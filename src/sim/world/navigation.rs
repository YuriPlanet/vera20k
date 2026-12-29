//! Navigation cache rebuilds read one explicit live map and bridge view.
//!
//! The cache borrows never move gameplay authority out of Simulation. Resident
//! world rebuilds and synchronous receiver rebuilds share the same policy.

use std::collections::BTreeSet;
use std::sync::Arc;

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};
use crate::rules::ruleset::RuleSet;
use crate::sim::bridge_state::BridgeRuntimeState;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::StringInterner;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;

/// The cells one marked structure blocks for movement: its base foundation
/// with the bib edge relaxed. Every structure-presence reader uses this rule.
///
/// Native: Techno enter/exit (0x005683C0 / 0x005687F0) call CellClass
/// AddContent/RemoveContent (0x0047E8A0 / 0x0047EA90), which mark/clear
/// occupation; see docs/research/bridges/02-cell-state-layering-zones/
/// BRIDGE_OCCUPANCY_OBJECT_LISTS_GHIDRA_REPORT.md. Held factory objects and
/// retained attached upgrades have no independent marked footprint. A dying
/// structure still blocks until the lifecycle owner unmarks it.
fn marked_structure_movement_cells<'a>(
    entity: &'a GameEntity,
    status: crate::sim::entity_store::HotStatus,
    interner: &StringInterner,
    rules: &'a RuleSet,
) -> impl Iterator<Item = (u16, u16)> + 'a {
    let marked = entity.category().is_structure() && status.cell_marked();
    marked
        .then(|| {
            let object_type = interner.object_type(entity.type_ref(), rules);
            let foundation = object_type
                .map(|object| &object.foundation)
                .unwrap_or_else(|| entity.seldom.type_facts.foundation());
            let has_bib = object_type.is_some_and(|object| object.bib);
            crate::sim::production::building_movement_blocking_cells(
                (entity.position.rx(), entity.position.ry()),
                foundation,
                has_bib,
            )
        })
        .into_iter()
        .flatten()
}

/// The real cells blocked by marked structures. MapClass::Place_Down
/// (0x0056846B) and Pick_Up (0x005688AD) resolve each foundation offset
/// through the map's cell array and skip missing slots.
pub(super) fn structure_movement_cells<'a>(
    entities: &'a EntityStore,
    interner: &'a StringInterner,
    rules: &'a RuleSet,
    terrain: &'a ResolvedTerrainGrid,
) -> impl Iterator<Item = (u16, u16)> + 'a {
    entities
        .values_of_category_with_status(EntityCategory::Structure)
        .flat_map(move |(entity, status)| {
            marked_structure_movement_cells(entity, status, interner, rules)
        })
        .filter_map(move |coord| terrain.allocated_cell_coord(coord))
}

/// The requested cells a marked structure blocks, from one structure scan.
pub(super) fn structure_blocked_among(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    terrain: Option<&ResolvedTerrainGrid>,
    cells: &[(u16, u16)],
) -> BTreeSet<(u16, u16)> {
    let Some(terrain) = terrain else {
        return BTreeSet::new();
    };
    let requested: BTreeSet<_> = cells
        .iter()
        .filter_map(|&coord| terrain.allocated_cell_coord(coord))
        .collect();
    if requested.is_empty() {
        return requested;
    }
    structure_movement_cells(entities, interner, rules, terrain)
        .filter(|cell| requested.contains(cell))
        .collect()
}

/// Publish the movement view of one cell after its terrain or bridge flags change.
/// The zone owners handle their own connectivity updates.
pub(super) fn publish_current_path_cell(
    path: &mut Option<Arc<PathGrid>>,
    terrain: &ResolvedTerrainGrid,
    overlays: Option<&OverlayGrid>,
    cell: &ResolvedTerrainCell,
    structure_blocked: bool,
) -> Result<(), String> {
    let Some(path) = path else {
        return Ok(());
    };
    if path.width() != terrain.width() || path.height() != terrain.height() {
        return Err("path dimensions differ from terrain".into());
    }
    if !path.resolved_cell_is_current(cell, overlays, structure_blocked)
        && !Arc::make_mut(path).refresh_resolved_cell(cell, overlays, structure_blocked)
    {
        return Err("current path cell could not be published".into());
    }
    Ok(())
}

/// The world's zone and path caches are its fields as they are
/// (`util::forked`), so a publication that finds a cell current only reads
/// them.
pub(super) struct NavigationCaches<'a> {
    pub(super) zones: &'a mut Option<ZoneGrid>,
    pub(super) path: &'a mut Option<Arc<PathGrid>>,
    /// The live overlay surface the path projection reads for bridge sprites.
    pub(super) overlays: Option<&'a OverlayGrid>,
    /// Current operation's world bounds; this borrowed view is never retained.
    pub(super) playfield_bounds: Option<crate::map::playfield::PlayfieldBounds>,
}

#[derive(Clone,Copy,Debug)]
pub(super) struct RegionalRecalcReport{
    pub plan:crate::sim::world::spatial_compute::PlanReport,
    pub path:Option<crate::sim::pathfinding::RegionalPathPublication>,
    pub zone:Option<crate::sim::pathfinding::zone_map::RegionalZonePublication>,
}

impl NavigationCaches<'_> {
    /// Publish one real Recalc receiver with its marked-structure presence.
    pub(super) fn publish_recalculated_cell_with_presence(
        &mut self,
        terrain: &ResolvedTerrainGrid,
        coord: (u16, u16),
        structure_blocked: bool,
    ) -> Result<(), String> {
        let cell = terrain
            .cell(coord.0, coord.1)
            .ok_or("Recalc cell is outside terrain")?;
        // Only a changed cell rewrites the grid, and only it takes the grid
        // for writing.
        self.refresh_recalculated_zone(terrain, coord);
        publish_current_path_cell(self.path, terrain, self.overlays, cell, structure_blocked)
    }

    fn refresh_recalculated_zone(&mut self, terrain: &ResolvedTerrainGrid, coord: (u16, u16)) {
        if self.zones.as_ref().is_some_and(|zones|
            !zones.base_cell_attributes_current(terrain, coord.0, coord.1))
            && let Some(zones) = self.zones.as_mut()
        {
            zones.refresh_base_cell_attributes_at(terrain, coord.0, coord.1);
        }
    }

    /// Recalc batch with no intervening callbacks or navigation consumers.
    /// Prepare from the same immutable terrain/overlay view and preserve
    /// original receiver order on BOTH zone and path owners. No zone repair
    /// or bridge recursion belongs in this detached calculation.
    #[cfg(any(test,feature="test-support"))]
    pub(super) fn publish_regional_recalc_batch(
        &mut self,
        terrain: &ResolvedTerrainGrid,
        coords: &[(u16, u16)],
        blocked: &BTreeSet<(u16, u16)>,
        config: (u16, bool),
    ) -> Option<crate::sim::world::spatial_compute::PlanReport> {
        self.publish_regional_recalc_with_cohorts(terrain,coords,blocked,config,
            &crate::sim::entity_store::RegionalCohortSchedule::default()).map(|report|report.plan)
    }

    pub(super) fn publish_regional_recalc_with_cohorts(
        &mut self,terrain:&ResolvedTerrainGrid,coords:&[(u16,u16)],
        blocked:&BTreeSet<(u16,u16)>,config:(u16,bool),
        cohorts:&crate::sim::entity_store::RegionalCohortSchedule,
    )->Option<RegionalRecalcReport>{
        use crate::sim::world::spatial_compute::{ComputeConfig,ComputeMode,plan_with_cohorts};
        let (tile,parallel)=config;
        // Single native receiver visits and very small batches stay local.
        if coords.len() < 32 || !(8..=512).contains(&tile) {
            return None;
        }
        let path = self.path.as_deref()?;
        if (path.width(), path.height()) != (terrain.width(), terrain.height()) {
            return None;
        }
        let cells: Vec<_> = coords.iter().map(|&(x, y)| terrain.cell(x, y))
            .collect::<Option<_>>()?;
        // The receivers were already mapped by allocated_cell_coord.
        // Do not authorize a dense alias or an out-of-bounds path store.
        if !cells.iter().zip(coords).all(|(cell, &coord)|
            (cell.rx, cell.ry) == coord && cell.rx < path.width() && cell.ry < path.height())
        {
            return None;
        }
        let first = (coords[0].0 / tile, coords[0].1 / tile);
        if coords.iter().all(|&(x, y)| (x / tile, y / tile) == first) {
            return None;
        }
        let overlays = self.overlays;
        let (projected, report) = plan_with_cohorts(
            ComputeConfig { mode: if parallel { ComputeMode::Parallel } else { ComputeMode::Serial }, tile_side: tile },
            cohorts,cells.len(),
            |i| Some((coords[i].0 / tile, coords[i].1 / tile)),
            || (),
            |_, i| (PathGrid::project_resolved_cell(cells[i], overlays, blocked.contains(&coords[i])),
                ZoneGrid::project_base_attributes(terrain,coords[i]).expect("validated real Cell")),
        );
        let (projected,zone_attributes):(Vec<_>,Vec<_>)=projected.into_iter().unzip();
        // The retained Zone low-level receiver deliberately rejects any
        // duplicate coordinate receipt. A caller batch may repeat the same
        // unchanged terrain coordinate (idempotent Recalc receipt), so build
        // the unique original-order set for the physical Zone publication.
        // Path projections already deduplicate identical receipts internally.
        let mut seen_coords = std::collections::BTreeSet::new();
        let zone_attributes: Vec<_> = coords
            .iter()
            .zip(zone_attributes.into_iter())
            .filter_map(|(&coord, attr)| seen_coords.insert(coord).then_some(attr))
            .collect();
        // Both physical recipients must admit the complete set before
        // starting either publication. Unchanged Arcs stay shared.
        let physical=path.regional_storage_tile()==Some(tile)
            &&path.regional_projections_valid(&projected)
            &&self.zones.as_ref().is_none_or(|zones|
                zones.regional_storage_tile()==Some(tile)&&zones.regional_attributes_valid(&zone_attributes));
        if physical{
            let zone_report=self.zones.as_mut().map(|zones|
                zones.publish_regional_attributes(&zone_attributes,parallel,cohorts)
                    .expect("preflighted retained Zone rows"));
            let path=self.path.as_mut().expect("preflighted path owner");
            let path_report=if projected.iter().any(|p|!path.resolved_projection_is_current(p)){
                Arc::make_mut(path).publish_regional_projections(&projected,parallel,cohorts)
                    .expect("preflighted PathGrid rows")
            }else{Default::default()};
            return Some(RegionalRecalcReport{plan:report,path:Some(path_report),zone:zone_report});
        }
        // Original ordered scalar publication (dense/mixed layout); no
        // bridge/zone repair or recursive receiver was moved.
        for (&coord, projection) in coords.iter().zip(projected) {
            self.refresh_recalculated_zone(terrain, coord);
            let path = self.path.as_mut().expect("preflighted path owner");
            if !path.resolved_projection_is_current(&projection) {
                assert!(Arc::make_mut(path).store_resolved_projection(projection));
            }
        }
        Some(RegionalRecalcReport{plan:report,path:None,zone:None})
    }

    /// Returns the structure cells it blocked, for the caller's derived cache.
    pub(super) fn rebuild_dynamic(
        &mut self,
        terrain: &ResolvedTerrainGrid,
        bridges: Option<&BridgeRuntimeState>,
        entities: &EntityStore,
        interner: &StringInterner,
        rules: &RuleSet,
    ) -> Result<BTreeSet<(u16, u16)>, String> {
        self.rebuild_dynamic_with_mode(terrain, bridges, entities, interner, rules, false)
    }

    /// Like [`Self::rebuild_dynamic`], but forces a full zone rebuild even when
    /// `PathGrid` already received cell updates earlier in the same frame
    /// (e.g. `Recalc_Ice`, cliff collapse, or firestorm fallback).
    pub(super) fn rebuild_dynamic_full(
        &mut self,
        terrain: &ResolvedTerrainGrid,
        bridges: Option<&BridgeRuntimeState>,
        entities: &EntityStore,
        interner: &StringInterner,
        rules: &RuleSet,
    ) -> Result<BTreeSet<(u16, u16)>, String> {
        self.rebuild_dynamic_with_mode(terrain, bridges, entities, interner, rules, true)
    }

    fn rebuild_dynamic_with_mode(
        &mut self,
        terrain: &ResolvedTerrainGrid,
        bridges: Option<&BridgeRuntimeState>,
        entities: &EntityStore,
        interner: &StringInterner,
        rules: &RuleSet,
        force_full_zones: bool,
    ) -> Result<BTreeSet<(u16, u16)>, String> {
        let mut grid = PathGrid::from_resolved_terrain_with_bridges(terrain, self.overlays);
        let layout=self.path.as_ref().and_then(|p|p.regional_storage_tile())
            .or_else(||self.zones.as_ref().and_then(ZoneGrid::regional_storage_tile));
        if let Some(tile)=layout{grid.enable_regional_storage(tile);}

        let structure_cells: BTreeSet<_> =
            structure_movement_cells(entities, interner, rules, terrain).collect();
        for &(x, y) in &structure_cells {
            grid.block_structure_cell(x, y);
        }

        if let Some(zones) = self.zones.as_mut()
            && zones.is_native_load_pending()
        {
            zones.finish_native_load(
                &grid,
                terrain,
                bridges
                    .map(BridgeRuntimeState::endpoint_records)
                    .unwrap_or(&[]),
                self.playfield_bounds,
            )?;
            *self.path = Some(Arc::new(grid));
        } else if force_full_zones {
            self.rebuild_zones_full(Arc::new(grid), terrain, bridges);
        } else {
            self.rebuild_zones(Arc::new(grid), terrain, bridges);
        }
        Ok(structure_cells)
    }

    /// Publish the path view of one completed47D2B0 Recalc before another
    /// bridge callback reads them. Zone IDs and hierarchy remain owned by the
    /// separate56C510/586990 callbacks. Height/slope changes require publication
    /// even when the narrower overlay passability receipt reports no change.
    pub(super) fn publish_recalculated_cell(
        &mut self,
        terrain: &ResolvedTerrainGrid,
        entities: &EntityStore,
        interner: &StringInterner,
        rules: &RuleSet,
        coord: (u16, u16),
    ) -> Result<(), String> {
        // The bridge callback already holds the real Cell receiver.
        let blocked =
            structure_movement_cells(entities, interner, rules, terrain).any(|cell| cell == coord);
        self.publish_recalculated_cell_with_presence(terrain, coord, blocked)
    }

    fn retain_path_layout(&self,mut path:Arc<PathGrid>)->Arc<PathGrid>{
        let tile=self.path.as_ref().and_then(|p|p.regional_storage_tile())
            .or_else(||self.zones.as_ref().and_then(ZoneGrid::regional_storage_tile));
        if let Some(tile)=tile&&path.regional_storage_tile()!=Some(tile){
            Arc::make_mut(&mut path).enable_regional_storage(tile);
        }
        path
    }

    /// Publish `path_grid` and the zones for it.
    pub(super) fn rebuild_zones(
        &mut self,
        path_grid: Arc<PathGrid>,
        terrain: &ResolvedTerrainGrid,
        bridges: Option<&BridgeRuntimeState>,
    ) {
        let path_grid=self.retain_path_layout(path_grid);
        let records = bridges
            .map(BridgeRuntimeState::endpoint_records)
            .unwrap_or(&[]);
        let geometry = bridges.and_then(BridgeRuntimeState::native_zone_source_size);
        if self
            .zones
            .as_ref()
            .is_some_and(|zones| !zones.bridge_inputs_match(records, geometry))
        {
            self.rebuild_zones_full(path_grid, terrain, bridges);
            return;
        }
        // Reuse the zones only when nothing changed: a changed batch carries no
        // Assign-vs-Merge provenance, so it rebuilds in full (exact one-cell
        // repairs go through `repair_zone_cell` at their mutation owners).
        if let (Some(prev), Some(zones)) = (self.path.as_deref(), self.zones.as_ref())
            && prev
                .diff_cells(&path_grid)
                .is_some_and(|changed| changed.is_empty())
            && (terrain.zone_types_cleared_by_user_load() || zones.movement_classes_match(terrain))
        {
            // PathGrid does not carry CellClass reduced zone type.
            // Both path state and retained base classes must match.
            *self.path = Some(path_grid);
            return;
        }
        self.rebuild_zones_full(path_grid, terrain, bridges);
    }

    /// Bypass reuse when a changed reduced zone type needs a full rebuild even
    /// though boolean walkability remains identical (e.g. OccupationBits=0).
    pub(super) fn rebuild_zones_full(
        &mut self,
        path_grid: Arc<PathGrid>,
        terrain: &ResolvedTerrainGrid,
        bridges: Option<&BridgeRuntimeState>,
    ) {
        let path_grid=self.retain_path_layout(path_grid);
        let records = bridges
            .map(BridgeRuntimeState::endpoint_records)
            .unwrap_or(&[]);
        let source_size = bridges.and_then(BridgeRuntimeState::native_zone_source_size);
        let rebuilt = if terrain.zone_types_cleared_by_user_load()
            && let Some(existing) = self.zones.as_ref()
            && (existing.width(), existing.height()) == (terrain.width(), terrain.height())
        {
            existing.rebuild_from_retained_classes_with_native_map_context(
                &path_grid,
                terrain,
                records,
                source_size,
                self.playfield_bounds,
            )
        } else {
            let mut built = ZoneGrid::build_with_native_map_context(
                &path_grid,
                terrain,
                records,
                source_size,
                self.playfield_bounds,
            );
            built.advance_hierarchy_replaces_from(self.zones.as_ref());
            built
        };
        *self.zones = Some(rebuilt);
        *self.path = Some(path_grid);
    }
}
