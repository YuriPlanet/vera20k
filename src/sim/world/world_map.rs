//! The map: MapClass's cells and the state it keeps beside them, which the
//! world holds as one owner ([`WorldMap`]).

use std::sync::Arc;

use crate::map::resolved_terrain::{
    RealCellBridgeFlags0x1180, ResolvedTerrainGrid, SharedCellDummy,
};
use crate::sim::bridge_state::BridgeRuntimeState;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;

/// The map's state: the terrain and navigation grids, the per-cell overlay,
/// smudge and bridge state, the scenario crates and the cursors MapClass
/// walks its cells with. Field paths are `Simulation.map.*`. The fields keep the
/// order they had on the world, so a save writes the same bytes.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct WorldMap {
    /// Retained native navigation base plane/raw movement rows plus the live
    /// derived hierarchy. ZoneGrid saves only its own retained base state;
    /// LoadContent67E8CD rebuilds hierarchy after bound Cell/object restoration.
    pub(crate) zone_grid: Option<ZoneGrid>,
    /// Canonical dynamic navigation projection. Every reader reads it at its
    /// point of use; a republish replaces the `Arc` without mutating readers'
    /// shared copies.
    #[serde(skip)]
    pub(crate) path_grid: Option<Arc<PathGrid>>,
    /// The marked-structure movement cells last published into `path_grid`.
    #[serde(skip)]
    pub(crate) structure_navigation_cells: super::sim_navigation_rebuild::StructureNavigationCells,
    #[serde(skip)]
    pub(crate) resolved_terrain: Option<ResolvedTerrainGrid>,
    /// Process-global MapClass fallback CellClass identity. Native owns this at
    /// `0x00ABDC50`, outside Scenario serialization; live in-scenario loads
    /// retain the current handle and rebuilt terrain is rebound to it.
    #[serde(skip, default)]
    pub(crate) shared_cell_dummy: SharedCellDummy,
    /// Shared Map+11C/+120 traversal for synchronous RevealZone578850/578710.
    /// Nested discovery actions overwrite this same cursor; never restore an
    /// outer cursor. Every exposed traversal resets before consuming it, and
    /// no action stack survives a save, so this private scratch is not saved
    /// or hashed. Terrain/query/input clones do not share its mutable state.
    #[serde(skip)]
    pub(super) native_local_cell_cursor:
        Option<crate::map::resolved_terrain::NativeLocalCellCursor>,
    /// The shared allocated-cell Reset/Next cursor (`0x00578350` /
    /// `0x00578290`): each walk over the allocated cells
    /// (`allocated_map_cells`) steps it, a cell's work may move it, and a
    /// nested walk overwrites it. Scratch, not saved or hashed.
    #[serde(skip)]
    pub(crate) native_allocated_cell_cursor:
        Option<crate::map::resolved_terrain::NativeAllocatedCellCursor>,
    /// Serialized value authority for allocated real CellClass bridge bits.
    /// The derived terrain grid is skipped; load installs its pristine map
    /// template and then writes these saved values directly back onto real
    /// cells. This is value state, never a setter/replay log.
    #[serde(default)]
    pub(crate) real_cell_bridge_flags_0x1180: RealCellBridgeFlags0x1180,
    /// Exact value projection of runtime isometric-tile replacement. The
    /// parsed terrain grid is derived/skipped and receives these values before
    /// overlay/bridge/navigation reconstruction on restore.
    #[serde(default)]
    pub(crate) dynamic_terrain_cells: crate::map::resolved_terrain::DynamicTerrainCells,
    /// Firestorm 2.0 MapClass+0x14C, the cracked ice waiting to freeze over
    /// (`ice`, docs/en/ts-ice.md). Empty unless the map runs ice.
    #[serde(default)]
    pub(super) ice_cracks: Vec<super::ice::CrackedIce>,
    /// Timed charges fixed to the ice, in planting order.
    #[serde(default)]
    pub(super) ice_charges: super::ice::IceCharges,
    /// The second step of the last terrain dent, Firestorm's one pending
    /// slot (`terrain_deformation`). Only terrain deformation fills it.
    pub(super) terrain_dent: Option<super::terrain_deformation::PendingTerrainDent>,
    pub(crate) bridge_state: Option<BridgeRuntimeState>,
    /// Resident Map+D4 ordered collapse coordinates. Independent of optional
    /// geometry so even standalone fallout/save retains its native publication.
    /// The bridge damage controller owns its mutations and synchronous drain.
    pub(crate) pending_bridge_collapses: super::bridge_orchestrator::PendingBridgeCells,
    /// Per-cell mutable overlay state (ore density, wall damage, bridge frames).
    /// Seeded from map [OverlayPack] at init, mutated during gameplay.
    pub(crate) overlay_grid: Option<crate::sim::overlay_grid::OverlayGrid>,
    /// Persistent MapClass scenario-crate slots, including accepted ghosts and
    /// their native timer words. This is authoritative save/hash state.
    pub(crate) crate_authority: crate::sim::crates::CrateAuthority,
    /// Per-cell smudge state (craters, scorches). Seeded from map [Smudge]
    /// entries at init, mutated by combat death-handling at runtime.
    pub(crate) smudge_grid: Option<crate::sim::smudge_grid::SmudgeGrid>,
}

/// Keep allocation identities between pictures, independently of navigation.
#[derive(Default)]
pub(super) struct PictureGrids {
    terrain: Option<ResolvedTerrainGrid>,
    overlays: Option<crate::sim::overlay_grid::OverlayGrid>,
    smudges: Option<crate::sim::smudge_grid::SmudgeGrid>,
}

impl WorldMap {
    pub(super) fn take_picture_grids(&mut self) -> PictureGrids {
        PictureGrids {
            terrain: self.resolved_terrain.take(),
            overlays: self.overlay_grid.take(),
            smudges: self.smudge_grid.take(),
        }
    }

    pub(super) fn presentation_copy(
        &mut self,
        mut grids: PictureGrids,
        dummy: SharedCellDummy,
    ) -> Self {
        fn update<T: Clone>(
            live: &mut Option<T>,
            view: &mut Option<T>,
            sync: impl FnOnce(&mut T, &mut T),
        ) {
            match live {
                Some(live) => sync(live, view.get_or_insert_with(|| live.clone())),
                None => *view = None,
            }
        }
        crate::sim::parallel::alongside(
            || {
                update(
                    &mut self.resolved_terrain,
                    &mut grids.terrain,
                    ResolvedTerrainGrid::sync_into,
                )
            },
            || {
                update(&mut self.overlay_grid, &mut grids.overlays, |grid, to| {
                    grid.sync_into(to)
                });
                update(&mut self.smudge_grid, &mut grids.smudges, |grid, to| {
                    grid.sync_into(to)
                });
            },
        );
        Self {
            zone_grid: None,
            path_grid: None,
            structure_navigation_cells: Default::default(),
            resolved_terrain: grids.terrain,
            shared_cell_dummy: dummy,
            native_local_cell_cursor: self.native_local_cell_cursor.clone(),
            native_allocated_cell_cursor: self.native_allocated_cell_cursor.clone(),
            real_cell_bridge_flags_0x1180: self.real_cell_bridge_flags_0x1180.clone(),
            dynamic_terrain_cells: self.dynamic_terrain_cells.clone(),
            ice_cracks: self.ice_cracks.clone(),
            ice_charges: self.ice_charges.clone(),
            terrain_dent: self.terrain_dent.clone(),
            bridge_state: self.bridge_state.clone(),
            pending_bridge_collapses: self.pending_bridge_collapses.clone(),
            overlay_grid: grids.overlays,
            crate_authority: self.crate_authority.clone(),
            smudge_grid: grids.smudges,
        }
    }
}

impl WorldMap {
    /// The resolved terrain grid, once a scenario bound one.
    pub fn resolved_terrain(&self) -> Option<&ResolvedTerrainGrid> {
        self.resolved_terrain.as_ref()
    }

    /// The live overlay grid, once a scenario bound one.
    pub fn overlay_grid(&self) -> Option<&crate::sim::overlay_grid::OverlayGrid> {
        self.overlay_grid.as_ref()
    }

    /// A world's map before a scenario binds one.
    pub(super) fn new() -> Self {
        Self {
            zone_grid: None,
            path_grid: None,
            structure_navigation_cells: Default::default(),
            resolved_terrain: None,
            shared_cell_dummy: SharedCellDummy::fresh(),
            native_local_cell_cursor: None,
            native_allocated_cell_cursor: None,
            real_cell_bridge_flags_0x1180: RealCellBridgeFlags0x1180::default(),
            dynamic_terrain_cells: Default::default(),
            ice_cracks: Vec::new(),
            ice_charges: Default::default(),
            terrain_dent: None,
            bridge_state: None,
            pending_bridge_collapses: Default::default(),
            overlay_grid: None,
            crate_authority: crate::sim::crates::CrateAuthority::default(),
            smudge_grid: None,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn ice_cracks_for_test(&self) -> &[super::ice::CrackedIce] {
        &self.ice_cracks
    }
}
