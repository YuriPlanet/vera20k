//! Zone-based connectivity map for hierarchical pathfinding.
//!
//! The map is partitioned into zones — connected regions of passable cells —
//! per `MovementZone`, projected from one native base topology built from the
//! resolved terrain (`MapClass::RebuildZoneConnectivity @ 0x0056C510`). This
//! enables:
//! - **O(1) reachability checks**: two cells are mutually reachable iff they
//!   share the same zone ID, as `MapClass::Can_Reach_Zone @ 0x0056D100`
//!   compares them.
//! - **Hierarchical search**: the shared three-level hierarchy feeds
//!   `Zone_precheck`, whose marked zones restrict the cell A*.
//!
//! Zones are built with the navigation caches and repaired or rebuilt when
//! terrain changes (building placement/destruction, bridge destruction).
//!
//! ## Dependency rules
//! - Part of sim/ — depends on sim/pathfinding, sim/locomotor.
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

#[path = "zone_map_history.rs"]
mod history;

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::util::sync::OnceLock;

use super::PathGrid;
use super::zone_build;
use super::zone_hierarchy::{ZONE_PRECHECK_LEVELS, ZoneHierarchy, ZoneLevelGraph};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::locomotor_type::MovementZone;
use crate::rules::terrain_rules::LandType;
use crate::sim::sim_geo::MovementLayer;

/// A native CellStruct pointer may refer to a copied local (Foot4D3810) or
/// retained CellClass+24 (Cell-click4DE1D0). Only the latter follows Dummy
/// coordinate writes performed by intervening map queries.
#[derive(Debug, Clone, Copy)]
pub enum ZoneQueryCell {
    Copied((i16, i16)),
    Retained(crate::map::cell_index::NativeCellIdentity),
}

impl ZoneQueryCell {
    pub fn coord(
        self,
        cells: &crate::map::resolved_terrain::NativeCellQuery<'_>,
    ) -> (i16, i16) {
        match self {
            Self::Copied(coord) => coord,
            Self::Retained(cell) => cells.coord(cell),
        }
    }
}

#[path = "bridge_repair_zones.rs"]
pub mod bridge_repair_zones;

/// Zone ID: 0 = impassable/unassigned, 1+ = valid zone.
// In-memory IDs can address a large hierarchy. Native word interpretation
// depends on the cell grid and the capacity of the movement hierarchy.
pub type ZoneId = u32;

#[inline]
pub fn raw_zone_invalid(grid: crate::map::cell_index::CellGrid) -> ZoneId {
    if grid.is_extended() {
        ZoneId::MAX
    } else {
        u32::from(u16::MAX)
    }
}

/// Per-cell bridge-layer redirect: the ground cell whose zone a bridge-layer
/// query reads, or `None` where the cell has no bridge layer. One table serves
/// every movement row that uses bridges, so the rows share it.
pub type BridgeRedirect = Arc<[Option<(u16, u16)>]>;

/// Sentinel for impassable or unassigned cells.
pub const ZONE_INVALID: ZoneId = 0;

/// Per-movement-zone cell-to-zone lookup.
#[derive(Debug, Clone)]
pub struct ZoneMap {
    /// Zone ID per cell, indexed by `y * width + x`. ZONE_INVALID = impassable.
    ///
    /// Compatibility projection of native retained node indices and each
    /// MovementZone's zoneIdByNodeIndex row. ZoneGrid owns those retained inputs
    /// and projects them when the row is first read after a rebuild.
    zone_ids: Vec<ZoneId>,
    /// Per-cell bridge redirect: for bridge cells, the ground endpoint cell
    /// whose zone ID should be returned for bridge-layer queries.
    /// None = no bridges on map. Mirrors gamemd.exe GetZoneID redirect (0x0056d230).
    bridge_redirect: Option<BridgeRedirect>,
    width: u16,
    height: u16,
}

impl ZoneMap {
    pub const fn width(&self) -> u16 {
        self.width
    }

    pub const fn height(&self) -> u16 {
        self.height
    }

    /// Construct a ZoneMap from pre-computed arrays.
    pub fn new(
        zone_ids: Vec<ZoneId>,
        bridge_redirect: Option<BridgeRedirect>,
        width: u16,
        height: u16,
    ) -> Self {
        Self {
            zone_ids,
            bridge_redirect,
            width,
            height,
        }
    }

    /// Highest assigned zone ID. Native-derived maps reserve label 1, so this
    /// can be greater than the number of publicly passable components.
    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub fn zone_count(&self) -> ZoneId {
        self.zone_ids.iter().copied().max().unwrap_or(ZONE_INVALID)
    }

    /// The ground-layer zone ID array (test fixtures only).
    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub fn zone_ids_slice(&self) -> &[ZoneId] {
        &self.zone_ids
    }

    /// Look up the zone ID for a cell at the given layer in the reduced
    /// PathGrid zone labels, not native GetZoneID (that is
    /// [`ZoneGrid::get_zone_id_native`]). The bridge layer reads a redirect
    /// table built at zone rebuild, not the live cells. Only a search without
    /// blocker counts reads it, through [`ZoneGrid::can_reach`]; Foot routing,
    /// miners and move orders answer through `can_reach_native`.
    ///
    /// For bridge-layer queries on a structural cell, returns the ground zone
    /// selected by the matching high-bridge record. Nonstructural cells a high
    /// record reaches keep their own ground zone. Any cell the redirect table
    /// does not cover — and every cell when the map has no high bridge at all —
    /// has no bridge layer and is invalid. Answering such a query with the
    /// ground zone would report every cell as bridge-reachable.
    #[inline]
    pub fn zone_at(&self, x: u16, y: u16, layer: MovementLayer) -> ZoneId {
        if x >= self.width || y >= self.height {
            return ZONE_INVALID;
        }
        let idx = y as usize * self.width as usize + x as usize;
        match layer {
            MovementLayer::Bridge => {
                let Some(redirect) = &self.bridge_redirect else {
                    return ZONE_INVALID;
                };
                let Some(Some((ex, ey))) = redirect.get(idx) else {
                    return ZONE_INVALID;
                };
                let e_idx = *ey as usize * self.width as usize + *ex as usize;
                self.zone_ids.get(e_idx).copied().unwrap_or(ZONE_INVALID)
            }
            _ => self.zone_ids[idx],
        }
    }

    /// 16-bit mask of cells in the 4x4 tile `(tx, ty)` where `component` stands
    /// on either the ground layer or the bridge deck, clipped to
    /// `[0, max_x) x [0, max_y)`. Bit `ly * 4 + lx` corresponds to
    /// `(tx * 4 + lx, ty * 4 + ly)`.
    #[inline]
    pub fn stands_mask_4x4(
        &self,
        tx: i32,
        ty: i32,
        component: ZoneId,
        max_x: i32,
        max_y: i32,
    ) -> u16 {
        let w = i32::from(self.width);
        let h = i32::from(self.height);
        let x_lim = max_x.min(w);
        let y_lim = max_y.min(h);
        let x0 = tx * 4;
        let y0 = ty * 4;
        if x0 >= x_lim || y0 >= y_lim || x0 + 4 <= 0 || y0 + 4 <= 0 {
            return 0;
        }
        let mut mask = 0u16;
        if x0 >= 0 && y0 >= 0 && x0 + 4 <= x_lim && y0 + 4 <= y_lim {
            let stride = self.width as usize;
            let base = y0 as usize * stride + x0 as usize;
            if let Some(redirect) = &self.bridge_redirect {
                for ly in 0..4usize {
                    let row = base + ly * stride;
                    let ground = &self.zone_ids[row..row + 4];
                    for lx in 0..4usize {
                        let stands = ground[lx] == component
                            || redirect
                                .get(row + lx)
                                .and_then(|entry| *entry)
                                .is_some_and(|(ex, ey)| {
                                    let e_idx = ey as usize * stride + ex as usize;
                                    self.zone_ids.get(e_idx).copied().unwrap_or(ZONE_INVALID)
                                        == component
                                });
                        if stands {
                            mask |= 1u16 << (ly * 4 + lx);
                        }
                    }
                }
            } else {
                for ly in 0..4usize {
                    let row = base + ly * stride;
                    let ground = &self.zone_ids[row..row + 4];
                    let shift = ly * 4;
                    if ground[0] == component {
                        mask |= 1u16 << shift;
                    }
                    if ground[1] == component {
                        mask |= 1u16 << (shift + 1);
                    }
                    if ground[2] == component {
                        mask |= 1u16 << (shift + 2);
                    }
                    if ground[3] == component {
                        mask |= 1u16 << (shift + 3);
                    }
                }
            }
            return mask;
        }
        for ly in 0..4i32 {
            let y = y0 + ly;
            if y < 0 || y >= y_lim {
                continue;
            }
            for lx in 0..4i32 {
                let x = x0 + lx;
                if x < 0 || x >= x_lim {
                    continue;
                }
                if self.zone_at(x as u16, y as u16, MovementLayer::Ground) == component
                    || self.zone_at(x as u16, y as u16, MovementLayer::Bridge) == component
                {
                    mask |= 1u16 << (ly * 4 + lx);
                }
            }
        }
        mask
    }

    pub fn set_ground_zone_at_index(&mut self, index: usize, zone: ZoneId) {
        if let Some(slot) = self.zone_ids.get_mut(index) {
            *slot = zone;
        }
    }

    /// Replace the bridge redirect table.
    pub fn set_bridge_redirect(&mut self, redirect: Option<BridgeRedirect>) {
        self.bridge_redirect = redirect;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn bridge_redirect_for_test(&self) -> Option<&BridgeRedirect> {
        self.bridge_redirect.as_ref()
    }
}

/// Complete zone system: zone maps for all movement zones, their shared base
/// topology and the route-selection hierarchy.
#[derive(Debug, Clone)]
pub struct ZoneGrid {
    /// The raw rows and base cell IDs below are authoritative. Only clients of
    /// the flat zone map need a per-cell copy for their movement type. A wall
    /// run can rebuild connectivity several times before anyone reads one.
    maps: BTreeMap<MovementZone, OnceLock<ZoneMap>>,
    bridge_redirect: Option<BridgeRedirect>,
    /// The gamemd-style route-selection hierarchy shared by all rows.
    hierarchy: ZoneHierarchy,
    /// Monotonic counter bumped whenever `hierarchy` is replaced or rebuilt.
    hierarchy_replaces: u64,
    /// Monotonic counter bumped whenever any retained zone map, bridge redirect,
    /// or navigation topology changes. Never saved or hashed.
    map_revision: u64,
    /// Derived digest of this owner's retained navigation history. Mutable
    /// entry points invalidate it before returning any writable borrow.
    navigation_history_hash: crate::util::sync::OnceLock<u64>,
    /// Deserialization restores the saved base plane/rows first. Native
    /// LoadContent67E8CD rebuilds the hierarchy only after Cell/object load.
    pending_native_load: bool,
    /// Cell-owned reduced classes, shared base clusters, and the retained raw
    /// per-row cluster mappings used by exact one-cell repair.
    base_topology: zone_build::BaseZoneTopology,
    /// Ordered bridge records paired with the native base-zone projection and
    /// hierarchy snapshot; record-only changes invalidate cached connectivity.
    bridge_records: Vec<crate::sim::sim_geo::BridgeEndpointRecord>,
    native_bridge_source_size: Option<(i32, i32)>,
    /// `Some(signed_levels)` while `base_topology` and `maps` are exactly what
    /// [`Self::rebuild_base_connectivity_preserving_hierarchy`] last produced
    /// with that terrain-deformation flag: no write has touched them since.
    /// The base rebuild reads only the retained classes, levels, that flag,
    /// the bridge records and the fixed sizes, so a rebuild with the same
    /// flag and records would produce them again and is skipped. Not saved.
    rebuilt_unchanged: Option<bool>,
    width: u16,
    height: u16,
}

/// Native Mouse Save5BE727..767 / Load5BE355..3A7 retain Map+68's
/// classbyte,heightbyte,baseIDshort plane and all13 raw movement rows. The
/// hierarchy, compatibility projections and digest are rebuilt, not saved.
#[derive(serde::Deserialize)]
struct RetainedZoneGrid {
    width: u16,
    height: u16,
    base_topology: zone_build::BaseZoneTopology,
}

impl serde::Serialize for ZoneGrid {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(serde::Serialize)]
        struct RetainedZoneGridRef<'a> {
            width: u16,
            height: u16,
            base_topology: &'a zone_build::BaseZoneTopology,
        }
        RetainedZoneGridRef {
            width: self.width,
            height: self.height,
            base_topology: &self.base_topology,
        }
        .serialize(serializer)
    }
}

impl<'de> serde::Deserialize<'de> for ZoneGrid {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let retained = RetainedZoneGrid::deserialize(deserializer)?;
        let base = retained.base_topology;
        // A traced placeholder skips the plane checks and the row projection.
        let maps = if crate::util::save_codec::layout::describing() {
            BTreeMap::new()
        } else {
            let count = usize::from(retained.width) * usize::from(retained.height);
            if base.movement_classes.len() != count
                || base.levels.len() != count
                || base.zone_ids.len() != count
            {
                return Err(serde::de::Error::custom(
                    "saved navigation plane dimensions differ",
                ));
            }
            let labels = base.raw_zone_ids_by_row[0].len();
            if labels == 0
                || base
                    .raw_zone_ids_by_row
                    .iter()
                    .any(|row| row.len() != labels)
                || base.zone_ids.iter().any(|id| *id as usize >= labels)
            {
                return Err(serde::de::Error::custom(
                    "saved navigation raw rows do not cover base IDs",
                ));
            }
            Self::empty_maps()
        };
        let native_bridge_source_size = base.native_bridge_source_size;
        let empty = || super::zone_hierarchy::ZoneLevelGraph::new(0);
        Ok(Self {
            maps,
            bridge_redirect: None,
            hierarchy: ZoneHierarchy::new(empty(), empty(), empty()),
            hierarchy_replaces: 1,
            map_revision: 1,
            navigation_history_hash: crate::util::sync::OnceLock::new(),
            pending_native_load: true,
            base_topology: base,
            bridge_records: Vec::new(),
            native_bridge_source_size,
            rebuilt_unchanged: None,
            width: retained.width,
            height: retained.height,
        })
    }
}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct ResolvedZoneAttribute{coord:(u16,u16),class:u8,level:u8}

#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub struct RegionalZonePublication{
    pub changed_cells:usize,
    pub classes:super::NavigationPlaneReport,
    pub levels:super::NavigationPlaneReport,
}

impl ZoneGrid {
    #[cfg(any(test, feature = "test-support"))]
    pub fn bridge_redirect_for_test(&self) -> Option<&BridgeRedirect> {
        self.bridge_redirect.as_ref()
    }

    pub const fn width(&self) -> u16 {
        self.width
    }

    pub const fn height(&self) -> u16 {
        self.height
    }

    pub fn is_native_load_pending(&self) -> bool {
        self.pending_native_load
    }

    pub fn saved_hierarchy(&self) -> &[ZoneLevelGraph; ZONE_PRECHECK_LEVELS] {
        self.hierarchy.saved_levels()
    }

    pub fn restore_saved_hierarchy(
        &mut self,
        levels: [ZoneLevelGraph; ZONE_PRECHECK_LEVELS],
    ) -> Result<(), &'static str> {
        let hierarchy = ZoneHierarchy::from_saved_levels(
            levels,
            (self.width, self.height),
            self.native_bridge_source_size,
        )?;
        self.replace_hierarchy(hierarchy);
        Ok(())
    }

    /// Original LoadContent67E8CD ->581F50 rebuilds levels2,1,0 from the
    /// loaded Map+68 plane and raw movement rows. It does not call56C510 to
    /// renumber base connectivity from current terrain. Executable retained
    /// Save/Load and physical rebuild controls: anytown_navigation_restore.
    pub fn finish_native_load(
        &mut self,
        path: &PathGrid,
        terrain: &ResolvedTerrainGrid,
        records: &[crate::sim::sim_geo::BridgeEndpointRecord],
        bounds: Option<crate::map::playfield::PlayfieldBounds>,
    ) -> Result<(), String> {
        if terrain.width() != self.width || terrain.height() != self.height {
            return Err("saved navigation dimensions differ from the bound map".into());
        }
        self.invalidate_navigation_history();
        self.rebuilt_unchanged = None;
        self.maps = Self::empty_maps();
        self.bridge_redirect = zone_build::build_bridge_redirect(
            path,
            Some(terrain),
            records,
            self.width,
            self.height,
        );
        self.hierarchy = zone_build::hierarchy::build_zone_hierarchy_with_query(
            &self.base_topology,
            Some(terrain),
            records,
            self.width,
            self.height,
            &mut |x, y| {
                crate::sim::sim_geo::cell_is_in_playfield_height_aware(
                    (x, y),
                    bounds,
                    Some(terrain),
                )
            },
        );
        self.hierarchy_replaces = self.hierarchy_replaces.wrapping_add(1);
        self.bridge_records = records.to_vec();
        self.pending_native_load = false;
        if let Some(tile)=path.regional_storage_tile(){self.enable_regional_storage(tile);}
        Ok(())
    }

    /// Read-only contribution of the retained native navigation state.
    /// Local56CB90/586990 updates preserve IDs, raw movement rows and ordered
    /// hierarchy history. These facts affect live queries and future repairs,
    /// so equal current terrain does not justify excluding them from the
    /// lockstep hash. Ordinary load intentionally rebuilds the hierarchy at
    /// LoadContent67E8CD; this method does not change save/load policy.
    pub fn fold_navigation_history(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        // Dimensions remain public read fields. Fold them outside the digest
        // so an existing dimension assignment cannot leave a stale cache.
        self.width.hash(hasher);
        self.height.hash(hasher);
        self.history_digest().hash(hasher);
    }

    fn invalidate_navigation_history(&mut self) {
        self.navigation_history_hash.take();
        self.map_revision = self.map_revision.wrapping_add(1);
    }

    /// Build zone maps from resolved terrain with no playfield bounds and no
    /// native Map Size receipt.
    #[cfg(any(test, feature = "test-support"))]
    pub fn build_with_terrain(
        path_grid: &PathGrid,
        terrain: &ResolvedTerrainGrid,
        bridge_records: &[crate::sim::sim_geo::BridgeEndpointRecord],
        width: u16,
        height: u16,
    ) -> Self {
        Self::build_with_native_bridge_geometry(
            path_grid,
            terrain,
            bridge_records,
            width,
            height,
            None,
        )
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn build_with_native_bridge_geometry(
        path_grid: &PathGrid,
        terrain: &ResolvedTerrainGrid,
        bridge_records: &[crate::sim::sim_geo::BridgeEndpointRecord],
        width: u16,
        height: u16,
        native_bridge_source_size: Option<(i32, i32)>,
    ) -> Self {
        Self::build_with_hierarchy_query(
            path_grid,
            terrain,
            bridge_records,
            (width, height),
            native_bridge_source_size,
            None,
        )
    }

    /// Zones from terrain whose zone classes follow `grid`: walkable cells are
    /// ground, the rest rock (test fixtures only).
    #[cfg(any(test, feature = "test-support"))]
    pub fn following_path_grid(grid: &PathGrid) -> Self {
        let (width, height) = (grid.width(), grid.height());
        let mut classes = Vec::with_capacity(usize::from(width) * usize::from(height));
        let mut levels = Vec::with_capacity(classes.capacity());
        for y in 0..height {
            for x in 0..width {
                classes.push(if grid.is_walkable(x, y) {
                    crate::map::resolved_terrain::zone_class::GROUND
                } else {
                    crate::map::resolved_terrain::zone_class::IMPASSABLE
                });
                levels.push(grid.cell(x, y).map_or(0, |cell| cell.ground_level));
            }
        }
        let terrain = terrain_from_zone_classes(width, height, &classes, &levels);
        Self::build_with_terrain(grid, &terrain, &[], width, height)
    }

    /// Live581F90 construction. Bounds are borrowed from the current world
    /// operation, never inferred from Size or retained in the navigation cache.
    pub fn build_with_native_map_context(
        path_grid: &PathGrid,
        terrain: &ResolvedTerrainGrid,
        bridge_records: &[crate::sim::sim_geo::BridgeEndpointRecord],
        native_bridge_source_size: Option<(i32, i32)>,
        bounds: Option<crate::map::playfield::PlayfieldBounds>,
    ) -> Self {
        Self::build_with_hierarchy_query(
            path_grid,
            terrain,
            bridge_records,
            (terrain.width(), terrain.height()),
            native_bridge_source_size,
            Some(&mut |x, y| {
                crate::sim::sim_geo::cell_is_in_playfield_height_aware(
                    (x, y),
                    bounds,
                    Some(terrain),
                )
            }),
        )
    }

    /// Rebuild base connectivity, movement-zone rows, and hierarchy from this
    /// grid's retained `Map+0x68` movement classes and levels (`0x0056C510` /
    /// `0x00581F50`) instead of re-reading `terrain`'s `Cell+0x4C` zone bytes.
    ///
    /// Used after a user save load where `restore_user_loaded_land` cleared
    /// `Cell+0x4C` to `zone_class::GROUND` on every untouched cell (mirroring
    /// `CellClass::Load @ 0x00483A12`), while later cell recalculations update
    /// individual entries via [`Self::refresh_base_cell_attributes_at`].
    pub fn rebuild_from_retained_classes_with_native_map_context(
        &self,
        path_grid: &PathGrid,
        terrain: &ResolvedTerrainGrid,
        bridge_records: &[crate::sim::sim_geo::BridgeEndpointRecord],
        native_bridge_source_size: Option<(i32, i32)>,
        bounds: Option<crate::map::playfield::PlayfieldBounds>,
    ) -> Self {
        let source_size = native_bridge_source_size.or(self.native_bridge_source_size);
        let mut base_topology = zone_build::rebuild_base_zone_topology(
            self.base_topology.movement_classes.to_vec(),
            self.base_topology.levels.to_vec(),
            terrain.terrain_deformation(),
            bridge_records,
            self.width,
            self.height,
            source_size,
        );
        if let Some(tile)=path_grid.regional_storage_tile().or(self.regional_storage_tile()){
            base_topology.enable_regional_attributes(self.width,self.height,tile);
        }
        let mut hierarchy = zone_build::hierarchy::build_zone_hierarchy_with_query(
            &base_topology,
            Some(terrain),
            bridge_records,
            self.width,
            self.height,
            &mut |x, y| {
                crate::sim::sim_geo::cell_is_in_playfield_height_aware(
                    (x, y),
                    bounds,
                    Some(terrain),
                )
            },
        );
        if let Some(tile) = base_topology.regional_tile() {
            hierarchy.enable_regional_zone_rows(self.width, self.height, tile);
        }
        let bridge_redirect = zone_build::build_bridge_redirect(
            path_grid,
            Some(terrain),
            bridge_records,
            self.width,
            self.height,
        );
        ZoneGrid {
            maps: Self::empty_maps(),
            bridge_redirect,
            hierarchy,
            hierarchy_replaces: self.hierarchy_replaces.wrapping_add(1),
            map_revision: self.map_revision.wrapping_add(1),
            navigation_history_hash: crate::util::sync::OnceLock::new(),
            pending_native_load: false,
            base_topology,
            bridge_records: bridge_records.to_vec(),
            native_bridge_source_size: source_size,
            rebuilt_unchanged: None,
            width: self.width,
            height: self.height,
        }
    }

    fn build_with_hierarchy_query(
        path_grid: &PathGrid,
        terrain: &ResolvedTerrainGrid,
        bridge_records: &[crate::sim::sim_geo::BridgeEndpointRecord],
        (width, height): (u16, u16),
        native_bridge_source_size: Option<(i32, i32)>,
        query: Option<&mut dyn FnMut(i32, i32) -> bool>,
    ) -> Self {
        let mut base_topology = zone_build::build_base_zone_topology(
            path_grid,
            terrain,
            bridge_records,
            width,
            height,
            native_bridge_source_size,
        );
        if let Some(tile)=path_grid.regional_storage_tile(){
            base_topology.enable_regional_attributes(width,height,tile);
        }
        let mut hierarchy = if let Some(query) = query {
            zone_build::hierarchy::build_zone_hierarchy_with_query(
                &base_topology,
                Some(terrain),
                bridge_records,
                width,
                height,
                &mut |x, y| query(x, y),
            )
        } else {
            zone_build::hierarchy::build_zone_hierarchy(
                &base_topology,
                Some(terrain),
                bridge_records,
                width,
                height,
            )
        };
        if let Some(tile) = base_topology.regional_tile() {
            hierarchy.enable_regional_zone_rows(width, height, tile);
        }
        let bridge_redirect = zone_build::build_bridge_redirect(
            path_grid,
            Some(terrain),
            bridge_records,
            width,
            height,
        );
        ZoneGrid {
            maps: Self::empty_maps(),
            bridge_redirect,
            hierarchy,
            hierarchy_replaces: 1,
            map_revision: 1,
            navigation_history_hash: crate::util::sync::OnceLock::new(),
            pending_native_load: false,
            base_topology,
            bridge_records: bridge_records.to_vec(),
            native_bridge_source_size,
            rebuilt_unchanged: None,
            width,
            height,
        }
    }

    fn empty_maps() -> BTreeMap<MovementZone, OnceLock<ZoneMap>> {
        MovementZone::all_ground()
            .iter()
            .map(|&movement| (movement, OnceLock::new()))
            .collect()
    }

    fn set_bridge_redirect(&mut self, redirect: Option<BridgeRedirect>) {
        for (movement, row) in &mut self.maps {
            if movement.can_use_bridges()
                && let Some(map) = row.get_mut()
            {
                map.set_bridge_redirect(redirect.clone());
            }
        }
        self.bridge_redirect = redirect;
    }

    pub fn bridge_inputs_match(
        &self,
        records: &[crate::sim::sim_geo::BridgeEndpointRecord],
        source_size: Option<(i32, i32)>,
    ) -> bool {
        self.bridge_records == records && self.native_bridge_source_size == source_size
    }

    /// Get the zone map for a movement zone.
    #[inline]
    pub fn map_for(&self, mz: MovementZone) -> Option<&ZoneMap> {
        let row = self.maps.get(&mz)?;
        Some(row.get_or_init(|| {
            // No worker-pool work inside this initializer. Parallel readers
            // can request the same row while building a navigation digest.
            let mut map = zone_build::build_zone_map_from_base_topology(
                &self.base_topology,
                mz,
                self.width,
                self.height,
            );
            if mz.can_use_bridges() {
                map.set_bridge_redirect(self.bridge_redirect.clone());
            }
            map
        }))
    }

    /// Mutable access to one row's zone map (test fixtures only).
    #[cfg(any(test, feature = "test-support"))]
    pub fn map_mut(&mut self, mz: MovementZone) -> Option<&mut ZoneMap> {
        self.invalidate_navigation_history();
        self.rebuilt_unchanged = None;
        self.map_for(mz)?;
        self.maps.get_mut(&mz)?.get_mut()
    }

    /// Exact non-bridge `MapClass::GetZoneID` raw-row lookup.
    ///
    /// Native `MapClass::GetZoneID @ 0x0056D230` packs both coordinate
    /// components to signed16-bit and indexes the retained source Size square
    /// `(Size.width + Size.height + 1)^2`. Legacy square fixtures without a
    /// source receipt retain their prior backing-width+1 inferred stride. Native
    /// clamps only the resulting signed linear index, and projects the base
    /// cluster through the requested raw movement-zone row. The extra final
    /// row and column are zero-initialized base cluster 0; raw labels `1` and
    /// `0xffff` are returned unchanged.
    ///
    /// This seam deliberately refuses compatibility-only or malformed Rust
    /// topology. Native permits an unchecked movement-row access, but Rust has
    /// no sound equivalent for that undefined read, so a non-concrete row or a
    /// missing cluster entry fails explicitly.
    #[inline]
    pub fn get_zone_id_nonbridge_native(
        &self,
        coord: (i32, i32),
        movement_zone: MovementZone,
    ) -> Option<ZoneId> {
        let base = &self.base_topology;
        let cell_count = usize::from(self.width) * usize::from(self.height);
        if base.zone_ids.len() != cell_count || base.movement_classes.len() != cell_count {
            return None;
        }
        let row = movement_zone.matrix_row()?;
        let raw_row = base.raw_zone_ids_by_row.get(row)?;
        // Same signed native node projection as56D430/56C510; source Size
        // travels with the derived record set, not the materialized rectangle.
        let source_size = base
            .native_bridge_source_size
            .or_else(|| (self.width == self.height).then_some((i32::from(self.width), 0)))?;
        let cluster = zone_build::bridge_endpoint_base_zone(
            &base.zone_ids,
            self.width,
            Some(source_size),
            (coord.0 as u16, coord.1 as u16),
        )?;
        raw_row.get(cluster as usize).copied()
    }

    /// `MapClass::GetZoneID @ 0x0056D230(cell, movementZone, checkBridge)`,
    /// the one port. With `checkBridge` set on a cell carrying the bridge
    /// flag `0x100`, it resolves the matching high `BridgeRecord` and answers
    /// the ground endpoint's zone, walking an inactive deck from the live
    /// cells; a missing record answers DWORD `0xFFFFFFFF`, distinct from the
    /// raw row value `0xFFFF`. Otherwise it projects the cell's own base
    /// cluster through the movement row. It reads the current native cell
    /// identity and flags rather than a cache.
    #[inline]
    pub fn get_zone_id_native(
        &self,
        terrain: &ResolvedTerrainGrid,
        coord: (u16, u16),
        movement_zone: MovementZone,
        check_bridge: bool,
    ) -> Option<u32> {
        self.get_zone_id_native_in_query(terrain, coord, movement_zone, check_bridge, None)
    }

    #[inline]
    pub fn get_zone_id_native_in_query(
        &self,
        terrain: &ResolvedTerrainGrid,
        coord: (u16, u16),
        movement_zone: MovementZone,
        check_bridge: bool,
        query: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
    ) -> Option<u32> {
        use crate::sim::sim_geo::{CellRef, get_cellclass_in_query};
        let mut selected = coord;
        if check_bridge {
            let cell = get_cellclass_in_query(
                Some(terrain),
                i32::from(coord.0 as i16),
                i32::from(coord.1 as i16),
                query,
            );
            let structural = match cell {
                CellRef::Real(cell) => cell.bridge_facts.has_structural_bridge(),
                CellRef::Dummy { cell } => cell.snapshot().bridge_flags_0x1180 & 0x100 != 0,
            };
            if structural {
                let Some(record) =
                    zone_build::find_high_bridge_record(&self.bridge_records, 0, coord, 1)
                else {
                    return Some(u32::MAX);
                };
                selected = record.endpoint_a;
                if !record.active {
                    //56D2B3 reloads the cell;481810 steps from the returned
                    // CellClass+24, including fixed-stride aliases and dummy.
                    // This live query owns writes; cache construction must not.
                    let mut current = get_cellclass_in_query(
                        Some(terrain),
                        i32::from(coord.0 as i16),
                        i32::from(coord.1 as i16),
                        query,
                    );
                    let vertical = record.endpoint_a.0 == record.endpoint_b.0;
                    let mut visited = std::collections::BTreeSet::new();
                    while current.bridge_flags_0x1180() & 0x100 != 0 {
                        let (position, is_dummy) = match &current {
                            CellRef::Real(cell) => ((cell.rx as i16, cell.ry as i16), false),
                            CellRef::Dummy { cell } => {
                                let c = cell.snapshot().coord;
                                ((c.0 as i16, c.1 as i16), true)
                            }
                        };
                        if !visited.insert((position, is_dummy)) {
                            // Native never returns on a repeated walk state.
                            // Explicit unresolved domain: None currently uses
                            // the caller's compatibility equality fallback.
                            log::warn!("unresolved cyclic native inactive bridge zone query");
                            return None;
                        }
                        let next = if vertical {
                            (position.0, position.1.wrapping_add(1))
                        } else {
                            (position.0.wrapping_add(1), position.1)
                        };
                        current = get_cellclass_in_query(
                            Some(terrain),
                            i32::from(next.0),
                            i32::from(next.1),
                            query,
                        );
                    }
                    // Constructor dummy tile65535 is outside both high sets
                    // in all six hash-bound retail theaters (bridge report).
                    if let CellRef::Real(exit) = current
                        && terrain.high_bridge_tile_offset(exit).is_some()
                        && exit.land_type != LandType::Rock.as_index()
                    {
                        selected = record.endpoint_b;
                    }
                }
            }
        }
        self.get_zone_id_nonbridge_native(
            (i32::from(selected.0), i32::from(selected.1)),
            movement_zone,
        )
        .map(u32::from)
    }

    /// Map56D100: asymmetric playfield/Size shortcuts, then target and source
    /// raw zone queries in that order. A missing topology is unavailable input,
    /// not a negative native predicate. Raw WORDFFFF and DWORDFFFFFFFF remain
    /// distinct. See walk_move_admission and walk_failed_path native corpora.
    #[inline]
    pub fn can_reach_native(
        &self,
        cells: &crate::map::resolved_terrain::NativeCellQuery<'_>,
        source: ZoneQueryCell,
        destination: ZoneQueryCell,
        movement_zone: MovementZone,
        source_bridge: bool,
        destination_bridge: bool,
        allow_destination_fringe: bool,
        bounds: crate::sim::sim_geo::PlayfieldBounds,
        size: (i32, i32),
    ) -> Option<bool> {
        use crate::sim::sim_geo::cell_is_in_playfield_height_aware_in_query;
        if movement_zone == MovementZone::Invalid {
            return Some(true);
        }
        let in_playfield = |cell: ZoneQueryCell| {
            let p = cell.coord(cells);
            cell_is_in_playfield_height_aware_in_query(
                (i32::from(p.0), i32::from(p.1)),
                Some(bounds),
                Some(cells.terrain()),
                Some(cells),
            )
        };
        let in_size = |cell: ZoneQueryCell| {
            let p = cell.coord(cells);
            cell_is_in_native_map_diamond((i32::from(p.0), i32::from(p.1)), size.0, size.1)
        };
        let source_in_playfield = in_playfield(source);
        //56D12D reloads the pointer after the height-aware query, which may
        //have stamped an aliased Dummy. Do not keep its pre-query coordinates.
        if in_size(source) && !source_in_playfield {
            return Some(true);
        }
        //56D187 executes even when argument6 disables this second shortcut.
        let destination_in_playfield = in_playfield(destination);
        let destination_in_size = in_size(destination);
        if allow_destination_fringe
            && source_in_playfield
            && !destination_in_playfield
            && destination_in_size
        {
            return Some(true);
        }
        let target = destination.coord(cells);
        let target_zone = self.get_zone_id_native_in_query(
            cells.terrain(),
            (target.0 as u16, target.1 as u16),
            movement_zone,
            destination_bridge,
            Some(cells),
        )?;
        let source = source.coord(cells);
        let source_zone = self.get_zone_id_native_in_query(
            cells.terrain(),
            (source.0 as u16, source.1 as u16),
            movement_zone,
            source_bridge,
            Some(cells),
        )?;
        Some(source_zone == target_zone)
    }

    /// The native projected endpoint can address padding or a linear alias.
    /// Ordinary A* expansion keeps its represented-cell lookup on the graph.
    #[inline]
    pub fn hierarchy_zone_at_native(
        &self,
        level: usize,
        coord: (u16, u16),
    ) -> Option<ZoneId> {
        let graph = self.hierarchy.level(level)?;
        if self.native_bridge_source_size.is_some() {
            graph.native_zone_at(coord, self.native_bridge_source_size)
        } else {
            Some(graph.zone_at(coord.0, coord.1))
        }
    }

    /// Get the shared route-selection hierarchy when this movement row exists.
    #[inline]
    pub fn hierarchy_for(&self, mz: MovementZone) -> Option<&ZoneHierarchy> {
        self.maps.contains_key(&mz).then_some(&self.hierarchy)
    }

    /// Current `(replace_count, in_place_generation)` tag of the shared
    /// route-selection hierarchy.
    #[inline]
    pub fn hierarchy_generation(&self) -> (u64, u64) {
        (self.hierarchy_replaces, self.hierarchy.generation())
    }

    /// Current `(replace_count, map_revision)` tag covering both full rebuilds
    /// and in-place zone/bridge updates. Never saved or hashed.
    #[inline]
    pub fn map_revision(&self) -> (u64, u64) {
        (self.hierarchy_replaces, self.map_revision)
    }

    /// Carry the hierarchy-replace generation forward from an overwritten grid
    /// so pass-level precheck caches always observe a new generation.
    #[inline]
    pub fn advance_hierarchy_replaces_from(&mut self, previous: Option<&ZoneGrid>) {
        self.hierarchy_replaces =
            previous.map_or(1, |zones| zones.hierarchy_replaces.wrapping_add(1));
        self.map_revision = previous.map_or(1, |zones| zones.map_revision.wrapping_add(1));
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn hierarchy_for_test(&self) -> &ZoneHierarchy {
        &self.hierarchy
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn hierarchy_mut_for_test(&mut self) -> &mut ZoneHierarchy {
        &mut self.hierarchy
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn base_topology_for_test(&self) -> &zone_build::BaseZoneTopology {
        &self.base_topology
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn maps_for_test(&self) -> impl Iterator<Item = (&MovementZone, &ZoneMap)> {
        self.maps.keys().map(|mz| (mz, self.map_for(*mz).unwrap()))
    }

    pub fn bridge_records(&self) -> &[crate::sim::sim_geo::BridgeEndpointRecord] {
        &self.bridge_records
    }

    /// Map 583820: find a structural bridge's exit cell in one hierarchy
    /// zone. EstimateZoneCost uses this for its two bridge-distance terms.
    /// Original instructions and bounded controls are retained alongside
    /// tools/spatial_oracle/fv_cell_attack/zone_cost.json.
    pub fn bridge_cell_for_hierarchy_zone(
        &self,
        terrain: &ResolvedTerrainGrid,
        original: (u16, u16),
        level: usize,
        zone: ZoneId,
        bounds: Option<crate::map::playfield::PlayfieldBounds>,
    ) -> Result<(u16, u16), String> {
        use crate::sim::sim_geo::{
            CellRef, cell_is_in_playfield_height_aware, get_cellclass_fallback,
        };
        use crate::util::direction::DIRECTION_DELTAS;

        let lookup = |coord: (u16, u16)| {
            get_cellclass_fallback(
                Some(terrain),
                i32::from(coord.0 as i16),
                i32::from(coord.1 as i16),
            )
        };
        let coord = |cell: &CellRef<'_>| match cell {
            CellRef::Real(cell) => (cell.rx, cell.ry),
            CellRef::Dummy { cell } => {
                let xy = cell.snapshot().coord;
                (xy.0 as u16, xy.1 as u16)
            }
        };
        let flags = |cell: &CellRef<'_>| match cell {
            CellRef::Real(cell) => cell.bridge_facts.raw_flags,
            CellRef::Dummy { cell } => cell.retained_bridge_flags(),
        };
        let is_exit = |cell: &CellRef<'_>| {
            matches!(cell, CellRef::Real(cell)
                if terrain.high_bridge_tile_offset(cell).is_some()
                && cell.land_type != LandType::Rock.as_index())
        };
        let step = |xy: (u16, u16), direction: usize| {
            let delta = DIRECTION_DELTAS[direction];
            (
                xy.0.wrapping_add(delta.0 as u16),
                xy.1.wrapping_add(delta.1 as u16),
            )
        };
        let mut positive = lookup(original);
        if flags(&positive) & 0x100 == 0 {
            return Ok(coord(&positive));
        }
        let direction = if flags(&positive) & 0x800 != 0 { 2 } else { 4 };
        let mut negative = positive.clone();
        let mut positive_exit = (0, 0);
        let mut negative_exit = (0, 0);
        let mut visited = std::collections::BTreeSet::new();
        loop {
            let state = (
                coord(&positive),
                matches!(positive, CellRef::Dummy { .. }),
                coord(&negative),
                matches!(negative, CellRef::Dummy { .. }),
            );
            if !visited.insert(state) {
                return Err("cyclic583820 bridge exit walk".into());
            }
            if flags(&positive) & 0x100 != 0 {
                positive = lookup(step(coord(&positive), direction));
                if flags(&positive) & 0x100 == 0 && is_exit(&positive) {
                    positive_exit = coord(&positive);
                }
            }
            if flags(&negative) & 0x100 != 0 {
                negative = lookup(step(coord(&negative), (direction + 4) & 7));
                if flags(&negative) & 0x100 == 0 && is_exit(&negative) {
                    negative_exit = coord(&negative);
                }
            }
            if flags(&positive) & 0x100 == 0 && flags(&negative) & 0x100 == 0 {
                break;
            }
        }
        // 583972..583AA0 probes six copied coordinates, including offsets
        // from the (0,0) sentinel. Each mode-1 bounds query executes in order.
        for candidate in [
            positive_exit,
            step(positive_exit, (direction + 2) & 7),
            step(positive_exit, (direction + 6) & 7),
            negative_exit,
            step(negative_exit, (direction + 2) & 7),
            step(negative_exit, (direction + 6) & 7),
        ] {
            if bounds.is_some_and(|bounds| {
                !cell_is_in_playfield_height_aware(
                    (i32::from(candidate.0 as i16), i32::from(candidate.1 as i16)),
                    Some(bounds),
                    Some(terrain),
                )
            }) {
                continue;
            }
            let found = self
                .hierarchy_zone_at_native(level, candidate)
                .ok_or("583820 requires the native hierarchy node")?;
            // The native load sign-extends the stored short, whereas its
            // requested zone argument is the zero-extended path identifier.
            if if self.hierarchy.uses_wide_ids() {
                found == zone
            } else {
                i64::from(found as i16) == i64::from(zone)
            } {
                return Ok(candidate);
            }
        }
        Ok((0, 0))
    }

    pub fn regional_storage_tile(&self)->Option<u16>{self.base_topology.regional_tile()}

    pub fn regional_storage_summary(&self)->Option<(usize,usize)>{
        self.regional_storage_tile()?;
        self.base_topology.movement_classes.summary()
    }

    /// Layout changes do not change retained attributes or navigation
    /// history. Represented hierarchy IDs use regional rows, but the graph's
    /// records, edges, padding and native repair sequencing remain global.
    pub fn enable_regional_storage(&mut self,tile:u16)->bool{
        let attrs = self.base_topology.enable_regional_attributes(self.width,self.height,tile);
        let ids = self.hierarchy.enable_regional_zone_rows(self.width,self.height,tile);
        attrs || ids
    }

    pub fn project_base_attributes(terrain:&ResolvedTerrainGrid,coord:(u16,u16))
        ->Option<ResolvedZoneAttribute>{
        let cell=terrain.cell(coord.0,coord.1)?;
        if (cell.rx,cell.ry)!=coord{return None;}
        Some(ResolvedZoneAttribute{coord,class:cell.zone_type,level:cell.level})
    }

    fn validated_regional_attributes(&self,attributes:&[ResolvedZoneAttribute])
        ->Option<Vec<(usize,ResolvedZoneAttribute)>>{
        let mut seen=BTreeMap::new();
        let mut unique=Vec::new();
        for &a in attributes{
            let(x,y)=a.coord;
            if x>=self.width||y>=self.height{return None;}
            let index=usize::from(y)*usize::from(self.width)+usize::from(x);
            self.base_topology.movement_classes.get(index)?;
            self.base_topology.levels.get(index)?;
            if seen.insert(index,a).is_some(){return None;}
            unique.push((index,a));
        }
        Some(unique)
    }

    pub fn regional_attributes_valid(&self,attributes:&[ResolvedZoneAttribute])->bool{
        self.regional_storage_tile().is_some()&&self.validated_regional_attributes(attributes).is_some()
    }

    pub fn resolved_attribute_is_current(&self,a:&ResolvedZoneAttribute)->bool{
        let (x,y)=a.coord;
        if x>=self.width||y>=self.height{return false;}
        let i=usize::from(y)*usize::from(self.width)+usize::from(x);
        self.base_topology.movement_classes.get(i)==Some(&a.class)
            &&self.base_topology.levels.get(i)==Some(&a.level)
    }

    /// Physical retained class and height publications. These are not zone
    /// IDs or a local zone repair. Each changed original cell invalidates
    /// the global history exactly once, as on the scalar path.
    pub fn publish_regional_attributes(&mut self,attributes:&[ResolvedZoneAttribute],
        parallel:bool,schedule:&vera20k_sim_base::sim::regional_cohorts::RegionalCohortSchedule)
        ->Option<RegionalZonePublication>{
        let unique=self.validated_regional_attributes(attributes)?;
        let mut classes=Vec::new();
        let mut levels=Vec::new();
        let mut changed_cells=0;
        for(i,a)in unique{
            let class_changed=self.base_topology.movement_classes[i]!=a.class;
            let level_changed=self.base_topology.levels[i]!=a.level;
            if class_changed||level_changed{
                changed_cells+=1;
            }
            if class_changed{classes.push((i,a.class));}
            if level_changed{levels.push((i,a.level));}
        }
        // Both physical planes must pass the shared Spatial Core preflight
        // before navigation history, rebuilt cache or either plane is touched.
        let classes_ready=self.base_topology.movement_classes.preflight_unique(&classes);
        let levels_ready=self.base_topology.levels.preflight_unique(&levels);
        if !classes_ready||!levels_ready||self.base_topology.regional_tile().is_none(){
            return None;
        }
        // Preserve the scalar receiver's revision semantics exactly: each
        // changed original cell advances the map revision once, not once per
        // batch. The history digest is already retired by invalidation.
        if changed_cells!=0{
            for _ in 0..changed_cells { self.invalidate_navigation_history(); }
            self.rebuilt_unchanged=None;
        }
        // A post-preflight publish failure terminates this frame; there is no
        // rollback or retry of a partially written transaction.
        let classes=self.base_topology.movement_classes.publish_unique(classes,parallel,schedule)
            .expect("preflighted retained classes; write failure terminates the frame");
        let levels=self.base_topology.levels.publish_unique(levels,parallel,schedule)
            .expect("preflighted retained levels; write failure terminates the frame");
        Some(RegionalZonePublication{changed_cells,classes,levels})
    }

    pub fn movement_classes_match(&self, terrain: &ResolvedTerrainGrid) -> bool {
        let base = &self.base_topology;
        base.movement_classes.len() == self.width as usize * self.height as usize
            && (0..self.height).all(|y| {
                (0..self.width).all(|x| {
                    let index = y as usize * self.width as usize + x as usize;
                    base.movement_classes[index]
                        == zone_build::movement_class_for_cell(terrain, x, y)
                })
            })
    }

    /// Project one RecalcAttributes cell into the retained base topology
    /// without assigning a zone or rebuilding hierarchy. Mutation owners that
    /// have a later native repair callback use this to make the new class/height
    /// visible to earlier ordered neighbor repairs.
    /// Whether the cell's retained class and level already match `terrain`;
    /// a shared copy (docs/en/sim-thread.md) is then left shared.
    pub fn base_cell_attributes_current(
        &self,
        terrain: &ResolvedTerrainGrid,
        x: u16,
        y: u16,
    ) -> bool {
        if x >= self.width || y >= self.height {
            return false;
        }
        let index = y as usize * self.width as usize + x as usize;
        self.base_topology.movement_classes.get(index)
            == Some(&zone_build::movement_class_for_cell(terrain, x, y))
            && self.base_topology.levels.get(index)
                == Some(&terrain.cell(x, y).map_or(0, |cell| cell.level))
    }

    pub fn refresh_base_cell_attributes_at(
        &mut self,
        terrain: &ResolvedTerrainGrid,
        x: u16,
        y: u16,
    ) -> bool {
        if x >= self.width || y >= self.height {
            return false;
        }
        if self.base_cell_attributes_current(terrain, x, y) {
            return true;
        }
        let index = y as usize * self.width as usize + x as usize;
        let class = zone_build::movement_class_for_cell(terrain, x, y);
        let level = terrain.cell(x, y).map_or(0, |cell| cell.level);
        self.invalidate_navigation_history();
        self.rebuilt_unchanged = None;
        let base = &mut self.base_topology;
        let Some(slot) = base.movement_classes.get_mut(index) else {
            return false;
        };
        *slot = class;
        base.levels[index] = level;
        true
    }

    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub fn base_movement_class_at(&self, x: u16, y: u16) -> Option<u8> {
        if x >= self.width || y >= self.height {
            return None;
        }
        self.base_topology
            .movement_classes
            .get(y as usize * self.width as usize + x as usize)
            .copied()
    }

    pub(super) fn base_topology_mut(&mut self) -> &mut zone_build::BaseZoneTopology {
        self.invalidate_navigation_history();
        self.rebuilt_unchanged = None;
        &mut self.base_topology
    }

    /// Read-only view of the retained base topology.
    pub(super) fn base_topology(&self) -> &zone_build::BaseZoneTopology {
        &self.base_topology
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn base_topology_mut_for_test(&mut self) -> &mut zone_build::BaseZoneTopology {
        self.base_topology_mut()
    }

    pub fn base_and_hierarchy_mut(
        &mut self,
    ) -> (&zone_build::BaseZoneTopology, &mut ZoneHierarchy) {
        self.invalidate_navigation_history();
        (&self.base_topology, &mut self.hierarchy)
    }

    /// Project one adopted base cluster through the retained raw 13-row maps.
    /// No topology, count, adjacency, or unrelated cell is rewritten.
    pub fn project_adopted_base_cell(&mut self, cell_index: usize) {
        self.invalidate_navigation_history();
        self.rebuilt_unchanged = None;
        let Some(&cluster) = self.base_topology.zone_ids.get(cell_index) else {
            return;
        };
        // A complete projection treats an unassigned cell as impassable.
        // Adoption can instead read an explicit retained label at index zero.
        // Preserve this exceptional write even on a previously unread row.
        if cluster == ZONE_INVALID {
            for &movement in MovementZone::all_ground() {
                let _ = self.map_for(movement);
            }
        }
        for (movement_zone, projection) in &mut self.maps {
            let Some(map) = projection.get_mut() else {
                // An unrequested row will project the adopted ID directly.
                continue;
            };
            let row = movement_zone.matrix_row().expect("concrete movement row");
            let raw = self.base_topology.raw_zone_ids_by_row[row]
                .get(cluster as usize)
                .copied()
                .unwrap_or(raw_zone_invalid(
                    crate::map::cell_index::CellGrid::for_extent(self.width, self.height),
                ));
            let projected = if raw > 1
                && raw
                    != raw_zone_invalid(crate::map::cell_index::CellGrid::for_extent(
                        self.width,
                        self.height,
                    )) {
                raw
            } else {
                ZONE_INVALID
            };
            map.set_ground_zone_at_index(cell_index, projected);
        }
    }

    pub fn replace_hierarchy(&mut self, mut hierarchy: ZoneHierarchy) {
        self.invalidate_navigation_history();
        if let Some(tile) = self.regional_storage_tile() {
            hierarchy.enable_regional_zone_rows(self.width, self.height, tile);
        }
        self.hierarchy = hierarchy;
        self.hierarchy_replaces = self.hierarchy_replaces.wrapping_add(1);
    }

    /// Rebuild the products owned by the base connectivity pass while retaining
    /// the hierarchy's append-only identifiers for the following local patch.
    pub fn rebuild_base_connectivity_preserving_hierarchy(
        &mut self,
        path_grid: &PathGrid,
        resolved_terrain: &ResolvedTerrainGrid,
        bridge_records: &[crate::sim::sim_geo::BridgeEndpointRecord],
    ) {
        self.invalidate_navigation_history();
        let signed_levels = resolved_terrain.terrain_deformation();
        let same_records = self.bridge_records.as_slice() == bridge_records;
        let tile = path_grid.regional_storage_tile().or(self.regional_storage_tile());
        if self.rebuilt_unchanged != Some(signed_levels) || !same_records {
            // Preserve all base IDs and row ordering produced by the regular
            // fill, including between successive segments of the same wall.
            let mut base_topology = zone_build::rebuild_base_zone_topology(
                self.base_topology.movement_classes.to_vec(),
                self.base_topology.levels.to_vec(),
                signed_levels,
                bridge_records,
                self.width,
                self.height,
                self.native_bridge_source_size,
            );
            if let Some(tile) = tile {
                base_topology.enable_regional_attributes(self.width, self.height, tile);
            }
            self.base_topology = base_topology;
            for row in self.maps.values_mut() {
                row.take();
            }
            self.rebuilt_unchanged = Some(signed_levels);
        }

        // Bridge redirects also depend on live terrain, even when the base
        // connectivity pass had no work.
        if !same_records
            || !zone_build::bridge_redirect_is_current(
                self.bridge_redirect.as_deref(),
                resolved_terrain,
                bridge_records,
                self.width,
                self.height,
            )
        {
            let redirect = zone_build::build_bridge_redirect(
                path_grid,
                Some(resolved_terrain),
                bridge_records,
                self.width,
                self.height,
            );
            self.set_bridge_redirect(redirect);
        }
        if !same_records {
            self.bridge_records = bridge_records.to_vec();
        }
    }

    /// Replace the one shared route-selection hierarchy (test fixtures only).
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_hierarchy(&mut self, hierarchy: ZoneHierarchy) {
        self.replace_hierarchy(hierarchy);
    }

    /// O(1) reachability check: can a unit with this movement zone reach `to`
    /// from `from`?
    ///
    /// This derived-cache predicate compares layer labels for the existing
    /// graph clients. It does not implement the ordered raw-zone and mutable
    /// Dummy protocol of Map56D100; live native callers use can_reach_native.
    ///
    /// Not modelled, recorded: the native opens with `if (speed_type == -1)
    /// return true`, a sentinel arm no caller can reach through
    /// `AStar_pathfind_search` (it resolves `-1` to `TechnoType+0x5B4` first) but
    /// which a caller passing a raw speed type would. Trigger and therefore
    /// frequency: UNCHECKED — no VERA call site passes a sentinel today. Player
    /// effect if it ever fires: gamemd waves the order through; VERA runs the
    /// zone test. Downstream risk: none, it is the first line of the function.
    ///
    /// And the native's two off-playfield
    /// short-circuits, which return `true` early when the source cell fails
    /// `Is_Cell_In_Playfield(cell, 1)` but lies inside the isometric diamond,
    /// and when the caller's flag is set with the source inside and the
    /// destination outside-but-in-diamond. VERA returns `false` for either,
    /// because an off-playfield cell yields `ZONE_INVALID`. Trigger: an order
    /// whose endpoint is in the map border outside the playfield rect. Player
    /// effect: the unit refuses an order retail accepts. Frequency: map-edge
    /// clicks only. Downstream risk: none; both are head-of-function predicates.
    #[inline]
    pub fn can_reach(
        &self,
        mz: MovementZone,
        from: (u16, u16),
        from_layer: MovementLayer,
        to: (u16, u16),
        to_layer: MovementLayer,
    ) -> bool {
        let Some(zone_map) = self.map_for(mz) else {
            return true; // No zone data — assume reachable (conservative)
        };
        let za = zone_map.zone_at(from.0, from.1, from_layer);
        za != ZONE_INVALID && za == zone_map.zone_at(to.0, to.1, to_layer)
    }
}

#[inline]
pub fn cell_is_in_native_map_diamond(
    coord: (i32, i32),
    map_size_width: i32,
    map_size_height: i32,
) -> bool {
    crate::map::playfield::size_diamond_contains(
        map_size_width,
        map_size_height,
        (coord.0 as i16, coord.1 as i16),
    )
}

// Tests are declared in zone/mod.rs (zone_map_tests.rs).

#[cfg(any(test, feature = "test-support"))]
pub fn terrain_from_zone_classes(
    width: u16,
    height: u16,
    classes: &[u8],
    levels: &[u8],
) -> ResolvedTerrainGrid {
    use crate::map::resolved_terrain::zone_class;
    assert_eq!(classes.len(), width as usize * height as usize);
    assert_eq!(levels.len(), classes.len());
    let cells = classes
        .iter()
        .zip(levels)
        .enumerate()
        .map(|(index, (&zone_type, &level))| {
            let rx = (index % width as usize) as u16;
            let ry = (index / width as usize) as u16;
            let mut cell = crate::map::resolved_terrain::test_flat_cell(rx, ry);
            cell.level = level;
            cell.zone_type = zone_type;
            cell.outside_playfield = zone_type == zone_class::OUTSIDE;
            cell.land_type = if zone_type == zone_class::WATER {
                crate::sim::pathfinding::passability::LandType::Water.as_index()
            } else if zone_type == zone_class::BEACH {
                crate::sim::pathfinding::passability::LandType::Beach.as_index()
            } else {
                crate::sim::pathfinding::passability::LandType::Clear.as_index()
            };
            cell.ground_walk_blocked = false;
            cell.terrain_object_blocks = false;
            cell.overlay_blocks = false;
            cell
        })
        .collect();
    ResolvedTerrainGrid::from_cells(width, height, cells)
}

#[cfg(all(test, tests_sim_pathfinding))]
#[path = "zone_history_hash_tests.rs"]
mod history_hash_tests;

#[cfg(all(test, tests_sim_pathfinding))]
#[path = "zone_upgrade_tests.rs"]
mod upgrade_tests;
