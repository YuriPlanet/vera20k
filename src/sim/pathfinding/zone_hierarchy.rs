//! Binary-style zone hierarchy: the gamemd-style hierarchy records used by
//! `Zone_precheck`, the route-selection data behind the hierarchy-marked A*.
//! Synthetic tests in this module do not assert stock Carville route cells,
//! route direction, or full high-bridge player-visible path parity.
//!
//! ## Dependency rules
//! - Part of sim/ - depends on sim/zone_map, pathfinding passability, and rules movement zones.
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, PoisonError};

use crate::util::sync::RwLock;

use super::passability;
use super::zone_map::{ZONE_INVALID, ZoneId};
use crate::rules::locomotor_type::MovementZone;
use crate::util::lookup_hash::LookupMap;
use crate::util::native_heap::NativeHeap;
use crate::util::native_x87::{NativeF32Bits, NativeF64Bits, X87Chop53, chop_sum_f32};

/// Retained House+57E4 reader. No Map/GetCell lookup belongs to585F40.
pub struct ZonePrecheckThreat<'a> {
    coefficient: NativeF64Bits,
    padded_lookup: &'a dyn Fn(i32) -> Result<i32, String>,
}

impl<'a> ZonePrecheckThreat<'a> {
    pub fn new(
        coefficient: NativeF64Bits,
        padded_lookup: &'a dyn Fn(i32) -> Result<i32, String>,
    ) -> Self {
        Self {
            coefficient,
            padded_lookup,
        }
    }
}

/// Original585F40. Native seed records identify the four-cell threat grid;
/// coarse level2 uses two leading corners of each endpoint block. Signed ADD
/// wraps before SAR1, and every coordinate addition wraps as a signed word.
/// Executable controls: fv_cell_attack/zone_threat.{py,json,meta.json}.
#[doc(hidden)]
pub fn estimate_zone_threat(
    graph: &ZoneLevelGraph,
    level: usize,
    source: ZoneId,
    target: ZoneId,
    lookup: &dyn Fn(i32) -> Result<i32, String>,
) -> Result<i32, String> {
    if level == 0 || level > 2 {
        return Ok(0);
    }
    let index = |zone| {
        graph
            .record(zone)
            .and_then(ZoneRecord::native_threat_index)
            .ok_or_else(|| format!("hierarchy level{level} zone{zone} lacks native threat seed"))
    };
    let target_index = index(target)?;
    if level == 1 {
        return lookup(target_index);
    }
    let decode = |index: i32| {
        let remainder = index.wrapping_sub(1) % (i32::from(graph.cell_grid().side()) / 4 + 2);
        let x = remainder.wrapping_mul(4);
        let y = (index.wrapping_sub(remainder) / (i32::from(graph.cell_grid().side()) / 4 + 2))
            .wrapping_mul(4)
            .wrapping_sub(4);
        let raw = (x as i16, y as i16);
        let aligned = (
            raw.0.wrapping_sub(i16::from((x / 4) % 2 != 0)),
            raw.1.wrapping_sub(i16::from((y / 4) % 2 != 0)),
        );
        (raw, aligned)
    };
    let (source_raw, source) = decode(index(source)?);
    let (target_raw, target) = decode(target_index);
    let read = |coord: (i16, i16)| {
        lookup(
            crate::sim::sim_geo::spatial_threat_index_for_grid(graph.cell_grid(), coord),
        )
    };
    if source == target {
        let a = read(target_raw)?;
        return Ok(a.wrapping_add(read(source_raw)?) >> 1);
    }
    let direction = if source.0 < target.0 {
        if source.1 < target.1 {
            3
        } else if source.1 == target.1 {
            2
        } else {
            1
        }
    } else if source.0 > target.0 {
        if source.1 < target.1 {
            5
        } else if source.1 == target.1 {
            6
        } else {
            7
        }
    } else if source.1 < target.1 {
        4
    } else {
        0
    };
    // Original bytes82A984/82A9C4; offsets populated by CRT585EE0.
    const START: [[usize; 2]; 8] = [
        [0, 1],
        [1, 1],
        [1, 3],
        [3, 3],
        [2, 3],
        [2, 2],
        [0, 2],
        [0, 0],
    ];
    const END: [[usize; 2]; 8] = [
        [2, 3],
        [2, 2],
        [0, 2],
        [0, 0],
        [0, 1],
        [1, 1],
        [1, 3],
        [3, 3],
    ];
    const CORNERS: [(i16, i16); 4] = [(0, 0), (4, 0), (0, 4), (4, 4)];
    let sample = |base: (i16, i16), corner: usize| {
        let offset = CORNERS[corner];
        read((base.0.wrapping_add(offset.0), base.1.wrapping_add(offset.1)))
    };
    let a = sample(source, START[direction][0])?;
    let b = sample(source, START[direction][1])?;
    let c = sample(target, END[direction][0])?;
    let d = sample(target, END[direction][1])?;
    Ok(a.min(b).wrapping_add(c.min(d)) >> 1)
}

pub const ZONE_PRECHECK_LEVELS: usize = 3;
const TOP_LEVEL: usize = 2;
/// Per-terrain-type base cost `Zone_precheck` @ `0x0042C290` adds per hop.
///
/// The native table is the eight f32s at `0x007E3794`
/// (`[1.0, 0, 0, 1.0, 1.0, 0, 1.0, 1.0]`). Costs are spilled to binary32
/// after every edge, including the binary64 `0.001` edge-flag contribution.
const ZONE_BASE_COSTS: [i32; passability::TERRAIN_TYPE_COUNT] = [1, 0, 0, 1, 1, 0, 1, 1];

/// Per-zone record in the binary-style hierarchy graph.
///
/// `parent` links to the next coarser level (`level + 1`) and is zero at the
/// top level. `zone_type` is the reduced 0..7 type consumed by the movement-zone
/// passability matrix and base-cost table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ZoneRecord {
    pub zone_id: ZoneId,
    pub parent: ZoneId,
    pub zone_type: u8,
    /// Native record+20, produced from the scanline seed (not a centroid).
    native_threat_index: Option<i32>,
}

impl ZoneRecord {
    pub fn new(zone_id: ZoneId, parent: ZoneId, zone_type: u8) -> Self {
        Self {
            zone_id,
            parent,
            zone_type,
            native_threat_index: None,
        }
    }

    /// Original581F90 and584550 truncate signed seed words by4, then add
    /// the House+57E4 padding. Both full and local rebuilds use this owner.
    pub fn from_seed(
        zone_id: ZoneId,
        parent: ZoneId,
        zone_type: u8,
        seed: (i16, i16),
        grid: crate::map::cell_index::CellGrid,
    ) -> Self {
        let mut record = Self::new(zone_id, parent, zone_type);
        record.native_threat_index =
            Some(crate::sim::sim_geo::spatial_threat_index_for_grid(grid, seed));
        record
    }

    /// Record 0, the Outside sentinel, has no seed: Original581F90 clears its
    /// temporary record's +20 (58205F) and copies it (58A59F). Bridge pairs can
    /// target it, and 42C580 estimates that edge before passability rejects it.
    pub fn native_threat_index(self) -> Option<i32> {
        self.native_threat_index
            .or((self.zone_id == ZONE_INVALID).then_some(0))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_native_threat_index_for_test(&mut self, index: Option<i32>) {
        self.native_threat_index = index;
    }
}

/// Ordered edge record. The order inside a zone's edge list is load-bearing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ZoneEdgeRecord {
    pub neighbor: ZoneId,
    pub flag: u8,
}

impl ZoneEdgeRecord {
    pub fn new(neighbor: ZoneId, flag: u8) -> Self {
        Self { neighbor, flag }
    }
}

/// One hierarchy level. Index 0 is the invalid sentinel zone.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ZoneLevelGraph {
    records: Vec<Option<ZoneRecord>>,
    edges: Vec<Vec<ZoneEdgeRecord>>,
    cell_zone_ids: Vec<ZoneId>,
    /// Native Map+70 also has addressable slots beyond our terrain rectangle.
    /// Original5824A0 can fill these and walk through them into represented
    /// cells. Store only their nonzero IDs; represented cells have one owner.
    /// Evidence: spatial_oracle/bridge_hierarchy padding/full/local witnesses.
    native_padding_zone_ids: BTreeMap<usize, ZoneId>,
    width: u16,
    height: u16,
}

impl ZoneLevelGraph {
    pub fn cell_grid(&self) -> crate::map::cell_index::CellGrid {
        crate::map::cell_index::CellGrid::for_extent(self.width, self.height)
    }
    pub fn new(zone_count: ZoneId) -> Self {
        Self {
            records: vec![None; zone_count as usize + 1],
            edges: vec![Vec::new(); zone_count as usize + 1],
            cell_zone_ids: Vec::new(),
            native_padding_zone_ids: BTreeMap::new(),
            width: 0,
            height: 0,
        }
    }

    pub fn with_cell_zone_ids(
        mut self,
        cell_zone_ids: Vec<ZoneId>,
        width: u16,
        height: u16,
    ) -> Self {
        debug_assert_eq!(cell_zone_ids.len(), width as usize * height as usize);
        self.cell_zone_ids = cell_zone_ids;
        self.width = width;
        self.height = height;
        self
    }

    pub fn set_record(&mut self, record: ZoneRecord) {
        let idx = record.zone_id as usize;
        if idx < self.records.len() {
            self.records[idx] = Some(record);
        }
    }

    /// Append one replacement record without reusing stale slots. Native local
    /// hierarchy repair keeps cleared records as holes and advances the
    /// one-past-highest identifier.
    pub fn append_record(&mut self, record: ZoneRecord) -> bool {
        let Ok(expected) = ZoneId::try_from(self.records.len()) else {
            return false;
        };
        if (!self.cell_grid().is_extended() && expected > u32::from(u16::MAX))
            || record.zone_id != expected
        {
            return false;
        }
        self.records.push(Some(record));
        self.edges.push(Vec::new());
        true
    }

    pub fn push_edge(&mut self, zone: ZoneId, edge: ZoneEdgeRecord) {
        let idx = zone as usize;
        if idx < self.edges.len() {
            self.edges[idx].push(edge);
        }
    }

    pub fn record_slot_count(&self) -> usize {
        self.records.len()
    }

    /// Remove `zone`'s edge list, leaving it empty, and hand it back.
    pub fn take_edges(&mut self, zone: ZoneId) -> Vec<ZoneEdgeRecord> {
        self.edges
            .get_mut(zone as usize)
            .map(std::mem::take)
            .unwrap_or_default()
    }

    /// RemoveBridgeZoneEdges (0x584E50) searches from the front by destination
    /// alone (0x5892D0), then shifts the surviving connections (0x589290).
    pub fn remove_first_edge_to(&mut self, zone: ZoneId, neighbor: ZoneId) {
        if let Some(edges) = self.edges.get_mut(zone as usize)
            && let Some(index) = edges.iter().position(|edge| edge.neighbor == neighbor)
        {
            edges.remove(index);
        }
    }

    /// Remove the last reciprocal occurrence while preserving every surviving
    /// edge's relative order.
    pub fn remove_last_edge_to(&mut self, zone: ZoneId, neighbor: ZoneId) {
        let Some(edges) = self.edges.get_mut(zone as usize) else {
            return;
        };
        if let Some(index) = edges.iter().rposition(|edge| edge.neighbor == neighbor) {
            edges.remove(index);
        }
    }

    pub fn set_parent(&mut self, zone: ZoneId, parent: ZoneId) {
        if let Some(Some(record)) = self.records.get_mut(zone as usize) {
            record.parent = parent;
        }
    }

    pub fn set_zone_at(&mut self, x: i32, y: i32, zone: ZoneId) {
        if x < 0 || y < 0 || x >= i32::from(self.width) || y >= i32::from(self.height) {
            return;
        }
        let index = y as usize * self.width as usize + x as usize;
        if let Some(slot) = self.cell_zone_ids.get_mut(index) {
            *slot = zone;
        }
    }

    #[inline]
    pub fn record(&self, zone: ZoneId) -> Option<ZoneRecord> {
        self.records.get(zone as usize).copied().flatten()
    }

    #[inline]
    pub fn edges(&self, zone: ZoneId) -> &[ZoneEdgeRecord] {
        self.edges
            .get(zone as usize)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    #[inline]
    pub fn zone_count(&self) -> ZoneId {
        self.records.len().saturating_sub(1) as ZoneId
    }

    #[inline]
    pub fn zone_at(&self, x: u16, y: u16) -> ZoneId {
        if x >= self.width || y >= self.height {
            return ZONE_INVALID;
        }
        let idx = y as usize * self.width as usize + x as usize;
        self.cell_zone_ids.get(idx).copied().unwrap_or(ZONE_INVALID)
    }

    pub fn cell_zone_ids(&self) -> &[ZoneId] {
        &self.cell_zone_ids
    }

    /// Original56D3F0 packed linear lookup, used by5851B0 and42C900's
    /// projected hierarchy endpoints. Padding can hold live IDs after5824A0;
    /// the base-cluster helper's constant padding0 does not apply here.
    pub fn native_zone_at(
        &self,
        coord: (u16, u16),
        source_size: Option<(i32, i32)>,
    ) -> Option<ZoneId> {
        let Some(size) = source_size else {
            return super::zone_build::bridge_endpoint_base_zone(
                &self.cell_zone_ids,
                self.width,
                None,
                coord,
            );
        };
        let (x, y) =
            super::zone_build::native_zone_grid_position(size, (coord.0 as i16, coord.1 as i16))?;
        if x < i32::from(self.width) && y < i32::from(self.height) {
            Some(self.zone_at(x as u16, y as u16))
        } else {
            let side = size.0.wrapping_add(size.1).wrapping_add(1);
            Some(self.native_padding_zone((y * side + x) as usize))
        }
    }

    /// The586990 fine-zone clear uses the same signed/clamped native record
    /// as56D3F0 reads, including mutable padding beyond represented cells.
    pub fn set_native_zone_at(
        &mut self,
        coord: (i16, i16),
        source_size: Option<(i32, i32)>,
        zone: ZoneId,
    ) -> Option<()> {
        let (x, y) = if let Some(size) = source_size {
            super::zone_build::native_zone_grid_position(size, coord)?
        } else {
            let (x, y) = (i32::from(coord.0), i32::from(coord.1));
            if x < 0 || y < 0 || x >= i32::from(self.width) || y >= i32::from(self.height) {
                return None;
            }
            (x, y)
        };
        if x < i32::from(self.width) && y < i32::from(self.height) {
            self.set_zone_at(x, y, zone);
        } else {
            let size = source_size?;
            let side = size.0.wrapping_add(size.1).wrapping_add(1);
            self.set_native_padding_zone((y * side + x) as usize, zone);
        }
        Some(())
    }

    pub fn cell_zone_ids_mut(&mut self) -> &mut [ZoneId] {
        &mut self.cell_zone_ids
    }

    pub fn native_padding_zone(&self, index: usize) -> ZoneId {
        self.native_padding_zone_ids
            .get(&index)
            .copied()
            .unwrap_or(0)
    }

    pub fn set_native_padding_zone(&mut self, index: usize, zone: ZoneId) {
        if zone == 0 {
            self.native_padding_zone_ids.remove(&index);
        } else {
            self.native_padding_zone_ids.insert(index, zone);
        }
    }
}

/// Three-level hierarchy searched by `Zone_precheck` @ `0x0042C290`.
#[derive(Debug, Clone)]
pub struct ZoneHierarchy {
    levels: [ZoneLevelGraph; ZONE_PRECHECK_LEVELS],
    memo: PrecheckMemo,
    generation: u64,
}

impl ZoneHierarchy {
    pub fn saved_levels(&self) -> &[ZoneLevelGraph; ZONE_PRECHECK_LEVELS] {
        &self.levels
    }

    /// Retain native record IDs and ordered edges after a custom checkpoint.
    /// Rebuild precheck answers from the validated history on demand.
    pub fn from_saved_levels(
        levels: [ZoneLevelGraph; ZONE_PRECHECK_LEVELS],
        dimensions: (u16, u16),
        native_source_size: Option<(i32, i32)>,
    ) -> Result<Self, &'static str> {
        let cell_count = usize::from(dimensions.0) * usize::from(dimensions.1);
        let native_slot_count = native_source_size
            .and_then(|(width, height)| width.checked_add(height)?.checked_add(1))
            .and_then(|side| usize::try_from(side).ok())
            .and_then(|side| side.checked_mul(side))
            .unwrap_or(cell_count);
        for (index, graph) in levels.iter().enumerate() {
            let slots = graph.records.len();
            if (graph.width, graph.height) != dimensions
                || graph.cell_zone_ids.len() != cell_count
                || graph.edges.len() != slots
                || slots == 0
            {
                return Err("saved zone level dimensions or record slots differ");
            }
            let parent_slots = levels
                .get(index + 1)
                .map_or(1, |parent| parent.records.len());
            let valid = |zone: ZoneId| (zone as usize) < slots;
            if graph.records.iter().enumerate().any(|(slot, record)| {
                record.is_some_and(|record| {
                    record.zone_id as usize != slot
                        || record.parent as usize >= parent_slots
                        || usize::from(record.zone_type) >= passability::TERRAIN_TYPE_COUNT
                })
            }) || graph
                .edges
                .iter()
                .flatten()
                .any(|edge| !valid(edge.neighbor))
                || graph.cell_zone_ids.iter().any(|&zone| !valid(zone))
                || graph.native_padding_zone_ids.iter().any(|(&slot, &zone)| {
                    slot >= native_slot_count || zone == ZONE_INVALID || !valid(zone)
                })
            {
                return Err("saved zone level references an invalid slot");
            }
        }
        Ok(Self {
            levels,
            memo: PrecheckMemo::default(),
            generation: 1,
        })
    }

    /// Fold the retained navigation history, including ordered native edges.
    /// Original584550 appends/replaces records after local changes;581F90 can
    /// produce a different graph from the same current Cell facts. Record+20
    /// then supplies585F40 threat reads and42C290 route selection. Ordinary
    /// LoadContent67E8CD intentionally rebuilds this history through581F50.
    pub fn fold_history_hash(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;

        for graph in &self.levels {
            graph.width.hash(hasher);
            graph.height.hash(hasher);
            (graph.records.len() as u64).hash(hasher);
            for record in &graph.records {
                record.is_some().hash(hasher);
                if let Some(record) = record {
                    record.zone_id.hash(hasher);
                    record.parent.hash(hasher);
                    record.zone_type.hash(hasher);
                    record.native_threat_index.hash(hasher);
                }
            }
            (graph.edges.len() as u64).hash(hasher);
            for edges in &graph.edges {
                (edges.len() as u64).hash(hasher);
                for edge in edges {
                    edge.neighbor.hash(hasher);
                    edge.flag.hash(hasher);
                }
            }
            crate::util::state_hasher::hash_records(&graph.cell_zone_ids, hasher, |id| {
                id.to_le_bytes()
            });
            (graph.native_padding_zone_ids.len() as u64).hash(hasher);
            for (index, id) in &graph.native_padding_zone_ids {
                (*index as u64).hash(hasher);
                id.hash(hasher);
            }
        }
    }

    /// Levels are passed low-to-high: level 0, level 1, level 2.
    pub fn new(
        level0: ZoneLevelGraph,
        level1: ZoneLevelGraph,
        level2: ZoneLevelGraph,
    ) -> Self {
        Self {
            levels: [level0, level1, level2],
            memo: PrecheckMemo::default(),
            generation: 1,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn memo_len_for_test(&self) -> usize {
        self.memo.len()
    }

    #[inline]
    pub fn level(&self, level: usize) -> Option<&ZoneLevelGraph> {
        self.levels.get(level)
    }

    /// Monotonic generation bumped on every construction and [`Self::levels_mut`]
    /// so external pass-level caches stay exact without hashing the graph.
    #[inline]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Every change to the levels comes through here, so it drops the
    /// precheck answers given for the old levels.
    pub fn levels_mut(&mut self) -> &mut [ZoneLevelGraph; ZONE_PRECHECK_LEVELS] {
        self.memo.clear();
        self.generation = self.generation.wrapping_add(1);
        &mut self.levels
    }

    fn ancestors_from_level0(&self, zone: ZoneId) -> Option<[ZoneId; ZONE_PRECHECK_LEVELS]> {
        let l0 = self.level(0)?.record(zone)?;
        let l1_zone = l0.parent;
        let l1 = self.level(1)?.record(l1_zone)?;
        let l2_zone = l1.parent;
        self.level(2)?.record(l2_zone)?;
        Some([zone, l1_zone, l2_zone])
    }
}

/// Canonical undirected zone-edge key used by `Zone_precheck` exclusions.
#[derive(Debug, Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
pub struct ZoneEdgeKey {
    a: ZoneId,
    b: ZoneId,
}

impl ZoneEdgeKey {
    pub fn new(a: ZoneId, b: ZoneId) -> Option<Self> {
        if a == ZONE_INVALID || b == ZONE_INVALID || a == b {
            return None;
        }
        Some(if a < b {
            Self { a, b }
        } else {
            Self { a: b, b: a }
        })
    }
}

/// The zone pairs `zone_precheck_flat` may not cross, per level: the three
/// vectors at `PathfinderClass+0x74` (`0x18` apart), which hold
/// `min << 16 | max` and which `Zone_precheck` scans for each edge it would
/// take (`0x0042C618..0x0042C664`). One path search owns them:
/// `AStar_pathfind_search` clears them as it starts (`0x0042C912..0x0042C925`)
/// and its retries add to them (`zone_search::precheck_retry`). Native
/// appends duplicates; a set answers the same scan.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ZonePrecheckExclusions {
    lookup: [BTreeSet<ZoneEdgeKey>; ZONE_PRECHECK_LEVELS],
}

impl ZonePrecheckExclusions {
    /// Exclude the pair `a`, `b` at `level`. Native never adds a pair of one
    /// zone (`0x0042CE04`, `0x0042D04E`, `0x0042D0EB`). One naming zone 0,
    /// the Outside sentinel no row may enter, is not kept.
    pub fn insert(&mut self, level: usize, a: ZoneId, b: ZoneId) -> bool {
        let Some(key) = ZoneEdgeKey::new(a, b) else {
            return false;
        };
        self.lookup
            .get_mut(level)
            .is_some_and(|set| set.insert(key))
    }

    /// The pairs excluded at `level`, unless it has none. A level search
    /// asks once, and most have none to test an edge against.
    fn at_level(&self, level: usize) -> Option<&BTreeSet<ZoneEdgeKey>> {
        self.lookup.get(level).filter(|set| !set.is_empty())
    }

    fn is_empty(&self) -> bool {
        self.lookup.iter().all(BTreeSet::is_empty)
    }
}

/// Whether one level's excluded pairs ([`ZonePrecheckExclusions::at_level`])
/// hold the pair `a`, `b`.
#[inline]
fn excludes(excluded: Option<&BTreeSet<ZoneEdgeKey>>, a: ZoneId, b: ZoneId) -> bool {
    match (excluded, ZoneEdgeKey::new(a, b)) {
        (Some(set), Some(key)) => set.contains(&key),
        _ => false,
    }
}

/// The zones one precheck level marked: its route's zones, as a bitset by
/// zone id. The cell A*'s corridor gate asks it for every neighbour, so
/// membership is one word test.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MarkedZones {
    /// Bit `z % 64` of word `z / 64` is set for each marked zone `z`; the last
    /// word holds the highest marked zone, so equal sets compare equal.
    bits: Vec<u64>,
}

impl MarkedZones {
    #[inline(always)]
    pub fn contains(&self, zone: &ZoneId) -> bool {
        let zone = *zone as usize;
        self.bits
            .get(zone / 64)
            .is_some_and(|word| word & (1 << (zone % 64)) != 0)
    }
}

impl FromIterator<ZoneId> for MarkedZones {
    fn from_iter<I: IntoIterator<Item = ZoneId>>(zones: I) -> Self {
        let mut bits = Vec::new();
        for zone in zones {
            let zone = zone as usize;
            if bits.len() <= zone / 64 {
                bits.resize(zone / 64 + 1, 0);
            }
            bits[zone / 64] |= 1 << (zone % 64);
        }
        Self { bits }
    }
}

/// Successful precheck output: each hierarchy level's selected route and the
/// zones it marks. A level the memo answered shares the memo's own copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZonePrecheckResult {
    levels: [Arc<PrecheckLevelResult>; ZONE_PRECHECK_LEVELS],
    #[cfg(any(test, feature = "test-support"))]
    pub pops: Vec<(usize, ZoneId, u32, u32)>,
}

impl ZonePrecheckResult {
    /// `level`'s route, start zone first.
    pub fn route(&self, level: usize) -> &[ZoneId] {
        &self.levels[level].path
    }

    /// Every level's route, level 0 first.
    pub fn routes(&self) -> [&[ZoneId]; ZONE_PRECHECK_LEVELS] {
        std::array::from_fn(|level| self.route(level))
    }

    /// The zones `level`'s route marks.
    pub fn marked(&self, level: usize) -> &MarkedZones {
        &self.levels[level].marked
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ZonePrecheckOutcome {
    Passed(ZonePrecheckResult),
    Failed,
}

/// One native `+64` search record per accepted edge, not per zone. A queued
/// record retains its own predecessor even if that zone receives a cheaper
/// record later (`42C666..42C690`).
struct PrecheckNode {
    /// The predecessor's record, an index into the search's records.
    parent: Option<u32>,
    zone: ZoneId,
    #[cfg(any(test, feature = "test-support"))]
    depth: u32,
}

/// Compare the costs in the heap itself. Fetch the predecessor record only
/// after removing the winner. Equal costs retain the normal heap order.
/// Eight bytes, so a sift moves half what a pointer-sized index would.
#[derive(Clone, Copy)]
struct QueuedZone {
    /// The record's index into the search's records.
    index: u32,
    cost: NativeF32Bits,
}

#[inline]
fn by_cost(a: &QueuedZone, b: &QueuedZone) -> bool {
    precheck_cost_less(a.cost, b.cost)
}

/// Deterministic finite binary32 order for the precheck heap, matching
/// `X87Chop53::compare == Less` without lifting both operands through x87.
#[inline(always)]
fn precheck_cost_less(a: NativeF32Bits, b: NativeF32Bits) -> bool {
    let less = f32::from_bits(a.bits()) < f32::from_bits(b.bits());
    debug_assert_eq!(
        less,
        X87Chop53::compare(
            X87Chop53::load_f32(a).expect("finite hierarchy cost"),
            X87Chop53::load_f32(b).expect("finite hierarchy cost"),
        ) == crate::util::native_x87::X87Ordering::Less
    );
    less
}

/// `42C5BB..42C5D2`: add base type cost, then the edge flag and spill once.
/// The active-retail control word is PC53/chop, including this binary32
/// store. Native FV heap-pop bits and equal-cost route controls are pinned in
/// `tools/spatial_oracle/fv_cell_attack/zone_cost.json`.
/// Its two eleven-edge/five-flag routes have equal rational cost, but the
/// different spill histories choose different paths than integer1000 scaling.
/// The selected hierarchy corridor therefore requires these deterministic
/// binary32 stores; when `flag == 0` and the non-negative operands satisfy the
/// exact-sum preconditions (`base + threat < 2^24`, `0 <= cost < 2^24`, and
/// either `threat == 0` or `cost == 0.0 || cost >= 1.0`), `chop_sum_f32`
/// reproduces the exact chopped binary32 spill directly. Every other hop of
/// non-negative operands, each flagged edge's among them, is summed on the
/// host one truncated binary64 add at a time ([`chop53_sum`]) and stored by
/// [`chop_to_f32`]; only a negative operand takes [`precheck_edge_cost_x87`].
#[inline]
fn precheck_edge_cost(cost: NativeF32Bits, base: i32, threat: i32, flag: u8) -> NativeF32Bits {
    let cost_f32 = f32::from_bits(cost.bits());
    // When `flag == 0` and all addends are non-negative with `cost_f32 < 2^24`
    // and `base + threat < 2^24`:
    // - If `threat == 0`, `chop_sum_f32(cost_f32, base as f32)` matches the
    //   single x87 add + chopped binary32 spill for every non-negative finite
    //   `cost_f32 < 2^24`.
    // - If `threat > 0` and `cost_f32 == 0.0 || cost_f32 >= 1.0`, `cost_f32`'s
    //   lowest set bit is at `>= 2^-23` while the total is `< 2^25`, so the
    //   entire span is `<= 48` bits (`<= 53` bits): both `base + cost` and
    //   `(base + cost) + threat` are exact in x87 PC53 and IEEE `f64`, and
    //   chopping that exact `f64` sum to `f32` matches `X87Chop53::store_f32`.
    if flag == 0
        && base >= 0
        && threat >= 0
        && let Some(int_add) = base.checked_add(threat)
        && int_add < (1 << 24)
        && cost_f32 >= 0.0
        && cost_f32 < 16_777_216.0
        && (threat == 0 || cost_f32 == 0.0 || cost_f32 >= 1.0)
    {
        let fast = NativeF32Bits::from_bits(chop_sum_f32(cost_f32, int_add as f32).to_bits());
        debug_assert_eq!(
            fast,
            precheck_edge_cost_x87(cost, base, threat, flag),
            "fast precheck_edge_cost mismatch for cost={cost_f32:e} base={base} threat={threat}"
        );
        return fast;
    }
    // Same-signed x87 adds truncate their exact sum to 53 bits, which
    // `chop53_sum` reproduces with the host's binary64 for any non-negative
    // operands; the 2^24 cost bound keeps the total far inside binary32.
    if base >= 0 && threat >= 0 && cost_f32 >= 0.0 && cost_f32 < 16_777_216.0 {
        let mut total = chop53_sum(f64::from(base), f64::from(cost_f32));
        if threat != 0 {
            total = chop53_sum(total, f64::from(threat));
        }
        if flag != 0 {
            total = chop53_sum(total, f64::from_bits(EDGE_FLAG_COST.bits()));
        }
        let fast = NativeF32Bits::from_bits(chop_to_f32(total).to_bits());
        debug_assert_eq!(
            fast,
            precheck_edge_cost_x87(cost, base, threat, flag),
            "host precheck_edge_cost mismatch for cost={cost_f32:e} base={base} \
             threat={threat} flag={flag}"
        );
        return fast;
    }
    precheck_edge_cost_x87(cost, base, threat, flag)
}

/// The binary64 `0.001` a flagged edge adds to its hop.
const EDGE_FLAG_COST: NativeF64Bits = NativeF64Bits::from_bits(0x3f50_624d_d2f1_a9fc);

/// [`precheck_edge_cost`] on the emulated x87, for operands of any sign.
fn precheck_edge_cost_x87(cost: NativeF32Bits, base: i32, threat: i32, flag: u8) -> NativeF32Bits {
    let mut total = X87Chop53::add(
        X87Chop53::load_i32(base),
        X87Chop53::load_f32(cost).expect("finite precheck node cost"),
    );
    if threat != 0 {
        total = X87Chop53::add(total, X87Chop53::load_i32(threat));
    }
    if flag != 0 {
        total = X87Chop53::add(
            total,
            X87Chop53::load_f64(EDGE_FLAG_COST).expect("native 0.001 edge cost"),
        );
    }
    X87Chop53::store_f32(total).expect("bounded hierarchy cost")
}

/// `a + b` for finite `a, b >= 0`, truncated to binary64 as an x87 add under
/// the 53-bit chop control word leaves it. The host's sum rounds to nearest;
/// the error that rounding made, which the two-sum recovers exactly, is
/// negative only when it rounded up, and the truncated sum is then the
/// binary64 just below.
#[inline(always)]
fn chop53_sum(a: f64, b: f64) -> f64 {
    debug_assert!(a >= 0.0 && b >= 0.0 && a.is_finite() && b.is_finite());
    let sum = a + b;
    let b_part = sum - a;
    let a_part = sum - b_part;
    let error = (a - a_part) + (b - b_part);
    if error < 0.0 {
        f64::from_bits(sum.to_bits() - 1)
    } else {
        sum
    }
}

/// A finite `value >= 0` stored to binary32 under the chop control word:
/// truncated, where the host's conversion rounds to nearest.
#[inline(always)]
fn chop_to_f32(value: f64) -> f32 {
    let nearest = value as f32;
    if f64::from(nearest) > value {
        f32::from_bits(nearest.to_bits() - 1)
    } else {
        nearest
    }
}

/// One level search's answer: its route and the zones the route marks.
#[derive(Debug, PartialEq, Eq)]
struct PrecheckLevelResult {
    path: Vec<ZoneId>,
    marked: MarkedZones,
    #[cfg(any(test, feature = "test-support"))]
    pops: Vec<(usize, ZoneId, u32, u32)>,
}

/// Level searches already answered for one hierarchy's levels.
///
/// Without exclusions or an active threat, a level search reads only the
/// levels, its start and goal zones and the movement zone: the parent
/// corridor it is confined to is the parent level's answer for the start's
/// and goal's own parents. Path searches keep asking for the same corridors,
/// and the top level, which no corridor confines, searches much of its graph
/// each time. The answers are exact, so the memo changes no result;
/// [`ZoneHierarchy::levels_mut`] clears it. Each level's answers are split
/// over [`PRECHECK_MEMO_SHARDS`] locks by start and goal zone, and a lookup
/// only reads its lock, so a path batch's workers wait on each other only
/// while one keeps a new answer (the coarse levels' few corridors are asked
/// for by nearly every search, and a lock each lookup held made the workers
/// queue on them); a kept answer, route and marked zones, is shared with
/// every precheck it answers, never copied.
#[derive(Default)]
struct PrecheckMemo([[RwLock<PrecheckAnswers>; PRECHECK_MEMO_SHARDS]; ZONE_PRECHECK_LEVELS]);

type PrecheckAnswers = LookupMap<PrecheckKey, Option<Arc<PrecheckLevelResult>>>;

/// Locks per memo level.
const PRECHECK_MEMO_SHARDS: usize = 16;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct PrecheckKey {
    movement_zone: MovementZone,
    start: ZoneId,
    goal: ZoneId,
}

/// Answers kept per level shard before that shard starts over. Bounds memory
/// on maps whose movers spread over many base-level zones; the coarse levels'
/// few, expensive answers outlive a base-level reset, and a dropped answer is
/// only searched again.
const PRECHECK_MEMO_ANSWERS: usize = (1 << 16) / PRECHECK_MEMO_SHARDS;

impl PrecheckMemo {
    fn shard(&self, level: usize, key: &PrecheckKey) -> &RwLock<PrecheckAnswers> {
        let pair = (u64::from(key.start) << 32) | u64::from(key.goal);
        // The product's top byte, which every bit of the goal and all but
        // the start's top four reach.
        let spread = pair.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 56;
        &self.0[level][spread as usize % PRECHECK_MEMO_SHARDS]
    }

    /// The memoized answer for `key` at `level`, else `search`'s, kept for
    /// next time. No lock is held while `search` runs.
    fn answer(
        &self,
        level: usize,
        key: PrecheckKey,
        search: impl FnOnce() -> Result<Option<PrecheckLevelResult>, String>,
    ) -> Result<Option<Arc<PrecheckLevelResult>>, String> {
        let shard = self.shard(level, &key);
        let kept = shard
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&key)
            .cloned();
        if let Some(answer) = kept {
            // Every test that prechecks also checks the memo against a new
            // search, including after production hierarchy repairs.
            #[cfg(any(test, feature = "test-support"))]
            assert_eq!(
                answer.as_deref(),
                search()?.as_ref(),
                "a kept precheck answer went stale"
            );
            return Ok(answer);
        }
        let answer = search()?.map(Arc::new);
        let mut answers = shard.write().unwrap_or_else(PoisonError::into_inner);
        if answers.len() >= PRECHECK_MEMO_ANSWERS {
            answers.clear();
        }
        answers.insert(key, answer.clone());
        Ok(answer)
    }

    fn clear(&mut self) {
        for shard in self.0.iter_mut().flatten() {
            shard
                .get_mut()
                .unwrap_or_else(PoisonError::into_inner)
                .clear();
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    fn len(&self) -> usize {
        self.0
            .iter()
            .flatten()
            .map(|shard| shard.read().unwrap_or_else(PoisonError::into_inner).len())
            .sum()
    }
}

/// A copy answers its own searches.
impl Clone for PrecheckMemo {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl std::fmt::Debug for PrecheckMemo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PrecheckMemo")
    }
}

/// Threat-weighted level searches already answered under one Foot's threat:
/// one coefficient over one House's threat, which the owner holds unchanged
/// while the memo lives, on hierarchies it does not change. Approach_Target
/// asks EstimateZoneCost about every candidate cell around its target, and
/// those prechecks keep asking for the same corridors; a hard-to-reach
/// target used to search the coarse levels afresh for each candidate. The
/// first precheck fixes the coefficient; one under another searches without
/// the memo. The answers are exact, as in [`PrecheckMemo`].
#[derive(Debug, Default)]
pub struct ThreatPrecheckMemo {
    coefficient: std::sync::OnceLock<NativeF64Bits>,
    answers: PrecheckMemo,
}

impl ThreatPrecheckMemo {
    fn holds(&self, coefficient: NativeF64Bits) -> bool {
        *self.coefficient.get_or_init(|| coefficient) == coefficient
    }
}

/// Original42C290: retained House threat is estimated before best-cost,
/// parent/passability and exclusion gates, multiplied by Foot4DC760's
/// coefficient, and converted by original7C5F00 before the binary32 cost spill.
/// `None` models its NULL Foot input; live Foot callers supply the shared House.
pub fn zone_precheck_flat(
    hierarchy: &ZoneHierarchy,
    start_level0: ZoneId,
    goal_level0: ZoneId,
    movement_zone: MovementZone,
    exclusions: &ZonePrecheckExclusions,
    threat: Option<ZonePrecheckThreat<'_>>,
) -> Result<ZonePrecheckOutcome, String> {
    zone_precheck(
        hierarchy,
        start_level0,
        goal_level0,
        movement_zone,
        exclusions,
        threat,
        None,
    )
}

/// [`zone_precheck_flat`] optionally reusing a pass-scoped
/// [`ThreatPrecheckMemo`] when `exclusions` is empty.
pub fn zone_precheck_flat_with_memo(
    hierarchy: &ZoneHierarchy,
    start_level0: ZoneId,
    goal_level0: ZoneId,
    movement_zone: MovementZone,
    exclusions: &ZonePrecheckExclusions,
    threat: Option<ZonePrecheckThreat<'_>>,
    threat_memo: Option<&ThreatPrecheckMemo>,
) -> Result<ZonePrecheckOutcome, String> {
    zone_precheck(
        hierarchy,
        start_level0,
        goal_level0,
        movement_zone,
        exclusions,
        threat,
        threat_memo,
    )
}

/// [`zone_precheck_flat`] without exclusions, whose threat-weighted level
/// searches `memo` answers once per corridor.
pub fn zone_precheck_flat_memoized(
    hierarchy: &ZoneHierarchy,
    start_level0: ZoneId,
    goal_level0: ZoneId,
    movement_zone: MovementZone,
    threat: ZonePrecheckThreat<'_>,
    memo: &ThreatPrecheckMemo,
) -> Result<ZonePrecheckOutcome, String> {
    zone_precheck(
        hierarchy,
        start_level0,
        goal_level0,
        movement_zone,
        &ZonePrecheckExclusions::default(),
        Some(threat),
        Some(memo),
    )
}

/// Native `ZoneHierarchy` active-threat threshold (`0.00001`).
const ACTIVE_THREAT_THRESHOLD: NativeF64Bits = NativeF64Bits::from_bits(0x3ee4_f8b5_88e3_68f1);

/// Whether `coefficient` exceeds [`ACTIVE_THREAT_THRESHOLD`]. Only active
/// threat coefficients use [`ThreatPrecheckMemo`]; zero or below-threshold
/// coefficients use `ZoneHierarchy::memo` directly.
#[inline]
pub fn is_active_threat_coefficient(coefficient: NativeF64Bits) -> bool {
    X87Chop53::load_f64(coefficient).is_ok_and(|value| {
        X87Chop53::compare(
            value,
            X87Chop53::load_f64(ACTIVE_THREAT_THRESHOLD).expect("native threshold"),
        ) == crate::util::native_x87::X87Ordering::Greater
    })
}

fn zone_precheck(
    hierarchy: &ZoneHierarchy,
    start_level0: ZoneId,
    goal_level0: ZoneId,
    movement_zone: MovementZone,
    exclusions: &ZonePrecheckExclusions,
    threat: Option<ZonePrecheckThreat<'_>>,
    threat_memo: Option<&ThreatPrecheckMemo>,
) -> Result<ZonePrecheckOutcome, String> {
    let coefficient = threat
        .as_ref()
        .map(|context| X87Chop53::load_f64(context.coefficient))
        .transpose()
        .map_err(|e| e.to_string())?;
    let active_threat = coefficient.filter(|coefficient| {
        X87Chop53::compare(
            *coefficient,
            X87Chop53::load_f64(ACTIVE_THREAT_THRESHOLD).expect("native threshold"),
        ) == crate::util::native_x87::X87Ordering::Greater
    });
    let Some(start_zones) = hierarchy.ancestors_from_level0(start_level0) else {
        return Ok(ZonePrecheckOutcome::Failed);
    };
    let Some(goal_zones) = hierarchy.ancestors_from_level0(goal_level0) else {
        return Ok(ZonePrecheckOutcome::Failed);
    };

    // Exclusions and threat costs are inputs the memo key does not hold; a
    // threat memo holds one threat's costs.
    let memo = if !exclusions.is_empty() {
        None
    } else if active_threat.is_none() {
        Some(&hierarchy.memo)
    } else {
        threat_memo
            .zip(threat.as_ref())
            .filter(|(memo, context)| memo.holds(context.coefficient))
            .map(|(memo, _)| &memo.answers)
    };
    let mut levels: [Option<Arc<PrecheckLevelResult>>; ZONE_PRECHECK_LEVELS] = Default::default();
    #[cfg(any(test, feature = "test-support"))]
    let mut pops = Vec::new();
    for level in (0..ZONE_PRECHECK_LEVELS).rev() {
        let parent_marked = if level < TOP_LEVEL {
            levels[level + 1].as_deref().map(|parent| &parent.marked)
        } else {
            None
        };
        let search = || {
            search_precheck_level(
                hierarchy.level(level).expect("fixed hierarchy level"),
                level,
                start_zones[level],
                goal_zones[level],
                movement_zone,
                parent_marked,
                exclusions,
                active_threat.zip(threat.as_ref().map(|context| context.padded_lookup)),
            )
        };
        let selected = match memo {
            Some(memo) => memo.answer(
                level,
                PrecheckKey {
                    movement_zone,
                    start: start_zones[level],
                    goal: goal_zones[level],
                },
                search,
            )?,
            None => search()?.map(Arc::new),
        };
        let Some(selected) = selected else {
            return Ok(ZonePrecheckOutcome::Failed);
        };
        #[cfg(any(test, feature = "test-support"))]
        pops.extend_from_slice(&selected.pops);
        levels[level] = Some(selected);
    }

    Ok(ZonePrecheckOutcome::Passed(ZonePrecheckResult {
        levels: levels.map(|level| level.expect("every level passed or the precheck failed")),
        #[cfg(any(test, feature = "test-support"))]
        pops,
    }))
}

/// Active threat coefficient paired with the padded House threat lookup.
type ActiveZoneThreat<'a> = (
    crate::util::native_x87::X87Value,
    &'a dyn Fn(i32) -> Result<i32, String>,
);

/// The size the PathfinderClass constructor gives the precheck's heap
/// (`0x2710` at `0x0042A7B2`). A full heap drops the insert, but the record
/// and the zone's best cost are kept.
const PRECHECK_HEAP_SIZE: usize = 0x2710;

/// Reusable scratch for `search_precheck_level`: pure scratch, nothing in it
/// outlives one level search.
struct PrecheckScratch {
    /// The best cost each zone has been reached with in the running search.
    best: Vec<f32>,
    nodes: Vec<PrecheckNode>,
    heap: NativeHeap<QueuedZone>,
}

impl Default for PrecheckScratch {
    fn default() -> Self {
        Self {
            best: Vec::new(),
            nodes: Vec::new(),
            heap: NativeHeap::new(PRECHECK_HEAP_SIZE),
        }
    }
}

thread_local! {
    /// Precheck scratch reused across calls; each thread runs one precheck at
    /// a time and a precheck never starts another.
    static PRECHECK_SCRATCH: std::cell::RefCell<PrecheckScratch> =
        std::cell::RefCell::new(PrecheckScratch::default());
}

fn search_precheck_level(
    graph: &ZoneLevelGraph,
    level: usize,
    start: ZoneId,
    goal: ZoneId,
    movement_zone: MovementZone,
    parent_marked: Option<&MarkedZones>,
    exclusions: &ZonePrecheckExclusions,
    threat: Option<ActiveZoneThreat<'_>>,
) -> Result<Option<PrecheckLevelResult>, String> {
    PRECHECK_SCRATCH.with(|cell| {
        let mut scratch = cell
            .try_borrow_mut()
            .expect("zone precheck re-entered: a precheck must not start another");
        search_precheck_level_in(
            &mut scratch,
            graph,
            level,
            start,
            goal,
            movement_zone,
            parent_marked,
            exclusions,
            threat,
        )
    })
}

fn search_precheck_level_in(
    scratch: &mut PrecheckScratch,
    graph: &ZoneLevelGraph,
    level: usize,
    start: ZoneId,
    goal: ZoneId,
    movement_zone: MovementZone,
    parent_marked: Option<&MarkedZones>,
    exclusions: &ZonePrecheckExclusions,
    threat: Option<ActiveZoneThreat<'_>>,
) -> Result<Option<PrecheckLevelResult>, String> {
    if graph.record(start).is_none() || graph.record(goal).is_none() {
        return Ok(None);
    }
    // 42C3B0..42C3E4 checks equality before any movement-type gate. The
    // start record is not type-gated even when a search is needed.
    if start == goal {
        return Ok(Some(PrecheckLevelResult {
            path: vec![start],
            marked: [start].into_iter().collect(),
            #[cfg(any(test, feature = "test-support"))]
            pops: Vec::new(),
        }));
    }

    let zone_count = graph.zone_count() as usize;
    let PrecheckScratch { best, nodes, heap } = scratch;
    // Every assignment to best has a corresponding node, even if a
    // full heap dropped the insert. Reuse those indices as the list
    // to clear. The edge loop can then read just one cost per zone.
    // Infinity compares above every finite path cost and is never
    // queued or used in arithmetic.
    for node in nodes.drain(..) {
        best[node.zone as usize] = f32::INFINITY;
    }
    if best.len() <= zone_count {
        best.resize(zone_count + 1, f32::INFINITY);
    }
    heap.clear();
    nodes.push(PrecheckNode {
        parent: None,
        zone: start,
        #[cfg(any(test, feature = "test-support"))]
        depth: 0,
    });
    best[start as usize] = 0.0;
    heap.push(
        QueuedZone {
            index: 0,
            cost: NativeF32Bits::from_bits(0),
        },
        by_cost,
    );
    #[cfg(any(test, feature = "test-support"))]
    let mut pops = Vec::new();
    // Without a threat term an edge's gates are read in no fixed order, so
    // the search settles once what stays fixed while it runs: the level's
    // excluded pairs (most searches have none) and, by zone type, whether
    // the movement zone may enter and what the hop costs.
    let excluded = exclusions.at_level(level);
    let hop_costs: [Option<i32>; passability::TERRAIN_TYPE_COUNT] =
        std::array::from_fn(|zone_type| {
            passability::is_passable_for_zone(zone_type as u8, movement_zone)
                .then_some(ZONE_BASE_COSTS[zone_type])
        });
    // Whether a full heap has dropped an insert in this search.
    let mut dropped = false;

    while let Some(QueuedZone { index, cost }) = heap.pop(by_cost) {
        let node = &nodes[index as usize];
        let zone = node.zone;
        #[cfg(any(test, feature = "test-support"))]
        let depth = node.depth;
        #[cfg(any(test, feature = "test-support"))]
        pops.push((level, zone, cost.bits(), depth));
        if zone == goal {
            let path = reconstruct_zone_path(nodes, index);
            return Ok(Some(PrecheckLevelResult {
                marked: path.iter().copied().collect(),
                path,
                #[cfg(any(test, feature = "test-support"))]
                pops,
            }));
        }

        // Native pops and expands retained records even after a cheaper
        // record for that zone was queued; the neighbour best-cost gate is
        // the only repeated-visit filter (42C5D8..42C5EA).
        //
        // Without a threat term such a record's expansion adds nothing, so
        // it is popped and passed over. No hop lowers a cost, so costs
        // leave the heap in order: the zone's cheaper record left first and
        // offered every neighbour, along the same edges, a cost no higher
        // than this record can, which the best-cost gate then refuses. The
        // pops, records and route stay as native leaves them. A dropped
        // insert may have been that cheaper record, so from the first drop
        // on every record is expanded.
        if threat.is_none() && !dropped && f32::from_bits(cost.bits()) > best[zone as usize] {
            continue;
        }
        for edge in graph.edges(zone) {
            let neighbor = edge.neighbor;
            if neighbor as usize > zone_count {
                continue;
            }
            // Without a threat term all edge costs are nonnegative. An
            // equal or cheaper visit cannot be improved through this node.
            // A threat lookup can contribute a signed cost and must run.
            let previous = best[neighbor as usize];
            if threat.is_none() && f32::from_bits(cost.bits()) >= previous {
                continue;
            }
            let Some(record) = graph.record(neighbor) else {
                continue;
            };
            //42C580 precedes all route-admission gates, including a known
            //best cost and explicit edge exclusion. Preserve read order when
            //threat lookup is active; otherwise reject outside-corridor,
            //impassable, and excluded edges before edge cost / best checks.
            let (threat_cost, base_cost) = if let Some((coefficient, lookup)) = threat {
                let estimate = estimate_zone_threat(graph, level, zone, neighbor, lookup)?;
                let threat_cost = if estimate == 0 {
                    0
                } else {
                    X87Chop53::ftol_i32_low_masked(X87Chop53::mul(
                        X87Chop53::load_i32(estimate),
                        coefficient,
                    ))
                };
                let Some(base_cost) = ZONE_BASE_COSTS.get(record.zone_type as usize).copied()
                else {
                    continue;
                };
                (threat_cost, base_cost)
            } else {
                if let Some(marked) = parent_marked
                    && record.zone_type != 1
                    && !marked.contains(&record.parent)
                {
                    continue;
                }
                let Some(base_cost) = hop_costs
                    .get(usize::from(record.zone_type))
                    .copied()
                    .flatten()
                else {
                    continue;
                };
                if excludes(excluded, zone, neighbor) {
                    continue;
                }
                (0, base_cost)
            };
            let new_cost = precheck_edge_cost(cost, base_cost, threat_cost, edge.flag);
            if f32::from_bits(new_cost.bits()) >= previous {
                continue;
            }
            if threat.is_some() {
                if let Some(marked) = parent_marked {
                    let parent_allowed = record.zone_type == 1 || marked.contains(&record.parent);
                    if !parent_allowed {
                        continue;
                    }
                }
                if !passability::is_passable_for_zone(record.zone_type, movement_zone) {
                    continue;
                }
                if excludes(excluded, zone, neighbor) {
                    continue;
                }
            }
            {
                best[neighbor as usize] = f32::from_bits(new_cost.bits());
                let next = u32::try_from(nodes.len()).expect("a level search's records fit u32");
                nodes.push(PrecheckNode {
                    parent: Some(index),
                    zone: neighbor,
                    #[cfg(any(test, feature = "test-support"))]
                    depth: depth + 1,
                });
                dropped |= !heap.push(
                    QueuedZone {
                        index: next,
                        cost: new_cost,
                    },
                    by_cost,
                );
            }
        }
    }

    Ok(None)
}

fn reconstruct_zone_path(nodes: &[PrecheckNode], goal: u32) -> Vec<ZoneId> {
    let mut path = Vec::new();
    let mut current = Some(goal);
    while let Some(index) = current {
        let node = &nodes[index as usize];
        path.push(node.zone);
        current = node.parent;
    }
    path.reverse();
    path
}

#[cfg(all(test, tests_sim_pathfinding))]
mod tests {
    use super::*;

    fn fixture_hierarchy() -> ZoneHierarchy {
        let mut level2 = ZoneLevelGraph::new(2);
        level2.set_record(ZoneRecord::new(1, 0, 0));
        level2.set_record(ZoneRecord::new(2, 0, 0));
        level2.push_edge(1, ZoneEdgeRecord::new(2, 0));
        level2.push_edge(2, ZoneEdgeRecord::new(1, 0));

        let mut level1 = ZoneLevelGraph::new(4);
        for (zone, parent) in [(1, 1), (2, 1), (3, 2), (4, 2)] {
            level1.set_record(ZoneRecord::new(zone, parent, 0));
        }
        level1.push_edge(1, ZoneEdgeRecord::new(2, 0));
        level1.push_edge(2, ZoneEdgeRecord::new(1, 0));
        level1.push_edge(2, ZoneEdgeRecord::new(3, 0));
        level1.push_edge(3, ZoneEdgeRecord::new(2, 0));
        level1.push_edge(3, ZoneEdgeRecord::new(4, 0));
        level1.push_edge(4, ZoneEdgeRecord::new(3, 0));

        let mut level0 = ZoneLevelGraph::new(7);
        for (zone, parent) in [(1, 1), (2, 1), (3, 2), (4, 3), (5, 4), (6, 4)] {
            level0.set_record(ZoneRecord::new(zone, parent, 0));
        }
        for (a, b, flag) in [(1, 2, 0), (2, 3, 0), (3, 4, 1), (4, 5, 0), (5, 6, 0)] {
            level0.push_edge(a, ZoneEdgeRecord::new(b, flag));
            level0.push_edge(b, ZoneEdgeRecord::new(a, flag));
        }

        ZoneHierarchy::new(level0, level1, level2)
    }

    #[test]
    fn marked_zones_hold_ids_past_the_first_word() {
        let marked: MarkedZones = [3, 64, 200].into_iter().collect();
        for zone in [3, 64, 200] {
            assert!(marked.contains(&zone), "{zone}");
        }
        for zone in [4, 63, 65, 199, 10_000] {
            assert!(!marked.contains(&zone), "{zone}");
        }
        assert_eq!(marked, [200, 64, 3].into_iter().collect());
        assert_ne!(marked, [3, 64].into_iter().collect());
    }

    #[test]
    fn zone_precheck_equal_cost_keeps_edge_insertion_order() {
        let mut level2 = ZoneLevelGraph::new(1);
        level2.set_record(ZoneRecord::new(1, 0, 0));

        let mut level1 = ZoneLevelGraph::new(1);
        level1.set_record(ZoneRecord::new(1, 1, 0));

        let mut level0 = ZoneLevelGraph::new(4);
        for zone in 1..=4 {
            level0.set_record(ZoneRecord::new(zone, 1, 0));
        }
        level0.push_edge(1, ZoneEdgeRecord::new(3, 0));
        level0.push_edge(1, ZoneEdgeRecord::new(2, 0));
        level0.push_edge(2, ZoneEdgeRecord::new(4, 0));
        level0.push_edge(3, ZoneEdgeRecord::new(4, 0));
        let hierarchy = ZoneHierarchy::new(level0, level1, level2);

        let ZonePrecheckOutcome::Passed(result) = zone_precheck_flat(
            &hierarchy,
            1,
            4,
            MovementZone::Crusher,
            &ZonePrecheckExclusions::default(),
            None,
        )
        .unwrap() else {
            panic!("precheck should pass");
        };
        assert_eq!(result.route(0), vec![1, 3, 4]);
    }

    #[test]
    fn zone_precheck_edge_flag_adds_tiny_tiebreak_cost() {
        let mut level2 = ZoneLevelGraph::new(1);
        level2.set_record(ZoneRecord::new(1, 0, 0));
        let mut level1 = ZoneLevelGraph::new(1);
        level1.set_record(ZoneRecord::new(1, 1, 0));
        let mut level0 = ZoneLevelGraph::new(4);
        for zone in 1..=4 {
            level0.set_record(ZoneRecord::new(zone, 1, 0));
        }
        level0.push_edge(1, ZoneEdgeRecord::new(2, 1));
        level0.push_edge(1, ZoneEdgeRecord::new(3, 0));
        level0.push_edge(2, ZoneEdgeRecord::new(4, 0));
        level0.push_edge(3, ZoneEdgeRecord::new(4, 0));
        let hierarchy = ZoneHierarchy::new(level0, level1, level2);

        let ZonePrecheckOutcome::Passed(result) = zone_precheck_flat(
            &hierarchy,
            1,
            4,
            MovementZone::Normal,
            &ZonePrecheckExclusions::default(),
            None,
        )
        .unwrap() else {
            panic!("precheck should pass");
        };
        assert_eq!(result.route(0), vec![1, 3, 4]);
    }

    #[test]
    fn zone_precheck_type_1_exception_still_obeys_passability_matrix() {
        let mut level2 = ZoneLevelGraph::new(1);
        level2.set_record(ZoneRecord::new(1, 0, 0));

        let mut level1 = ZoneLevelGraph::new(1);
        level1.set_record(ZoneRecord::new(1, 1, 0));

        let mut level0 = ZoneLevelGraph::new(7);
        level0.set_record(ZoneRecord::new(1, 1, 0));
        level0.set_record(ZoneRecord::new(6, 1, 0));
        level0.set_record(ZoneRecord::new(7, 99, 1));
        level0.push_edge(1, ZoneEdgeRecord::new(7, 0));
        level0.push_edge(7, ZoneEdgeRecord::new(6, 0));
        let hierarchy = ZoneHierarchy::new(level0, level1, level2);

        assert_eq!(
            zone_precheck_flat(
                &hierarchy,
                1,
                6,
                MovementZone::Normal,
                &ZonePrecheckExclusions::default(),
                None
            )
            .unwrap(),
            ZonePrecheckOutcome::Failed,
            "type 1 bypasses the parent gate, not the movement-zone passability matrix"
        );

        let ZonePrecheckOutcome::Passed(result) = zone_precheck_flat(
            &hierarchy,
            1,
            6,
            MovementZone::Crusher,
            &ZonePrecheckExclusions::default(),
            None,
        )
        .unwrap() else {
            panic!("crusher should be allowed through type 1");
        };
        assert_eq!(result.route(0), vec![1, 7, 6]);
    }

    #[test]
    fn zone_precheck_rejects_invalid_zone_type() {
        let mut level2 = ZoneLevelGraph::new(1);
        level2.set_record(ZoneRecord::new(1, 0, 0));

        let mut level1 = ZoneLevelGraph::new(1);
        level1.set_record(ZoneRecord::new(1, 1, 0));

        let mut level0 = ZoneLevelGraph::new(2);
        level0.set_record(ZoneRecord::new(1, 1, 0));
        level0.set_record(ZoneRecord::new(2, 1, passability::TERRAIN_TYPE_COUNT as u8));
        level0.push_edge(1, ZoneEdgeRecord::new(2, 0));
        let hierarchy = ZoneHierarchy::new(level0, level1, level2);

        assert_eq!(
            zone_precheck_flat(
                &hierarchy,
                1,
                2,
                MovementZone::Crusher,
                &ZonePrecheckExclusions::default(),
                None
            )
            .unwrap(),
            ZonePrecheckOutcome::Failed
        );
    }

    #[test]
    fn zone_precheck_manual_exclusion_skips_only_matching_edge() {
        let mut hierarchy = fixture_hierarchy();
        hierarchy.levels_mut()[0].push_edge(3, ZoneEdgeRecord::new(5, 0));
        hierarchy.levels_mut()[0].push_edge(5, ZoneEdgeRecord::new(3, 0));
        let mut exclusions = ZonePrecheckExclusions::default();
        assert!(exclusions.insert(0, 3, 4));

        let ZonePrecheckOutcome::Passed(result) =
            zone_precheck_flat(&hierarchy, 1, 6, MovementZone::Normal, &exclusions, None).unwrap()
        else {
            panic!("precheck should pass through another route");
        };
        assert_eq!(result.route(0), vec![1, 2, 3, 5, 6]);
    }

    #[test]
    fn zone_precheck_missing_parent_record_fails_closed() {
        let mut level2 = ZoneLevelGraph::new(1);
        level2.set_record(ZoneRecord::new(1, 0, 0));

        let level1 = ZoneLevelGraph::new(1);
        let mut level0 = ZoneLevelGraph::new(2);
        level0.set_record(ZoneRecord::new(1, 1, 0));
        level0.set_record(ZoneRecord::new(2, 1, 0));
        level0.push_edge(1, ZoneEdgeRecord::new(2, 0));
        let hierarchy = ZoneHierarchy::new(level0, level1, level2);

        assert_eq!(
            zone_precheck_flat(
                &hierarchy,
                1,
                2,
                MovementZone::Normal,
                &ZonePrecheckExclusions::default(),
                None
            )
            .unwrap(),
            ZonePrecheckOutcome::Failed
        );
    }

    #[test]
    fn precheck_edge_cost_fast_path_matches_x87_at_boundaries() {
        let cases = [
            // Odd sum past 2^24 where round-to-nearest-even would round up,
            // while PC53/chop truncates toward zero.
            (16_777_215.0f32.to_bits(), 2, 0, 0),
            (16_777_215.0f32.to_bits(), 4, 0, 0),
            // Signed -0.0 + 0 must produce +0.0 identically.
            ((-0.0f32).to_bits(), 0, 0, 0),
            // Exact boundary inside 2^24.
            (16_777_214.0f32.to_bits(), 1, 0, 0),
            // Fallback & threat-fast-path cases: flag != 0, threat != 0,
            // fractional costs, near-2^24 threat sums, negative cost/threat.
            (10.0f32.to_bits(), 2, 0, 1),
            (10.0f32.to_bits(), 2, 7, 0),
            (0.0f32.to_bits(), 1, 7, 0),
            ((-0.0f32).to_bits(), 0, 5, 0),
            (0.001f32.to_bits(), 1, 17, 0),
            (1.001f32.to_bits(), 1, 17, 0),
            (1.001f32.to_bits(), 1, (1 << 24) - 2, 0),
            (16_777_215.0f32.to_bits(), 1, (1 << 24) - 2, 0),
            (16_777_215.0f32.to_bits(), 1, (1 << 24) - 1, 0),
            (16_777_215.0f32.to_bits(), 1, 1 << 24, 0),
            (10.0f32.to_bits(), 1, -3, 0),
            ((-1.5f32).to_bits(), 3, 0, 0),
            // Subnormal costs (threat == 0 hits fast path; threat > 0 falls back),
            // i32::MAX overflow guard, and 1.0+eps at int_add == 2^24 - 1.
            (1u32, 1, 0, 0),
            (0x007f_ffffu32, 1, 0, 0),
            (1u32, 1, 5, 0),
            (0x007f_ffffu32, 1, 5, 0),
            (10.0f32.to_bits(), 1, i32::MAX, 0),
            ((1.0f32 + f32::EPSILON).to_bits(), 0, (1 << 24) - 1, 0),
            // Flagged edges, which the host's truncated binary64 adds take:
            // the 0.001 alone and after whole, fractional and subnormal
            // costs, with threats, up to 2^24 and past it, and beside a
            // negative operand, which the x87 still takes.
            (0.0f32.to_bits(), 0, 0, 1),
            ((-0.0f32).to_bits(), 0, 0, 1),
            (0.0f32.to_bits(), 1, 0, 1),
            (0.001f32.to_bits(), 1, 0, 1),
            (2.003f32.to_bits(), 0, 0, 1),
            (12.006f32.to_bits(), 1, 0, 1),
            (1.001f32.to_bits(), 1, 17, 1),
            (8_388_607.5f32.to_bits(), 1, 0, 1),
            (16_777_215.0f32.to_bits(), 0, 0, 1),
            (16_777_215.0f32.to_bits(), 1, 0, 1),
            (16_777_215.0f32.to_bits(), 1, (1 << 24) - 1, 1),
            (1u32, 0, 0, 1),
            (0x007f_ffffu32, 1, 3, 1),
            (10.0f32.to_bits(), 1, i32::MAX, 1),
            (10.0f32.to_bits(), 1, -3, 1),
            ((-1.5f32).to_bits(), 1, 0, 1),
        ];
        for (cost_bits, base, threat, flag) in cases {
            let cost = NativeF32Bits::from_bits(cost_bits);
            let actual = precheck_edge_cost(cost, base, threat, flag);
            let mut expected = X87Chop53::add(
                X87Chop53::load_i32(base),
                X87Chop53::load_f32(cost).unwrap(),
            );
            expected = X87Chop53::add(expected, X87Chop53::load_i32(threat));
            if flag != 0 {
                expected = X87Chop53::add(
                    expected,
                    X87Chop53::load_f64(NativeF64Bits::from_bits(0x3f50_624d_d2f1_a9fc)).unwrap(),
                );
            }
            let expected = X87Chop53::store_f32(expected).unwrap();
            assert_eq!(
                actual, expected,
                "cost={cost_bits:#x} base={base} threat={threat} flag={flag}"
            );
        }
    }

    /// The host's sums store what the x87 stores for hops of every kind:
    /// costs from every binade below 2^24, whole costs and the sums of
    /// thousandths flagged hops leave, with and without a base, threats
    /// small, large and negative, flagged or not.
    #[test]
    fn precheck_edge_cost_matches_x87_across_random_hops() {
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        for _ in 0..100_000 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let low = state as u32;
            let cost_bits = match state >> 32 & 3 {
                // 0x4B80_0000 is 2^24's binary32 bits.
                0 => low % 0x4B80_0000,
                1 => ((low >> 8) as f32).to_bits(),
                2 => ((low % 1_000_000) as f32 * 0.001).to_bits(),
                _ => 0,
            };
            let base = (state >> 34 & 1) as i32;
            let threat = match state >> 35 & 3 {
                0 => 0,
                1 => (state >> 40 & 0xFF) as i32,
                2 => (state >> 40 & 0xFF_FFFF) as i32,
                _ => (state >> 32) as i32,
            };
            let flag = (state >> 37 & 1) as u8;
            let cost = NativeF32Bits::from_bits(cost_bits);
            assert_eq!(
                precheck_edge_cost(cost, base, threat, flag),
                precheck_edge_cost_x87(cost, base, threat, flag),
                "cost={cost_bits:#x} base={base} threat={threat} flag={flag}"
            );
        }
    }

    /// A level search's route and pops.
    type LevelSearch = (Vec<ZoneId>, Vec<(usize, ZoneId, u32, u32)>);

    /// A level search as native runs it, nothing taken out of turn: every
    /// popped record is expanded, each gate is read for each edge and each
    /// hop is summed on the emulated x87. Its route and pops, and how many
    /// of the popped records a cheaper one of their zone had already left
    /// behind.
    fn native_level_search(
        graph: &ZoneLevelGraph,
        level: usize,
        start: ZoneId,
        goal: ZoneId,
        movement_zone: MovementZone,
        parent_marked: Option<&MarkedZones>,
        exclusions: &ZonePrecheckExclusions,
    ) -> (Option<LevelSearch>, usize) {
        if graph.record(start).is_none() || graph.record(goal).is_none() {
            return (None, 0);
        }
        if start == goal {
            return (Some((vec![start], Vec::new())), 0);
        }
        let less = |a: &(usize, u32), b: &(usize, u32)| f32::from_bits(a.1) < f32::from_bits(b.1);
        let mut best = vec![f32::INFINITY; graph.zone_count() as usize + 1];
        // Each record's predecessor, zone and depth.
        let mut records: Vec<(Option<usize>, ZoneId, u32)> = vec![(None, start, 0)];
        let mut heap = NativeHeap::new(PRECHECK_HEAP_SIZE);
        best[start as usize] = 0.0;
        heap.push((0, 0), less);
        let mut pops = Vec::new();
        let mut stale = 0;
        while let Some((index, cost)) = heap.pop(less) {
            let (_, zone, depth) = records[index];
            pops.push((level, zone, cost, depth));
            stale += usize::from(f32::from_bits(cost) > best[zone as usize]);
            if zone == goal {
                let mut route = Vec::new();
                let mut at = Some(index);
                while let Some(record) = at {
                    route.push(records[record].1);
                    at = records[record].0;
                }
                route.reverse();
                return (Some((route, pops)), stale);
            }
            let parent_cost = NativeF32Bits::from_bits(cost);
            for edge in graph.edges(zone) {
                let neighbor = edge.neighbor;
                // No record answers past the level's zones.
                let Some(record) = graph.record(neighbor) else {
                    continue;
                };
                let outside_corridor = record.zone_type != 1
                    && parent_marked.is_some_and(|marked| !marked.contains(&record.parent));
                let passable = passability::is_passable_for_zone(record.zone_type, movement_zone);
                let key = ZoneEdgeKey::new(zone, neighbor);
                let excluded = key.is_some_and(|key| exclusions.lookup[level].contains(&key));
                if outside_corridor || !passable || excluded {
                    continue;
                }
                let base = ZONE_BASE_COSTS[usize::from(record.zone_type)];
                let hop = precheck_edge_cost_x87(parent_cost, base, 0, edge.flag);
                let hop = f32::from_bits(hop.bits());
                if hop >= best[neighbor as usize] {
                    continue;
                }
                best[neighbor as usize] = hop;
                records.push((Some(index), neighbor, depth + 1));
                heap.push((records.len() - 1, hop.to_bits()), less);
            }
        }
        (None, stale)
    }

    /// On random level graphs, with flagged edges, free, closed and missing
    /// zones, corridors and exclusions, a level search pops the records and
    /// finds the route the native loop does, though it passes over the
    /// records a cheaper one of their zone has left behind.
    #[test]
    fn a_level_search_pops_and_routes_as_the_native_loop_does() {
        let mut state = 0x2545_F491_4F6C_DD1D_u64;
        let mut next = |bound: u32| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 32) as u32 % bound
        };
        let mut scratch = PrecheckScratch::default();
        let mut stale_pops = 0;
        for trial in 0..300 {
            let zone_count = 8 + next(120);
            let mut graph = ZoneLevelGraph::new(zone_count);
            for zone in 1..=zone_count {
                if next(24) == 0 {
                    continue;
                }
                // Mostly ground; crushable zones cost nothing to enter.
                let zone_type = [0, 0, 0, 1, 1, 3, 5][next(7) as usize];
                graph.set_record(ZoneRecord::new(zone, 1 + next(6), zone_type));
            }
            for zone in 1..=zone_count {
                for _ in 0..1 + next(4) {
                    // Now and then an edge past the level's zones or to
                    // the Outside sentinel.
                    let neighbor = match next(16) {
                        0 => zone_count + 1 + next(3),
                        1 => 0,
                        _ => 1 + next(zone_count),
                    };
                    let flag = u8::from(next(3) == 0);
                    graph.push_edge(zone, ZoneEdgeRecord::new(neighbor, flag));
                    graph.push_edge(neighbor, ZoneEdgeRecord::new(zone, flag));
                }
            }
            let level = next(3) as usize;
            let movement_zone = [
                MovementZone::Normal,
                MovementZone::Crusher,
                MovementZone::AmphibiousDestroyer,
            ][next(3) as usize];
            let parent_marked = if next(3) == 0 {
                let mut parents = Vec::new();
                for parent in 1..=6 {
                    if next(4) != 0 {
                        parents.push(parent);
                    }
                }
                Some(parents.into_iter().collect::<MarkedZones>())
            } else {
                None
            };
            let mut exclusions = ZonePrecheckExclusions::default();
            for _ in 0..next(4) {
                exclusions.insert(level, 1 + next(zone_count), 1 + next(zone_count));
            }
            // Another level's exclusions change nothing here.
            let other_level = (level + 1) % ZONE_PRECHECK_LEVELS;
            exclusions.insert(other_level, 1 + next(zone_count), 1 + next(zone_count));
            let (start, goal) = (1 + next(zone_count), 1 + next(zone_count));

            let (expected, stale) = native_level_search(
                &graph,
                level,
                start,
                goal,
                movement_zone,
                parent_marked.as_ref(),
                &exclusions,
            );
            stale_pops += stale;
            let found = search_precheck_level_in(
                &mut scratch,
                &graph,
                level,
                start,
                goal,
                movement_zone,
                parent_marked.as_ref(),
                &exclusions,
                None,
            )
            .unwrap();
            assert_eq!(
                found.map(|result| (result.path, result.pops)),
                expected,
                "trial {trial}"
            );
        }
        assert!(stale_pops > 0, "no search popped a record to pass over");
    }

    /// Once a full heap has dropped an insert, a zone's costlier record is
    /// expanded like any other: the cheaper record it would be passed over
    /// for may be the one dropped.
    #[test]
    fn after_a_dropped_insert_a_costlier_record_is_still_expanded() {
        // Start 1 reaches zone 2 over a flagged edge, at 1.001, before it
        // fills the heap: free crushable zone 5 at 0, then the fillers at
        // 0.001, the last of which are dropped. Zone 5 offers zone 2 at 1
        // while the heap is full again, and only zone 2 leads on to the
        // goal, 3.
        let fillers = PRECHECK_HEAP_SIZE as ZoneId;
        let zone_count = 5 + fillers;
        let mut graph = ZoneLevelGraph::new(zone_count);
        for zone in 1..=3 {
            graph.set_record(ZoneRecord::new(zone, 1, 0));
        }
        for zone in 4..=zone_count {
            graph.set_record(ZoneRecord::new(zone, 1, 1));
        }
        graph.push_edge(1, ZoneEdgeRecord::new(2, 1));
        graph.push_edge(1, ZoneEdgeRecord::new(5, 0));
        for filler in 6..=zone_count {
            graph.push_edge(1, ZoneEdgeRecord::new(filler, 1));
        }
        graph.push_edge(5, ZoneEdgeRecord::new(4, 0));
        graph.push_edge(5, ZoneEdgeRecord::new(2, 0));
        graph.push_edge(2, ZoneEdgeRecord::new(3, 0));
        let exclusions = ZonePrecheckExclusions::default();

        let (expected, stale) =
            native_level_search(&graph, 0, 1, 3, MovementZone::Crusher, None, &exclusions);
        assert_eq!(stale, 1, "zone 2's first record is left behind");
        let found = search_precheck_level_in(
            &mut PrecheckScratch::default(),
            &graph,
            0,
            1,
            3,
            MovementZone::Crusher,
            None,
            &exclusions,
            None,
        )
        .unwrap()
        .expect("zone 2's first record leads on to the goal");
        assert_eq!(found.path, [1, 2, 3]);
        assert_eq!(Some((found.path, found.pops)), expected);
    }

    #[test]
    fn threat_precheck_memo_active_threshold_reuse_and_exclusions() {
        assert!(!is_active_threat_coefficient(NativeF64Bits::POSITIVE_ZERO));
        assert!(!is_active_threat_coefficient(ACTIVE_THREAT_THRESHOLD));
        assert!(is_active_threat_coefficient(NativeF64Bits::from_bits(
            ACTIVE_THREAT_THRESHOLD.bits() + 1
        )));
        assert!(!is_active_threat_coefficient(NativeF64Bits::from_bits(
            (-1.0f64).to_bits()
        )));
        assert!(!is_active_threat_coefficient(NativeF64Bits::from_bits(
            f64::NAN.to_bits()
        )));
        assert!(!is_active_threat_coefficient(NativeF64Bits::from_bits(
            f64::INFINITY.to_bits()
        )));

        let mut hierarchy = fixture_hierarchy();
        for level in hierarchy.levels_mut().iter_mut() {
            for rec in level.records.iter_mut().flatten() {
                if rec.zone_id != ZONE_INVALID {
                    rec.native_threat_index = Some(rec.zone_id as i32);
                }
            }
        }
        hierarchy.levels_mut()[0].push_edge(3, ZoneEdgeRecord::new(5, 0));
        hierarchy.levels_mut()[0].push_edge(5, ZoneEdgeRecord::new(3, 0));
        let lookup = |zone: i32| Ok(if zone == 3 { 500 } else { 0 });
        let active = || ZonePrecheckThreat {
            coefficient: NativeF64Bits::ONE,
            padded_lookup: &lookup,
        };
        let inactive = || ZonePrecheckThreat {
            coefficient: NativeF64Bits::POSITIVE_ZERO,
            padded_lookup: &lookup,
        };

        // Inactive threat uses `hierarchy.memo` and leaves `ThreatPrecheckMemo` empty.
        let memo = ThreatPrecheckMemo::default();
        let unmemoized_inactive = zone_precheck_flat(
            &hierarchy,
            1,
            6,
            MovementZone::Normal,
            &ZonePrecheckExclusions::default(),
            Some(inactive()),
        )
        .unwrap();
        let memoized_inactive = zone_precheck_flat_with_memo(
            &hierarchy,
            1,
            6,
            MovementZone::Normal,
            &ZonePrecheckExclusions::default(),
            Some(inactive()),
            Some(&memo),
        )
        .unwrap();
        assert_eq!(memoized_inactive, unmemoized_inactive);
        assert_eq!(memo.answers.len(), 0);

        // Active threat populates `ThreatPrecheckMemo` and reuses answers across calls.
        let unmemoized_active = zone_precheck_flat(
            &hierarchy,
            1,
            6,
            MovementZone::Normal,
            &ZonePrecheckExclusions::default(),
            Some(active()),
        )
        .unwrap();
        let first_active = zone_precheck_flat_with_memo(
            &hierarchy,
            1,
            6,
            MovementZone::Normal,
            &ZonePrecheckExclusions::default(),
            Some(active()),
            Some(&memo),
        )
        .unwrap();
        let second_active = zone_precheck_flat_with_memo(
            &hierarchy,
            1,
            6,
            MovementZone::Normal,
            &ZonePrecheckExclusions::default(),
            Some(active()),
            Some(&memo),
        )
        .unwrap();
        assert_eq!(first_active, unmemoized_active);
        assert_eq!(second_active, unmemoized_active);
        assert!(memo.answers.len() > 0);

        // Non-empty exclusions bypass the memo and reflect the excluded edge.
        let mut exclusions = ZonePrecheckExclusions::default();
        exclusions.insert(0, 3, 5);
        let excluded_expected = zone_precheck_flat(
            &hierarchy,
            1,
            6,
            MovementZone::Normal,
            &exclusions,
            Some(active()),
        )
        .unwrap();
        let excluded_with_memo = zone_precheck_flat_with_memo(
            &hierarchy,
            1,
            6,
            MovementZone::Normal,
            &exclusions,
            Some(active()),
            Some(&memo),
        )
        .unwrap();
        assert_eq!(excluded_with_memo, excluded_expected);
        assert_ne!(excluded_with_memo, first_active);
    }
}
