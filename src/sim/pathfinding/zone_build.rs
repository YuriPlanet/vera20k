//! Zone map construction: the native base topology, its per-row projection,
//! the bridge redirect and the route-selection hierarchy.
//!
//! This module is private to sim/ — public API lives in zone_map.rs.
//!
//! ## Dependency rules
//! - Part of sim/ — depends on sim/pathfinding, sim/locomotor.
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

pub(crate) mod hierarchy;

use std::collections::VecDeque;

use super::PathGrid;
use super::passability;
use super::zone_hierarchy::{ZoneEdgeRecord, ZoneLevelGraph};
use super::zone_map::{ZONE_INVALID, ZoneId, ZoneMap};
use crate::map::resolved_terrain::{ResolvedTerrainGrid, zone_class};
use crate::rules::locomotor_type::MovementZone;
use crate::rules::terrain_rules::LandType;
use crate::sim::bridge_state::BridgeEndpointRecord;
use crate::util::lookup_hash::LookupSet;

/// Shared persistent topology projected through all 13 MovementZone rows.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct BaseZoneTopology {
    /// Derived record source Size, shared by full and incremental hierarchy use.
    pub(super) native_bridge_source_size: Option<(i32, i32)>,
    pub(super) movement_classes: Vec<u8>,
    /// Unsigned cached heights: Map+68 byte1 and Map+70 byte8. Original
    /// 47D2B0 publishes both with the class on every non-dummy Recalc exit;
    /// 56CB90 and hierarchy flood consume these, not current PathGrid heights.
    pub(super) levels: Vec<u8>,
    pub(super) zone_ids: Vec<ZoneId>,
    /// Raw `MapClass+0x18[row][base_cluster]` values. Label 1 and `0xffff`
    /// remain represented here even though the flattened compatibility maps
    /// expose both as an invalid cell zone.
    pub(super) raw_zone_ids_by_row: [Vec<ZoneId>; passability::ZONE_LAYER_COUNT],
}

impl BaseZoneTopology {
    pub(crate) fn native_bridge_source_size(&self) -> Option<(i32, i32)> {
        self.native_bridge_source_size
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn movement_classes(&self) -> &[u8] {
        &self.movement_classes
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn levels(&self) -> &[u8] {
        &self.levels
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn zone_ids(&self) -> &[ZoneId] {
        &self.zone_ids
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn raw_zone_ids_by_row(&self) -> &[Vec<ZoneId>; passability::ZONE_LAYER_COUNT] {
        &self.raw_zone_ids_by_row
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_native_bridge_source_size_for_test(&mut self, value: Option<(i32, i32)>) {
        self.native_bridge_source_size = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn movement_classes_mut_for_test(&mut self) -> &mut Vec<u8> {
        &mut self.movement_classes
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn levels_mut_for_test(&mut self) -> &mut Vec<u8> {
        &mut self.levels
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn zone_ids_mut_for_test(&mut self) -> &mut Vec<ZoneId> {
        &mut self.zone_ids
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn raw_zone_ids_by_row_mut_for_test(
        &mut self,
    ) -> &mut [Vec<ZoneId>; passability::ZONE_LAYER_COUNT] {
        &mut self.raw_zone_ids_by_row
    }
}

struct BaseEdgeBuckets {
    buckets: Vec<Vec<(ZoneId, ZoneId)>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct HierarchyTempEdge {
    existing: ZoneId,
    current: ZoneId,
    flag: u8,
}

/// Native temporary edge table used by `BuildZoneLevel`.
///
/// The directed `(existing, current)` pair within its bucket is the identity:
/// a later reversed pair remains distinct, while reinserting the exact pair
/// preserves its first flag and discovery position. The bridge transcript can
/// file one stored pair under several buckets
/// (`register_native_hierarchy_pair`). Buckets drain in ascending index order.
struct HierarchyEdgeBuckets {
    buckets: Vec<Vec<HierarchyTempEdge>>,
    /// Every pushed edge's bucket and pair, so a repeat is found without
    /// scanning its bucket (large maps hold hundreds per bucket).
    pushed: LookupSet<(usize, ZoneId, ZoneId)>,
}

impl HierarchyEdgeBuckets {
    fn new() -> Self {
        Self {
            buckets: vec![Vec::new(); 256],
            pushed: LookupSet::default(),
        }
    }

    fn register(&mut self, existing: ZoneId, current: ZoneId, flag: u8) {
        let bucket = (((existing & 0x0f) << 4) | (current & 0x0f)) as usize;
        self.push_new(
            bucket,
            HierarchyTempEdge {
                existing,
                current,
                flag,
            },
        );
    }

    /// Push `edge` unless `bucket` already holds its exact pair.
    fn push_new(&mut self, bucket: usize, edge: HierarchyTempEdge) {
        // Tuple identity prevents the extended IDs from overlapping packed fields.
        let key = (bucket, edge.existing, edge.current);
        if self.pushed.insert(key) {
            self.buckets[bucket].push(edge);
        }
    }

    fn drain_into(self, graph: &mut ZoneLevelGraph) {
        for bucket in self.buckets {
            for edge in bucket {
                graph.push_edge(edge.current, ZoneEdgeRecord::new(edge.existing, edge.flag));
                graph.push_edge(edge.existing, ZoneEdgeRecord::new(edge.current, edge.flag));
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct HierarchyBlock {
    x_min: i32,
    x_max: i32,
    y_min: i32,
    y_max: i32,
}

impl HierarchyBlock {
    fn contains(self, x: i32, y: i32) -> bool {
        x >= self.x_min && x <= self.x_max && y >= self.y_min && y <= self.y_max
    }
}

impl BaseEdgeBuckets {
    fn new() -> Self {
        Self {
            buckets: vec![Vec::new(); 256],
        }
    }

    fn register(&mut self, neighbor: ZoneId, current: ZoneId) {
        if neighbor == ZONE_INVALID || current == ZONE_INVALID || neighbor == current {
            return;
        }
        let bucket = (((neighbor & 0x0f) << 4) | (current & 0x0f)) as usize;
        let pair = (neighbor, current);
        if !self.buckets[bucket].contains(&pair) {
            self.buckets[bucket].push(pair);
        }
    }

    /// Each base cluster's bordering clusters (1-indexed), in discovery order.
    fn into_adjacency(self, zone_count: ZoneId) -> Vec<Vec<ZoneId>> {
        let mut adjacency = vec![Vec::new(); zone_count as usize + 1];
        for bucket in self.buckets {
            for (neighbor, current) in bucket {
                add_adjacency(&mut adjacency, neighbor, current);
            }
        }
        adjacency
    }
}

/// Build the one native base topology shared by every MovementZone projection.
pub(crate) fn build_base_zone_topology(
    path_grid: &PathGrid,
    resolved_terrain: &ResolvedTerrainGrid,
    bridge_records: &[BridgeEndpointRecord],
    width: u16,
    height: u16,
    native_bridge_source_size: Option<(i32, i32)>,
) -> BaseZoneTopology {
    let movement_classes: Vec<u8> = (0..height)
        .flat_map(|ry| (0..width).map(move |rx| movement_class_for_cell(resolved_terrain, rx, ry)))
        .collect();

    rebuild_base_zone_topology(
        movement_classes,
        retained_levels_from_path(path_grid, width, height),
        resolved_terrain.terrain_deformation(),
        bridge_records,
        width,
        height,
        native_bridge_source_size,
    )
}

/// Original56C510 consumes retained Map+68 class/height bytes. Recalc owns those
/// bytes; connectivity clears/rebuilds only the base IDs and derived rows.
/// Evidence: tools/spatial_oracle/bridge_connectivity.{py,json,meta.json}.
pub(crate) fn rebuild_base_zone_topology(
    movement_classes: Vec<u8>,
    levels: Vec<u8>,
    signed_levels: bool,
    bridge_records: &[BridgeEndpointRecord],
    width: u16,
    height: u16,
    native_bridge_source_size: Option<(i32, i32)>,
) -> BaseZoneTopology {
    assert_eq!(
        movement_classes.len(),
        usize::from(width) * usize::from(height)
    );

    assert_eq!(levels.len(), movement_classes.len());
    let (zone_ids, zone_count, mut edge_buckets) =
        rebuild_node_indices(&movement_classes, &levels, signed_levels, width, height);
    register_bridge_base_edges(
        &mut edge_buckets,
        &zone_ids,
        bridge_records,
        width,
        native_bridge_source_size,
    );
    let adjacency = edge_buckets.into_adjacency(zone_count);

    // Each movement row derives its zones from the shared graph alone, so the
    // rows run on the worker pool; `parallel::map` keeps them in row order.
    let grid = crate::map::cell_index::CellGrid::for_extent(width, height);
    let node_classes = node_movement_classes(&movement_classes, &zone_ids, zone_count);
    let rows = crate::sim::parallel::map(MovementZone::all_ground(), |&movement_zone| {
        rebuild_zone_ids_for_movement_zone(
            &node_classes,
            zone_count,
            &adjacency,
            movement_zone,
            grid,
        )
    });
    let raw_zone_ids_by_row = rows
        .try_into()
        .unwrap_or_else(|_| unreachable!("all_ground lists the 13 concrete movement rows"));

    BaseZoneTopology {
        native_bridge_source_size,
        movement_classes,
        levels,
        zone_ids,
        raw_zone_ids_by_row,
    }
}

/// Base topology plus one already-derived MovementZone row, for callers that
/// classify their own grid and do not carry a `ResolvedTerrainGrid`.
pub(crate) struct BaseZoneComponents {
    pub(crate) zone_ids: Vec<ZoneId>,
    pub(crate) derived: Vec<ZoneId>,
    /// Strictly largest base component; lowest id wins ties.
    pub(crate) largest: ZoneId,
}

/// Run `RebuildZoneConnectivity @ 0x0056C510` and its flood `0x0056CB90` over
/// caller-supplied classes and levels, then derive the requested row.
/// Bridges are absent from this entry: the RMG starts stage runs before any
/// bridge record exists.
pub(crate) fn build_base_zone_components(
    movement_classes: &[u8],
    levels: &[u8],
    width: u16,
    height: u16,
    movement_zone: MovementZone,
) -> BaseZoneComponents {
    assert_eq!(
        movement_classes.len(),
        usize::from(width) * usize::from(height)
    );
    assert_eq!(levels.len(), movement_classes.len());

    let (zone_ids, zone_count, edge_buckets) =
        rebuild_node_indices(movement_classes, levels, false, width, height);
    let adjacency = edge_buckets.into_adjacency(zone_count);
    let grid = crate::map::cell_index::CellGrid::for_extent(width, height);
    let node_classes = node_movement_classes(movement_classes, &zone_ids, zone_count);
    let derived = rebuild_zone_ids_for_movement_zone(
        &node_classes,
        zone_count,
        &adjacency,
        movement_zone,
        grid,
    );

    let mut sizes = vec![0usize; zone_count as usize + 1];
    for &zone in &zone_ids {
        if zone != ZONE_INVALID {
            sizes[zone as usize] += 1;
        }
    }
    let mut largest = 0 as ZoneId;
    let mut largest_size = 0usize;
    for zone in 1..=zone_count {
        if sizes[zone as usize] > largest_size {
            largest_size = sizes[zone as usize];
            largest = zone;
        }
    }

    BaseZoneComponents {
        zone_ids,
        derived,
        largest,
    }
}

/// Project the shared base topology through one exact MovementZone matrix row.
pub(crate) fn build_zone_map_from_base_topology(
    base: &BaseZoneTopology,
    movement_zone: MovementZone,
    width: u16,
    height: u16,
) -> ZoneMap {
    let row_index = movement_zone
        .matrix_row()
        .expect("ZoneGrid builds only the 13 concrete movement rows");
    let derived_by_base = &base.raw_zone_ids_by_row[row_index];
    let zone_ids: Vec<ZoneId> = base
        .zone_ids
        .iter()
        .map(|&base_id| {
            if base_id == ZONE_INVALID {
                return ZONE_INVALID;
            }
            let derived = derived_by_base[base_id as usize];
            if derived > 1
                && derived
                    != super::zone_map::raw_zone_invalid(
                        crate::map::cell_index::CellGrid::for_extent(width, height),
                    )
            {
                derived
            } else {
                ZONE_INVALID
            }
        })
        .collect();
    // Exact derived IDs already are the reachability components; no graph
    // reconnects distinct IDs.
    ZoneMap::new(
        zone_ids, None, // bridge_redirect set by caller
        width, height,
    )
}

pub(crate) fn movement_class_for_cell(
    resolved_terrain: &ResolvedTerrainGrid,
    x: u16,
    y: u16,
) -> u8 {
    resolved_terrain
        .cell(x, y)
        .map_or(zone_class::OUTSIDE, |cell| cell.zone_type)
}

/// Initial navigation construction snapshots already projected cell levels.
/// Subsequent Recalc publication updates only the affected retained cell.
fn retained_levels_from_path(path_grid: &PathGrid, width: u16, height: u16) -> Vec<u8> {
    (0..height)
        .flat_map(|y| {
            (0..width).map(move |x| path_grid.cell(x, y).map_or(0, |cell| cell.ground_level))
        })
        .collect()
}

fn rebuild_node_indices(
    movement_classes: &[u8],
    levels: &[u8],
    signed_levels: bool,
    width: u16,
    height: u16,
) -> (Vec<ZoneId>, ZoneId, BaseEdgeBuckets) {
    let mut fill = BaseZoneFill {
        movement_classes,
        levels,
        signed_levels,
        width,
        height,
        node_indices: vec![0 as ZoneId; movement_classes.len()],
        edge_buckets: BaseEdgeBuckets::new(),
    };
    let mut next_node: ZoneId = 1;
    // One stack of pending runs serves every zone's fill.
    let mut pending = Vec::new();

    for ry in 0..height {
        let mut rx = 0i32;
        while rx < i32::from(width) {
            if rx < 0 {
                rx += 1;
                continue;
            }
            let idx = ry as usize * width as usize + rx as usize;
            if movement_classes[idx] == zone_class::OUTSIDE || fill.node_indices[idx] != 0 {
                rx += 1;
                continue;
            }
            let run_advance =
                fill.flood_fill_node_index(rx, i32::from(ry), next_node, &mut pending);
            next_node += 1;
            // Native rechecks the returned rightmost run cell; the ordinary
            // assigned-cell branch then advances past it.
            rx += run_advance;
        }
    }

    (
        fill.node_indices,
        next_node.saturating_sub(1),
        fill.edge_buckets,
    )
}

/// The retained class and Level bytes one base-zone pass reads, and the zone
/// IDs and edges it writes.
struct BaseZoneFill<'a> {
    movement_classes: &'a [u8],
    levels: &'a [u8],
    signed_levels: bool,
    width: u16,
    height: u16,
    node_indices: Vec<ZoneId>,
    edge_buckets: BaseEdgeBuckets,
}

/// One filled scanline run whose adjacent rows are still being scanned: the
/// state one native recursion level keeps in its frame.
struct ScanlineRun {
    seed_x: i32,
    seed_y: i32,
    /// The first cells left and right of the run.
    left: i32,
    right: i32,
    /// The adjacent-row cell scanned next, in the row above until that row is
    /// done, then in the row below.
    scan_x: i32,
    below: bool,
}

impl BaseZoneFill<'_> {
    /// `MapClass__FloodFillBaseZoneScanline @ 0x0056CB90`: fills the run
    /// through the seed, then each unassigned cell of the same class in the
    /// rows above and below it, and returns how far the caller's scan
    /// advances.
    ///
    /// Native calls itself at 0x0056CEB5 and 0x0056D000. VERA keeps the
    /// pending runs on the heap so a winding zone can be filled in the same
    /// depth-first order even when it exceeds the browser's call stack.
    fn flood_fill_node_index(
        &mut self,
        start_x: i32,
        start_y: i32,
        node_id: ZoneId,
        pending: &mut Vec<ScanlineRun>,
    ) -> i32 {
        let start_idx = start_y as usize * self.width as usize + start_x as usize;
        // Every run below the seed's is entered only on a cell of this class.
        let movement_class = self.movement_classes[start_idx];
        let Some(seed_level) =
            base_level_at(self.levels, start_x, start_y, self.width, self.height)
        else {
            return 0;
        };

        let root = self.fill_run(start_x, start_y, seed_level, node_id, movement_class);
        pending.push(root);
        while let Some(run) = pending.last_mut() {
            if let Some((x, y, level)) = self.next_child_seed(run, node_id, movement_class) {
                let child = self.fill_run(x, y, level, node_id, movement_class);
                pending.push(child);
                continue;
            }
            let advance = run.right - run.seed_x - 1;
            pending.pop();
            let Some(parent) = pending.last_mut() else {
                return advance;
            };
            // Retail rechecks the rightmost cell in both rows. VERA's upper
            // scan skips that recheck since the child already marked the cell
            // with this zone ID. Keep the previous scan order on both rows.
            parent.scan_x += if parent.below { advance } else { advance + 1 };
        }
        unreachable!("the root run's pop returns")
    }

    /// The seed row's scans, before the native function looks at the rows
    /// above and below.
    fn fill_run(
        &mut self,
        seed_x: i32,
        seed_y: i32,
        seed_level: u8,
        node_id: ZoneId,
        movement_class: u8,
    ) -> ScanlineRun {
        let (width, height) = (self.width, self.height);
        let mut carried_level = seed_level;

        // The native scan first walks left with a carried <=1 height reference.
        // Horizontal scans overwrite prior zone IDs; only vertical recursion tests
        // for an unassigned candidate.
        let mut left = seed_x;
        while let Some(index) = base_record_index(left, seed_y, width, height) {
            if self.movement_classes[index] != movement_class {
                break;
            }
            let Some(level) = base_level_at(self.levels, left, seed_y, width, height) else {
                break;
            };
            if level_gap(level, carried_level, self.signed_levels) >= 2 {
                break;
            }
            self.node_indices[index] = node_id;
            carried_level = level;
            left -= 1;
        }
        register_scanline_edge(
            &mut self.edge_buckets,
            left,
            seed_y,
            left + 1,
            seed_y,
            node_id,
            movement_class,
            &self.node_indices,
            self.levels,
            self.signed_levels,
            width,
            height,
        );

        // Right starts at the seed but retains the level carried out of the left
        // scan. The retail comparison is strictly <4.
        let mut right = seed_x;
        while let Some(index) = base_record_index(right, seed_y, width, height) {
            if self.movement_classes[index] != movement_class {
                break;
            }
            let Some(level) = base_level_at(self.levels, right, seed_y, width, height) else {
                break;
            };
            if level_gap(level, carried_level, self.signed_levels) >= 4 {
                break;
            }
            self.node_indices[index] = node_id;
            carried_level = level;
            right += 1;
        }
        register_scanline_edge(
            &mut self.edge_buckets,
            right,
            seed_y,
            right - 1,
            seed_y,
            node_id,
            movement_class,
            &self.node_indices,
            self.levels,
            self.signed_levels,
            width,
            height,
        );

        ScanlineRun {
            seed_x,
            seed_y,
            left,
            right,
            scan_x: left,
            below: false,
        }
    }

    /// Scans `run`'s adjacent rows on from `run.scan_x` and stops at the next
    /// cell the native function calls itself on, returned with its Level;
    /// `None` once both rows are done.
    fn next_child_seed(
        &mut self,
        run: &mut ScanlineRun,
        node_id: ZoneId,
        movement_class: u8,
    ) -> Option<(i32, i32, u8)> {
        let (width, height) = (self.width, self.height);
        loop {
            // Both adjacent-row scans include the two flanks [L-1, R+1]. Their
            // current-row reference is one cell right, clamped to R.
            if run.scan_x > run.right {
                if run.below {
                    return None;
                }
                run.below = true;
                run.scan_x = run.left;
                continue;
            }
            let candidate_y = if run.below {
                run.seed_y + 1
            } else {
                run.seed_y - 1
            };
            let reference_x = (run.scan_x + 1).min(run.right - 1);
            if let (Some(candidate), Some(candidate_level), Some(reference_level)) = (
                base_record_index(run.scan_x, candidate_y, width, height),
                base_level_at(self.levels, run.scan_x, candidate_y, width, height),
                base_level_at(self.levels, reference_x, run.seed_y, width, height),
            ) {
                let neighbor = self.node_indices[candidate];
                let height_allowed =
                    level_gap(candidate_level, reference_level, self.signed_levels) < 2;
                if neighbor == 0
                    && self.movement_classes[candidate] == movement_class
                    && height_allowed
                {
                    return Some((run.scan_x, candidate_y, candidate_level));
                } else if neighbor != 0
                    && neighbor != node_id
                    && (height_allowed || movement_class == zone_class::IMPASSABLE)
                {
                    self.edge_buckets.register(neighbor, node_id);
                }
            }
            run.scan_x += 1;
        }
    }
}

fn base_record_index(x: i32, y: i32, width: u16, height: u16) -> Option<usize> {
    if x < 0 || y < 0 || x >= i32::from(width) || y >= i32::from(height) {
        return None;
    }
    Some(y as usize * width as usize + x as usize)
}

fn base_level_at(levels: &[u8], x: i32, y: i32, width: u16, height: u16) -> Option<u8> {
    levels.get(base_record_index(x, y, width, height)?).copied()
}

/// Height gap between two retained zone Levels. Native reads both bytes
/// zero-extended (`MapClass__FloodFillBaseZoneScanline @ 0x0056CBC0` and
/// `MapClass__FloodFillZoneLevelScanline @ 0x0058253C`: `xor eax,eax;
/// mov al,[record]`), the signed gap for every Level below 128. Terrain
/// deformation lowers ground below Level 0, so with it switched on
/// ([`ResolvedTerrainGrid::terrain_deformation`]) they read signed, as a
/// cell's own height is; unsigned, a crater would split from the ground
/// around it at the next zone rebuild.
pub(super) fn level_gap(a: u8, b: u8, signed: bool) -> u8 {
    if signed {
        (a as i8).abs_diff(b as i8)
    } else {
        a.abs_diff(b)
    }
}

fn register_scanline_edge(
    edge_buckets: &mut BaseEdgeBuckets,
    candidate_x: i32,
    candidate_y: i32,
    reference_x: i32,
    reference_y: i32,
    current_zone: ZoneId,
    captured_class: u8,
    node_indices: &[ZoneId],
    levels: &[u8],
    signed_levels: bool,
    width: u16,
    height: u16,
) {
    let Some(candidate) = base_record_index(candidate_x, candidate_y, width, height) else {
        return;
    };
    let neighbor = node_indices[candidate];
    if neighbor == ZONE_INVALID || neighbor == current_zone {
        return;
    }
    let height_allowed = match (
        base_level_at(levels, candidate_x, candidate_y, width, height),
        base_level_at(levels, reference_x, reference_y, width, height),
    ) {
        (Some(candidate_level), Some(reference_level)) => {
            level_gap(candidate_level, reference_level, signed_levels) < 2
        }
        _ => false,
    };
    if height_allowed || captured_class == zone_class::IMPASSABLE {
        edge_buckets.register(neighbor, current_zone);
    }
}

/// Each base node's movement class: that of its first cell in cell order.
/// Every movement row reads the same table, so a rebuild scans the cells
/// for it once rather than once per row.
fn node_movement_classes(
    movement_classes: &[u8],
    node_indices: &[ZoneId],
    node_count: ZoneId,
) -> Vec<u8> {
    let mut node_movement_classes = vec![zone_class::OUTSIDE; node_count as usize + 1];
    for (&node, &movement_class) in node_indices.iter().zip(movement_classes.iter()) {
        if node != 0 && node_movement_classes[node as usize] == zone_class::OUTSIDE {
            node_movement_classes[node as usize] = movement_class;
        }
    }
    node_movement_classes
}

fn rebuild_zone_ids_for_movement_zone(
    node_movement_classes: &[u8],
    node_count: ZoneId,
    node_adj: &[Vec<ZoneId>],
    movement_zone: MovementZone,
    grid: crate::map::cell_index::CellGrid,
) -> Vec<ZoneId> {
    let Some(row_index) = movement_zone.matrix_row() else {
        return vec![0 as ZoneId; node_count as usize + 1];
    };
    let row = passability::MOVEMENT_ZONE_PASSABILITY[row_index];
    let mut zone_id_by_node = vec![1 as ZoneId; node_count as usize + 1];
    for node in 1..=node_count {
        let movement_class = node_movement_classes[node as usize] as usize;
        if row[movement_class] == 1 {
            zone_id_by_node[node as usize] = 0;
        }
    }

    let mut next_label: ZoneId = 2;
    // Each label's walk empties the queue, so one serves them all.
    let mut queue = VecDeque::new();
    for start_node in 1..=node_count {
        if zone_id_by_node[start_node as usize] != 0 {
            continue;
        }
        zone_id_by_node[start_node as usize] = next_label;
        queue.push_back(start_node);

        while let Some(cur) = queue.pop_front() {
            for &neighbor in &node_adj[cur as usize] {
                if zone_id_by_node[neighbor as usize] != 0 {
                    continue;
                }
                zone_id_by_node[neighbor as usize] = next_label;
                queue.push_back(neighbor);
            }
        }

        next_label += 1;
    }

    zone_id_by_node[0] = super::zone_map::raw_zone_invalid(grid);
    zone_id_by_node
}

/// Native bridge-record consumer inside RebuildZoneConnectivity56C510:
/// reverse records, signed clamped native node lookup, canonical zone pair.
/// See PHASE3_CELL_ITERATION_BRIDGE_RECORDS_20260910.md and native vectors.
fn register_bridge_base_edges(
    edge_buckets: &mut BaseEdgeBuckets,
    ground_zones: &[ZoneId],
    bridge_records: &[BridgeEndpointRecord],
    width: u16,
    native_source_size: Option<(i32, i32)>,
) {
    for record in bridge_records.iter().rev().filter(|r| r.active) {
        let zone =
            |coord| bridge_endpoint_base_zone(ground_zones, width, native_source_size, coord);
        let (Some(a), Some(b)) = (zone(record.endpoint_a), zone(record.endpoint_b)) else {
            continue;
        };
        if a == b {
            continue;
        }
        let pair = (a.min(b), a.max(b));
        let bucket = (((pair.0 & 15) << 4) | (pair.1 & 15)) as usize;
        // Native includes node0; class7 prevents traversal, but the edge is
        // retained in native bucket/adjacency state. Generic register excludes0.
        if !edge_buckets.buckets[bucket].contains(&pair) {
            edge_buckets.buckets[bucket].push(pair);
        }
    }
}

pub(crate) fn bridge_endpoint_base_zone(
    zones: &[ZoneId],
    rust_width: u16,
    source_size: Option<(i32, i32)>,
    (x, y): (u16, u16),
) -> Option<ZoneId> {
    let Some((w, h)) = source_size else {
        // Explicit compatibility topology without native Size provenance.
        return zones
            .get(usize::from(y) * usize::from(rust_width) + usize::from(x))
            .copied();
    };
    if rust_width == 0 {
        return None;
    }
    let (nx, ny) = native_zone_grid_position((w, h), (x as i16, y as i16))?;
    let width = usize::from(rust_width);
    if nx as usize >= width || ny as usize >= zones.len() / width {
        // InitZoneMap567110 initializes padding to class7, and the rebuild
        // leaves its base node0 after clearing every zone word.
        Some(0)
    } else {
        zones.get(ny as usize * width + nx as usize).copied()
    }
}

/// Shared56D3F0/56D430 signed packed-coordinate projection. Clamp the linear
/// index only: exterior X can alias a real cell on the next row.
pub(crate) fn native_zone_grid_position(size: (i32, i32), coord: (i16, i16)) -> Option<(i32, i32)> {
    let side = size.0.wrapping_add(size.1).wrapping_add(1);
    let count = side.checked_mul(side)?;
    if side <= 0 || count <= 0 {
        return None;
    }
    let index = i32::from(coord.1)
        .wrapping_mul(side)
        .wrapping_add(i32::from(coord.0))
        .clamp(0, count - 1);
    Some((index % side, index / side))
}

pub(crate) fn projected_zone_record_index(
    width: u16,
    height: u16,
    source_size: Option<(i32, i32)>,
    coord: (i16, i16),
) -> Option<usize> {
    let (x, y) = if let Some(size) = source_size {
        native_zone_grid_position(size, coord)?
    } else {
        (i32::from(coord.0), i32::from(coord.1))
    };
    base_record_index(x, y, width, height)
}

/// Starting at `start_index`, return the first high-bridge record whose axis
/// covers `query` within the requested perpendicular tolerance. Record
/// activity is deliberately ignored, matching `MapClass::FindBridgeRecord`
/// @ `0x0056DA10`.
///
/// Native compares the query against the endpoints in their stored order; it
/// does not normalise a reversed span. Active `ComputeBridgeZones @ 0x0056D6E0`
/// stores endpoint A at the scan cell and endpoint B after walking direction 2
/// (east) or 4 (south). Rust's retail-derived high-record builder uses exactly
/// those two `HIGH_BRIDGE_WALK_DIRECTION` values, so its active records are
/// monotone. Keeping the native comparisons here also makes injected/corrupt
/// reversed records fail exactly as `FindBridgeRecord @ 0x0056DA10` does.
pub(crate) fn find_high_bridge_record(
    bridge_records: &[BridgeEndpointRecord],
    start_index: usize,
    query: (u16, u16),
    tolerance: u16,
) -> Option<&BridgeEndpointRecord> {
    find_high_bridge_record_index(bridge_records, start_index, query, tolerance)
        .map(|index| &bridge_records[index])
}

pub(crate) fn find_high_bridge_record_index(
    bridge_records: &[BridgeEndpointRecord],
    start_index: usize,
    query: (u16, u16),
    tolerance: u16,
) -> Option<usize> {
    bridge_records
        .iter()
        .enumerate()
        .skip(start_index)
        .find(|(_, record)| {
            high_record_reaches_row(record, query.1, tolerance)
                && high_record_reaches_column(record, query.0, tolerance)
        })
        .map(|(index, _)| index)
}

///56DA10 compares signed endpoint words and widens before distance.
fn signed_endpoints(record: &BridgeEndpointRecord) -> ((i32, i32), (i32, i32)) {
    let widen = |(x, y): (u16, u16)| (i32::from(x as i16), i32::from(y as i16));
    (widen(record.endpoint_a), widen(record.endpoint_b))
}

/// The row half of `find_high_bridge_record`'s test: whether a high record
/// can match some cell of row `y`.
fn high_record_reaches_row(record: &BridgeEndpointRecord, y: u16, tolerance: u16) -> bool {
    let ((ax, ay), (bx, by)) = signed_endpoints(record);
    let qy = i32::from(y as i16);
    record.is_high()
        && if ax == bx {
            qy >= ay && qy <= by
        } else {
            (qy - ay).abs() <= i32::from(tolerance)
        }
}

/// The column half of `find_high_bridge_record`'s test.
fn high_record_reaches_column(record: &BridgeEndpointRecord, x: u16, tolerance: u16) -> bool {
    let ((ax, _), (bx, _)) = signed_endpoints(record);
    let qx = i32::from(x as i16);
    if ax == bx {
        (qx - ax).abs() <= i32::from(tolerance)
    } else {
        qx >= ax && qx <= bx
    }
}

///583180/5835D0 subtract packed words before floating distance and retain
/// only the signed low word of Math_ftol for comparison.
pub(crate) fn native_packed_cell_distance(lhs: (u16, u16), rhs: (u16, u16)) -> i16 {
    crate::util::native_x87::sqrt_approx_length([
        i32::from(lhs.0.wrapping_sub(rhs.0) as i16),
        i32::from(lhs.1.wrapping_sub(rhs.1) as i16),
    ]) as i16
}

/// Build the exact per-cell bridge redirect used by bridge-aware zone lookup.
/// Nonstructural cells a high record reaches resolve to themselves. Structural
/// cells require the first matching high record at tolerance one. Every other
/// cell is left absent, which reads as "no bridge layer here".
pub(crate) fn build_bridge_redirect(
    _path_grid: &PathGrid,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    bridge_records: &[BridgeEndpointRecord],
    width: u16,
    height: u16,
) -> Option<super::zone_map::BridgeRedirect> {
    let terrain = resolved_terrain?;

    // Each cell's entry reads only the terrain and the records, so the rows
    // run on the worker pool; `parallel::map` keeps them in row order.
    let rows: Vec<u16> = (0..height).collect();
    let rows = crate::sim::parallel::map(&rows, |&ry| {
        // Only the records that reach this row can match one of its cells,
        // and they keep their order, so the first match is unchanged.
        let bridge_records: Vec<BridgeEndpointRecord> = bridge_records
            .iter()
            .filter(|record| high_record_reaches_row(record, ry, 1))
            .copied()
            .collect();
        let bridge_records = bridge_records.as_slice();
        let mut row: Vec<Option<(u16, u16)>> = vec![None; usize::from(width)];
        let mut has_structural_cell = false;
        for rx in 0..width {
            let Some(cell) = terrain.cell(rx, ry) else {
                continue;
            };
            let idx = usize::from(rx);
            if !cell.bridge_facts.has_structural_bridge() {
                // A nonstructural cell keeps its own ground zone on the bridge
                // layer only where a high record actually reaches it — the deck
                // approach and its endpoint cells. Cells no high record covers
                // have no bridge layer at all; that includes every cell of a low
                // bridge, which is ground movement rather than deck movement.
                if find_high_bridge_record(bridge_records, 0, (rx, ry), 1).is_some() {
                    row[idx] = Some((rx, ry));
                }
                continue;
            }
            has_structural_cell = true;

            row[idx] = bridge_redirect_for_structural_cell(terrain, bridge_records, (rx, ry));
        }
        (row, has_structural_cell)
    });

    let has_structural_cell = rows.iter().any(|(_, structural)| *structural);
    has_structural_cell.then(|| rows.into_iter().flat_map(|(row, _)| row).collect())
}

/// `MapClass::GetZoneID` 0x0056D230, bridge branch. Verified term by term
/// 2026-08-19: a structural cell (`+0x140` bit 0x100) must match the first
/// high `BridgeRecord` at **tolerance 1**; an intact record always resolves
/// through endpoint A; an inactive record walks east or south along the
/// record axis until the cell stops being structural and picks endpoint B
/// only when the exit is still a concrete or wood bridge tile whose LandType
/// is not Rock, otherwise A.
///
/// This is NOT `MapClass::ResolvePathCoord_BridgeAware` 0x00583180, which is
/// the live hierarchy resolver in zone_search::live_hierarchy_projection.
/// This legacy cache remains side-effect free; live queries own dummy writes.
fn bridge_redirect_for_structural_cell(
    terrain: &ResolvedTerrainGrid,
    bridge_records: &[BridgeEndpointRecord],
    query: (u16, u16),
) -> Option<(u16, u16)> {
    let record = find_high_bridge_record(bridge_records, 0, query, 1)?;
    if record.active {
        return Some(record.endpoint_a);
    }

    let direction = if record.endpoint_a.0 == record.endpoint_b.0 {
        4
    } else {
        2
    };
    let mut cursor = query;
    loop {
        let Some(next) = terrain.step_coord_by_direction(cursor, direction) else {
            return Some(record.endpoint_a);
        };
        let Some(cell) = terrain.cell(next.0, next.1) else {
            return Some(record.endpoint_a);
        };
        cursor = next;
        if cell.bridge_facts.has_structural_bridge() {
            continue;
        }
        return Some(
            if terrain.high_bridge_tile_offset(cell).is_some()
                && cell.land_type != LandType::Rock.as_index()
            {
                record.endpoint_b
            } else {
                record.endpoint_a
            },
        );
    }
}

/// Add a bidirectional adjacency edge, preserving first discovery order.
pub(crate) fn add_adjacency(adj: &mut [Vec<ZoneId>], a: ZoneId, b: ZoneId) {
    if !adj[a as usize].contains(&b) {
        adj[a as usize].push(b);
    }
    if !adj[b as usize].contains(&a) {
        adj[b as usize].push(a);
    }
}

#[cfg(test)]
pub(crate) use tests::{
    assert_native_hierarchy_graphs, hierarchy_native_bounds, hierarchy_native_fixture,
};

#[cfg(test)] // shared by test groups
mod tests {
    use super::hierarchy::*;
    use crate::sim::pathfinding::zone_hierarchy::ZoneHierarchy;
    include!("bridge_hierarchy_native_tests.rs");
    include!("tube_hierarchy_native_tests.rs");
    use super::*;
    include!("bridge_base_native_tests.rs");
    use crate::map::resolved_terrain::ResolvedTerrainCell;
    use crate::sim::bridge_state::{BridgeEndpointRecord, BridgeRecordKind};
    use crate::sim::movement::locomotor::MovementLayer;

    // Existing projection regressions now invoke the sole production owner.
    // No configured bounds in these synthetic fixtures means membership is supplied.
    fn project_live_cell_for_test(
        terrain: &ResolvedTerrainGrid,
        records: &[BridgeEndpointRecord],
        query: (u16, u16),
        enabled: bool,
    ) -> (u16, u16) {
        let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
        let cell = cells.lookup((query.0 as i16, query.1 as i16));
        crate::sim::pathfinding::zone_search::native_path_entry::live_hierarchy_projection(
            &cells, records, cell, enabled, None,
        )
        .expect("fixture has an addressable terminating projection")
    }

    fn redirect_terrain(
        width: u16,
        height: u16,
        bridge_set_start: Option<u16>,
        wood_bridge_set_start: Option<u16>,
        mut configure: impl FnMut(&mut ResolvedTerrainCell),
    ) -> ResolvedTerrainGrid {
        let mut cells = Vec::with_capacity(usize::from(width) * usize::from(height));
        for ry in 0..height {
            for rx in 0..width {
                let mut cell = ResolvedTerrainCell {
                    tileset_index: None,
                    land_type: LandType::Clear.as_index(),
                    zone_type: zone_class::GROUND,
                    base_land_type: LandType::Clear.as_index(),
                    ..crate::map::resolved_terrain::test_flat_cell(rx, ry)
                };
                configure(&mut cell);
                cells.push(cell);
            }
        }
        let mut terrain = ResolvedTerrainGrid::from_cells(width, height, cells);
        terrain.test_set_high_bridge_set_starts(bridge_set_start, wood_bridge_set_start);
        terrain
    }

    fn hierarchy_base(movement_classes: Vec<u8>, zone_ids: Vec<ZoneId>) -> BaseZoneTopology {
        assert_eq!(movement_classes.len(), zone_ids.len());
        let zone_count = zone_ids.iter().copied().max().unwrap_or(ZONE_INVALID);
        let adjacency = vec![Vec::new(); zone_count as usize + 1];
        let node_classes = node_movement_classes(&movement_classes, &zone_ids, zone_count);
        let raw_zone_ids_by_row = std::array::from_fn(|row| {
            rebuild_zone_ids_for_movement_zone(
                &node_classes,
                zone_count,
                &adjacency,
                MovementZone::all_ground()[row],
                crate::map::cell_index::CellGrid::Retail,
            )
        });
        BaseZoneTopology {
            native_bridge_source_size: None,
            levels: vec![0; movement_classes.len()],
            movement_classes,
            zone_ids,
            raw_zone_ids_by_row,
        }
    }

    fn bridge_record(kind: BridgeRecordKind) -> BridgeEndpointRecord {
        BridgeEndpointRecord {
            endpoint_a: (0, 0),
            endpoint_b: (4, 0),
            active: true,
            bridge_kind: kind,
        }
    }

    #[test]
    fn gsi_04_12_topology_find_record_uses_tolerance_first_order_and_ignores_active() {
        let records = [
            BridgeEndpointRecord {
                endpoint_a: (2, 0),
                endpoint_b: (2, 4),
                active: false,
                bridge_kind: BridgeRecordKind::High,
            },
            BridgeEndpointRecord {
                endpoint_a: (1, 0),
                endpoint_b: (1, 4),
                active: true,
                bridge_kind: BridgeRecordKind::High,
            },
        ];

        assert_eq!(
            find_high_bridge_record(&records, 0, (1, 2), 1).map(|record| record.endpoint_a),
            Some((2, 0))
        );
        assert_eq!(
            find_high_bridge_record(&records, 0, (1, 2), 0).map(|record| record.endpoint_a),
            Some((1, 0))
        );
        assert_eq!(
            find_high_bridge_record(&records, 1, (1, 2), 1).map(|record| record.endpoint_a),
            Some((1, 0))
        );
        assert!(find_high_bridge_record(&records, 2, (1, 2), 1).is_none());
        assert!(find_high_bridge_record(&records, 0, (1, 5), 1).is_none());
    }

    #[test]
    fn playfield_bridge_record_lookup_preserves_native_stored_endpoint_order() {
        let records = [
            BridgeEndpointRecord {
                endpoint_a: (2, 4),
                endpoint_b: (2, 0),
                active: true,
                bridge_kind: BridgeRecordKind::High,
            },
            BridgeEndpointRecord {
                endpoint_a: (4, 2),
                endpoint_b: (0, 2),
                active: true,
                bridge_kind: BridgeRecordKind::High,
            },
        ];

        assert!(
            find_high_bridge_record(&records, 0, (2, 2), 0).is_none(),
            "0x0056DA10 does not normalize a reversed vertical A-to-B span"
        );
        assert!(
            find_high_bridge_record(&records, 1, (2, 2), 0).is_none(),
            "0x0056DA10 does not normalize a reversed horizontal A-to-B span"
        );
    }

    #[test]
    fn gsi_04_12_topology_intact_redirect_uses_a_nonstructural_self_missing_invalid() {
        let terrain = redirect_terrain(6, 1, None, None, |cell| {
            if (1..=3).contains(&cell.rx) || cell.rx == 5 {
                cell.bridge_facts.raw_flags = crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
            }
        });
        let path_grid = PathGrid::from_resolved_terrain(&terrain);
        let records = [BridgeEndpointRecord {
            endpoint_a: (0, 0),
            endpoint_b: (4, 0),
            active: true,
            bridge_kind: BridgeRecordKind::High,
        }];
        let redirect = build_bridge_redirect(&path_grid, Some(&terrain), &records, 6, 1).unwrap();

        assert_eq!(redirect[3], Some((0, 0)));
        assert_eq!(redirect[4], Some((4, 0)));
        assert_eq!(redirect[5], None);

        let zone_map = ZoneMap::new(vec![9, 1, 1, 1, 7, 5], Some(redirect), 6, 1);
        assert_eq!(zone_map.zone_at(3, 0, MovementLayer::Bridge), 9);
        assert_eq!(zone_map.zone_at(4, 0, MovementLayer::Bridge), 7);
        assert_eq!(zone_map.zone_at(5, 0, MovementLayer::Bridge), ZONE_INVALID);
    }

    #[test]
    fn gsi_04_12_hierarchy_projection_disabled_or_nonstructural_is_raw() {
        let terrain = redirect_terrain(6, 3, None, None, |cell| {
            if (cell.rx, cell.ry) == (2, 1) {
                cell.bridge_facts.raw_flags = crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL
                    | crate::map::bridge_facts::BRIDGE_FLAG_DIRECTION_ZERO;
            }
        });
        let records = [BridgeEndpointRecord {
            endpoint_a: (0, 1),
            endpoint_b: (5, 1),
            active: true,
            bridge_kind: BridgeRecordKind::High,
        }];

        assert_eq!(
            project_live_cell_for_test(&terrain, &records, (2, 1), false),
            (2, 1)
        );
        assert_eq!(
            project_live_cell_for_test(&terrain, &records, (2, 0), true),
            (2, 0)
        );
    }

    fn assert_zero_edge(graph: &ZoneLevelGraph, a: (u16, u16), b: (u16, u16)) {
        let za = graph.zone_at(a.0, a.1);
        let zb = graph.zone_at(b.0, b.1);
        assert!(
            graph
                .edges(za)
                .iter()
                .any(|edge| edge.neighbor == zb && edge.flag == 0),
            "missing flag-0 edge {a:?} zone {za} -> {b:?} zone {zb}"
        );
    }

    #[test]
    fn gsi_04_06_scanline_storage_fringe_has_one_base_zone() {
        let mut grid = PathGrid::new(2, 2);
        for y in 0..2 {
            for x in 0..2 {
                grid.set_cell_for_test(x, y, 0, false, false);
            }
        }

        let (zone_ids, zone_count, _) = rebuild_node_indices(
            &[zone_class::GROUND, 7, 7, zone_class::GROUND],
            &retained_levels_from_path(&grid, 2, 2),
            false,
            2,
            2,
        );

        assert_eq!(zone_ids, vec![1, 0, 0, 1]);
        assert_eq!(zone_count, 1);
    }

    #[test]
    fn gsi_04_06_scanline_rejects_right_delta_four() {
        let mut grid = PathGrid::new(2, 1);
        grid.set_cell_for_test(0, 0, 0, false, false);
        grid.set_cell_for_test(1, 0, 4, false, false);

        let (zone_ids, zone_count, _) = rebuild_node_indices(
            &[0; 2],
            &retained_levels_from_path(&grid, 2, 1),
            false,
            2,
            1,
        );

        assert_eq!(zone_ids, vec![1, 2]);
        assert_eq!(zone_count, 2);
    }

    #[test]
    fn bridge_redirect_ignores_low_bridge_records() {
        let mut grid = PathGrid::new(5, 1);
        for rx in 1..=3 {
            grid.set_cell_for_test(rx, 0, 0, true, false);
        }

        let records = [bridge_record(BridgeRecordKind::Low)];
        let redirect = build_bridge_redirect(&grid, None, &records, 5, 1);

        assert!(redirect.is_none());
    }

    // OPEN: accepted raw path tokens can address native process data outside
    // the proven direction/zero slots; missing Tube pairs may change routes.
    // See PHASE3_TUBE_HIERARCHY_20260910.md for trigger and bounded delivery.
    // Residual (formerly an ignored placeholder test): 429780 arbitrary raw direction-data and invalid registry reads remain unproved.
    // Unresolved: raw process-memory reads accepted by7283C0 into429780.
}
