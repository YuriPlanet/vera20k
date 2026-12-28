//! Shared base-zone connectivity for map loading and RMG generation.
//!
//! `MapClass__RebuildZoneConnectivity @ 0x0056C510` and its scanline flood
//! `MapClass__FloodFillBaseZoneScanline @ 0x0056CB90` build the base zone
//! graph over retained class and Level bytes. The loaded-map path and the RMG
//! starts phase both read this one implementation.

use std::collections::VecDeque;

use crate::map::resolved_terrain::zone_class;

/// Zone ID: 0 = impassable/unassigned, 1+ = valid zone.
pub type ZoneId = u32;

/// Sentinel for impassable or unassigned cells.
pub const ZONE_INVALID: ZoneId = 0;

pub struct BaseEdgeBuckets {
    buckets: Vec<Vec<(ZoneId, ZoneId)>>,
}

impl BaseEdgeBuckets {
    pub fn new() -> Self {
        Self {
            buckets: vec![Vec::new(); 256],
        }
    }

    pub fn register(&mut self, neighbor: ZoneId, current: ZoneId) {
        if neighbor == ZONE_INVALID || current == ZONE_INVALID || neighbor == current {
            return;
        }
        self.register_pair(neighbor, current);
    }

    /// Register a pair exactly as native's bucket table does, including node 0.
    /// `register` excludes the invalid sentinel; bridge records keep a node-0
    /// edge in native bucket state even though class 7 suppresses traversal.
    pub fn register_native_pair(&mut self, neighbor: ZoneId, current: ZoneId) {
        self.register_pair(neighbor, current);
    }

    fn register_pair(&mut self, neighbor: ZoneId, current: ZoneId) {
        let bucket = (((neighbor & 0x0f) << 4) | (current & 0x0f)) as usize;
        let pair = (neighbor, current);
        if !self.buckets[bucket].contains(&pair) {
            self.buckets[bucket].push(pair);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn pairs(&self) -> impl Iterator<Item = (ZoneId, ZoneId)> + '_ {
        self.buckets.iter().flatten().copied()
    }

    /// Each base cluster's bordering clusters (1-indexed), in discovery order.
    pub fn into_adjacency(self, zone_count: ZoneId) -> Vec<Vec<ZoneId>> {
        let mut adjacency = vec![Vec::new(); zone_count as usize + 1];
        for bucket in self.buckets {
            for (neighbor, current) in bucket {
                add_adjacency(&mut adjacency, neighbor, current);
            }
        }
        adjacency
    }
}

pub fn rebuild_node_indices(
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
            let Some(candidate) = base_record_index(run.scan_x, candidate_y, width, height) else {
                run.scan_x += 1;
                continue;
            };
            let neighbor = self.node_indices[candidate];
            if neighbor == node_id {
                // On the way back up the fill stack, much of the adjacent
                // row already belongs to this node. None of those cells can
                // start a run or add an edge, whatever the two heights are.
                let last = run.right.min(i32::from(width) - 1);
                let end = candidate + (last - run.scan_x) as usize;
                let span = &self.node_indices[candidate..=end];
                run.scan_x += span
                    .iter()
                    .position(|&id| id != node_id)
                    .unwrap_or(span.len()) as i32;
                continue;
            }
            let reference_x = (run.scan_x + 1).min(run.right - 1);
            if let (Some(candidate_level), Some(reference_level)) = (
                self.levels.get(candidate).copied(),
                base_level_at(self.levels, reference_x, run.seed_y, width, height),
            ) {
                let height_allowed =
                    level_gap(candidate_level, reference_level, self.signed_levels) < 2;
                if neighbor == 0
                    && self.movement_classes[candidate] == movement_class
                    && height_allowed
                {
                    return Some((run.scan_x, candidate_y, candidate_level));
                } else if neighbor != 0
                    && (height_allowed || movement_class == zone_class::IMPASSABLE)
                {
                    self.edge_buckets.register(neighbor, node_id);
                }
            }
            run.scan_x += 1;
        }
    }
}

pub fn base_record_index(x: i32, y: i32, width: u16, height: u16) -> Option<usize> {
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
pub fn level_gap(a: u8, b: u8, signed: bool) -> u8 {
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
pub fn node_movement_classes(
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

pub fn rebuild_zone_ids_for_passability(
    node_movement_classes: &[u8],
    node_count: ZoneId,
    node_adj: &[Vec<ZoneId>],
    passable: impl Fn(u8) -> bool,
    invalid: ZoneId,
) -> Vec<ZoneId> {
    let mut zone_id_by_node = vec![1 as ZoneId; node_count as usize + 1];
    for node in 1..=node_count {
        let movement_class = node_movement_classes[node as usize];
        if passable(movement_class) {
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
        // Live movement rows reserve the word maximum for unrestricted
        // nearby-cell searches on both grids. It also means outside on the
        // compact grid. The generator uses zero and keeps its own numbering.
        if next_label == ZoneId::from(u16::MAX) && invalid != ZONE_INVALID {
            next_label += 1;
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

    zone_id_by_node[0] = invalid;
    zone_id_by_node
}

/// Base topology plus one already-derived passability row, for callers that
/// classify their own grid and do not carry a `ResolvedTerrainGrid`.
pub(crate) struct BaseZoneComponents {
    pub zone_ids: Vec<ZoneId>,
    pub derived: Vec<ZoneId>,
    /// Strictly largest base component; lowest id wins ties.
    pub largest: ZoneId,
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
    passable: impl Fn(u8) -> bool,
    invalid: ZoneId,
) -> BaseZoneComponents {
    assert_eq!(
        movement_classes.len(),
        usize::from(width) * usize::from(height)
    );
    assert_eq!(levels.len(), movement_classes.len());

    let (zone_ids, zone_count, edge_buckets) =
        rebuild_node_indices(movement_classes, levels, false, width, height);
    let adjacency = edge_buckets.into_adjacency(zone_count);
    let node_classes = node_movement_classes(movement_classes, &zone_ids, zone_count);
    let derived =
        rebuild_zone_ids_for_passability(&node_classes, zone_count, &adjacency, &passable, invalid);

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

/// Add a bidirectional adjacency edge, preserving first discovery order.
fn add_adjacency(adj: &mut [Vec<ZoneId>], a: ZoneId, b: ZoneId) {
    if !adj[a as usize].contains(&b) {
        adj[a as usize].push(b);
    }
    if !adj[b as usize].contains(&a) {
        adj[b as usize].push(a);
    }
}
