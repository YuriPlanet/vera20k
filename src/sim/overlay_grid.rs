//! Per-cell mutable overlay state — runtime fork of the immutable map OverlayPack.
//!
//! Mirrors CellClass +0x44 (OverlayTypeIndex) and +0x11E (OverlayData) from gamemd.exe.
//! Seeded from map data at init, mutated during gameplay by ore growth, wall damage,
//! and bridge overlay damage.
//!
//! Dependency rules: depends on map/overlay (OverlayEntry for seeding).
//! Never depends on render/, ui/, audio/, net/.

use crate::map::authored_overlay::{FinalizedOverlayCell, FinalizedOverlayPayload};
use crate::map::overlay::{OverlayDataPack, OverlayEntry};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::overlay_types::{
    NO_OVERLAY_ID, OverlayId, OverlayTypeRegistry, clears_tiberium_on_slope,
};
use crate::sim::intern::InternedId;
use crate::sim::pathfinding::zone_incremental::ZoneRepairKind;
use crate::util::direction::DIRECTION_DELTAS;
use crate::util::native_x87::object_distance;

/// The overlay index `BuildingClass::AfterDestruction` stamps on a destroyed
/// building's foundation (`MOV [ESI+0x44],0xEF` at `0x0044202C`). Retail
/// `[OverlayTypes]` puts `RUBBLE_OVERLAY` (`IsRubble=yes`) there.
pub const RUBBLE_OVERLAY_INDEX: OverlayId = 0xEF;

/// Building facts consumed by the one-shot map-wall owner reconstruction pass.
/// Callers preserve BuildingClass allocation order in this slice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MapWallOwnerCandidate {
    pub owner: InternedId,
    pub world_x: i32,
    pub world_y: i32,
    pub world_z: i32,
    pub object_alive: bool,
    pub cell_marked: bool,
    pub house_wall_owner: bool,
}

/// Per-cell mutable overlay state — mirrors CellClass +0x44 / +0x11E.
///
/// The save wire keeps an `Option<u8>` low byte in `overlay_id`'s place and
/// stores the high byte in `overlay_id_high`, a field every writer before the
/// 65535-overlay-id change lacked. A converted cell therefore gains one zero
/// byte and keeps its id: the old byte could only hold 0..=254. `Serialize`
/// and `Deserialize` are written by hand for that pair; the field here stays
/// a `u16` id so every reader keeps using it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct OverlayCell {
    /// Overlay type index into OverlayTypeRegistry. None = no overlay.
    pub overlay_id: Option<OverlayId>,
    /// Multi-purpose data byte:
    /// - Ore/gems (Tiberium=true): density 0-11 (SHP frame index)
    /// - Walls (Wall=true): (damage_level << 4) | connectivity_bitmask
    ///   Connectivity: N=1, E=2, S=4, W=8
    /// - Bridges: damage state 0-17 (EW 0-8, NS 9-17)
    /// - Other: raw frame index
    pub overlay_data: u8,
    /// Owning house for a placed wall. Map-pack overlays start unowned.
    ///
    /// A cleared GAWALL/NAWALL cell may retain this value after native's
    /// isolated-neighbor cleanup. It is inert while `overlay_id` is `None` and
    /// is overwritten by the next placement.
    pub wall_owner: Option<InternedId>,
    /// The destroyed building type whose rubble this cell draws
    /// (`CellClass+0x40`). Only `BuildingClass::AfterDestruction @
    /// 0x00441F60` writes it: null on every foundation cell, then the type on
    /// the origin cell. The overlay draws read it only under an `IsRubble`
    /// identity (`0x0047F6A0`, `0x0047F510`), which no other runtime writer
    /// creates, so the whole-cell overlay writers resetting it is invisible.
    /// Serialized but not hashed: no simulation reader.
    pub rubble_building_type: Option<InternedId>,
}

impl OverlayCell {
    /// The saved field names, in wire order. `overlay_id_high` sits directly
    /// after the low byte so a conversion inserts it without moving the id.
    const SAVED_FIELDS: &'static [&'static str] = &[
        "overlay_id",
        "overlay_id_high",
        "overlay_data",
        "wall_owner",
        "rubble_building_type",
    ];

    /// The low and high bytes the wire stores for this cell's id.
    fn saved_id_bytes(self) -> (Option<u8>, Option<u8>) {
        match self.overlay_id {
            Some(id) => (
                Some(id.to_le_bytes()[0]),
                if id > u16::from(u8::MAX) {
                    Some(id.to_le_bytes()[1])
                } else {
                    None
                },
            ),
            None => (None, None),
        }
    }

    /// This cell's state hash record. `rubble_building_type` has no
    /// simulation reader (see its note), so the hash leaves it out.
    #[inline]
    pub fn hash_record(&self) -> [u8; 9] {
        let Self {
            overlay_id,
            overlay_data,
            wall_owner,
            rubble_building_type: _,
        } = *self;
        let [id0, id1] = overlay_id.unwrap_or(0).to_le_bytes();
        let [o0, o1, o2, o3] = wall_owner.map_or(0, InternedId::index).to_le_bytes();
        [
            u8::from(overlay_id.is_some()),
            id0,
            id1,
            overlay_data,
            u8::from(wall_owner.is_some()),
            o0,
            o1,
            o2,
            o3,
        ]
    }
}

impl serde::Serialize for OverlayCell {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;

        if self.overlay_id == Some(NO_OVERLAY_ID) {
            return Err(serde::ser::Error::custom(
                "overlay id 65535 is the no-overlay sentinel",
            ));
        }
        let (low, high) = self.saved_id_bytes();
        let mut cell = serializer.serialize_struct("OverlayCell", Self::SAVED_FIELDS.len())?;
        cell.serialize_field(Self::SAVED_FIELDS[0], &low)?;
        cell.serialize_field(Self::SAVED_FIELDS[1], &high)?;
        cell.serialize_field(Self::SAVED_FIELDS[2], &self.overlay_data)?;
        cell.serialize_field(Self::SAVED_FIELDS[3], &self.wall_owner)?;
        cell.serialize_field(Self::SAVED_FIELDS[4], &self.rubble_building_type)?;
        cell.end()
    }
}

impl<'de> serde::Deserialize<'de> for OverlayCell {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Fields;

        impl<'de> serde::de::Visitor<'de> for Fields {
            type Value = OverlayCell;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("an overlay cell")
            }

            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> Result<Self::Value, A::Error> {
                let low: Option<u8> = seq.next_element()?.unwrap_or(None);
                let high: Option<u8> = seq.next_element()?.unwrap_or(None);
                let overlay_data: u8 = seq.next_element()?.unwrap_or(0);
                let wall_owner: Option<InternedId> = seq.next_element()?.unwrap_or(None);
                let rubble_building_type: Option<InternedId> = seq.next_element()?.unwrap_or(None);
                let overlay_id = low.map(|low| u16::from(high.unwrap_or(0)) << 8 | u16::from(low));
                if overlay_id == Some(NO_OVERLAY_ID) {
                    return Err(serde::de::Error::custom(
                        "overlay id 65535 is the no-overlay sentinel",
                    ));
                }
                Ok(OverlayCell {
                    overlay_id,
                    overlay_data,
                    wall_owner,
                    rubble_building_type,
                })
            }
        }

        deserializer.deserialize_struct("OverlayCell", OverlayCell::SAVED_FIELDS, Fields)
    }
}

/// Per-overlay-ID cell counts and 65536-bit presence mask for O(1) map-wide
/// wall/crate checks. Derived cache; never serialized or hashed.
#[derive(Debug, Clone)]
struct OverlayPresence {
    counts: Vec<u32>,
    present_ids: Vec<u64>,
    /// One past the highest word `present_ids` has ever set, so a map-wide
    /// mask test walks the ids the map actually places instead of all 1024
    /// words: plain-cell facts ask this per cell, and a map's ore alone
    /// never intersects a wall/crate mask. Only grows; a cleared id leaves
    /// its zeroed word in the walked prefix.
    present_words: usize,
}

impl Default for OverlayPresence {
    fn default() -> Self {
        Self {
            counts: vec![0; usize::from(u16::MAX) + 1],
            present_ids: vec![0; (usize::from(u16::MAX) + 1).div_ceil(64)],
            present_words: 0,
        }
    }
}

impl OverlayPresence {
    #[inline]
    fn add(&mut self, id: OverlayId) {
        let idx = usize::from(id);
        self.counts[idx] += 1;
        self.present_ids[idx >> 6] |= 1u64 << (idx & 63);
        self.present_words = self.present_words.max((idx >> 6) + 1);
    }

    #[inline]
    fn remove(&mut self, id: OverlayId) -> bool {
        let idx = usize::from(id);
        let Some(next) = self.counts[idx].checked_sub(1) else {
            return false;
        };
        self.counts[idx] = next;
        if next == 0 {
            self.present_ids[idx >> 6] &= !(1u64 << (idx & 63));
        }
        true
    }

    #[inline]
    fn matches_mask(&self, mask: &[u64]) -> bool {
        let words = self.present_words.min(mask.len());
        self.present_ids[..words]
            .iter()
            .zip(&mask[..words])
            .any(|(&present, &masked)| present & masked != 0)
    }
}

/// Mutable overlay state grid — seeded from map [OverlayPack] at init,
/// mutated during gameplay by ore growth, wall damage, bridge damage.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct OverlayGrid {
    width: u16,
    height: u16,
    /// Synced in chunks into the presentation copy (docs/en/sim-thread.md).
    cells: crate::util::synced::ChunkedVec<OverlayCell>,
    /// Retained wall and Foot contribution to CellClass+0x122, one byte per
    /// cell. It is the sole wall authority, even when all zero: final wall
    /// identities are never scanned as a substitute.
    retained_neighbor_counts: crate::util::synced::SyncedBytePlane,
    /// Derived overlay-ID presence counts and bitmask for O(1) wall/crate
    /// checks. `None` after deserialization or `cell_mut_for_test` (answers
    /// conservatively `true`). Never serialized or hashed.
    #[serde(skip, default)]
    presence: Option<Box<OverlayPresence>>,
    /// Cells mutated this tick — drained by Simulation's end-of-frame finalizer
    /// before the authoritative hash. Not part of game state; never serialized.
    #[serde(skip, default)]
    dirty_cells: Vec<(u16, u16)>,
    /// Test-only epoch bumped by mutators that can change overlay identity or
    /// retained neighbor bytes at the public and wall-transaction entry points.
    #[cfg(any(test, feature = "test-support"))]
    #[serde(skip)]
    mutation_epoch: u64,
    /// Projectile work stays valid across ore growth and foot traffic.
    /// Wall edits invalidate it.
    #[serde(skip)]
    wall_plane_epoch: u64,
    /// Cells whose overlay identity was erased this tick *without* a native
    /// attribute recalc. Presentation must drop their render entry, but
    /// `CrateSlot__RemoveCrateOverlayFromCell @ 0x004A1AA0` ends at its two
    /// field writes with no `CellClass::RecalcAttributes @ 0x0047D2B0` tail —
    /// so the cell keeps the land type the removed overlay gave it, and these
    /// coordinates must NOT enter `dirty_cells`, whose frame-tail drain
    /// re-derives land, speed and zone from the pristine tile.
    /// Not part of game state; never serialized.
    #[serde(skip, default)]
    removed_render_cells: Vec<(u16, u16)>,
    /// Coordinates whose synchronous overlay recalc changed movement authority,
    /// in first-seen order. `Simulation` publishes each through the one-cell
    /// navigation owner at its next path reader or the frame tail, whichever
    /// comes first; zone IDs stay with the mutation owner's native helper.
    #[serde(skip, default)]
    synchronous_navigation_cells: Vec<(u16, u16)>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct OverlayRecalcOutcome {
    pub navigation_changed: bool,
    pub zone_changed: bool,
}

impl crate::sim::sim_geo::BridgeOverlayLookup for OverlayGrid {
    #[inline]
    fn has_intact_bridge_sprite(&self, rx: u16, ry: u16, raw_flags: u32) -> bool {
        crate::sim::bridge_state::cell_render_state(self.cell(rx, ry), raw_flags).is_some()
    }
}

impl OverlayGrid {
    /// Create an empty grid with no overlays and an all-zero wall plane.
    pub fn new(width: u16, height: u16) -> Self {
        let count = width as usize * height as usize;
        Self {
            width,
            height,
            cells: crate::util::synced::ChunkedVec::filled(OverlayCell::default(), count),
            retained_neighbor_counts: vec![0; count].into(),
            presence: Some(Box::default()),
            dirty_cells: Vec::new(),
            #[cfg(any(test, feature = "test-support"))]
            mutation_epoch: 0,
            wall_plane_epoch: 0,
            removed_render_cells: Vec::new(),
            synchronous_navigation_cells: Vec::new(),
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn seed_neighbor_counts_for_tests(&mut self, value: u8) {
        self.retained_neighbor_counts.fill(value);
        self.wall_plane_epoch = self.wall_plane_epoch.wrapping_add(1);
    }

    /// Consume the one finalized map payload. This boundary has no raw-pack,
    /// rules, source-filter, RNG, Mark, or Recalc capability.
    pub fn from_finalized_map_payload(payload: FinalizedOverlayPayload) -> Self {
        let (width, height, finalized, retained_neighbor_counts) = payload.into_parts();
        let expected = usize::from(width) * usize::from(height);
        assert_eq!(finalized.len(), expected, "finalized overlay cell shape");
        assert_eq!(
            retained_neighbor_counts.len(),
            expected,
            "finalized wall-neighbor plane shape"
        );
        let mut presence = Box::new(OverlayPresence::default());
        // Write straight into the live overlay chunks. A temporary vector
        // of the same cells would coexist with both storage layouts.
        let mut cells = crate::util::synced::ChunkedVec::new();
        for cell in finalized {
            let overlay_id = cell.overlay_id();
            if let Some(id) = overlay_id {
                presence.add(id);
            }
            cells.push(OverlayCell {
                overlay_id,
                overlay_data: cell.state(),
                wall_owner: None,
                rubble_building_type: None,
            });
        }
        Self {
            width,
            height,
            cells,
            retained_neighbor_counts: retained_neighbor_counts.into(),
            presence: Some(presence),
            dirty_cells: Vec::new(),
            #[cfg(any(test, feature = "test-support"))]
            mutation_epoch: 0,
            wall_plane_epoch: 0,
            removed_render_cells: Vec::new(),
            synchronous_navigation_cells: Vec::new(),
        }
    }

    /// Monotonic counter bumped on every write to `self.cells`. Never
    /// serialized or hashed.
    #[inline]
    pub fn cell_writes(&self) -> u64 {
        self.cells.writes()
    }

    #[inline]
    fn note_overlay_change(&mut self, old: Option<OverlayId>, new: Option<OverlayId>) {
        if old == new {
            return;
        }
        let Some(presence) = self.presence.as_deref_mut() else {
            return;
        };
        if let Some(prev) = old
            && !presence.remove(prev)
        {
            self.presence = None;
            return;
        }
        if let Some(next) = new {
            presence.add(next);
        }
    }

    /// Whether any cell currently holds a `Wall=yes` overlay. Conservatively
    /// answers `true` if presence tracking was invalidated (e.g. after save
    /// deserialization or `cell_mut_for_test`).
    #[inline]
    pub fn has_any_wall(&self, registry: &OverlayTypeRegistry) -> bool {
        self.presence
            .as_deref()
            .is_none_or(|p| p.matches_mask(registry.wall_mask()))
    }

    /// Whether any cell currently holds a `Wall=yes` or `Crate=yes` overlay.
    /// Conservatively answers `true` if presence tracking was invalidated.
    #[inline]
    pub fn has_any_wall_or_crate(&self, registry: &OverlayTypeRegistry) -> bool {
        self.presence
            .as_deref()
            .is_none_or(|p| p.matches_mask(registry.wall_or_crate_mask()))
    }

    /// Borrow the exact live CellClass identity/state pair for one load-time
    /// Recalc. Runtime-only owner metadata is deliberately excluded.
    pub fn finalized_map_cell(&self, rx: u16, ry: u16) -> Option<FinalizedOverlayCell> {
        index_of(self.width, self.height, rx, ry).map(|index| {
            let cell = &self.cells[index];
            FinalizedOverlayCell::from_parts(
                cell.overlay_id.map_or(-1, i32::from),
                cell.overlay_data,
            )
        })
    }

    /// Whether [`Self::write_finalized_map_cell`] would leave the cell as it
    /// is.
    pub fn holds_finalized_map_cell(
        &self,
        rx: u16,
        ry: u16,
        finalized: FinalizedOverlayCell,
    ) -> bool {
        index_of(self.width, self.height, rx, ry).is_none_or(|index| {
            let cell = &self.cells[index];
            cell.overlay_id == finalized.overlay_id() && cell.overlay_data == finalized.state()
        })
    }

    /// Commit the one identity/state pair returned by the final authored-load
    /// Recalc without disturbing retained wall counts or later wall ownership.
    pub fn write_finalized_map_cell(
        &mut self,
        rx: u16,
        ry: u16,
        finalized: FinalizedOverlayCell,
    ) -> bool {
        let Some(index) = index_of(self.width, self.height, rx, ry) else {
            return false;
        };
        let old = self.cells[index].overlay_id;
        let new = finalized.overlay_id();
        let cell = &mut self.cells[index];
        cell.overlay_id = new;
        cell.overlay_data = finalized.state();
        self.note_overlay_change(old, new);
        true
    }

    /// Seed from parsed map overlay entries, bridges included.
    #[cfg(any(test, feature = "test-support"))]
    pub fn from_overlay_entries(entries: &[OverlayEntry], width: u16, height: u16) -> Self {
        let mut grid = Self::new(width, height);
        for entry in entries {
            if let Some(idx) = index_of(width, height, entry.rx, entry.ry) {
                let old = grid.cells[idx].overlay_id;
                grid.cells[idx] = OverlayCell {
                    overlay_id: Some(entry.overlay_id),
                    overlay_data: entry.frame,
                    wall_owner: None,
                    rubble_building_type: None,
                };
                grid.note_overlay_change(old, Some(entry.overlay_id));
            }
        }
        grid
    }

    /// Seed overlay identities from `[OverlayPack]`, then apply the raw
    /// `[OverlayDataPack]` byte to every cell when that pack is present.
    ///
    /// The native map reader performs the data-pack overwrite after stamping
    /// overlay identities, including cells whose overlay identity is empty.
    /// Initialization writes directly so it creates no runtime dirtiness.
    #[cfg(any(test, feature = "test-support"))]
    pub fn from_overlay_packs(
        entries: &[OverlayEntry],
        data: &OverlayDataPack,
        width: u16,
        height: u16,
    ) -> Self {
        let mut grid = Self::from_overlay_entries(entries, width, height);
        if data.is_present() {
            for ry in 0..height {
                for rx in 0..width {
                    let idx = ry as usize * width as usize + rx as usize;
                    grid.cells[idx].overlay_data = data.byte_at(rx, ry);
                }
            }
        }
        grid
    }

    /// The random-map generator's overlays, written into their cells the way
    /// the generator writes them. Native never runs `OverlayClass::Mark` for
    /// them: `ReadMapOverlayPacks @ 0x005FD2E0` has one caller,
    /// `InitializeScenarioFromINI` (`0x00687A34`), which a generated launch
    /// reaches only through `RandomMapGenerator::InitMapFromSyntheticINI @
    /// 0x00599650` (`0x00598A74`), on a synthetic INI with no overlay packs
    /// and before any overlay exists. The generator then stores each overlay
    /// index (`CellClass+0x44`) and data byte (`+0x11E`) itself, with no
    /// `OverlayClass` constructed: ore through
    /// `RandomMapGenerator::CreateTiberium` (`0x00598EF4`, writer
    /// `0x005A28C0`), rocks through `0x005A3AE0` (`0x00599232`), low-bridge
    /// decks through `0x0058F2C0`. So no slope, art, crate or passability
    /// gate applies, no crate sentinel is written and no wall neighbour count
    /// moves; `CellClass::RecalcAttributes` afterwards clears the resources
    /// the slope rule rejects, data included.
    pub fn from_generated_overlays(
        entries: &[OverlayEntry],
        data: &OverlayDataPack,
        terrain: &mut ResolvedTerrainGrid,
        registry: &OverlayTypeRegistry,
    ) -> Self {
        let width = terrain.width();
        let height = terrain.height();
        let mut grid = Self::new(width, height);
        for entry in entries {
            if let Some(index) = terrain.index(entry.rx, entry.ry) {
                let old = grid.cells[index].overlay_id;
                grid.cells[index].overlay_id = Some(entry.overlay_id);
                grid.note_overlay_change(old, Some(entry.overlay_id));
            }
        }
        if data.is_present() {
            for ry in 0..height {
                for rx in 0..width {
                    if let Some(index) = terrain.index(rx, ry) {
                        grid.cells[index].overlay_data = data.byte_at(rx, ry);
                    }
                }
            }
        }
        for entry in entries {
            recalc_overlay_passability(&mut grid, terrain, registry, entry.rx, entry.ry);
        }
        grid
    }

    /// Rectangular physical overlay identity tiles, with canonical save and
    /// presentation order. Presence and Dummy stay coordinator-owned.
    pub fn enable_regional_storage(&mut self, tile: u16) -> bool {
        let installed = self.cells.enable_regional_storage(self.width, self.height, tile);
        let counts = self.retained_neighbor_counts.enable_regional_storage(self.width, self.height, tile);
        installed || counts
    }

    pub fn regional_storage_summary(&self) -> Option<(u16, usize, usize)> {
        self.cells.regional_summary()
    }

    pub fn neighbor_storage_summary(&self) -> Option<(u16, usize, usize)> {
        self.retained_neighbor_counts.regional_summary()
    }

    /// Read cell at (rx, ry). Returns default (no overlay) for out-of-bounds.
    /// Every cell in row-major order (`ry * width + rx`).
    #[inline]
    pub fn cells(&self) -> &crate::util::synced::ChunkedVec<OverlayCell> {
        &self.cells
    }

    #[inline]
    pub fn cell(&self, rx: u16, ry: u16) -> &OverlayCell {
        match index_of(self.width, self.height, rx, ry) {
            Some(idx) => &self.cells[idx],
            None => &DEFAULT_CELL,
        }
    }

    /// Epoch of mutating entry points; see the field note.
    #[cfg(any(test, feature = "test-support"))]
    pub fn mutation_epoch(&self) -> u64 {
        self.mutation_epoch
    }

    /// Bump the test-only `mutation_epoch`; a no-op in other builds.
    #[inline]
    fn bump_mutation_epoch(&mut self) {
        #[cfg(any(test, feature = "test-support"))]
        {
            self.mutation_epoch = self.mutation_epoch.wrapping_add(1);
        }
    }

    /// Mutable access to cell. Panics if out-of-bounds.
    #[cfg(any(test, feature = "test-support"))]
    pub fn cell_mut_for_test(&mut self, rx: u16, ry: u16) -> &mut OverlayCell {
        self.bump_mutation_epoch();
        self.presence = None;
        let idx =
            index_of(self.width, self.height, rx, ry).expect("OverlayGrid::cell_mut out of bounds");
        &mut self.cells[idx]
    }

    /// Empty the whole cell without dirty-cell or neighbor bookkeeping: a
    /// resource that cannot lie on its slope ([`recalc_overlay_passability`])
    /// and the resource under an authored terrain object at map load.
    /// Panics if out-of-bounds.
    pub fn clear_cell_silently(&mut self, rx: u16, ry: u16) {
        self.bump_mutation_epoch();
        let idx = index_of(self.width, self.height, rx, ry)
            .expect("OverlayGrid::clear_cell_silently out of bounds");
        let old = self.cells[idx].overlay_id;
        self.cells[idx] = OverlayCell::default();
        self.note_overlay_change(old, None);
    }

    /// Update only CellClass's bridge-overlay identity.
    ///
    /// Bridge damage/repair owns neither OverlayData nor wall ownership, and
    /// it performs its terrain recalc synchronously in the world cascade. This
    /// deliberately avoids the ordinary dirty-cell channel used by independent
    /// runtime overlay placement/removal.
    pub fn write_bridge_overlay_identity(&mut self, rx: u16, ry: u16, overlay_byte: u8) -> bool {
        let Some(idx) = index_of(self.width, self.height, rx, ry) else {
            return false;
        };
        let overlay_id = (overlay_byte != u8::MAX).then_some(OverlayId::from(overlay_byte));
        let old = self.cells[idx].overlay_id;
        if old == overlay_id {
            return false;
        }
        self.cells[idx].overlay_id = overlay_id;
        self.note_overlay_change(old, overlay_id);
        true
    }

    /// Wall edits invalidate any projectile work that read the old walls.
    #[inline]
    pub fn blocker_plane_epoch(&self) -> u64 {
        self.wall_plane_epoch
    }

    /// Read the retained wall and Foot contribution plane. All-zero is
    /// authoritative and must not fall back to a final-identity scan.
    #[inline]
    pub fn retained_neighbor_counts(&self) -> &crate::util::synced::SyncedBytePlane {
        &self.retained_neighbor_counts
    }

    /// Foot counter loops use one saved packed source for all eight probes,
    /// unlike wall Adjacent_Cell which rereads a potentially restamped Dummy.
    pub fn adjust_foot_neighbor_source(
        &mut self,
        terrain: Option<&ResolvedTerrainGrid>,
        source: (i16, i16),
        add: bool,
    ) {
        self.bump_mutation_epoch();
        let terrain = terrain.expect("retained neighbor counts need native CellClass lookup");
        // Around an interior source each probe's lookup finds the real cell
        // its coordinate gives, without a side effect, so its counter's
        // index is the source's plus the step.
        if let (Ok(x), Ok(y)) = (u16::try_from(source.0), u16::try_from(source.1))
            && (self.width, self.height) == (terrain.width(), terrain.height())
            && terrain
                .interior_cells()
                .is_some_and(|interior| interior.contains((x, y)))
        {
            let index = usize::from(y) * usize::from(self.width) + usize::from(x);
            for (dx, dy) in DIRECTION_DELTAS {
                let step = dy as isize * self.width as isize + dx as isize;
                self.adjust_foot_neighbor_count(index.wrapping_add_signed(step), add);
            }
            return;
        }
        self.adjust_foot_neighbors_by_lookup(terrain, source, add);
    }

    /// [`Self::adjust_foot_neighbor_source`]'s eight probes, each through
    /// the native lookup.
    fn adjust_foot_neighbors_by_lookup(
        &mut self,
        terrain: &ResolvedTerrainGrid,
        source: (i16, i16),
        add: bool,
    ) {
        for (dx, dy) in DIRECTION_DELTAS {
            let target = native_runtime_overlay_cell_lookup(
                self.width,
                self.height,
                Some(terrain),
                i32::from(source.0.wrapping_add(dx as i16)),
                i32::from(source.1.wrapping_add(dy as i16)),
            );
            match target {
                Some(NativeRuntimeOverlayCell::Real(x, y)) => {
                    let index = usize::from(y) * usize::from(self.width) + usize::from(x);
                    self.adjust_foot_neighbor_count(index, add);
                }
                Some(NativeRuntimeOverlayCell::Dummy) => {
                    terrain.shared_cell_dummy().adjust_neighbor_count(add)
                }
                None => unreachable!("native lookup always yields CellClass"),
            }
        }
    }

    /// One Foot source's probe of the real cell at `index`.
    fn adjust_foot_neighbor_count(&mut self, index: usize, add: bool) {
        let count = &mut self.retained_neighbor_counts[index];
        *count = if add {
            count.wrapping_add(1)
        } else {
            count.wrapping_sub(1)
        };
    }

    fn adjust_retained_wall_neighbor_source(
        &mut self,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
        rx: u16,
        ry: u16,
        add: bool,
    ) {
        self.adjust_retained_wall_neighbor_source_target(
            resolved_terrain,
            NativeRuntimeOverlayCell::Real(rx, ry),
            add,
        );
    }

    fn adjust_retained_wall_neighbor_source_target(
        &mut self,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
        source: NativeRuntimeOverlayCell,
        add: bool,
    ) {
        self.bump_mutation_epoch();
        self.wall_plane_epoch = self.wall_plane_epoch.wrapping_add(1);
        // Native wall lifecycle evidence: OverlayClass::Mark increments at
        // 0x005FC762..0x005FC775; DestroyOverlay decrements at
        // 0x00481070..0x00481082; cleanup auto-removal's conditional decrement
        // uses the zone comparison returned by recalculate_runtime_cell below.
        let (width, height) = (self.width, self.height);
        let counts = &mut self.retained_neighbor_counts;
        let terrain = resolved_terrain
            .expect("retained wall-neighbor authority requires resolved CellClass lookup state");
        assert_eq!(
            (width, height),
            (terrain.width(), terrain.height()),
            "retained wall-neighbor authority must match resolved terrain"
        );
        assert_eq!(
            counts.len(),
            usize::from(width) * usize::from(height),
            "retained wall-neighbor authority must match overlay shape"
        );

        for (dx, dy) in DIRECTION_DELTAS {
            // Adjacent_Cell rereads the receiver's packed coordinate for each
            // probe. This matters when the receiver itself is the shared
            // dummy: a miss restamps +0x24 before the next direction.
            let Some((base_x, base_y)) = native_runtime_overlay_target_coord(Some(terrain), source)
            else {
                continue;
            };
            let Some(NativeRuntimeOverlayCell::Real(nx, ny)) = native_runtime_overlay_cell_lookup(
                width,
                height,
                Some(terrain),
                base_x + dx,
                base_y + dy,
            ) else {
                // The lookup already stamped the shared fallback identity.
                // Its counter lives with that identity, not in the real plane.
                terrain.shared_cell_dummy().adjust_neighbor_count(add);
                continue;
            };
            let Some(index) = index_of(width, height, nx, ny) else {
                continue;
            };
            counts[index] = if add {
                counts[index].wrapping_add(1)
            } else {
                counts[index].wrapping_sub(1)
            };
        }
    }

    /// One wrapping increment of `CellClass+0x122` on a cell
    /// `OverlayClass::Mark`'s wall tail resolved (`0x005FC762..0x005FC773`).
    /// The shared dummy keeps its own count.
    pub fn increment_retained_wall_neighbor_count(
        &mut self,
        resolved_terrain: &ResolvedTerrainGrid,
        cell: crate::map::cell_index::NativeCellIdentity,
    ) {
        self.bump_mutation_epoch();
        let crate::map::cell_index::NativeCellIdentity::Real(_) = cell else {
            resolved_terrain
                .shared_cell_dummy()
                .adjust_neighbor_count(true);
            return;
        };
        let (x, y) = resolved_terrain.native_cell_coord(cell);
        let Some(index) = index_of(self.width, self.height, x as u16, y as u16) else {
            return;
        };
        self.wall_plane_epoch = self.wall_plane_epoch.wrapping_add(1);
        self.retained_neighbor_counts[index] = self.retained_neighbor_counts[index].wrapping_add(1);
    }

    pub fn remove_retained_wall_neighbor_source(
        &mut self,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
        rx: u16,
        ry: u16,
    ) {
        self.bump_mutation_epoch();
        self.adjust_retained_wall_neighbor_source(resolved_terrain, rx, ry, false);
    }

    fn remove_retained_wall_neighbor_source_target(
        &mut self,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
        source: NativeRuntimeOverlayCell,
    ) {
        self.adjust_retained_wall_neighbor_source_target(resolved_terrain, source, false);
    }

    /// Remove overlay from cell entirely. Returns previous overlay_id if any.
    pub fn clear_overlay(&mut self, rx: u16, ry: u16) -> Option<OverlayId> {
        self.bump_mutation_epoch();
        let idx = index_of(self.width, self.height, rx, ry)?;
        let prev = self.cells[idx].overlay_id;
        self.cells[idx] = OverlayCell::default();
        self.note_overlay_change(prev, None);
        self.dirty_cells.push((rx, ry));
        prev
    }

    /// Place overlay at cell.
    pub fn place_overlay(&mut self, rx: u16, ry: u16, overlay_id: OverlayId, data: u8) {
        self.bump_mutation_epoch();
        if let Some(idx) = index_of(self.width, self.height, rx, ry) {
            let prev = self.cells[idx].overlay_id;
            self.cells[idx] = OverlayCell {
                overlay_id: Some(overlay_id),
                overlay_data: data,
                wall_owner: None,
                rubble_building_type: None,
            };
            self.note_overlay_change(prev, Some(overlay_id));
            self.dirty_cells.push((rx, ry));
        }
    }

    /// `OverlayClass::Mark @ 0x005FC570`'s literal `CellClass+0x44` store,
    /// without the `RecalcAttributes` tail. Mark interleaves its data stores,
    /// wall cleanup, germination and CellAnim before its own Recalc. A bridge
    /// identity also projects the terrain's bridge layer and deck, so a caller
    /// that can place one passes the terrain; ore placement passes none.
    /// False outside the grid or for an unregistered type.
    pub fn write_mark_identity(
        &mut self,
        resolved_terrain: Option<&mut ResolvedTerrainGrid>,
        registry: &OverlayTypeRegistry,
        rx: u16,
        ry: u16,
        overlay_id: OverlayId,
    ) -> bool {
        let wrote = self
            .write_identity_fields(resolved_terrain, registry, (rx, ry), overlay_id, None)
            .is_some();
        if wrote {
            self.bump_mutation_epoch();
        }
        wrote
    }

    /// The literal `CellClass+0x11E` store, with or without an identity and
    /// without a dirty entry or Recalc: `OverlayClass::Mark`'s data stores and
    /// the stores that follow an Overlay constructor
    /// (`CellClass::PlaceTiberium @ 0x004872A0`, `AnimClass::AI @
    /// 0x00424155`), and map-load germination's densities. False outside the
    /// grid.
    pub fn write_cell_data(&mut self, rx: u16, ry: u16, overlay_data: u8) -> bool {
        let Some(idx) = index_of(self.width, self.height, rx, ry) else {
            return false;
        };
        self.bump_mutation_epoch();
        self.cells[idx].overlay_data = overlay_data;
        true
    }

    /// `BuildingClass::AfterDestruction @ 0x00441F60`'s foundation-cell
    /// write: `CellClass+0x44 = 0xEF` (the rubble overlay index) and
    /// `+0x40 = NULL` (`0x0044202C..0x00442033`). The data byte (`+0x11E`)
    /// and wall owner keep their values; the caller runs the RecalcAttributes
    /// tail ([`Self::recalculate_runtime_cell`]). False when the cell is
    /// outside the grid or the table has no index 0xEF.
    pub fn write_rubble_fields(
        &mut self,
        resolved_terrain: &mut ResolvedTerrainGrid,
        registry: &OverlayTypeRegistry,
        rx: u16,
        ry: u16,
    ) -> bool {
        let Some(idx) = self.write_identity_fields(
            Some(resolved_terrain),
            registry,
            (rx, ry),
            RUBBLE_OVERLAY_INDEX,
            None,
        ) else {
            return false;
        };
        self.cells[idx].rubble_building_type = None;
        true
    }

    /// The literal `CellClass+0x44` store, with `+0x11E` when `overlay_data`
    /// is given; a bridge identity projects the terrain's bridge layer when
    /// the terrain is given. No Recalc tail. Returns the cell index, or `None` outside the grid or
    /// for an unregistered type.
    fn write_identity_fields(
        &mut self,
        resolved_terrain: Option<&mut ResolvedTerrainGrid>,
        registry: &OverlayTypeRegistry,
        (rx, ry): (u16, u16),
        overlay_id: OverlayId,
        overlay_data: Option<u8>,
    ) -> Option<usize> {
        let idx = index_of(self.width, self.height, rx, ry)?;
        registry.flags(overlay_id)?;
        let prev = self.cells[idx].overlay_id;
        let cell = &mut self.cells[idx];
        cell.overlay_id = Some(overlay_id);
        if let Some(overlay_data) = overlay_data {
            cell.overlay_data = overlay_data;
        }
        self.note_overlay_change(prev, Some(overlay_id));
        self.dirty_cells.push((rx, ry));
        if let Some(terrain) = resolved_terrain {
            terrain.set_runtime_overlay_bridge_identity(rx, ry, overlay_id);
        }
        Some(idx)
    }

    /// AfterDestruction's origin-cell write, `CellClass+0x40 = Type`
    /// (`0x00442082`), after every foundation cell took the rubble overlay.
    pub fn set_rubble_building_type(
        &mut self,
        rx: u16,
        ry: u16,
        building_type: InternedId,
    ) -> bool {
        let Some(idx) = index_of(self.width, self.height, rx, ry) else {
            return false;
        };
        self.cells[idx].rubble_building_type = Some(building_type);
        self.dirty_cells.push((rx, ry));
        true
    }

    /// Erase the two literal CellClass overlay fields a crate removal clears.
    ///
    /// `CrateSlot__RemoveCrateOverlayFromCell @ 0x004A1AA0` writes
    /// `CellClass+0x44 = -1` (`0x004A1BE1`) and `CellClass+0x11E = 0`
    /// (`0x004A1BE8`) after its screen-dirty request and changes no other
    /// field, so this deliberately keeps `wall_owner`, the terrain's bridge
    /// layer and every Recalc-derived attribute — unlike
    /// [`OverlayGrid::clear_overlay`], which resets the whole cell. The random
    /// placer admits only cells without an overlay, so in stock rules a
    /// removal never undoes a bridge identity.
    pub fn clear_crate_mark_fields(&mut self, rx: u16, ry: u16) -> bool {
        let Some(idx) = index_of(self.width, self.height, rx, ry) else {
            return false;
        };
        let prev = self.cells[idx].overlay_id;
        self.cells[idx].overlay_id = None;
        self.cells[idx].overlay_data = 0;
        self.note_overlay_change(prev, None);
        self.removed_render_cells.push((rx, ry));
        true
    }

    /// Drain the coordinates whose overlay identity was erased without a
    /// recalc. The frame finalizer forwards these to presentation so the
    /// removed sprite stops drawing.
    pub fn take_removed_render_cells(&mut self) -> Vec<(u16, u16)> {
        std::mem::take(&mut self.removed_render_cells)
    }

    /// Write only the raw `CellClass::OverlayData` byte and emit the setter's
    /// immediate radar-dirty event. High-bridge setters do this even when the
    /// target cell has no overlay identity yet.
    pub fn write_crate_mark_data_field(&mut self, rx: u16, ry: u16, overlay_data: u8) -> bool {
        if !self.write_literal_bridge_state(rx, ry, overlay_data) {
            return false;
        }
        self.dirty_cells.push((rx, ry));
        true
    }

    /// Literal47E040 +11E store, including cells without an overlay. Its
    /// caller owns the later fallout/radar sequence; no Recalc receipt here.
    pub fn write_literal_bridge_state(&mut self, rx: u16, ry: u16, overlay_data: u8) -> bool {
        let Some(idx) = index_of(self.width, self.height, rx, ry) else {
            return false;
        };
        self.cells[idx].overlay_data = overlay_data;
        true
    }

    /// Literal576BA0 / AreaDamage48A2F0 +44=-1. Keep
    /// the state, wall owner and retained attributes; only presentation drops
    /// the removed identity. This must not enqueue a frame-tail Recalc.
    pub fn clear_literal_overlay_identity(&mut self, rx: u16, ry: u16) -> bool {
        self.bump_mutation_epoch();
        let Some(idx) = index_of(self.width, self.height, rx, ry) else {
            return false;
        };
        let prev = self.cells[idx].overlay_id;
        self.cells[idx].overlay_id = None;
        self.note_overlay_change(prev, None);
        self.removed_render_cells.push((rx, ry));
        true
    }

    /// Building458A80's clear-site stores458B3F..458B48: erase a present
    /// overlay's identity/data/rubble reference, retaining the wall owner and
    /// all Recalc-derived cell attributes. There is no neighbor or Recalc
    /// callback here; subsequent Limbo/Unlimbo supplies its own cell callbacks.
    pub fn clear_building_placement_fields(
        &mut self,
        terrain: &ResolvedTerrainGrid,
        rx: u16,
        ry: u16,
    ) -> bool {
        let Some(idx) = index_of(self.width, self.height, rx, ry) else {
            return false;
        };
        let prev = self.cells[idx].overlay_id;
        if prev.is_none() {
            return false;
        }
        self.bump_mutation_epoch();
        self.cells[idx].overlay_id = None;
        self.cells[idx].overlay_data = 0;
        self.cells[idx].rubble_building_type = None;
        self.note_overlay_change(prev, None);
        self.removed_render_cells.push((rx, ry));
        // A coordinate outside the native allocation resolves to the shared
        // dummy, which clears its own identity and state.
        let cell = terrain.native_cell_identity((rx as i16, ry as i16));
        if cell == crate::map::cell_index::NativeCellIdentity::Dummy {
            terrain.shared_cell_dummy().set_overlay_fields(None, 0);
        }
        true
    }

    /// Pending overlay/radar dirty coordinates without consuming the runtime
    /// receipt. Initial presentation uses this to include every real cell
    /// written by a multi-cell startup Mark transaction.
    pub fn pending_dirty_cells(&self) -> &[(u16, u16)] {
        &self.dirty_cells
    }

    /// Cell47D210, called by InitCellAttributes568E16 after Buildings load.
    /// Building5F6360 receives the Cell as its target (47D278..27B): its
    /// RTTI487E60 is11, so no Building-target foundation discount applies.
    /// Strict signed improvement from INT_MAX preserves the first tie.
    /// Source: original47D210..47D2A6; shared numeric controls are consumed by
    /// `recruit_oracle_tests::object_distance_matches_the_original`
    /// (`vera20k-sim-teams`).
    pub fn reconstruct_map_wall_owners(
        &mut self,
        resolved_terrain: &ResolvedTerrainGrid,
        registry: &OverlayTypeRegistry,
        buildings: &[MapWallOwnerCandidate],
    ) {
        for ry in 0..self.height {
            for rx in 0..self.width {
                let Some(idx) = index_of(self.width, self.height, rx, ry) else {
                    continue;
                };
                let is_wall = self.cells[idx]
                    .overlay_id
                    .and_then(|id| registry.flags(id))
                    .is_some_and(|flags| flags.wall);
                if !is_wall {
                    continue;
                }

                self.cells[idx].wall_owner = None;
                let Some(cell) = resolved_terrain.cell(rx, ry) else {
                    continue;
                };
                let Some(wall) = crate::sim::sim_geo::CellRef::Real(cell).center_coordinate()
                else {
                    continue;
                };
                let mut best_distance = i32::MAX;
                let mut best_owner = None;
                for building in buildings {
                    if !building.object_alive || !building.cell_marked || !building.house_wall_owner
                    {
                        continue;
                    }
                    let distance = object_distance(
                        [building.world_x, building.world_y, building.world_z],
                        [wall.x, wall.y, wall.z],
                        None,
                    );
                    if distance < best_distance {
                        best_distance = distance;
                        best_owner = Some(building.owner);
                    }
                }
                self.cells[idx].wall_owner = best_owner;
            }
        }
    }

    /// Stamp a player-owned wall overlay at a cell.
    #[cfg(any(test, feature = "test-support"))]
    pub fn place_owned_wall(
        &mut self,
        rx: u16,
        ry: u16,
        overlay_id: OverlayId,
        data: u8,
        owner: InternedId,
    ) {
        self.bump_mutation_epoch();
        self.stamp_wall_identity(rx, ry, overlay_id, data);
        self.set_wall_owner(rx, ry, owner);
    }

    /// Initialize a test wall fixture before assigning its owner. Runtime
    /// OverlayClass::Mark uses `write_mark_identity` to retain cell state.
    #[cfg(any(test, feature = "test-support"))]
    pub fn stamp_wall_identity(&mut self, rx: u16, ry: u16, overlay_id: OverlayId, data: u8) {
        self.bump_mutation_epoch();
        if let Some(idx) = index_of(self.width, self.height, rx, ry) {
            let prev = self.cells[idx].overlay_id;
            self.cells[idx] = OverlayCell {
                overlay_id: Some(overlay_id),
                overlay_data: data,
                wall_owner: None,
                rubble_building_type: None,
            };
            self.note_overlay_change(prev, Some(overlay_id));
            self.dirty_cells.push((rx, ry));
        }
    }

    pub fn set_wall_owner(&mut self, rx: u16, ry: u16, owner: InternedId) {
        self.bump_mutation_epoch();
        if let Some(idx) = index_of(self.width, self.height, rx, ry) {
            self.cells[idx].wall_owner = Some(owner);
        }
    }

    /// Clear type/data while retaining the wall owner.
    fn clear_overlay_preserving_owner(&mut self, rx: u16, ry: u16) -> Option<OverlayId> {
        self.bump_mutation_epoch();
        let idx = index_of(self.width, self.height, rx, ry)?;
        let prev = self.cells[idx].overlay_id;
        self.cells[idx].overlay_id = None;
        self.cells[idx].overlay_data = 0;
        self.note_overlay_change(prev, None);
        self.dirty_cells.push((rx, ry));
        prev
    }

    /// Update overlay_data in place (density change, damage increment).
    /// No-op if out-of-bounds or cell has no overlay.
    pub fn set_overlay_data(&mut self, rx: u16, ry: u16, data: u8) {
        self.bump_mutation_epoch();
        if let Some(idx) = index_of(self.width, self.height, rx, ry)
            && self.cells[idx].overlay_id.is_some()
        {
            self.cells[idx].overlay_data = data;
            self.dirty_cells.push((rx, ry));
        }
    }

    /// Iterate all cells that have an overlay (for hashing).
    pub fn iter_occupied(&self) -> impl Iterator<Item = (u16, u16, &OverlayCell)> {
        self.cells
            .iter()
            .enumerate()
            .filter_map(move |(idx, cell)| {
                if cell.overlay_id.is_some() {
                    let rx = (idx % self.width as usize) as u16;
                    let ry = (idx / self.width as usize) as u16;
                    Some((rx, ry, cell))
                } else {
                    None
                }
            })
    }

    /// Occupied cells as presentation entries carrying the full Cell+0x11E
    /// byte (wall connectivity plus damage nibble). Fresh map loads and saved
    /// worlds seed their overlay presentation from this one projection.
    pub fn occupied_entries(&self) -> Vec<OverlayEntry> {
        self.iter_occupied()
            .filter_map(|(rx, ry, cell)| {
                cell.overlay_id.map(|overlay_id| OverlayEntry {
                    rx,
                    ry,
                    overlay_id,
                    frame: cell.overlay_data,
                })
            })
            .collect()
    }

    #[inline]
    pub fn width(&self) -> u16 {
        self.width
    }

    #[inline]
    pub fn height(&self) -> u16 {
        self.height
    }

    /// Serialized cell storage must remain exactly width × height. Snapshot
    /// restoration validates this before any coordinate-indexed sweep.
    pub fn cell_storage_len(&self) -> usize {
        self.cells.len()
    }

    /// Recalculate one runtime mutation and queue its navigation receipt.
    /// A later unchanged projection cannot erase an earlier change: the
    /// receipt keeps first-seen order independently of the presentation
    /// dirty list until `Simulation` publishes it.
    ///
    /// Zone comparison serves ordered wall cleanup: CellClass cleanup
    /// @ 0x00480630 runs Recalc @ 0x00480969, compares old/new zone at
    /// 0x0048096E..0x00480977, then repairs the graph before its neighbor-count
    /// tail. The caller still owns those callbacks in their native slots.
    ///
    /// This is gamemd's own `CellClass::RecalcAttributes` call, so it makes
    /// the call's CliffBack neighbour reads before projecting the cell.
    pub fn recalculate_runtime_cell(
        &mut self,
        terrain: &mut ResolvedTerrainGrid,
        registry: &OverlayTypeRegistry,
        cell: (u16, u16),
    ) -> OverlayRecalcOutcome {
        terrain.read_cliff_back_neighbours(cell, registry.cliff_back_impassability());
        self.recalculate_deferred_cell(terrain, registry, cell)
    }

    /// [`Self::recalculate_runtime_cell`] for a Recalc whose neighbour reads
    /// its owner already made in their gamemd place: an ordinary Overlay's
    /// Mark that leaves the projection to its batch
    /// (`OverlayRecalc::DeferOrdinary`).
    pub fn recalculate_deferred_cell(
        &mut self,
        terrain: &mut ResolvedTerrainGrid,
        registry: &OverlayTypeRegistry,
        cell: (u16, u16),
    ) -> OverlayRecalcOutcome {
        self.bump_mutation_epoch();
        let old_zone = terrain.cell(cell.0, cell.1).map(|cell| cell.zone_type);
        let navigation_changed =
            recalc_overlay_passability(self, terrain, registry, cell.0, cell.1);
        let zone_changed = old_zone
            .zip(terrain.cell(cell.0, cell.1).map(|cell| cell.zone_type))
            .is_some_and(|(old, new)| old != new);
        if navigation_changed && !self.synchronous_navigation_cells.contains(&cell) {
            self.synchronous_navigation_cells.push(cell);
        }
        OverlayRecalcOutcome {
            navigation_changed,
            zone_changed,
        }
    }

    /// Whether [`Self::take_synchronous_navigation_cells`] would return any cell.
    #[inline]
    pub fn has_synchronous_navigation_cells(&self) -> bool {
        !self.synchronous_navigation_cells.is_empty()
    }

    /// Drain movement-authority changes after all inline overlay callbacks that
    /// precede the next path/zone reader have completed.
    pub fn take_synchronous_navigation_cells(&mut self) -> Vec<(u16, u16)> {
        std::mem::take(&mut self.synchronous_navigation_cells)
    }

    /// Drain the cells mutated since the last call. Simulation's frame
    /// finalizer recalculates their attributes and publishes navigation.
    ///
    /// Drained at the first frame boundary with rules, resolved terrain, and an
    /// overlay registry. Partial-input frames retain it so derived terrain and
    /// navigation cannot miss the mutation. Runtime-only; never serialized.
    pub fn take_dirty_cells(&mut self) -> Vec<(u16, u16)> {
        std::mem::take(&mut self.dirty_cells)
    }
}

/// Recompute overlay-driven fields on ResolvedTerrainCell after an overlay mutation.
///
/// Reads overlay_id from the grid, checks registry flags for reduced ZoneType,
/// computes new overlay_blocks / zone_type / land_type / speed_costs values, writes
/// them to resolved_terrain. Returns true if any passability- or zone-relevant value
/// changed (caller should trigger zone rebuild).
///
/// Mirrors gamemd.exe RecalcAttributes stage 3a, scoped to overlay->passability +
/// overlay->LandType (+0xEC).
///
/// Receipt-free projection for map admission, snapshot reconstruction, frame
/// finalizer replay and bridge-owned immediate publication. Ordinary runtime
/// overlay mutations use `OverlayGrid::recalculate_runtime_cell` to keep projection
/// and downstream notification together.
///
/// None of those uses is a gamemd Recalc call. The frame-end pass replays
/// cells whose Recalc ran inside the mutation. No load function calls
/// `CellClass::RecalcAttributes`, and MapClass::Resize's whole-map pass
/// (`0x00567110`, through `0x00568BB0`) comes before it reconstructs the
/// Dummy (`0x005670E7..0x005670F2`). The generator's own passes
/// (`0x0059937D`) cover the whole map, not its overlays. So this reads no
/// cell through the Map lookup and leaves the shared Dummy where it was.
pub fn recalc_overlay_passability(
    overlay_grid: &mut OverlayGrid,
    resolved_terrain: &mut ResolvedTerrainGrid,
    registry: &OverlayTypeRegistry,
    rx: u16,
    ry: u16,
) -> bool {
    let Some(slope_type) = resolved_terrain.cell(rx, ry).map(|cell| cell.slope_type) else {
        return false;
    };
    let mut overlay_id = overlay_grid.cell(rx, ry).overlay_id;
    let source_flags = overlay_id.and_then(|id| registry.flags(id));
    let mut cleared_resource_for_slope = false;
    if source_flags.is_some_and(|flags| clears_tiberium_on_slope(flags, slope_type)) {
        overlay_grid.clear_cell_silently(rx, ry);
        overlay_id = None;
        cleared_resource_for_slope = true;
    }
    let flags = overlay_id.and_then(|id| registry.flags(id));
    let land_flags = if cleared_resource_for_slope {
        source_flags
    } else {
        flags
    };
    // Do not short circuit the projection when literal storage was cleared.
    let projection_changed = resolved_terrain.apply_overlay_attributes(
        rx,
        ry,
        flags,
        land_flags,
        registry.cliff_back_rock(),
    );
    cleared_resource_for_slope || projection_changed
}

/// Ordered writes produced by one `DestroyOverlay` call, including its inline
/// recursive cardinal chain and fixed post-destruction cleanup fan-out.
#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WallMutationKind {
    DirectUpdated,
    DirectRemoved,
    CleanupUpdated,
    CleanupRemoved,
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WallMutation {
    pub rx: u16,
    pub ry: u16,
    pub kind: WallMutationKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WallDirtyStep {
    Tactical,
    Radar,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WallPointerTarget {
    Real(u16, u16),
    SharedDummy,
}

impl WallPointerTarget {
    pub fn from_cell(
        terrain: &ResolvedTerrainGrid,
        cell: crate::map::cell_index::NativeCellIdentity,
    ) -> Self {
        match cell {
            crate::map::cell_index::NativeCellIdentity::Real(index) => {
                let cell = terrain.draw_cell_at(index);
                Self::Real(cell.rx, cell.ry)
            }
            crate::map::cell_index::NativeCellIdentity::Dummy => Self::SharedDummy,
        }
    }
}

/// World-owned synchronous effects inside one native DestroyOverlay call.
/// Implementations publish dirty state, update live navigation authority, and
/// broadcast the distinct cell-pointer expiry callback. None can be
/// reconstructed from an after-return mutation list without losing native
/// recursive and cleanup-visit order.
pub trait WallDamageTransactionHost {
    fn wall_buildings(&self) -> Option<&dyn crate::sim::sim_geo::WallBuildingConnect>;

    fn dirty_step(&mut self, step: WallDirtyStep, packed_coord: (u16, u16));

    fn navigation_step(
        &mut self,
        terrain: &ResolvedTerrainGrid,
        overlays: &OverlayGrid,
        cell: (u16, u16),
        navigation_changed: bool,
        repair: ZoneRepairKind,
    );

    fn pointer_expired(&mut self, target: WallPointerTarget);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NativeRuntimeOverlayCell {
    Real(u16, u16),
    Dummy,
}

impl From<WallPointerTarget> for NativeRuntimeOverlayCell {
    fn from(target: WallPointerTarget) -> Self {
        match target {
            WallPointerTarget::Real(rx, ry) => Self::Real(rx, ry),
            WallPointerTarget::SharedDummy => Self::Dummy,
        }
    }
}

impl From<NativeRuntimeOverlayCell> for WallPointerTarget {
    fn from(target: NativeRuntimeOverlayCell) -> Self {
        match target {
            NativeRuntimeOverlayCell::Real(rx, ry) => Self::Real(rx, ry),
            NativeRuntimeOverlayCell::Dummy => Self::SharedDummy,
        }
    }
}

/// Resolve one runtime CellClass lookup, retaining the shared-dummy result.
///
/// Native `Adjacent_Cell @ 0x00481810` narrows each coordinate to a signed
/// word, then `MapClass::Get_CellClass @ 0x005657A0` selects `y*512+x` without
/// rejecting either axis independently. Consequently a request such as west
/// of `(0,1)` aliases real cell `(511,0)`. A true miss stamps CellClass+0x24 on
/// the shared dummy and returns that same live object. `None` terrain retains
/// rectangular behavior only for legacy focused helpers with no CellClass
/// authority.
fn native_runtime_overlay_cell_lookup(
    width: u16,
    height: u16,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    x: i32,
    y: i32,
) -> Option<NativeRuntimeOverlayCell> {
    let Some(terrain) = resolved_terrain else {
        return (x >= 0 && y >= 0 && x < i32::from(width) && y < i32::from(height))
            .then_some(NativeRuntimeOverlayCell::Real(x as u16, y as u16));
    };
    assert_eq!(
        (width, height),
        (terrain.width(), terrain.height()),
        "runtime overlay lookup must match resolved terrain"
    );
    let narrowed_x = i32::from(x as i16);
    let narrowed_y = i32::from(y as i16);
    if let Some(index) = terrain.native_fixed_cell_index(x as i16, y as i16)
        && let cell = terrain.draw_cell_at(index)
        && cell.rx < width
        && cell.ry < height
    {
        return Some(NativeRuntimeOverlayCell::Real(cell.rx, cell.ry));
    }
    terrain.stamp_dummy_cell_requested_coord(narrowed_x, narrowed_y);
    Some(NativeRuntimeOverlayCell::Dummy)
}

/// Resolve one inner N/E/S/W/self cleanup-table entry from a retained outer
/// receiver pointer. A real receiver keeps its own coordinate throughout. A
/// dummy receiver rereads shared CellClass+0x24 before every directional entry,
/// so successive misses can walk the dummy and a later request can alias a real
/// fixed-grid cell. The self entry reuses the receiver pointer and therefore has
/// no represented real coordinate when that receiver is the dummy.
fn native_runtime_overlay_target_coord(
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    target: NativeRuntimeOverlayCell,
) -> Option<(i32, i32)> {
    match target {
        NativeRuntimeOverlayCell::Real(rx, ry) => Some((i32::from(rx), i32::from(ry))),
        NativeRuntimeOverlayCell::Dummy => Some(resolved_terrain?.dummy_cell_requested_coord()),
    }
}

fn native_runtime_overlay_target_packed_coord(
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    target: NativeRuntimeOverlayCell,
) -> Option<(u16, u16)> {
    let (x, y) = native_runtime_overlay_target_coord(resolved_terrain, target)?;
    Some((x as i16 as u16, y as i16 as u16))
}

fn native_cleanup_visit_target(
    width: u16,
    height: u16,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    receiver: NativeRuntimeOverlayCell,
    dx: i32,
    dy: i32,
) -> Option<NativeRuntimeOverlayCell> {
    if (dx, dy) == (0, 0) {
        return Some(receiver);
    }
    let (base_x, base_y) = native_runtime_overlay_target_coord(resolved_terrain, receiver)?;
    native_runtime_overlay_cell_lookup(width, height, resolved_terrain, base_x + dx, base_y + dy)
}

/// Result of a wall damage attempt.
#[derive(Debug, Clone, Default)]
pub struct WallDamageResult {
    /// Cells where overlay_data changed (need re-render).
    pub changed_cells: Vec<(u16, u16)>,
    /// Cells where wall was fully destroyed (need zone rebuild + render removal).
    /// A shared Dummy removal contributes a packed coordinate resolving to the
    /// Dummy, for target-detach sweeps by allocation identity.
    pub destroyed_cells: Vec<(u16, u16)>,
    /// Exact mutation order. This is deliberately a wall-local trace, not a
    /// generalized gameplay event system.
    #[cfg(any(test, feature = "test-support"))]
    pub mutations: Vec<WallMutation>,
    /// Diagnostic trace of packed CellStruct values submitted to
    /// MarkTerrainDirty, deduplicated in first-call order. Production mutation
    /// authority is the synchronous host callback, never replay of this list.
    /// True-dummy coordinates retain their raw signed-word bit patterns.
    #[cfg(any(test, feature = "test-support"))]
    pub radar_dirty_cells: Vec<(u16, u16)>,
}

#[cfg(any(test, feature = "test-support"))]
fn push_wall_radar_dirty(result: &mut WallDamageResult, coord: (u16, u16)) {
    if !result.radar_dirty_cells.contains(&coord) {
        result.radar_dirty_cells.push(coord);
    }
}

fn publish_wall_dirty_step(
    host: &mut Option<&mut dyn WallDamageTransactionHost>,
    _result: &mut WallDamageResult,
    step: WallDirtyStep,
    packed_coord: (u16, u16),
) {
    if let Some(host) = host.as_deref_mut() {
        host.dirty_step(step, packed_coord);
    }
    #[cfg(any(test, feature = "test-support"))]
    if step == WallDirtyStep::Radar {
        push_wall_radar_dirty(_result, packed_coord);
    }
}

/// Damage a wall overlay, matching gamemd.exe CellClass::DestroyOverlay (0x00480CB0).
///
/// 1. Random damage check against Strength
/// 2. Increment damage level (upper nibble of overlay_data)
/// 3. At penultimate damage level: chain-damage cardinal neighbors
/// 4. At full destruction: clear overlay, add to destroyed list
///
/// `damage == -1` bypasses the random check (forced destruction).
#[cfg(all(test, tests_sim_bridge))]
pub fn damage_wall_overlay(
    overlay_grid: &mut OverlayGrid,
    registry: &OverlayTypeRegistry,
    rx: u16,
    ry: u16,
    damage: i32,
    rng: &mut crate::sim::rng::SimRng,
) -> WallDamageResult {
    // Production always damages walls with its resolved CellClass grid; a
    // flat clear one of the grid's size stands in.
    let mut terrain = tests::clear_terrain_grid(overlay_grid.width(), overlay_grid.height());
    damage_wall_overlay_with_terrain(
        overlay_grid,
        registry,
        Some(&mut terrain),
        rx,
        ry,
        damage,
        rng,
    )
}

/// Runtime-authoritative wall damage. Finalized grids require the resolved
/// CellClass lookup state so each terminal removal reverses exactly one
/// wrapping eight-neighbor wall contribution, including fixed-stride aliases.
#[cfg(any(test, feature = "test-support"))]
pub fn damage_wall_overlay_with_terrain(
    overlay_grid: &mut OverlayGrid,
    registry: &OverlayTypeRegistry,
    resolved_terrain: Option<&mut ResolvedTerrainGrid>,
    rx: u16,
    ry: u16,
    damage: i32,
    rng: &mut crate::sim::rng::SimRng,
) -> WallDamageResult {
    damage_wall_overlay_with_runtime_host(
        overlay_grid,
        registry,
        resolved_terrain,
        WallPointerTarget::Real(rx, ry),
        damage,
        200,
        rng,
        None,
        false,
    )
}

/// Damage the already retained Cell receiver, including its shared-Dummy
/// identity. The caller has performed Map5657A0; do not look it up again.
pub fn damage_wall_overlay_with_runtime_host(
    overlay_grid: &mut OverlayGrid,
    registry: &OverlayTypeRegistry,
    mut resolved_terrain: Option<&mut ResolvedTerrainGrid>,
    target: WallPointerTarget,
    damage: i32,
    adjacent_wall_damage: i32,
    rng: &mut crate::sim::rng::SimRng,
    mut host: Option<&mut dyn WallDamageTransactionHost>,
    collapse_isolated_fences: bool,
) -> WallDamageResult {
    assert!(
        resolved_terrain.is_some(),
        "retained wall-neighbor authority requires resolved terrain for wall damage"
    );
    let mut result = WallDamageResult::default();
    damage_wall_recursive(
        overlay_grid,
        registry,
        &mut resolved_terrain,
        &mut host,
        target.into(),
        damage,
        adjacent_wall_damage,
        rng,
        collapse_isolated_fences,
        &mut result,
    );
    result
}

fn damage_wall_recursive(
    grid: &mut OverlayGrid,
    registry: &OverlayTypeRegistry,
    resolved_terrain: &mut Option<&mut ResolvedTerrainGrid>,
    host: &mut Option<&mut dyn WallDamageTransactionHost>,
    target: NativeRuntimeOverlayCell,
    damage: i32,
    adjacent_wall_damage: i32,
    rng: &mut crate::sim::rng::SimRng,
    collapse_isolated_fences: bool,
    result: &mut WallDamageResult,
) {
    let (overlay_identity, overlay_data) =
        native_runtime_overlay_target_state(grid, resolved_terrain.as_deref(), target);
    let Some(overlay_id) = overlay_identity else {
        return;
    };
    let Some(flags) = registry.flags(overlay_id) else {
        return;
    };
    if !flags.wall {
        return;
    }

    // Random damage check (gamemd): when damage < Strength, draw
    // RandomRanged(0, Strength) — INCLUSIVE on the high end, range [0, Strength]
    // — and apply damage only when roll < damage; otherwise no effect. The
    // engine uses `< damage` (so roll == damage is a no-op) and the inclusive
    // top, both of which differ from an exclusive `[0, Strength-1]` / `>` test.
    // CellClass::DestroyOverlay480CE9..480D18 compares signed dwords and
    // forwards the full bound to RandomRanged65C7E0, including negative ones.
    if damage != -1 && damage < flags.strength {
        let roll = rng.next_range_i32_inclusive(0, flags.strength);
        if roll >= damage {
            return;
        }
    }

    // CellClass::DestroyOverlay dirties the tactical footprint for every
    // accepted wall hit before writing the upper damage nibble. A rejected RNG
    // attempt emits nothing; a retained partial hit emits no radar step.
    let target_coord =
        native_runtime_overlay_target_packed_coord(resolved_terrain.as_deref(), target);
    if let Some(coord) = target_coord {
        publish_wall_dirty_step(host, result, WallDirtyStep::Tactical, coord);
    }

    // Increment damage level (upper nibble).
    let new_data = overlay_data.wrapping_add(0x10);
    // Native writes CellClass+0x11E before entering the recursive cardinal
    // chain. Besides making the increment visible to each nested call, this
    // prevents a stateful shared-dummy receiver from recursively selecting
    // itself as a pristine wall.
    write_native_runtime_overlay_target_state_untracked(
        grid,
        resolved_terrain.as_deref(),
        target,
        new_data,
    );
    let damage_level = new_data >> 4;

    // At penultimate damage level: chain-damage cardinal neighbors.
    if flags.damage_levels > 2 && i32::from(damage_level) == flags.damage_levels.wrapping_sub(1) {
        const CARDINAL: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];
        for (dx, dy) in CARDINAL {
            let Some((base_x, base_y)) =
                native_runtime_overlay_target_coord(resolved_terrain.as_deref(), target)
            else {
                continue;
            };
            let Some(neighbor_target) = native_runtime_overlay_cell_lookup(
                grid.width(),
                grid.height(),
                resolved_terrain.as_deref(),
                base_x + dx,
                base_y + dy,
            ) else {
                continue;
            };
            let (neighbor_id, neighbor_data) = native_runtime_overlay_target_state(
                grid,
                resolved_terrain.as_deref(),
                neighbor_target,
            );
            if neighbor_id == Some(overlay_id) && (neighbor_data >> 4) == 0 {
                damage_wall_recursive(
                    grid,
                    registry,
                    resolved_terrain,
                    host,
                    neighbor_target,
                    adjacent_wall_damage,
                    adjacent_wall_damage,
                    rng,
                    collapse_isolated_fences,
                    result,
                );
            }
        }
    }

    // Check if fully destroyed.
    let post_chain_data =
        native_runtime_overlay_target_state(grid, resolved_terrain.as_deref(), target).1;
    let post_chain_level = post_chain_data >> 4;
    let connected = post_chain_data & 0x0F != 0;
    // DestroyOverlay480EDD..480EEA tests signed stage<levels BEFORE DEC.
    // In particular i32::MIN removes, rather than wrapping its penultimate
    // into a positive value and retaining the wall.
    let stage = i32::from(post_chain_level);
    let retain =
        stage < flags.damage_levels && (stage != flags.damage_levels.wrapping_sub(1) || connected);
    if damage != -1 && retain {
        // The native state write preceded the chain. Export a real-cell render
        // mutation only; the shared dummy's pair stays live through its handle.
        if let NativeRuntimeOverlayCell::Real(rx, ry) = target {
            grid.dirty_cells.push((rx, ry));
            result.changed_cells.push((rx, ry));
            #[cfg(any(test, feature = "test-support"))]
            result.mutations.push(WallMutation {
                rx,
                ry,
                kind: WallMutationKind::DirectUpdated,
            });
        }
        return;
    }

    // Full destruction.
    clear_native_runtime_overlay_target(grid, resolved_terrain.as_deref(), target, false);
    if let NativeRuntimeOverlayCell::Real(rx, ry) = target {
        result.destroyed_cells.push((rx, ry));
        #[cfg(any(test, feature = "test-support"))]
        result.mutations.push(WallMutation {
            rx,
            ry,
            kind: WallMutationKind::DirectRemoved,
        });
    } else if let Some(coord) = target_coord {
        // The shared Dummy is one target regardless of its restamped
        // coordinate; keep its pre-chain packed coordinate so outer sweeps
        // can match the direct target without double-reporting it.
        result.destroyed_cells.push(coord);
    }

    // Native clears the direct cell and runs its RecalcAttributes before any
    // cardinal PostDestructionWallCleanup call. Keep the modeled terrain and
    // navigation publication signal inside that same recursive transaction.
    if let NativeRuntimeOverlayCell::Real(rx, ry) = target
        && let Some(terrain) = resolved_terrain.as_deref_mut()
    {
        let recalc = grid.recalculate_runtime_cell(terrain, registry, (rx, ry));
        if let Some(host) = host.as_deref_mut() {
            host.navigation_step(
                terrain,
                grid,
                (rx, ry),
                recalc.navigation_changed,
                ZoneRepairKind::AssignOrphaned,
            );
        }
    }

    // Native publishes the direct target's radar terrain dirty only after its
    // Recalc + AssignOrphaned/graph tail, before cardinal cleanup begins. A
    // shared dummy is read here, after any recursive chain may have restamped
    // its packed coordinate.
    if let Some(coord) =
        native_runtime_overlay_target_packed_coord(resolved_terrain.as_deref(), target)
    {
        publish_wall_dirty_step(host, result, WallDirtyStep::Radar, coord);
    }

    // Native cleanup is part of this direct-destruction call. A recursive
    // cardinal therefore completes its own direct clear + fixed cleanup before
    // the parent advances to the next cardinal.
    cleanup_wall_neighbors_into(
        grid,
        registry,
        resolved_terrain,
        host,
        target,
        collapse_isolated_fences,
        result,
    );
    if let Some(host) = host.as_deref_mut() {
        host.pointer_expired(target.into());
    }
    // CellClass::DestroyOverlay @ 0x00480CB0 reverses this wall's
    // CellClass+0x122 contribution at 0x00481070..0x00481082 only after its
    // complete cardinal cleanup fan-out.
    grid.remove_retained_wall_neighbor_source_target(resolved_terrain.as_deref(), target);
}

/// Outcome of `recompute_wall_connectivity_at`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecomputeResult {
    /// Cell was not a wall, or no nibble change.
    NoChange,
    /// Connectivity nibble changed; cell remains.
    Updated,
    /// Auto-destruct threshold tripped; cell cleared.
    Destroyed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RuntimeWallCleanupVisit {
    pub packed_coord: (u16, u16),
    pub real_cell: Option<(u16, u16)>,
    pub was_wall: bool,
    pub recomputed: RecomputeResult,
}

/// Per-overlay-type byte-value thresholds at which neighbor cleanup destroys an
/// already-damaged isolated wall.
///
/// PostDestructionWallCleanup @ 0x00480630 also hardcodes CYCL/BARB/FENC rows,
/// but retail never sets those types Wall=yes; the outer wall gate keeps those
/// TS/mod-only rows dormant. Only the three active-retail rows belong here.
fn auto_destruct_threshold(overlay_id: OverlayId, full_byte: u8) -> bool {
    match overlay_id {
        0x00 => matches!(full_byte, 0x10 | 0x20), // GASAND
        0x02 => matches!(full_byte, 0x20 | 0x30), // GAWALL
        0x1A => matches!(full_byte, 0x20 | 0x30), // NAWALL
        _ => false,
    }
}

/// Refresh one cell's connectivity nibble against its 4 cardinal neighbors,
/// then apply the per-type auto-destruct safety net.
///
/// Overlay-only fixture with no building occupants.
#[cfg(any(test, feature = "test-support"))]
pub fn recompute_wall_connectivity_at(
    grid: &mut OverlayGrid,
    registry: &OverlayTypeRegistry,
    rx: u16,
    ry: u16,
) -> RecomputeResult {
    recompute_wall_connectivity_at_with_terrain(grid, registry, None, rx, ry)
}

/// Runtime form of [`recompute_wall_connectivity_at`] using native fixed-grid
/// cardinal lookup. The coordinate being recomputed is already a real cell;
/// only its neighbor probes pass through Get_CellClass semantics.
#[cfg(any(test, feature = "test-support"))]
pub fn recompute_wall_connectivity_at_with_terrain(
    grid: &mut OverlayGrid,
    registry: &OverlayTypeRegistry,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    rx: u16,
    ry: u16,
) -> RecomputeResult {
    recompute_wall_connectivity_target(
        grid,
        registry,
        resolved_terrain,
        NativeRuntimeOverlayCell::Real(rx, ry),
        None,
        false,
    )
}

fn native_runtime_overlay_target_state(
    grid: &OverlayGrid,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    target: NativeRuntimeOverlayCell,
) -> (Option<OverlayId>, u8) {
    match target {
        NativeRuntimeOverlayCell::Real(rx, ry) => {
            let cell = grid.cell(rx, ry);
            (cell.overlay_id, cell.overlay_data)
        }
        NativeRuntimeOverlayCell::Dummy => {
            let Some(terrain) = resolved_terrain else {
                return (None, 0);
            };
            let (identity, state) = terrain.shared_cell_dummy().overlay_identity_state();
            (OverlayId::try_from(identity).ok(), state)
        }
    }
}

fn write_native_runtime_overlay_target_state(
    grid: &mut OverlayGrid,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    target: NativeRuntimeOverlayCell,
    state: u8,
) {
    match target {
        NativeRuntimeOverlayCell::Real(rx, ry) => grid.set_overlay_data(rx, ry, state),
        NativeRuntimeOverlayCell::Dummy => {
            if let Some(terrain) = resolved_terrain {
                terrain.shared_cell_dummy().write_overlay_state(state);
            }
        }
    }
}

fn write_native_runtime_overlay_target_state_untracked(
    grid: &mut OverlayGrid,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    target: NativeRuntimeOverlayCell,
    state: u8,
) {
    match target {
        NativeRuntimeOverlayCell::Real(rx, ry) => {
            if let Some(index) = index_of(grid.width, grid.height, rx, ry)
                && grid.cells[index].overlay_id.is_some()
            {
                grid.cells[index].overlay_data = state;
            }
        }
        NativeRuntimeOverlayCell::Dummy => {
            if let Some(terrain) = resolved_terrain {
                terrain.shared_cell_dummy().write_overlay_state(state);
            }
        }
    }
}

fn clear_native_runtime_overlay_target(
    grid: &mut OverlayGrid,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    target: NativeRuntimeOverlayCell,
    preserve_owner: bool,
) {
    match target {
        NativeRuntimeOverlayCell::Real(rx, ry) => {
            if preserve_owner {
                grid.clear_overlay_preserving_owner(rx, ry);
            } else {
                grid.clear_overlay(rx, ry);
            }
        }
        NativeRuntimeOverlayCell::Dummy => {
            if let Some(terrain) = resolved_terrain {
                // The shared dummy's owner field is independent and is not part
                // of this overlay identity/state authority. Both native clear
                // branches zero +0x11E and write +0x44=-1.
                terrain
                    .shared_cell_dummy()
                    .write_overlay_identity_state(-1, 0);
            }
        }
    }
}

fn recompute_wall_connectivity_target(
    grid: &mut OverlayGrid,
    registry: &OverlayTypeRegistry,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    target: NativeRuntimeOverlayCell,
    buildings: Option<&dyn crate::sim::sim_geo::WallBuildingConnect>,
    collapse_isolated_fences: bool,
) -> RecomputeResult {
    let (overlay_id, overlay_data) =
        native_runtime_overlay_target_state(grid, resolved_terrain, target);
    let Some(overlay_id) = overlay_id else {
        return RecomputeResult::NoChange;
    };
    let Some(flags) = registry.flags(overlay_id) else {
        return RecomputeResult::NoChange;
    };
    if !flags.wall {
        return RecomputeResult::NoChange;
    }

    // Cardinal neighbor connectivity scan, bits N=0, E=1, S=2, W=3.
    const CARDINAL: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];
    let mut connectivity: u8 = 0;
    for (bit, (dx, dy)) in CARDINAL.iter().enumerate() {
        // A real target retains its canonical coordinate. A dummy target is
        // the same shared pointer that each miss restamps, so reread +0x24
        // before every Adjacent_Cell call.
        let Some((base_x, base_y)) = native_runtime_overlay_target_coord(resolved_terrain, target)
        else {
            continue;
        };
        let Some(neighbor) = native_runtime_overlay_cell_lookup(
            grid.width(),
            grid.height(),
            resolved_terrain,
            base_x + dx,
            base_y + dy,
        ) else {
            continue;
        };
        let neighbor_id = native_runtime_overlay_target_state(grid, resolved_terrain, neighbor).0;
        let connects = match crate::sim::sim_geo::wall_connection_step(
            neighbor_id.map_or(-1, i32::from),
            i32::from(overlay_id),
            Some(registry),
            // Never read here: the Ares answer decides only the
            // `requested == -1` query, and this one names its own overlay.
            false,
            None,
        ) {
            crate::sim::sim_geo::WallConnectionStep::Return(connected) => connected,
            crate::sim::sim_geo::WallConnectionStep::Buildings(family) => match neighbor {
                NativeRuntimeOverlayCell::Real(rx, ry) => buildings
                    .is_some_and(|buildings| buildings.connects((rx, ry), family, *dx != 0)),
                NativeRuntimeOverlayCell::Dummy => false,
            },
        };
        if connects {
            connectivity |= 1 << bit;
        }
    }

    let old_connectivity = overlay_data & 0x0F;
    let damage_nibble = overlay_data & 0xF0;
    let new_byte = damage_nibble | connectivity;

    // Auto-destruct threshold fires whenever cleanup runs over an already-
    // damaged isolated wall, even if the connectivity nibble itself is
    // unchanged. Mirrors PostDestructionWallCleanup §5.2.
    // VERA improvement (`[General] CollapseIsolatedFences=`, default true):
    // also collapse a real crushable wall/fence post that just lost its last
    // cardinal neighbor. When off, gamemd's path runs unchanged.
    let native_auto_destruct = auto_destruct_threshold(overlay_id, new_byte);
    let collapse_isolated = collapse_isolated_fences
        && matches!(target, NativeRuntimeOverlayCell::Real(..))
        && flags.crushable
        && connectivity == 0
        && old_connectivity != 0;
    if native_auto_destruct || collapse_isolated {
        clear_native_runtime_overlay_target(
            grid,
            resolved_terrain,
            target,
            native_auto_destruct && matches!(overlay_id, 0x02 | 0x1A),
        );
        return RecomputeResult::Destroyed;
    }

    if new_byte == overlay_data {
        return RecomputeResult::NoChange;
    }

    write_native_runtime_overlay_target_state(grid, resolved_terrain, target, new_byte);
    RecomputeResult::Updated
}

/// Execute the overlay-identity/connectivity half of one native
/// PostDestructionWallCleanup visit selected by Get_CellClass. The returned
/// packed coordinate is captured before wall logic and therefore includes a
/// true shared-dummy receiver exactly as MarkTerrainDirty sees it. Real-cell
/// Recalc/zone/count consequences remain with the world transaction owner.
pub fn runtime_wall_cleanup_visit_at(
    grid: &mut OverlayGrid,
    registry: &OverlayTypeRegistry,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    x: i32,
    y: i32,
    host: &mut dyn WallDamageTransactionHost,
) -> Option<RuntimeWallCleanupVisit> {
    let target =
        native_runtime_overlay_cell_lookup(grid.width(), grid.height(), resolved_terrain, x, y)?;
    runtime_wall_cleanup_visit(grid, registry, resolved_terrain, target, host)
}

fn runtime_wall_cleanup_visit(
    grid: &mut OverlayGrid,
    registry: &OverlayTypeRegistry,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    target: NativeRuntimeOverlayCell,
    host: &mut dyn WallDamageTransactionHost,
) -> Option<RuntimeWallCleanupVisit> {
    let packed_coord = native_runtime_overlay_target_packed_coord(resolved_terrain, target)?;
    host.dirty_step(WallDirtyStep::Tactical, packed_coord);
    host.dirty_step(WallDirtyStep::Radar, packed_coord);
    let was_wall = native_runtime_overlay_target_state(grid, resolved_terrain, target)
        .0
        .and_then(|overlay_id| registry.flags(overlay_id))
        .is_some_and(|flags| flags.wall);
    let recomputed = if was_wall {
        recompute_wall_connectivity_target(
            grid,
            registry,
            resolved_terrain,
            target,
            host.wall_buildings(),
            false,
        )
    } else {
        RecomputeResult::NoChange
    };
    if recomputed == RecomputeResult::Destroyed {
        host.pointer_expired(target.into());
    }
    let real_cell = match target {
        NativeRuntimeOverlayCell::Real(rx, ry) => Some((rx, ry)),
        NativeRuntimeOverlayCell::Dummy => None,
    };
    Some(RuntimeWallCleanupVisit {
        packed_coord,
        real_cell,
        was_wall,
        recomputed,
    })
}

/// Cell480630 visits the four neighbors and the receiver itself. The wall
/// Mark and the building placement/removal callers share this transaction.
pub fn refresh_wall_connections(
    grid: &mut OverlayGrid,
    registry: &OverlayTypeRegistry,
    terrain: &mut ResolvedTerrainGrid,
    anchor: WallPointerTarget,
    host: &mut dyn WallDamageTransactionHost,
) {
    const CLEANUP_CROSS: [(i32, i32); 5] = [(0, -1), (1, 0), (0, 1), (-1, 0), (0, 0)];
    for (dx, dy) in CLEANUP_CROSS {
        let Some(target) = native_cleanup_visit_target(
            grid.width(),
            grid.height(),
            Some(terrain),
            anchor.into(),
            dx,
            dy,
        ) else {
            continue;
        };
        let Some(visit) = runtime_wall_cleanup_visit(grid, registry, Some(terrain), target, host)
        else {
            continue;
        };
        if let (true, Some((nx, ny))) = (visit.was_wall, visit.real_cell) {
            let result = visit.recomputed;
            let recalc = grid.recalculate_runtime_cell(terrain, registry, (nx, ny));
            if recalc.zone_changed {
                host.navigation_step(
                    terrain,
                    grid,
                    (nx, ny),
                    recalc.navigation_changed,
                    if result == RecomputeResult::Destroyed {
                        ZoneRepairKind::AssignOrphaned
                    } else {
                        ZoneRepairKind::MergeAdjacent
                    },
                );
            }
            // gamemd-derived: `CellClass::PostDestructionWallCleanup @
            // 0x00480630` runs its own eight-step `+0x122` decrement
            // (`0x00480999..0x004809EF`) only when this cell's hardcoded
            // isolated removal fired (`TEST BL,BL` at `0x0048097D`) AND
            // `RecalcAttributes` changed its zone type (load at
            // `0x00480972`, compare at `0x00480975`). A removed wall whose zone is unchanged keeps its
            // eight contributions, natively.
            if result == RecomputeResult::Destroyed && recalc.zone_changed {
                grid.remove_retained_wall_neighbor_source(Some(terrain), nx, ny);
            }
        }
    }
}

/// Reproduce the fixed cleanup fan-out after direct destruction.
///
/// N/W/S/E receivers each receive a N/E/S/W/self cross update in table order.
/// Cleanup removals do not recursively expand this fixed scope.
#[cfg(any(test, feature = "test-support"))]
pub fn cleanup_wall_neighbors(
    grid: &mut OverlayGrid,
    registry: &OverlayTypeRegistry,
    rx: u16,
    ry: u16,
) -> Vec<(u16, u16)> {
    let mut result = WallDamageResult::default();
    let mut resolved_terrain = None;
    let mut host = None;
    cleanup_wall_neighbors_into(
        grid,
        registry,
        &mut resolved_terrain,
        &mut host,
        NativeRuntimeOverlayCell::Real(rx, ry),
        false,
        &mut result,
    );
    result.destroyed_cells
}

fn cleanup_wall_neighbors_into(
    grid: &mut OverlayGrid,
    registry: &OverlayTypeRegistry,
    resolved_terrain: &mut Option<&mut ResolvedTerrainGrid>,
    host: &mut Option<&mut dyn WallDamageTransactionHost>,
    center: NativeRuntimeOverlayCell,
    collapse_isolated_fences: bool,
    result: &mut WallDamageResult,
) {
    const CLEANUP_RECEIVERS: [(i32, i32); 4] = [(0, -1), (-1, 0), (0, 1), (1, 0)];
    const CROSS: [(i32, i32); 5] = [(0, -1), (1, 0), (0, 1), (-1, 0), (0, 0)];

    for (outer_dx, outer_dy) in CLEANUP_RECEIVERS {
        let Some((center_x, center_y)) =
            native_runtime_overlay_target_coord(resolved_terrain.as_deref(), center)
        else {
            continue;
        };
        let Some(receiver) = native_runtime_overlay_cell_lookup(
            grid.width(),
            grid.height(),
            resolved_terrain.as_deref(),
            center_x + outer_dx,
            center_y + outer_dy,
        ) else {
            continue;
        };
        for (dx, dy) in CROSS {
            let Some(target) = native_cleanup_visit_target(
                grid.width(),
                grid.height(),
                resolved_terrain.as_deref(),
                receiver,
                dx,
                dy,
            ) else {
                continue;
            };
            let target_coord =
                native_runtime_overlay_target_packed_coord(resolved_terrain.as_deref(), target);
            if let Some(coord) = target_coord {
                // PostDestructionWallCleanup submits both calls before it
                // checks overlay identity or Wall=. Capture once so later
                // shared-dummy probes cannot split the pair across coords.
                publish_wall_dirty_step(host, result, WallDirtyStep::Tactical, coord);
                publish_wall_dirty_step(host, result, WallDirtyStep::Radar, coord);
            }
            let was_wall =
                native_runtime_overlay_target_state(grid, resolved_terrain.as_deref(), target)
                    .0
                    .and_then(|overlay_id| registry.flags(overlay_id))
                    .is_some_and(|flags| flags.wall);
            if !was_wall {
                continue;
            }
            let recomputed = recompute_wall_connectivity_target(
                grid,
                registry,
                resolved_terrain.as_deref(),
                target,
                host.as_deref()
                    .and_then(WallDamageTransactionHost::wall_buildings),
                collapse_isolated_fences,
            );
            if recomputed == RecomputeResult::Destroyed
                && let Some(host) = host.as_deref_mut()
            {
                host.pointer_expired(target.into());
            }
            let NativeRuntimeOverlayCell::Real(nx, ny) = target else {
                // RecalcAttributes' first identity check suppresses the shared
                // dummy. Its overlay state and coordinate walk above remain
                // live, including pointer expiry when cleanup cleared it, but
                // no real-cell mutation or zone/count output exists. Report
                // its pre-probe coordinate when cleanup destroyed it so the
                // caller's target sweep reaches attackers of the shared Dummy.
                if recomputed == RecomputeResult::Destroyed
                    && let Some(coord) = target_coord
                {
                    result.destroyed_cells.push(coord);
                }
                continue;
            };
            match recomputed {
                RecomputeResult::NoChange => {}
                RecomputeResult::Updated => {
                    result.changed_cells.push((nx, ny));
                    #[cfg(any(test, feature = "test-support"))]
                    result.mutations.push(WallMutation {
                        rx: nx,
                        ry: ny,
                        kind: WallMutationKind::CleanupUpdated,
                    });
                }
                RecomputeResult::Destroyed => {
                    result.destroyed_cells.push((nx, ny));
                    #[cfg(any(test, feature = "test-support"))]
                    result.mutations.push(WallMutation {
                        rx: nx,
                        ry: ny,
                        kind: WallMutationKind::CleanupRemoved,
                    });
                }
            }
            // PostDestructionWallCleanup Recalcs every visited wall, including
            // a wall whose connectivity byte was already current. A cleanup
            // removal's retained-count reversal is completed here only after
            // that Recalc proves the reduced zone changed.
            if let Some(terrain) = resolved_terrain.as_deref_mut() {
                let recalc = grid.recalculate_runtime_cell(terrain, registry, (nx, ny));
                if recalc.zone_changed
                    && let Some(host) = host.as_deref_mut()
                {
                    host.navigation_step(
                        terrain,
                        grid,
                        (nx, ny),
                        recalc.navigation_changed,
                        if recomputed == RecomputeResult::Destroyed {
                            ZoneRepairKind::AssignOrphaned
                        } else {
                            ZoneRepairKind::MergeAdjacent
                        },
                    );
                }
                // gamemd-derived: `CellClass::PostDestructionWallCleanup @
                // 0x00480630` runs its own eight-step `+0x122` decrement
                // (`0x00480999..0x004809EF`) only when this cell's hardcoded
                // isolated removal fired (`TEST BL,BL` at `0x0048097D`) AND
                // `RecalcAttributes` changed its zone type (load at
                // `0x00480972`, compare at `0x00480975`). A removed wall whose zone is unchanged keeps its
                // eight contributions, natively.
                if recomputed == RecomputeResult::Destroyed && recalc.zone_changed {
                    grid.remove_retained_wall_neighbor_source(Some(terrain), nx, ny);
                }
            }
        }
    }
}

/// Static default for out-of-bounds reads.
const DEFAULT_CELL: OverlayCell = OverlayCell {
    overlay_id: None,
    overlay_data: 0,
    wall_owner: None,
    rubble_building_type: None,
};

fn index_of(width: u16, height: u16, rx: u16, ry: u16) -> Option<usize> {
    (rx < width && ry < height).then_some(ry as usize * width as usize + rx as usize)
}

/// A `Wall=yes` overlay on each of `cells`, written by the production
/// overlay attribute writer, with its type bound to `terrain` as a loaded map
/// binds its registry. Its land is retail `[Clear]`, so `0x004834A0`'s wall
/// test, not a missing land row, is what refuses a mover.
#[cfg(any(test, feature = "test-support"))]
pub fn test_wall_overlays(terrain: &mut ResolvedTerrainGrid, cells: &[(u16, u16)]) -> OverlayGrid {
    let registry = OverlayTypeRegistry::from_ini(
        &crate::rules::ini_parser::IniFile::from_str(&format!(
            "[OverlayTypes]\n0=TESTWALL\n[TESTWALL]\nWall=yes\n{}",
            crate::map::resolved_terrain::TEST_RETAIL_CLEAR_INI
        )),
        None,
    );
    terrain.set_overlay_types_for_test(&registry);
    let mut overlays = OverlayGrid::new(terrain.width(), terrain.height());
    for &(x, y) in cells {
        overlays.place_overlay(x, y, 0, 0);
        recalc_overlay_passability(&mut overlays, terrain, &registry, x, y);
    }
    overlays
}

impl OverlayGrid {
    /// Bring `mirror`, the presentation copy of the world's grid, up to
    /// date. Copy changed overlay chunks and the flat counter plane if dirty.
    pub fn sync_into(&mut self, mirror: &mut Self) {
        let Self {
            width,
            height,
            cells,
            retained_neighbor_counts,
            dirty_cells,
            #[cfg(any(test, feature = "test-support"))]
            mutation_epoch,
            wall_plane_epoch,
            removed_render_cells,
            synchronous_navigation_cells,
            presence,
        } = self;
        mirror.width = *width;
        mirror.height = *height;
        cells.sync_into(&mut mirror.cells);
        retained_neighbor_counts.sync_into(&mut mirror.retained_neighbor_counts);
        mirror.dirty_cells.clone_from(dirty_cells);
        mirror.presence.clone_from(presence);
        #[cfg(any(test, feature = "test-support"))]
        {
            mirror.mutation_epoch = *mutation_epoch;
        }
        mirror.wall_plane_epoch = *wall_plane_epoch;
        mirror.removed_render_cells.clone_from(removed_render_cells);
        mirror
            .synchronous_navigation_cells
            .clone_from(synchronous_navigation_cells);
    }
}

#[cfg(all(test, tests_sim_bridge))]
mod tests {
    use super::*;

    #[test]
    fn spatial_rect_overlay_storage_preserves_wire_receipts_and_bridge_flags() {
        use crate::util::save_codec::{serialize, deserialize};
        use crate::map::resolved_terrain::{ResolvedTerrainGrid, test_flat_cell, RealCellBridgeFlags0x1180};
        use std::hash::{Hash, Hasher};
        let mut grid = OverlayGrid::new(19, 11);
        grid.place_overlay(0, 0, 1, 7);
        grid.place_overlay(18, 10, 2, 3);
        let mut expected = grid.clone();
        let wire = serialize(&grid).unwrap();
        let dirty = grid.pending_dirty_cells().to_vec();
        assert!(grid.enable_regional_storage(8));
        assert_eq!(grid.regional_storage_summary(), Some((8, 6, 209)));
        assert_eq!(serialize(&grid).unwrap(), wire);
        assert_eq!(grid.pending_dirty_cells(), dirty);
        let restored: OverlayGrid = deserialize(&wire).unwrap();
        assert_eq!(restored.cells(), grid.cells());
        assert_eq!(restored.regional_storage_summary(), None);

        let mut mirror = expected.clone();
        grid.sync_into(&mut mirror);
        grid.set_overlay_data(18, 10, 4);
        expected.set_overlay_data(18, 10, 4);
        grid.sync_into(&mut mirror);
        assert_eq!(grid.cells(), expected.cells());
        assert_eq!(mirror.cells(), grid.cells());
        assert_eq!(serialize(&grid).unwrap(), serialize(&expected).unwrap());

        let terrain = ResolvedTerrainGrid::from_cells(19, 11,
            (0..209).map(|i| test_flat_cell(i % 19, i / 19)).collect());
        let mut authority = terrain.capture_real_cell_bridge_flags_0x1180();
        let dense = authority.clone();
        assert!(authority.enable_regional_storage(8));
        assert_eq!(authority.regional_storage_summary(), Some((8, 6, 209)));
        assert_eq!(authority, dense);
        let wire = serialize(&dense).unwrap();
        assert_eq!(serialize(&authority).unwrap(), wire);
        let restored: RealCellBridgeFlags0x1180 = deserialize(&wire).unwrap();
        assert_eq!(restored, authority);
        assert_eq!(restored.regional_storage_summary(), None);
        let hash = |flags: &RealCellBridgeFlags0x1180| {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            flags.hash(&mut h);
            h.finish()
        };
        assert_eq!(hash(&dense), hash(&authority));
        authority.set_allocated_cell(208, 0x1000);
        let mut expected = dense;
        expected.set_allocated_cell(208, 0x1000);
        assert_eq!(authority, expected);
        assert_eq!(hash(&authority), hash(&expected));
    }

    #[test]
    fn spatial_rect_retained_neighbor_history_matches_native_and_mirror() {
        use crate::map::resolved_terrain::test_flat_cell;
        use crate::util::save_codec::{deserialize, serialize};
        use std::hash::{Hash, Hasher};
        let (w, h) = (19u16, 11u16);
        let terrain = || {
            let mut terrain = ResolvedTerrainGrid::from_cells(w, h,
                (0..h).flat_map(|y| (0..w).map(move |x| test_flat_cell(x, y))).collect());
            let allocated: Vec<_> = (0..h).flat_map(|y| (0..w).map(move |x| (x,y)))
                .filter(|&coord| coord != (8, 4)).collect();
            terrain.test_set_native_allocated_cells(&allocated);
            terrain
        };
        let (dense_terrain, regional_terrain) = (terrain(), terrain());
        let mut dense = OverlayGrid::new(w, h);
        dense.seed_neighbor_counts_for_tests(255);
        let mut regional = dense.clone();
        let mut mirror = dense.clone();
        let before = serialize(&dense).unwrap();
        assert!(regional.enable_regional_storage(8));
        assert_eq!(regional.neighbor_storage_summary(), Some((8, 6, 209)));
        assert_eq!(serialize(&regional).unwrap(), before);
        regional.sync_into(&mut mirror);
        for (source, add) in [((7, 3), true), ((9, 4), true), ((0, 1), false),
            ((-1, 0), true), ((18, 10), false), ((7, 3), false)] {
            dense.adjust_foot_neighbor_source(Some(&dense_terrain), source, add);
            regional.adjust_foot_neighbor_source(Some(&regional_terrain), source, add);
            // Include both sides of the wall/Foot shared byte plane, with the
            // wall epoch and native Dummy side effects preserved independently.
            dense.adjust_retained_wall_neighbor_source(Some(&dense_terrain), 8, 3, add);
            regional.adjust_retained_wall_neighbor_source(Some(&regional_terrain), 8, 3, add);
            assert_eq!(dense.retained_neighbor_counts(), regional.retained_neighbor_counts());
            assert_eq!(dense.blocker_plane_epoch(), regional.blocker_plane_epoch());
            assert_eq!(dense.mutation_epoch, regional.mutation_epoch);
            assert_eq!(dense_terrain.shared_cell_dummy().neighbor_count(), regional_terrain.shared_cell_dummy().neighbor_count());
            assert_eq!(dense_terrain.dummy_cell_requested_coord(), regional_terrain.dummy_cell_requested_coord());
            regional.sync_into(&mut mirror);
            assert_eq!(mirror.retained_neighbor_counts(), dense.retained_neighbor_counts());
        }
        assert_ne!(serialize(&regional).unwrap(), before);
        let wire = serialize(&dense).unwrap();
        assert_eq!(serialize(&regional).unwrap(), wire);
        let restored: OverlayGrid = deserialize(&wire).unwrap();
        assert_eq!(restored.neighbor_storage_summary(), None);
        assert_eq!(restored.retained_neighbor_counts(), regional.retained_neighbor_counts());
        let hash = |grid: &OverlayGrid| {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            grid.retained_neighbor_counts().hash(&mut hasher);
            hasher.finish()
        };
        assert_eq!(hash(&dense), hash(&regional));
        assert_eq!(hash(&dense), hash(&restored));
    }

    #[test]
    fn gsi_04_07_map_seeded_overlay_is_unowned() {
        let grid = OverlayGrid::from_overlay_entries(
            &[OverlayEntry {
                rx: 1,
                ry: 2,
                overlay_id: 2,
                frame: 0x18,
            }],
            4,
            4,
        );
        let cell = grid.cell(1, 2);
        assert_eq!(cell.overlay_id, Some(2));
        assert_eq!(cell.overlay_data, 0x18);
        assert_eq!(cell.wall_owner, None);
    }

    #[test]
    fn bridge_publication_literal_fields_do_not_schedule_attribute_recalc() {
        let mut grid = OverlayGrid::new(1, 1);
        assert!(grid.write_literal_bridge_state(0, 0, 15));
        assert_eq!(grid.cell(0, 0).overlay_id, None);
        assert_eq!(grid.cell(0, 0).overlay_data, 15);
        assert!(grid.pending_dirty_cells().is_empty());
        grid.cells[0].overlay_id = Some(24);
        grid.cells[0].wall_owner = Some(crate::sim::intern::test_intern("RetainedOwner"));
        let owner = grid.cells[0].wall_owner;
        assert!(grid.clear_literal_overlay_identity(0, 0));
        assert_eq!(grid.cell(0, 0).overlay_id, None);
        assert_eq!(
            grid.cell(0, 0).overlay_data,
            15,
            "identity and state are independent stores"
        );
        assert_eq!(grid.cell(0, 0).wall_owner, owner);
        assert!(grid.pending_dirty_cells().is_empty());
        assert_eq!(grid.take_removed_render_cells(), vec![(0, 0)]);
    }

    /// The probes around an interior source reach the counters the native
    /// lookups reach, in the same order, on a holed terrain too: the counts,
    /// the wall epoch and shared dummy still agree.
    #[test]
    fn interior_foot_probes_match_the_native_lookups() {
        use crate::map::resolved_terrain::test_flat_cell;
        let (width, height) = (9u16, 7u16);
        let terrain = || {
            let mut terrain = ResolvedTerrainGrid::from_cells(
                width,
                height,
                (0..height)
                    .flat_map(|y| (0..width).map(move |x| test_flat_cell(x, y)))
                    .collect(),
            );
            let allocated: Vec<_> = (0..height)
                .flat_map(|y| (0..width).map(move |x| (x, y)))
                .filter(|&cell| cell != (5, 3))
                .collect();
            terrain.test_set_native_allocated_cells(&allocated);
            terrain
        };
        let (probed, looked_up) = (terrain(), terrain());
        assert!(
            probed
                .interior_cells()
                .is_some_and(|interior| interior.contains((2, 2)) && !interior.contains((4, 3)))
        );
        let mut fast = OverlayGrid::new(width, height);
        let mut slow = OverlayGrid::new(width, height);
        for add in [true, false, true] {
            for y in -1..=height as i16 {
                for x in -1..=width as i16 {
                    fast.adjust_foot_neighbor_source(Some(&probed), (x, y), add);
                    slow.bump_mutation_epoch();
                    slow.adjust_foot_neighbors_by_lookup(&looked_up, (x, y), add);
                }
            }
        }
        assert_eq!(
            fast.retained_neighbor_counts(),
            slow.retained_neighbor_counts()
        );
        assert_eq!(fast.blocker_plane_epoch(), slow.blocker_plane_epoch());
        assert_eq!(fast.mutation_epoch, slow.mutation_epoch);
        assert_eq!(
            probed.shared_cell_dummy().neighbor_count(),
            looked_up.shared_cell_dummy().neighbor_count()
        );
        assert_eq!(
            probed.dummy_cell_requested_coord(),
            looked_up.dummy_cell_requested_coord()
        );
    }

    #[test]
    fn set_overlay_data_pushes_only_when_cell_has_overlay() {
        let mut grid = OverlayGrid::new(10, 10);
        // No overlay → no push.
        grid.set_overlay_data(1, 1, 42);
        assert!(grid.dirty_cells.is_empty());
        // With overlay → push.
        grid.place_overlay(1, 1, 9, 0);
        grid.dirty_cells.clear();
        grid.set_overlay_data(1, 1, 42);
        assert_eq!(grid.dirty_cells, vec![(1, 1)]);
    }

    fn single_cell_terrain(
        base_land_type: u8,
        speed_costs: crate::rules::terrain_rules::SpeedCostProfile,
        base_ground_walk_blocked: bool,
    ) -> crate::map::resolved_terrain::ResolvedTerrainGrid {
        use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid, zone_class};

        ResolvedTerrainGrid::from_cells(
            1,
            1,
            vec![ResolvedTerrainCell {
                filled_clear: true,
                tileset_index: None,
                land_type: base_land_type,
                speed_costs,
                accepts_smudge: true,
                ground_walk_blocked: base_ground_walk_blocked,
                zone_type: zone_class::GROUND,
                base_ground_walk_blocked,
                base_land_type,
                base_speed_costs: speed_costs,
                ..crate::map::resolved_terrain::test_flat_cell(0, 0)
            }],
        )
    }

    pub(super) fn clear_terrain_grid(width: u16, height: u16) -> ResolvedTerrainGrid {
        crate::map::resolved_terrain::test_grid(
            width,
            height,
            crate::map::resolved_terrain::test_loader_clear_cell,
        )
    }

    fn gsi_04_04_registry() -> OverlayTypeRegistry {
        use crate::rules::ini_parser::IniFile;

        let ini = IniFile::from_str(
            "\
[OverlayTypes]
0=CRUSHWALL
1=WALLFLAG
2=ZEROLAND
3=ROCKFLAG
4=RUBBLE
5=GATEOVL
6=ONELAND
7=ROADKEEP
8=ROADRESTORE
9=WALLLAND
10=RAILLAND
11=ORE
12=WATERKEEP
13=ROUGHKEEP
14=STOCKORE
15=WALLORE
16=RAILORE
[Clear]
Wheel=100%
[Road]
Foot=80%
Track=70%
Wheel=55%
[Water]
Float=66%
Wheel=44%
[Rock]
Wheel=0%
[Wall]
Wheel=40%
[Tiberium]
Foot=90%
Track=70%
Wheel=80%
[Rough]
Foot=77%
Wheel=33%
[Ice]
Wheel=1%
[Railroad]
Wheel=60%
[CRUSHWALL]
Crushable=yes
Wall=yes
NoUseTileLandType=no
[WALLFLAG]
Wall=yes
NoUseTileLandType=no
[ZEROLAND]
Land=Rock
NoUseTileLandType=no
[ROCKFLAG]
IsARock=yes
NoUseTileLandType=no
[RUBBLE]
IsRubble=yes
NoUseTileLandType=no
[GATEOVL]
Gate=yes
NoUseTileLandType=no
[ONELAND]
Land=Ice
NoUseTileLandType=no
[ROADKEEP]
Land=Road
NoUseTileLandType=yes
[ROADRESTORE]
Land=Road
NoUseTileLandType=no
[WALLLAND]
Land=Wall
NoUseTileLandType=no
[RAILLAND]
Land=Railroad
NoUseTileLandType=no
[ORE]
Tiberium=yes
NoUseTileLandType=no
[WATERKEEP]
Land=Water
NoUseTileLandType=yes
[ROUGHKEEP]
Land=Rough
NoUseTileLandType=yes
[STOCKORE]
Tiberium=yes
[WALLORE]
Tiberium=yes
Land=Wall
NoUseTileLandType=no
[RAILORE]
Tiberium=yes
Land=Railroad
NoUseTileLandType=no
",
        );
        OverlayTypeRegistry::from_ini(&ini, None)
    }

    /// A 3x3 array with RUBBLE as overlay 0 under `cliff_back`, the Dummy cell
    /// left at (7, 7). Cell (0, 1) lacks three of its six CliffBack
    /// neighbours: (-1, 1), (2, 3) and (-1, 2), read in that order.
    fn cliff_back_edge_scene(
        cliff_back: u8,
    ) -> (
        crate::map::resolved_terrain::ResolvedTerrainGrid,
        OverlayTypeRegistry,
    ) {
        use crate::map::resolved_terrain::{ResolvedTerrainGrid, test_flat_cell};
        let registry = OverlayTypeRegistry::from_ini(
            &crate::rules::ini_parser::IniFile::from_str(&format!(
                "[General]\nCliffBackImpassability={cliff_back}\n[OverlayTypes]\n0=RUBBLE\n\
                 [Clear]\nTrack=100%\n[Rock]\nTrack=0%\n[RUBBLE]\nIsRubble=yes\n",
            )),
            None,
        );
        let cells = (0..3)
            .flat_map(|y| (0..3).map(move |x| test_flat_cell(x, y)))
            .collect();
        let terrain = ResolvedTerrainGrid::from_cells(3, 3, cells);
        terrain.shared_cell_dummy().stamp_coord(7, 7);
        (terrain, registry)
    }

    /// `CellClass::RecalcAttributes` (`0x0047D2B0`) reads the six CliffBack
    /// neighbours through the Map lookup on every Recalc of a real cell
    /// unless the rules byte is 0: the early overlay branch at
    /// `0x0047D386..0x0047D393`, a tile without a body at
    /// `0x0047D5FF..0x0047D60D`, every other cell at `0x0047DB59..0x0047DB66`.
    /// A missing neighbour answers with the shared Dummy, stamped with its
    /// coordinate.
    #[test]
    fn a_runtime_recalc_reads_the_cliff_back_neighbours_unless_the_byte_is_zero() {
        let dummy_after = |cliff_back: u8, overlay: bool| {
            let (mut terrain, registry) = cliff_back_edge_scene(cliff_back);
            let mut overlay_grid = OverlayGrid::new(3, 3);
            if overlay {
                overlay_grid.place_overlay(0, 1, 0, 0);
            }
            overlay_grid.recalculate_runtime_cell(&mut terrain, &registry, (0, 1));
            terrain.shared_cell_dummy().snapshot().coord
        };
        for overlay in [true, false] {
            assert_eq!(dummy_after(0, overlay), (7, 7));
            assert_eq!(dummy_after(1, overlay), (-1, 2));
            assert_eq!(dummy_after(2, overlay), (-1, 2));
        }
    }

    #[test]
    fn gsi_04_04_runtime_land_writer_retains_profiles_and_restores_pristine_tile() {
        use crate::rules::terrain_rules::{LandType, SpeedCostProfile};

        let registry = gsi_04_04_registry();
        let base_speed = SpeedCostProfile {
            wheel: Some(crate::util::native_x87::NativeF32Bits::ONE),
            winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
            ..Default::default()
        };

        for (overlay_id, land) in [
            (7, LandType::Road),
            (9, LandType::Wall),
            (10, LandType::Railroad),
            (12, LandType::Water),
            (13, LandType::Rough),
        ] {
            let mut overlay_grid = OverlayGrid::new(1, 1);
            overlay_grid.place_overlay(0, 0, overlay_id, 0);
            let mut terrain = single_cell_terrain(LandType::Clear.as_index(), base_speed, false);
            recalc_overlay_passability(&mut overlay_grid, &mut terrain, &registry, 0, 0);
            let cell = terrain.cell(0, 0).expect("retained land cell");
            assert_eq!(cell.land_type, land.as_index(), "overlay {overlay_id}");
            assert_eq!(
                cell.speed_costs,
                registry
                    .flags(overlay_id)
                    .unwrap()
                    .land_speed_costs
                    .unwrap(),
                "overlay {overlay_id} profile"
            );
        }

        let mut overlay_grid = OverlayGrid::new(1, 1);
        overlay_grid.place_overlay(0, 0, 8, 0);
        let mut terrain = single_cell_terrain(LandType::Clear.as_index(), base_speed, false);
        recalc_overlay_passability(&mut overlay_grid, &mut terrain, &registry, 0, 0);
        assert_eq!(
            terrain.cell(0, 0).unwrap().land_type,
            LandType::Clear.as_index()
        );

        overlay_grid.place_overlay(0, 0, 7, 0);
        recalc_overlay_passability(&mut overlay_grid, &mut terrain, &registry, 0, 0);
        assert_eq!(
            terrain.cell(0, 0).unwrap().land_type,
            LandType::Road.as_index()
        );
        overlay_grid.clear_overlay(0, 0);
        recalc_overlay_passability(&mut overlay_grid, &mut terrain, &registry, 0, 0);
        let restored = terrain.cell(0, 0).unwrap();
        assert_eq!(restored.land_type, LandType::Clear.as_index());
        assert_eq!(restored.speed_costs, base_speed);
    }

    /// Round-trip on tiberium overlay add/remove: a fresh-spread or TIBTRE-spawned
    /// ore cell must inherit Tiberium-mode `land_type` / `speed_costs`, and a harvested-to-zero ore cell must revert to the
    /// underlying terrain values. Regression test for the §10 parity bug where
    /// runtime ore placement bypassed RecalcAttributes-equivalent logic.
    #[test]
    fn gsi_04_04_tiberium_overlay_round_trip_updates_terrain_metadata() {
        use crate::map::resolved_terrain::{ResolvedTerrainCell, zone_class};
        use crate::rules::ini_parser::IniFile;
        use crate::rules::terrain_rules::LandType;
        use crate::rules::terrain_rules::SpeedCostProfile;

        // Registry with overlay id=0 marked Tiberium=yes (mirrors stock TIB01).
        let ini = IniFile::from_str(
            "[OverlayTypes]\n0=TIB01\n[Tiberium]\nTrack=70%\nFoot=90%\n[TIB01]\nTiberium=yes\n",
        );
        let registry = OverlayTypeRegistry::from_ini(&ini, None);

        // A single Clear-base cell at (5, 5). Underlying values mirror what
        // `resolved_terrain::build()` would produce on a clear-grass tile.
        let clear_lt = LandType::Clear.as_index();
        let base_speed = SpeedCostProfile::default();
        let mut terrain =
            crate::map::resolved_terrain::test_grid(10, 10, |rx, ry| ResolvedTerrainCell {
                filled_clear: true,
                tileset_index: None,
                land_type: clear_lt,
                speed_costs: base_speed,
                accepts_smudge: true,
                zone_type: zone_class::GROUND,
                base_land_type: clear_lt,
                base_speed_costs: base_speed,
                ..crate::map::resolved_terrain::test_flat_cell(rx, ry)
            });

        // Install a distinct Tiberium-mode speed profile so we can prove the
        // round-trip actually copies it (not the same default).
        let tib_speed = SpeedCostProfile {
            foot: Some(crate::rules::terrain_rules::test_speed_percent(90)),
            track: Some(crate::rules::terrain_rules::test_speed_percent(70)),
            wheel: Some(crate::util::native_x87::NativeF32Bits::ONE),
            float: Some(crate::util::native_x87::NativeF32Bits::ONE),
            amphibious: Some(crate::util::native_x87::NativeF32Bits::ONE),
            float_beach: Some(crate::util::native_x87::NativeF32Bits::ONE),
            hover: Some(crate::util::native_x87::NativeF32Bits::ONE),
            winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
        };
        let mut overlay_grid = OverlayGrid::new(10, 10);
        let tib_lt = LandType::Tiberium.as_index();

        // 1. Place ore overlay → recalc must flip cell to Tiberium-mode.
        overlay_grid.place_overlay(5, 5, 0, 3);
        let changed = recalc_overlay_passability(&mut overlay_grid, &mut terrain, &registry, 5, 5);
        assert!(changed, "tiberium placement must report a change");
        let idx = 5 * 10 + 5;
        let cell = &terrain.cells()[idx];
        assert_eq!(cell.land_type, tib_lt, "land_type → Tiberium");
        assert_eq!(cell.land_type, tib_lt, "land_type → 5");
        assert_eq!(
            cell.speed_costs, tib_speed,
            "speed_costs sourced from [Tiberium]"
        );
        assert_eq!(cell.zone_type, zone_class::GROUND);
        assert!(!cell.overlay_blocks);

        // 2. Remove ore overlay (harvested to zero) → recalc must restore base values.
        overlay_grid.clear_overlay(5, 5);
        let changed = recalc_overlay_passability(&mut overlay_grid, &mut terrain, &registry, 5, 5);
        assert!(changed, "tiberium removal must report a change");
        let cell = &terrain.cells()[idx];
        assert_eq!(cell.land_type, clear_lt, "land_type → underlying Clear");
        assert_eq!(cell.land_type, clear_lt);
        assert_eq!(
            cell.speed_costs, base_speed,
            "speed_costs → underlying default"
        );
        assert_eq!(cell.zone_type, zone_class::GROUND);
        assert!(!cell.overlay_blocks);
    }

    fn fence_collapse_registry() -> OverlayTypeRegistry {
        use crate::rules::ini_parser::IniFile;

        let ini = IniFile::from_str(&format!(
            "[OverlayTypes]\n\
             0=GASAND\n\
             2=GAWALL\n\
             241=CAFNCP\n\
             [GASAND]\nWall=yes\nCrushable=yes\nStrength=100\n\
             [GAWALL]\nWall=yes\nStrength=300\nDamageLevels=3\n\
             [CAFNCP]\nWall=yes\nCrushable=yes\nStrength=100\n\
             {}",
            crate::map::resolved_terrain::TEST_RETAIL_CLEAR_INI
        ));
        OverlayTypeRegistry::from_ini(&ini, None)
    }

    fn seed_wall_cells(
        grid: &mut OverlayGrid,
        terrain: &mut ResolvedTerrainGrid,
        registry: &OverlayTypeRegistry,
        overlay_id: OverlayId,
        cells: &[(u16, u16)],
    ) {
        terrain.set_overlay_types_for_test(registry);
        for &(rx, ry) in cells {
            grid.place_overlay(rx, ry, overlay_id, 0);
            grid.adjust_retained_wall_neighbor_source(Some(terrain), rx, ry, true);
            let _ = grid.recalculate_runtime_cell(terrain, registry, (rx, ry));
        }
        for &(rx, ry) in cells {
            let _ =
                recompute_wall_connectivity_at_with_terrain(grid, registry, Some(terrain), rx, ry);
        }
        grid.take_dirty_cells();
    }

    #[test]
    fn collapse_isolated_fences_off_keeps_retail_lone_post() {
        let registry = fence_collapse_registry();
        let cafncp = registry.id_for_name("CAFNCP").unwrap();
        let mut grid = OverlayGrid::new(12, 12);
        let mut terrain = clear_terrain_grid(12, 12);
        seed_wall_cells(
            &mut grid,
            &mut terrain,
            &registry,
            cafncp,
            &[(5, 5), (6, 5), (7, 5)],
        );

        let mut rng = crate::sim::rng::SimRng::new(1);
        let _ = damage_wall_overlay_with_runtime_host(
            &mut grid,
            &registry,
            Some(&mut terrain),
            WallPointerTarget::Real(5, 5),
            -1,
            200,
            &mut rng,
            None,
            false,
        );
        let _ = damage_wall_overlay_with_runtime_host(
            &mut grid,
            &registry,
            Some(&mut terrain),
            WallPointerTarget::Real(6, 5),
            -1,
            200,
            &mut rng,
            None,
            false,
        );

        assert_eq!(grid.cell(5, 5).overlay_id, None);
        assert_eq!(grid.cell(6, 5).overlay_id, None);
        assert_eq!(grid.cell(7, 5).overlay_id, Some(cafncp));
        assert_eq!(grid.cell(7, 5).overlay_data, 0x00);
    }

    /// GAWALL with three damage stages, as retail art.ini gives it. The chain
    /// pass only runs on the penultimate stage, so the fixture needs
    /// `DamageLevels=` from the art layer rather than the default 1.
    fn cardinal_chain_registry() -> OverlayTypeRegistry {
        use crate::rules::ini_parser::IniFile;

        let ini = IniFile::from_str(&format!(
            "[OverlayTypes]\n\
             0=GAWALL\n\
             [GAWALL]\nWall=yes\nStrength=300\n\
             {}",
            crate::map::resolved_terrain::TEST_RETAIL_CLEAR_INI
        ));
        let art = IniFile::from_str("[GAWALL]\nDamageLevels=3\n");
        OverlayTypeRegistry::from_ini(&ini, Some(&art))
    }

    #[test]
    fn adjacent_wall_damage_controls_cardinal_chain() {
        let registry = cardinal_chain_registry();
        let gawall = registry.id_for_name("GAWALL").unwrap();
        assert_eq!(
            registry.flags(gawall).map(|flags| flags.damage_levels),
            Some(3),
            "the chain pass needs a penultimate stage"
        );

        // Two hits exactly at Strength skip the random gate, so the centre
        // reaches its penultimate stage deterministically; only that second
        // hit runs the cardinal pass with AdjacentWallDamage.
        let chain = |adjacent_wall_damage: i32, seed: u64| {
            let mut grid = OverlayGrid::new(12, 12);
            let mut terrain = clear_terrain_grid(12, 12);
            seed_wall_cells(
                &mut grid,
                &mut terrain,
                &registry,
                gawall,
                &[(5, 5), (6, 5)],
            );
            let mut rng = crate::sim::rng::SimRng::new(seed);
            for _ in 0..2 {
                let _ = damage_wall_overlay_with_runtime_host(
                    &mut grid,
                    &registry,
                    Some(&mut terrain),
                    WallPointerTarget::Real(5, 5),
                    300,
                    adjacent_wall_damage,
                    &mut rng,
                    None,
                    false,
                );
            }
            (*grid.cell(5, 5), *grid.cell(6, 5))
        };

        // Zero chain damage never passes the neighbour's Strength gate, so it
        // keeps its pristine damage stage.
        let (centre, neighbour) = chain(0, 4);
        assert_eq!(centre.overlay_id, Some(gawall));
        assert_eq!(centre.overlay_data >> 4, 2);
        assert_eq!(neighbour.overlay_id, Some(gawall));
        assert_eq!(neighbour.overlay_data >> 4, 0);

        // A chain value above Strength is accepted and advances the neighbour.
        let (centre, neighbour) = chain(301, 5);
        assert_eq!(centre.overlay_id, Some(gawall));
        assert_eq!(centre.overlay_data >> 4, 2);
        assert_eq!(neighbour.overlay_id, Some(gawall));
        assert_eq!(neighbour.overlay_data >> 4, 1);
    }

    #[test]
    fn destroyed_shared_dummy_wall_reports_its_packed_coordinate() {
        let registry = cardinal_chain_registry();
        let gawall = registry.id_for_name("GAWALL").unwrap();
        let mut grid = OverlayGrid::new(12, 12);
        let mut terrain = clear_terrain_grid(12, 12);
        terrain.set_overlay_types_for_test(&registry);
        let dummy = terrain.shared_cell_dummy();
        dummy.set_overlay_fields(Some(gawall), 0x20);
        terrain.stamp_dummy_cell_requested_coord(12, 5);

        let mut rng = crate::sim::rng::SimRng::new(6);
        let result = damage_wall_overlay_with_runtime_host(
            &mut grid,
            &registry,
            Some(&mut terrain),
            WallPointerTarget::SharedDummy,
            -1,
            200,
            &mut rng,
            None,
            false,
        );

        assert_eq!(result.destroyed_cells, vec![(12, 5)]);
        assert_eq!(dummy.overlay_identity_state(), (-1, 0));
    }

    #[test]
    fn collapse_isolated_fences_on_collapses_end_and_middle_crushable_posts() {
        use crate::map::resolved_terrain::zone_class;
        use crate::rules::terrain_rules::LandType;

        let registry = fence_collapse_registry();
        let cafncp = registry.id_for_name("CAFNCP").unwrap();
        let owner = crate::sim::intern::test_intern("Americans");

        // End crush: crushing (5,5) keeps (6,5)-(7,5) connected; crushing (6,5)
        // auto-collapses the newly isolated (7,5) post and restores its terrain
        // and retained wall-neighbor counts.
        let mut grid = OverlayGrid::new(12, 12);
        let mut terrain = clear_terrain_grid(12, 12);
        seed_wall_cells(
            &mut grid,
            &mut terrain,
            &registry,
            cafncp,
            &[(5, 5), (6, 5), (7, 5)],
        );
        grid.set_wall_owner(7, 5, owner);

        let mut rng = crate::sim::rng::SimRng::new(2);
        let first = damage_wall_overlay_with_runtime_host(
            &mut grid,
            &registry,
            Some(&mut terrain),
            WallPointerTarget::Real(5, 5),
            -1,
            200,
            &mut rng,
            None,
            true,
        );
        assert_eq!(first.destroyed_cells, vec![(5, 5)]);
        assert_eq!(grid.cell(6, 5).overlay_id, Some(cafncp));
        assert_eq!(grid.cell(6, 5).overlay_data, 0x02);
        assert_eq!(grid.cell(7, 5).overlay_id, Some(cafncp));
        assert_eq!(grid.cell(7, 5).overlay_data, 0x08);

        let second = damage_wall_overlay_with_runtime_host(
            &mut grid,
            &registry,
            Some(&mut terrain),
            WallPointerTarget::Real(6, 5),
            -1,
            200,
            &mut rng,
            None,
            true,
        );
        assert!(second.destroyed_cells.contains(&(6, 5)));
        assert!(second.destroyed_cells.contains(&(7, 5)));
        assert_eq!(grid.cell(7, 5).overlay_id, None);
        assert_eq!(grid.cell(7, 5).overlay_data, 0);
        assert_eq!(grid.cell(7, 5).wall_owner, None);
        let restored = terrain.cell(7, 5).unwrap();
        assert_eq!(restored.land_type, LandType::Clear.as_index());
        assert_eq!(restored.zone_type, zone_class::GROUND);
        assert_eq!(grid.retained_neighbor_counts()[5 * 12 + 7], 0);
        assert_eq!(grid.retained_neighbor_counts()[5 * 12 + 8], 0);

        // Middle crush: crushing (6,5) of (5,5)-(6,5)-(7,5) collapses both ends.
        let mut grid = OverlayGrid::new(12, 12);
        let mut terrain = clear_terrain_grid(12, 12);
        seed_wall_cells(
            &mut grid,
            &mut terrain,
            &registry,
            cafncp,
            &[(5, 5), (6, 5), (7, 5)],
        );
        let middle = damage_wall_overlay_with_runtime_host(
            &mut grid,
            &registry,
            Some(&mut terrain),
            WallPointerTarget::Real(6, 5),
            -1,
            200,
            &mut rng,
            None,
            true,
        );
        assert!(middle.destroyed_cells.contains(&(5, 5)));
        assert!(middle.destroyed_cells.contains(&(6, 5)));
        assert!(middle.destroyed_cells.contains(&(7, 5)));
        assert_eq!(grid.cell(5, 5).overlay_id, None);
        assert_eq!(grid.cell(6, 5).overlay_id, None);
        assert_eq!(grid.cell(7, 5).overlay_id, None);
    }

    #[test]
    fn collapse_isolated_fences_respects_concrete_standalone_and_placement_boundaries() {
        struct NoopWallHost;
        impl WallDamageTransactionHost for NoopWallHost {
            fn wall_buildings(&self) -> Option<&dyn crate::sim::sim_geo::WallBuildingConnect> {
                None
            }
            fn dirty_step(&mut self, _: WallDirtyStep, _: (u16, u16)) {}
            fn navigation_step(
                &mut self,
                _: &ResolvedTerrainGrid,
                _: &OverlayGrid,
                _: (u16, u16),
                _: bool,
                _: ZoneRepairKind,
            ) {
            }
            fn pointer_expired(&mut self, _: WallPointerTarget) {}
        }

        let registry = fence_collapse_registry();
        let gasand = registry.id_for_name("GASAND").unwrap();
        let gawall = registry.id_for_name("GAWALL").unwrap();
        let cafncp = registry.id_for_name("CAFNCP").unwrap();
        let mut rng = crate::sim::rng::SimRng::new(3);

        // Non-crushable concrete wall (GAWALL) is immune even when option is on.
        let mut grid = OverlayGrid::new(12, 12);
        let mut terrain = clear_terrain_grid(12, 12);
        seed_wall_cells(
            &mut grid,
            &mut terrain,
            &registry,
            gawall,
            &[(5, 5), (6, 5)],
        );
        let _ = damage_wall_overlay_with_runtime_host(
            &mut grid,
            &registry,
            Some(&mut terrain),
            WallPointerTarget::Real(5, 5),
            -1,
            200,
            &mut rng,
            None,
            true,
        );
        assert_eq!(grid.cell(5, 5).overlay_id, None);
        assert_eq!(grid.cell(6, 5).overlay_id, Some(gawall));
        assert_eq!(grid.cell(6, 5).overlay_data, 0x00);

        // Pre-existing standalone post across a 1-cell gap is untouched by cleanup
        // fan-out when an unrelated connected pair collapses.
        let mut grid = OverlayGrid::new(12, 12);
        let mut terrain = clear_terrain_grid(12, 12);
        seed_wall_cells(
            &mut grid,
            &mut terrain,
            &registry,
            cafncp,
            &[(4, 5), (5, 5), (7, 5)],
        );
        assert_eq!(grid.cell(7, 5).overlay_data, 0x00);
        let _ = damage_wall_overlay_with_runtime_host(
            &mut grid,
            &registry,
            Some(&mut terrain),
            WallPointerTarget::Real(5, 5),
            -1,
            200,
            &mut rng,
            None,
            true,
        );
        assert_eq!(grid.cell(4, 5).overlay_id, None);
        assert_eq!(grid.cell(5, 5).overlay_id, None);
        assert_eq!(grid.cell(7, 5).overlay_id, Some(cafncp));
        assert_eq!(grid.cell(7, 5).overlay_data, 0x00);

        // Placing a single crushable wall (refresh_wall_connections) never auto-destroys it.
        let mut grid = OverlayGrid::new(12, 12);
        let mut terrain = clear_terrain_grid(12, 12);
        seed_wall_cells(&mut grid, &mut terrain, &registry, gasand, &[(5, 5)]);
        let mut host = NoopWallHost;
        refresh_wall_connections(
            &mut grid,
            &registry,
            &mut terrain,
            WallPointerTarget::Real(5, 5),
            &mut host,
        );
        assert_eq!(grid.cell(5, 5).overlay_id, Some(gasand));
        assert_eq!(grid.cell(5, 5).overlay_data, 0x00);
    }

    #[test]
    fn overlay_presence_tracks_walls_and_crates_and_falls_back_conservatively() {
        use crate::rules::ini_parser::IniFile;

        let ini = IniFile::from_str(&format!(
            "[OverlayTypes]\n\
             2=GAWALL\n\
             102=TIB01\n\
             240=CRATE\n\
             [GAWALL]\nWall=yes\nStrength=300\n\
             [TIB01]\nTiberium=yes\n\
             [CRATE]\nCrate=yes\n\
             {}",
            crate::map::resolved_terrain::TEST_RETAIL_CLEAR_INI
        ));
        let registry = OverlayTypeRegistry::from_ini(&ini, None);
        let wall = registry.id_for_name("GAWALL").unwrap();
        let ore = registry.id_for_name("TIB01").unwrap();
        let crate_id = registry.id_for_name("CRATE").unwrap();

        let mut grid = OverlayGrid::new(8, 8);
        assert!(!grid.has_any_wall(&registry));
        assert!(!grid.has_any_wall_or_crate(&registry));

        // Non-wall, non-crate overlay keeps both false.
        grid.place_overlay(1, 1, ore, 5);
        assert!(!grid.has_any_wall(&registry));
        assert!(!grid.has_any_wall_or_crate(&registry));

        // Crate flips wall-or-crate only.
        grid.place_overlay(2, 2, crate_id, 0);
        assert!(!grid.has_any_wall(&registry));
        assert!(grid.has_any_wall_or_crate(&registry));

        // Wall flips both; replacing it with ore clears has_any_wall.
        grid.place_overlay(3, 3, wall, 0);
        assert!(grid.has_any_wall(&registry));
        assert!(grid.has_any_wall_or_crate(&registry));
        grid.place_overlay(3, 3, ore, 2);
        assert!(!grid.has_any_wall(&registry));
        assert!(grid.has_any_wall_or_crate(&registry));

        // Clearing the crate returns both to false.
        assert!(grid.clear_crate_mark_fields(2, 2));
        assert!(!grid.has_any_wall(&registry));
        assert!(!grid.has_any_wall_or_crate(&registry));

        // Mirror sync preserves exact presence state.
        let mut mirror = OverlayGrid::new(8, 8);
        grid.place_overlay(4, 4, wall, 0);
        grid.sync_into(&mut mirror);
        assert!(mirror.has_any_wall(&registry));
        grid.clear_overlay(4, 4);
        grid.sync_into(&mut mirror);
        assert!(!mirror.has_any_wall(&registry));
        assert!(!mirror.has_any_wall_or_crate(&registry));

        // Raw test mutation and deserialization conservatively report true.
        let bytes = crate::util::save_codec::serialize(&grid).unwrap();
        let restored: OverlayGrid = crate::util::save_codec::deserialize(&bytes).unwrap();
        assert!(restored.has_any_wall(&registry));
        assert!(restored.has_any_wall_or_crate(&registry));

        let _ = grid.cell_mut_for_test(0, 0);
        assert!(grid.has_any_wall(&registry));
        assert!(grid.has_any_wall_or_crate(&registry));
    }

    #[test]
    fn overlay_presence_sees_walls_above_the_retail_byte_range() {
        use crate::rules::ini_parser::IniFile;

        // 301 registered types put the wall at id 300, past the 256-bit mask
        // retail ids fit. Ore sits on the map first, as on an ordinary map,
        // so the wall/crate scan cannot stop at the first placed id.
        let types: String = (0..=300)
            .map(|index| format!("{index}=TYPE{index}\n"))
            .collect();
        let ini = IniFile::from_str(&format!(
            "[OverlayTypes]\n{types}\
             [TYPE299]\nTiberium=yes\n\
             [TYPE300]\nWall=yes\nStrength=300\n\
             {}",
            crate::map::resolved_terrain::TEST_RETAIL_CLEAR_INI
        ));
        let registry = OverlayTypeRegistry::from_ini(&ini, None);
        let ore = registry.id_for_name("TYPE299").unwrap();
        let wall = registry.id_for_name("TYPE300").unwrap();
        assert!(usize::from(wall) > usize::from(u8::MAX));

        let mut grid = OverlayGrid::new(8, 8);
        assert!(!grid.has_any_wall(&registry));
        assert!(!grid.has_any_wall_or_crate(&registry));
        grid.place_overlay(1, 1, ore, 5);
        assert!(!grid.has_any_wall(&registry));
        assert!(!grid.has_any_wall_or_crate(&registry));

        grid.place_overlay(2, 2, wall, 0);
        assert!(grid.has_any_wall(&registry));
        assert!(grid.has_any_wall_or_crate(&registry));
        grid.clear_overlay(2, 2);
        assert!(!grid.has_any_wall(&registry));
        assert!(!grid.has_any_wall_or_crate(&registry));
    }
}
