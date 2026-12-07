//! The map: MapClass's cells and the state it keeps beside them, which the
//! world holds as one owner ([`WorldMap`]).

use std::sync::Arc;

use crate::map::resolved_terrain::{
    RealCellBridgeFlags0x1180, ResolvedTerrainGrid, SharedCellDummy,
};
use crate::sim::bridge_state::BridgeRuntimeState;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::util::forked::Forked;

/// The map's state: the terrain and navigation grids, the per-cell overlay,
/// smudge and bridge state, the scenario crates and the cursors MapClass
/// walks its cells with. Field paths are `Simulation.map.*`; each field is a
/// [`Forked`] value, like the world's own (`fork.rs`). The fields keep the
/// order they had on the world, so a save writes the same bytes.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct WorldMap {
    /// Retained native navigation base plane/raw movement rows plus the live
    /// derived hierarchy. ZoneGrid saves only its own retained base state;
    /// LoadContent67E8CD rebuilds hierarchy after bound Cell/object restoration.
    pub(crate) zone_grid: Forked<Option<ZoneGrid>>,
    /// Canonical dynamic navigation projection. Every reader reads it at its
    /// point of use; a republish replaces the `Arc` without mutating readers'
    /// shared copies.
    #[serde(skip)]
    pub(crate) path_grid: Forked<Option<Arc<PathGrid>>>,
    /// The marked-structure movement cells last published into `path_grid`.
    #[serde(skip)]
    pub(crate) structure_navigation_cells:
        Forked<super::sim_navigation_rebuild::StructureNavigationCells>,
    #[serde(skip)]
    pub(crate) resolved_terrain: Forked<Option<ResolvedTerrainGrid>>,
    /// Process-global MapClass fallback CellClass identity. Native owns this at
    /// `0x00ABDC50`, outside Scenario serialization; live in-scenario loads
    /// retain the current handle and rebuilt terrain is rebound to it.
    #[serde(skip, default)]
    pub(crate) shared_cell_dummy: Forked<SharedCellDummy>,
    /// Shared Map+11C/+120 traversal for synchronous RevealZone578850/578710.
    /// Nested discovery actions overwrite this same cursor; never restore an
    /// outer cursor. Every exposed traversal resets before consuming it, and
    /// no action stack survives a save, so this private scratch is not saved
    /// or hashed. Terrain/query/input clones do not share its mutable state.
    #[serde(skip)]
    pub(super) native_local_cell_cursor:
        Forked<Option<crate::map::resolved_terrain::NativeLocalCellCursor>>,
    /// The shared allocated-cell Reset/Next cursor (`0x00578350` /
    /// `0x00578290`): each walk over the allocated cells
    /// (`allocated_map_cells`) steps it, a cell's work may move it, and a
    /// nested walk overwrites it. Scratch, not saved or hashed.
    #[serde(skip)]
    pub(in crate::sim) native_allocated_cell_cursor:
        Forked<Option<crate::map::resolved_terrain::NativeAllocatedCellCursor>>,
    /// Serialized value authority for allocated real CellClass bridge bits.
    /// The derived terrain grid is skipped; load installs its pristine map
    /// template and then writes these saved values directly back onto real
    /// cells. This is value state, never a setter/replay log.
    #[serde(default)]
    pub(crate) real_cell_bridge_flags_0x1180: Forked<RealCellBridgeFlags0x1180>,
    /// Exact value projection of runtime isometric-tile replacement. The
    /// parsed terrain grid is derived/skipped and receives these values before
    /// overlay/bridge/navigation reconstruction on restore.
    #[serde(default)]
    pub(crate) dynamic_terrain_cells: Forked<crate::map::resolved_terrain::DynamicTerrainCells>,
    /// Firestorm 2.0 MapClass+0x14C, the cracked ice waiting to freeze over
    /// (`ice`, docs/en/ts-ice.md). Empty unless the map runs ice.
    #[serde(default)]
    pub(super) ice_cracks: Forked<Vec<super::ice::CrackedIce>>,
    /// The second step of the last terrain dent, Firestorm's one pending
    /// slot (`terrain_deformation`). Only terrain deformation fills it.
    pub(super) terrain_dent: Forked<Option<super::terrain_deformation::PendingTerrainDent>>,
    pub(crate) bridge_state: Forked<Option<BridgeRuntimeState>>,
    /// Resident Map+D4 ordered collapse coordinates. Independent of optional
    /// geometry so even standalone fallout/save retains its native publication.
    /// The bridge damage controller owns its mutations and synchronous drain.
    pub(super) pending_bridge_collapses: Forked<super::bridge_orchestrator::PendingBridgeCells>,
    /// Per-cell mutable overlay state (ore density, wall damage, bridge frames).
    /// Seeded from map [OverlayPack] at init, mutated during gameplay.
    pub(crate) overlay_grid: Forked<Option<crate::sim::overlay_grid::OverlayGrid>>,
    /// Persistent MapClass scenario-crate slots, including accepted ghosts and
    /// their native timer words. This is authoritative save/hash state.
    pub(crate) crate_authority: Forked<crate::sim::crates::CrateAuthority>,
    /// Per-cell smudge state (craters, scorches). Seeded from map [Smudge]
    /// entries at init, mutated by combat death-handling at runtime.
    pub(crate) smudge_grid: Forked<Option<crate::sim::smudge_grid::SmudgeGrid>>,
}

impl WorldMap {
    /// A world's map before a scenario binds one.
    pub(super) fn new() -> Self {
        Self {
            zone_grid: Forked::new(None),
            path_grid: Forked::new(None),
            structure_navigation_cells: Forked::new(Default::default()),
            resolved_terrain: Forked::new(None),
            shared_cell_dummy: Forked::new(SharedCellDummy::fresh()),
            native_local_cell_cursor: Forked::new(None),
            native_allocated_cell_cursor: Forked::new(None),
            real_cell_bridge_flags_0x1180: Forked::new(RealCellBridgeFlags0x1180::default()),
            dynamic_terrain_cells: Default::default(),
            ice_cracks: Forked::new(Vec::new()),
            terrain_dent: Forked::new(None),
            bridge_state: Forked::new(None),
            pending_bridge_collapses: Default::default(),
            overlay_grid: Forked::new(None),
            crate_authority: Forked::new(crate::sim::crates::CrateAuthority::default()),
            smudge_grid: Forked::new(None),
        }
    }
}

super::fork::fork_helpers! {
    WorldMap, "map.":
    zone_grid,
    path_grid,
    structure_navigation_cells,
    resolved_terrain,
    shared_cell_dummy,
    native_local_cell_cursor,
    native_allocated_cell_cursor,
    real_cell_bridge_flags_0x1180,
    dynamic_terrain_cells,
    ice_cracks,
    terrain_dent,
    bridge_state,
    pending_bridge_collapses,
    overlay_grid,
    crate_authority,
    smudge_grid,
}
