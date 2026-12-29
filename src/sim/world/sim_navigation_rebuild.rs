//! `Simulation` cache and navigation rebuilds: post-load cache restore, logic
//! membership, path and zone grids, recalculated-cell publication and wall
//! damage.

use std::collections::BTreeSet;
use std::sync::Arc;

use crate::map::overlay::OverlayEntry;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::overlay_grid::damage_wall_overlay_with_runtime_host;
use crate::sim::overlay_grid::recalc_overlay_passability;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::terrain_speed;
use crate::sim::pathfinding::zone_incremental::ZoneRepairKind;

use super::Simulation;
use super::SimulationWallRuntimeHost;
use super::navigation;
use super::repair_zone_after_recalc;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::bridge_state::BridgeRuntimeState;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::rng::SimRng;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::lifecycle::object_placement_scope_active;
use crate::sim::world::sim_construction::resolve_rule_animation_lists;

/// Derived cache: the marked-structure movement cells last published into
/// the path grid. Source of truth is the marked structures themselves
/// (`navigation::structure_movement_cells`). A full navigation rebuild
/// resets it; synchronous Mark/Recalc publication updates affected cells.
/// Frame-end structure publication reconciles the union of this set and
/// the current one, skipping cells already current.
#[derive(Clone, Debug, Default)]
pub struct StructureNavigationCells(BTreeSet<(u16, u16)>);

impl StructureNavigationCells {
    /// A full navigation rebuild's cells.
    fn reset(&mut self, cells: BTreeSet<(u16, u16)>) {
        self.0 = cells;
    }

    /// Whether `cell` was last published as a structure's.
    pub(crate) fn contains(&self, cell: (u16, u16)) -> bool {
        self.0.contains(&cell)
    }

    /// `cell` published as a structure's, or as no longer one.
    fn publish(&mut self, cell: (u16, u16), blocked: bool) {
        if blocked {
            self.0.insert(cell);
        } else {
            self.0.remove(&cell);
        }
    }

    /// The cells last published.
    pub(super) fn cells(&self) -> &BTreeSet<(u16, u16)> {
        &self.0
    }
}

impl Simulation {
    /// Restore externally-derived cache fields after validated snapshot
    /// identity fixup and substrate re-registration.
    ///
    /// The caller must provide the same map/rules data that was used to initialize
    /// the original simulation. Cache fields were `#[serde(skip)]`'d and are at
    /// their Default values after deserialization. The caller must first run
    /// `restore_after_snapshot_load`, which resolves stable-ID references and
    /// rebinds turn kinds and restores the cell lists.
    ///
    /// Overlay, bridge, and navigation authority are restored separately by
    /// `restore_map_authority_after_snapshot_load` once rules and the overlay
    /// registry are bound. Rule animation lists are re-interned from names:
    /// an outgoing simulation's numeric IDs do not belong to this saved world.
    /// The Phobos limbo hooks are on again only if the saved rules play Phobos.
    pub fn rebuild_caches_after_load(
        &mut self,
        resolved_terrain: ResolvedTerrainGrid,
        terrain_speed_config: terrain_speed::TerrainSpeedConfig,
        rules: &RuleSet,
    ) {
        crate::sim::house_tracking::settle_phobos_limbo_control(
            &mut self.substrate.phobos_limbo_control,
            rules.phobos(),
        );
        rebuild_caches_after_load(
            &mut self.interner,
            &self.terrain_objects,
            &mut self.map.resolved_terrain,
            &self.map.shared_cell_dummy,
            &mut self.bridge_explosions,
            &mut self.metallic_debris,
            &mut self.terrain_speed_config,
            resolved_terrain,
            terrain_speed_config,
            rules,
        )
    }
}

/// Restore externally-derived cache fields after validated snapshot
/// identity fixup and substrate re-registration.
///
/// The caller must provide the same map/rules data that was used to initialize
/// the original simulation. Cache fields were `#[serde(skip)]`'d and are at
/// their Default values after deserialization. The caller must first run
/// `restore_after_snapshot_load`, which resolves stable-ID references and
/// rebinds turn kinds and restores the cell lists.
///
/// Overlay, bridge, and navigation authority are restored separately by
/// `restore_map_authority_after_snapshot_load` once rules and the overlay
/// registry are bound. Rule animation lists are re-interned from names:
/// an outgoing simulation's numeric IDs do not belong to this saved world.
pub fn rebuild_caches_after_load(
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    resolved_terrain_grid: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    bridge_explosions: &mut Vec<InternedId>,
    metallic_debris: &mut Vec<InternedId>,
    terrain_speed_config_owner: &mut crate::sim::pathfinding::terrain_speed::TerrainSpeedConfig,
    mut resolved_terrain: ResolvedTerrainGrid,
    terrain_speed_config: terrain_speed::TerrainSpeedConfig,
    rules: &RuleSet,
) {
    resolved_terrain.bind_shared_cell_dummy((*shared_cell_dummy).clone());
    // Restore externally-derived data only. Substrate caches are rebuilt
    // transactionally by `restore_after_snapshot_load` before this call.
    // The supplied map grid predates runtime Terrain lifecycle changes, so
    // serialized Terrain objects must overwrite that derived projection.
    // Clear the map's derived projection, including cells outside saved
    // anchors. CellLoad483B9F restores its own heads independently of
    // current Type geometry or whether an instance ever had a footprint.
    let projected_cells: Vec<_> = resolved_terrain
        .cells()
        .iter()
        .filter(|cell| cell.terrain_object_occupation.is_some())
        .map(|cell| (cell.rx, cell.ry))
        .collect();
    for cell in projected_cells {
        resolved_terrain.set_terrain_object_occupation(cell, None);
    }
    // RecalcZone483C80 selects the first Terrain in saved cell order.
    // Replaying storage order would select the wrong surviving mask.
    for &cell in terrain_objects.cell_index().keys() {
        terrain_objects.project_cell_occupation(&mut resolved_terrain, cell);
    }
    // VERA terrain deformation follows the saved rules, as on a new map.
    resolved_terrain.set_terrain_deformation(rules.combat_damage.terrain_deformation);
    *resolved_terrain_grid = Some(resolved_terrain);
    *terrain_speed_config_owner = terrain_speed_config;
    resolve_rule_animation_lists(interner, bridge_explosions, metallic_debris, rules);
}

impl Simulation {
    /// Borrow the current canonical dynamic navigation projection.
    pub fn path_grid(&self) -> Option<&PathGrid> {
        self.map.path_grid.as_deref()
    }

    /// Clone the current projection's `Arc` only to split borrows at a point
    /// of use (the grid read alongside a `&mut self` call). Take it where the
    /// grid is read, never to carry a view across a republish.
    pub fn path_grid_snapshot(&self) -> Option<Arc<PathGrid>> {
        path_grid_snapshot(&self.map.path_grid)
    }
}

/// Clone the current projection's `Arc` only to split borrows at a point
/// of use (the grid read alongside a `&mut self` call). Take it where the
/// grid is read, never to carry a view across a republish.
pub fn path_grid_snapshot(
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
) -> Option<Arc<PathGrid>> {
    (*path_grid_slot).clone()
}

impl Simulation {
    /// Rebuild dynamic structure blockers, zones, and the canonical PathGrid
    /// as one simulation-owned projection.
    pub fn rebuild_dynamic_navigation(&mut self, rules: &RuleSet) -> bool {
        rebuild_dynamic_navigation(
            self.playfield_bounds(),
            &self.substrate.entities,
            &self.interner,
            &mut self.map.zone_grid,
            &mut self.map.path_grid,
            &mut self.map.structure_navigation_cells,
            self.map.resolved_terrain.as_ref(),
            self.map.bridge_state.as_ref(),
            self.map.overlay_grid.as_ref(),
            rules,
        )
    }
}

/// Rebuild dynamic structure blockers, zones, and the canonical PathGrid
/// as one simulation-owned projection.
pub fn rebuild_dynamic_navigation(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &mut crate::sim::world::StructureNavigationCells,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    bridge_state: Option<&BridgeRuntimeState>,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
) -> bool {
    rebuild_dynamic_navigation_with_mode(
        playfield_bounds,
        entities,
        interner,
        zone_grid_slot,
        path_grid_slot,
        structure_navigation_cells,
        resolved_terrain,
        bridge_state,
        overlays,
        rules,
        false,
    )
}

/// Like [`rebuild_dynamic_navigation`], but bypasses the unchanged-`PathGrid`
/// zone reuse path after cell movement classes changed earlier in the frame.
pub(crate) fn rebuild_dynamic_navigation_full(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &mut crate::sim::world::StructureNavigationCells,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    bridge_state: Option<&BridgeRuntimeState>,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
) -> bool {
    rebuild_dynamic_navigation_with_mode(
        playfield_bounds,
        entities,
        interner,
        zone_grid_slot,
        path_grid_slot,
        structure_navigation_cells,
        resolved_terrain,
        bridge_state,
        overlays,
        rules,
        true,
    )
}

#[allow(clippy::too_many_arguments)]
fn rebuild_dynamic_navigation_with_mode(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &mut crate::sim::world::StructureNavigationCells,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    bridge_state: Option<&BridgeRuntimeState>,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
    force_full_zones: bool,
) -> bool {
    let Some(terrain) = resolved_terrain else {
        return false;
    };
    let mut caches = navigation::NavigationCaches {
        zones: &mut *zone_grid_slot,
        path: &mut *path_grid_slot,
        overlays,
        playfield_bounds,
    };
    let result = if force_full_zones {
        caches.rebuild_dynamic_full(terrain, bridge_state, entities, interner, rules)
    } else {
        caches.rebuild_dynamic(terrain, bridge_state, entities, interner, rules)
    };
    match result {
        Ok(cells) => structure_navigation_cells.reset(cells),
        Err(error) => {
            log::error!("Navigation restoration refused: {error}");
            return false;
        }
    }
    true
}

/// Publish marked-structure footprint changes into the path view only.
/// Native cell occupation marks are read live by the pathfinder, and the
/// zone map is built from terrain movement classes, which structures do
/// not change; zone IDs therefore stay as they are.
fn publish_structure_navigation(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &mut crate::sim::world::StructureNavigationCells,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    bridge_state: Option<&BridgeRuntimeState>,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
) {
    let Some(terrain) = resolved_terrain else {
        return;
    };
    let current: BTreeSet<_> =
        navigation::structure_movement_cells(entities, interner, rules, terrain).collect();
    let candidates: Vec<_> = current
        .union(structure_navigation_cells.cells())
        .copied()
        .collect();
    publish_recalculated_cells_with_presence(
        playfield_bounds,
        entities,
        interner,
        zone_grid_slot,
        path_grid_slot,
        structure_navigation_cells,
        resolved_terrain,
        bridge_state,
        overlays,
        rules,
        &candidates,
        &current,
    );
}

/// What the frame's end owes navigation ([`finalize_frame_overlays_and_navigation`]),
/// left as data by the owners whose changes it reads: a zone and path rebuild
/// after the land changed (an ice run's Recalc_Ice) or a bridge changed state,
/// and a structure-footprint republish after a structure was destroyed (its
/// Mark(REMOVE) already published its own cells). Applied once when the frame
/// completes, which also reports the bridge and structure changes in the
/// tick's result. Derived frame output, never saved or hashed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NavigationRequests {
    pub(super) land: bool,
    pub(super) bridges: bool,
    pub(super) structures: bool,
}

impl NavigationRequests {
    /// An ice run's Recalc_Ice changed land: rebuild zones and paths.
    pub(crate) fn land_changed(&mut self) {
        self.land = true;
    }

    /// A bridge changed state: rebuild zones and paths.
    pub(crate) fn bridge_changed(&mut self) {
        self.bridges = true;
    }

    /// A structure was destroyed: republish structure footprints.
    pub(crate) fn structure_left(&mut self) {
        self.structures = true;
    }

    /// The frame's requests, leaving none.
    pub(super) fn take(&mut self) -> Self {
        std::mem::take(self)
    }
}

/// The frame-tail overlay replay has no inline Mark callbacks. Only a
/// complete, distinct batch of ordinary allocated cells may use tile jobs.
/// The map owner still prepares every projection before dispatch and owns
/// the hot cache, while the caller keeps first-seen navigation receipts.
pub(super) fn try_regional_overlay_replay(
    entities: &EntityStore,
    grid: &OverlayGrid,
    terrain: &mut ResolvedTerrainGrid,
    registry: &crate::rules::overlay_types::OverlayTypeRegistry,
    cells: &[(u16, u16)],
) -> Option<Vec<bool>> {
    let (tile, parallel) = entities.regional_storage_config()?;
    if cells.len() < 8
        || terrain.regional_storage_summary()?.0 != tile
        || grid.regional_storage_summary()?.0 != tile
        || grid.width() != terrain.width() || grid.height() != terrain.height()
    {
        return None;
    }
    let requests: Vec<_> = cells.iter().map(|&coord| {
        let flags = match grid.cell(coord.0, coord.1).overlay_id {
            Some(id) => Some(registry.flags(id)?),
            None => None,
        };
        Some((coord, flags))
    }).collect::<Option<_>>()?;
    let schedule = entities.regional_cohort_schedule();
    let (changed, (completed, dispatch)) = terrain.publish_regional_overlay_batch(
        &requests,
        registry.cliff_back_rock(),
        |jobs| schedule.dispatch(jobs, parallel, |job| Some(job.key()), |job| {
            let start = std::time::Instant::now();
            let thread = std::thread::current().id();
            let writes = job.apply();
            (thread, start, std::time::Instant::now(), writes)
        }),
    )?;
    let writes: usize = completed.iter().map(|done| done.3).sum();
    if writes != 0 {
        let threads = completed.iter().map(|done| done.0).collect::<std::collections::HashSet<_>>().len();
        let overlap = completed.iter().enumerate().any(|(i, a)| completed[i+1..].iter()
            .any(|b| a.0 != b.0 && a.1 < b.2 && b.1 < a.2));
        log::debug!("spatial_regional_terrain_rows physical_writes={writes} regions={} threads={threads} scheduled_groups={} coalesced_jobs={} overlap={overlap} actual_rows=true global_bridge_ordered=true",
            completed.len(), dispatch.scheduled_groups, dispatch.coalesced_jobs);
    }
    Some(changed)
}

/// Finalize mutable overlay identity, passability, and canonical navigation
/// before the frame hash is latched.
///
/// `dirty_cells` carries mutations that also re-derive CellClass attributes,
/// mirroring `OverlayClass::Mark`'s `RecalcAttributes` tail; only its
/// occupied cells produce an upsert. Identity erasures that native performs
/// *without* a recalc arrive separately through `take_removed_render_cells`
/// and cross the boundary as removals, since an upsert list cannot express
/// one.
pub fn finalize_frame_overlays_and_navigation(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    frame_overlay_removals: &mut Vec<(u16, u16)>,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &mut crate::sim::world::StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    bridge_state: Option<&BridgeRuntimeState>,
    overlay_grid: &mut Option<OverlayGrid>,
    rules: &RuleSet,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    land_changed: bool,
    bridge_state_changed: bool,
    structures_changed: bool,
) -> Vec<OverlayEntry> {
    if entities.regional_storage_enabled() && (land_changed || bridge_state_changed || structures_changed) {
        log::debug!("spatial_native_terrain_publication land={land_changed} bridge={bridge_state_changed} structures={structures_changed} authority=ordered_coordinator independent_frame_eligible=false");
    }
    let mut overlay_updates = Vec::new();
    let mut navigation_cells = Vec::new();
    let overlay_ready = resolved_terrain.as_ref().is_some() && overlay_registry.is_some();
    if overlay_ready && let Some(grid) = overlay_grid.as_mut() {
        *frame_overlay_removals = grid.take_removed_render_cells();
        let dirty_cells = grid.take_dirty_cells();
        navigation_cells = grid.take_synchronous_navigation_cells();

        let terrain = resolved_terrain.as_mut().expect("overlay-ready terrain");
        let registry = overlay_registry.expect("overlay-ready registry");
        if let Some(changed) = try_regional_overlay_replay(entities, grid, terrain, registry, &dirty_cells) {
            for (&coord, changed) in dirty_cells.iter().zip(changed) {
                if changed && !navigation_cells.contains(&coord) {
                    navigation_cells.push(coord);
                }
            }
        } else {
            for &(rx, ry) in &dirty_cells {
                if recalc_overlay_passability(grid, terrain, registry, rx, ry)
                    && !navigation_cells.contains(&(rx, ry))
                {
                    navigation_cells.push((rx, ry));
                }
            }
        }
        for (rx, ry) in dirty_cells {
            let cell = grid.cell(rx, ry);
            if let Some(overlay_id) = cell.overlay_id {
                overlay_updates.push(OverlayEntry {
                    rx,
                    ry,
                    overlay_id,
                    frame: cell.overlay_data,
                });
            }
        }
    }

    if land_changed || bridge_state_changed {
        // Overlay passability changes on the same frame must also refresh
        // `ZoneGrid`'s retained classes before a post-user-load rebuild reads
        // them instead of cleared `Cell+0x4C` bytes.
        let overlays_changed = !navigation_cells.is_empty();
        if overlays_changed
            && let (Some(zones), Some(terrain)) =
                (zone_grid_slot.as_mut(), resolved_terrain.as_ref())
        {
            for &(rx, ry) in &navigation_cells {
                let _ = zones.refresh_base_cell_attributes_at(terrain, rx, ry);
            }
        }
        // Ice (`land_changed`) and same-frame overlay passability changes
        // already updated `PathGrid` / retained `ZoneGrid` movement classes
        // earlier in the frame, so they must force a full zone rebuild rather
        // than reusing stale labels. Pure `bridge_state_changed` frames keep
        // the incremental reuse path when `PathGrid` and bridge inputs match.
        let _ = if land_changed || overlays_changed {
            rebuild_dynamic_navigation_full(
                playfield_bounds,
                entities,
                interner,
                zone_grid_slot,
                path_grid_slot,
                structure_navigation_cells,
                resolved_terrain.as_ref(),
                bridge_state,
                overlay_grid.as_ref(),
                rules,
            )
        } else {
            rebuild_dynamic_navigation(
                playfield_bounds,
                entities,
                interner,
                zone_grid_slot,
                path_grid_slot,
                structure_navigation_cells,
                resolved_terrain.as_ref(),
                bridge_state,
                overlay_grid.as_ref(),
                rules,
            )
        };
    } else {
        if structures_changed {
            publish_structure_navigation(
                playfield_bounds,
                entities,
                interner,
                zone_grid_slot,
                path_grid_slot,
                structure_navigation_cells,
                resolved_terrain.as_ref(),
                bridge_state,
                overlay_grid.as_ref(),
                rules,
            );
        }
        publish_recalculated_cells(
            playfield_bounds,
            entities,
            interner,
            zone_grid_slot,
            path_grid_slot,
            structure_navigation_cells,
            resolved_terrain.as_ref(),
            bridge_state,
            overlay_grid.as_ref(),
            rules,
            &navigation_cells,
        );
    }
    overlay_updates
}

impl Simulation {
    /// Publish completed structure/overlay/terrain Recalcs (`CellClass::RecalcAttributes`
    /// @ `0x0047D2B0`) through the one-cell navigation owner. Zone IDs are not
    /// touched: gamemd's non-wall Mark (`0x005FC570`) and ReduceTiberium
    /// (`0x00480A80`) run no zone helper, and the wall, sale and terrain owners
    /// run theirs themselves.
    pub(crate) fn publish_recalculated_cells(&mut self, rules: &RuleSet, cells: &[(u16, u16)]) {
        publish_recalculated_cells(
            self.playfield_bounds(),
            &self.substrate.entities,
            &self.interner,
            &mut self.map.zone_grid,
            &mut self.map.path_grid,
            &mut self.map.structure_navigation_cells,
            self.map.resolved_terrain.as_ref(),
            self.map.bridge_state.as_ref(),
            self.map.overlay_grid.as_ref(),
            rules,
            cells,
        )
    }
}

/// Publish completed structure/overlay/terrain Recalcs (`CellClass::RecalcAttributes`
/// @ `0x0047D2B0`) through the one-cell navigation owner. Zone IDs are not
/// touched: gamemd's non-wall Mark (`0x005FC570`) and ReduceTiberium
/// (`0x00480A80`) run no zone helper, and the wall, sale and terrain owners
/// run theirs themselves.
pub(crate) fn publish_recalculated_cells(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &mut crate::sim::world::StructureNavigationCells,
    terrain: Option<&ResolvedTerrainGrid>,
    bridge_state: Option<&BridgeRuntimeState>,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
    cells: &[(u16, u16)],
) {
    // During initial map Reveal no navigation views are installed yet;
    // their first full rebuild reads every admitted Mark. Avoid scanning
    // all structures once per placement before that rebuild.
    if cells.is_empty()
        || (path_grid_slot.as_deref().is_none() && zone_grid_slot.as_ref().is_none())
    {
        return;
    }
    let blocked = navigation::structure_blocked_among(entities, interner, rules, terrain, cells);
    publish_recalculated_cells_with_presence(
        playfield_bounds,
        entities,
        interner,
        zone_grid_slot,
        path_grid_slot,
        structure_navigation_cells,
        terrain,
        bridge_state,
        overlays,
        rules,
        cells,
        &blocked,
    );
}

thread_local! {
    static REGIONAL_NAV_LOGGED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// [`publish_recalculated_cells`] with structure presence already
/// scanned. A cache that cannot take one cell (mis-sized during a load
/// transition) is rebuilt whole rather than left stale.
fn publish_recalculated_cells_with_presence(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &mut crate::sim::world::StructureNavigationCells,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    bridge_state: Option<&BridgeRuntimeState>,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
    cells: &[(u16, u16)],
    blocked: &BTreeSet<(u16, u16)>,
) {
    // No cell publishes nothing, and takes no cache for writing.
    if cells.is_empty() {
        return;
    }
    let Some(terrain) = resolved_terrain else {
        return;
    };
    let mut caches = navigation::NavigationCaches {
        zones: &mut *zone_grid_slot,
        path: &mut *path_grid_slot,
        overlays,
        playfield_bounds,
    };
    // These receipts form one callback-free publication window. Bridge
    // recursion and TerrainLimbo's per-cell zone repairs still call the
    // original ordered single-cell path below.
    if let Some(config) = entities.regional_storage_config() && cells.len() >= 32 {
        let coords: Vec<_> = cells.iter().filter_map(|&coord| terrain.allocated_cell_coord(coord)).collect();
        if let Some(report) = caches.publish_regional_recalc_with_cohorts(terrain,&coords,blocked,config,
            entities.regional_cohort_schedule()) {
            for coord in coords {
                structure_navigation_cells.publish(coord, blocked.contains(&coord));
            }
            if let Some(path)=report.path{
                let zone=report.zone.unwrap_or_default();
                let planes=[path.cells,path.terrain_bits,path.walk_without,zone.classes,zone.levels];
                let physical_writes=planes.iter().map(|p|p.writes).sum::<usize>();
                if physical_writes!=0{
                    let threads=planes.iter().map(|p|p.threads).max().unwrap_or(0);
                    let regions=planes.iter().map(|p|p.regions).max().unwrap_or(0);
                    let grouped=planes.iter().map(|p|p.coalesced_jobs).sum::<usize>();
                    let overlap=planes.iter().any(|p|p.overlap);
                    let first=REGIONAL_NAV_LOGGED.with(|flag|!flag.replace(true));
                    let level=if first{log::Level::Info}else{log::Level::Debug};
                    log::log!(level,"spatial_regional_navigation_rows path_cells={} zone_cells={} physical_writes={} regions={} threads={} coalesced_jobs={} overlap={} actual_rows=true global_zone_graph_ordered=true",
                        path.changed_cells,zone.changed_cells,physical_writes,regions,threads,grouped,overlap);
                }
            }
            log::debug!("spatial_regional_recalc cells={} regions={} threads={} overlap={} ordered_path_zone_commit=true",
                report.plan.candidates, report.plan.regions, report.plan.threads, report.plan.cross_region_overlap);
            return;
        }
    }
    // CellClass::RecalcAttributes (0x0047D2B8) returns on the shared Dummy.
    // Skip missing receivers and keep publishing later real cells.
    for coord in cells
        .iter()
        .filter_map(|&coord| terrain.allocated_cell_coord(coord))
    {
        let structure_blocked = blocked.contains(&coord);
        if let Err(error) =
            caches.publish_recalculated_cell_with_presence(terrain, coord, structure_blocked)
        {
            log::warn!("Recalc navigation publication fell back to a rebuild: {error}");
            let _ = rebuild_dynamic_navigation(
                playfield_bounds,
                entities,
                interner,
                zone_grid_slot,
                path_grid_slot,
                structure_navigation_cells,
                resolved_terrain,
                bridge_state,
                overlays,
                rules,
            );
            return;
        }
        structure_navigation_cells.publish(coord, structure_blocked);
    }
}

impl Simulation {
    /// Rebuild the zone connectivity map from the current PathGrid. Call after
    /// the PathGrid has been rebuilt so that zones reflect the latest
    /// walkability state. Unchanged cells and classes keep the current zones.
    #[cfg(any(test, feature = "test-support"))]
    pub fn rebuild_zone_grid(&mut self, path_grid: &PathGrid) {
        rebuild_zone_grid(
            self.playfield_bounds(),
            &mut self.map.zone_grid,
            &mut self.map.path_grid,
            self.map.resolved_terrain.as_ref(),
            self.map.bridge_state.as_ref(),
            self.map.overlay_grid.as_ref(),
            path_grid,
        )
    }
}

/// Rebuild the zone connectivity map from the current PathGrid. Call after
/// the PathGrid has been rebuilt so that zones reflect the latest
/// walkability state. Unchanged cells and classes keep the current zones.
#[cfg(any(test, feature = "test-support"))]
pub fn rebuild_zone_grid(
    playfield_bounds: Option<PlayfieldBounds>,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    bridge_state: Option<&BridgeRuntimeState>,
    overlays: Option<&OverlayGrid>,
    path_grid: &PathGrid,
) {
    let Some(terrain) = resolved_terrain else {
        return;
    };
    navigation::NavigationCaches {
        zones: &mut *zone_grid_slot,
        path: &mut *path_grid_slot,
        overlays,
        playfield_bounds,
    }
    .rebuild_zones(Arc::new(path_grid.clone()), terrain, bridge_state);
}

/// Rebuild without `rebuild_zones`' reuse of unchanged inputs. Reduced zone
/// type can change while boolean walkability stays identical (notably a
/// live OccupationBits=0 terrain object changing Building to Ground).
///
/// Publishes `path_grid` as it is.
pub fn rebuild_zone_grid_full(
    playfield_bounds: Option<PlayfieldBounds>,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    bridge_state: Option<&BridgeRuntimeState>,
    overlays: Option<&OverlayGrid>,
    path_grid: Arc<PathGrid>,
) {
    let Some(terrain) = resolved_terrain else {
        return;
    };
    navigation::NavigationCaches {
        zones: &mut *zone_grid_slot,
        path: &mut *path_grid_slot,
        overlays,
        playfield_bounds,
    }
    .rebuild_zones_full(path_grid, terrain, bridge_state);
}

/// Consume terrain/overlay receipts before the next path reader. Overlay
/// receipts publish their Recalc only. A destroyed terrain object follows
/// `TerrainClass::Limbo` @ `0x0071C930`: Recalc (`0x0071CA2A`), then
/// AssignOrphanedCellZone (`0x0071CA42`) and the local graph update
/// (`0x0071CA51`) outside the ScenarioInit scope. Production Terrain
/// Limbo publishes synchronously before the following receiver.
pub(super) fn finish_terrain_navigation_changes(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    object_placement_scope_depth: u32,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &mut crate::sim::world::StructureNavigationCells,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    bridge_state: Option<&BridgeRuntimeState>,
    overlay_grid: &mut Option<OverlayGrid>,
    dirty_cells: &mut DirtyCells,
    rules: &RuleSet,
    terrain_changed_cells: &[(u16, u16)],
) {
    // Asked through a read first: a grid with no receipt is not written.
    let overlay_cells = if overlay_grid
        .as_ref()
        .is_some_and(|grid| grid.has_synchronous_navigation_cells())
    {
        overlay_grid
            .as_mut()
            .map(|grid| grid.take_synchronous_navigation_cells())
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let all_cells: Vec<_> = overlay_cells
        .iter()
        .chain(terrain_changed_cells)
        .copied()
        .collect();
    if entities.regional_storage_enabled() && !all_cells.is_empty() {
        log::debug!("spatial_native_terrain_recalc overlay_cells={} terrain_cells={} authority=ordered_coordinator independent_frame_eligible=false",
            overlay_cells.len(),terrain_changed_cells.len());
    }
    let blocked = navigation::structure_blocked_among(
        entities,
        interner,
        rules,
        resolved_terrain,
        &all_cells,
    );
    publish_recalculated_cells_with_presence(
        playfield_bounds,
        entities,
        interner,
        zone_grid_slot,
        path_grid_slot,
        structure_navigation_cells,
        resolved_terrain,
        bridge_state,
        overlay_grid.as_ref(),
        rules,
        &overlay_cells,
        &blocked,
    );
    // Each Limbo's AssignOrphaned sees later deaths' cells unpublished.
    for &cell in terrain_changed_cells {
        // TerrainLimbo71C9F9..71CA2A reaches this suffix even when
        // already InLimbo. Its canonical lookup must stamp the shared
        // Dummy, whose Recalc47D2B0 immediately returns (47D2B8).
        // Resize565C10's allocation diamond excludes cell0, so the
        // never-Unlimbo'd zero constructor has no real-cell Recalc work.
        let real = resolved_terrain.is_some_and(|terrain| {
            matches!(
                terrain.native_cell_identity((cell.0 as i16, cell.1 as i16)),
                crate::map::cell_index::NativeCellIdentity::Real(_)
            )
        });
        let initializing = object_placement_scope_active(object_placement_scope_depth);
        if real {
            // Recalc resolves the real receiver. Zone/hierarchy71CA42/51
            // below independently index the original packed Location.
            publish_recalculated_cells_with_presence(
                playfield_bounds,
                entities,
                interner,
                zone_grid_slot,
                path_grid_slot,
                structure_navigation_cells,
                resolved_terrain,
                bridge_state,
                overlay_grid.as_ref(),
                rules,
                &[cell],
                &blocked,
            );
        }
        // 71CA2F..71CA60 gates zone/hierarchy only on ScenarioInit.
        // A Map-Dummy can select a real retained zone record because
        // 56D460 uses the separate Size-derived stride and clamp.
        if !initializing
            && let (Some(terrain), Some(path)) = (resolved_terrain, path_grid_slot.as_deref())
        {
            repair_zone_after_recalc(
                &mut *zone_grid_slot,
                path,
                terrain,
                bridge_state,
                playfield_bounds,
                cell,
                ZoneRepairKind::AssignOrphaned,
            );
        }
        // Zero's retained zone class7 returns at56D4E8..56D51B;
        // hierarchy58456A..584571 independently rejects its playfield.
        // Do not turn absent Dummy cache input into a global rebuild.
        if !initializing {
            // 71CA2F..71CA60 gates zone repair and radar6551C0 on
            // ScenarioInit==0, independently of the InLimbo prefix.
            dirty_cells.mark_radar([cell]);
        }
    }
}

/// One Recalc'd cell's navigation publication, then
/// AssignOrphanedCellZone (`0x0056D460`) and the local graph update
/// (`0x00584550`): the per-cell tail `TerrainClass::Limbo` and
/// `BuildingClass::AfterDestruction` share. `blocked` is the structure
/// presence already scanned for the caller's cells, or calculated here for
/// a single native caller such as Anim::Start424EE8/424EF3.
pub(crate) fn publish_cell_and_assign_orphaned_zone(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &mut crate::sim::world::StructureNavigationCells,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    bridge_state: Option<&BridgeRuntimeState>,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
    cell: (u16, u16),
    blocked: Option<&BTreeSet<(u16, u16)>>,
) {
    let owned_blocked;
    let blocked = match blocked {
        Some(blocked) => blocked,
        None => {
            owned_blocked = navigation::structure_blocked_among(
                entities,
                interner,
                rules,
                resolved_terrain,
                &[cell],
            );
            &owned_blocked
        }
    };
    publish_recalculated_cells_with_presence(
        playfield_bounds,
        entities,
        interner,
        zone_grid_slot,
        path_grid_slot,
        structure_navigation_cells,
        resolved_terrain,
        bridge_state,
        overlays,
        rules,
        &[cell],
        blocked,
    );
    if let (Some(terrain), Some(path)) = (resolved_terrain, path_grid_slot.as_deref()) {
        repair_zone_after_recalc(
            &mut *zone_grid_slot,
            path,
            terrain,
            bridge_state,
            playfield_bounds,
            cell,
            ZoneRepairKind::AssignOrphaned,
        );
    }
}

impl Simulation {
    /// Direct Cell480CB0 caller, retaining its receiver across synchronous
    /// callbacks. Unit73B056 uses the same transaction host as AreaDamage;
    /// the latter's additional outer detach belongs to its own caller.
    #[cfg(any(test, feature = "test-support"))]
    pub fn apply_wall_damage(
        &mut self,
        target: crate::sim::overlay_grid::WallPointerTarget,
        damage: i32,
        rules: &RuleSet,
        overlay_registry: &crate::rules::overlay_types::OverlayTypeRegistry,
    ) -> Vec<(u16, u16)> {
        apply_wall_damage(
            self.playfield_bounds(),
            self.substrate.wall_buildings(&self.interner, rules),
            &mut self.scenario_rng,
            &mut self.map.zone_grid,
            &mut self.map.path_grid,
            &mut self.map.resolved_terrain,
            self.map.bridge_state.as_ref(),
            &mut self.map.overlay_grid,
            &mut self.dirty_cells,
            target,
            damage,
            overlay_registry,
        )
    }
}

/// Direct Cell480CB0 caller, retaining its receiver across synchronous
/// callbacks. Unit73B056 uses the same transaction host as AreaDamage;
/// the latter's additional outer detach belongs to its own caller. Returns
/// the wall cells the call destroyed, for the caller's detach sweep under
/// `RuleSet::detaches_destroyed_wall_targets`.
pub(crate) fn apply_wall_damage(
    playfield_bounds: Option<PlayfieldBounds>,
    buildings: crate::sim::cell_kernel::WallBuildings<'_>,
    rng: &mut SimRng,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    bridge_state: Option<&BridgeRuntimeState>,
    overlay_grid_owner: &mut Option<OverlayGrid>,
    dirty_cells: &mut DirtyCells,
    target: crate::sim::overlay_grid::WallPointerTarget,
    damage: i32,
    overlay_registry: &crate::rules::overlay_types::OverlayTypeRegistry,
) -> Vec<(u16, u16)> {
    let Some(grid) = overlay_grid_owner.as_mut() else {
        return Vec::new();
    };
    let collapse_isolated_fences = buildings.rules.general.collapse_isolated_fences;
    let mut host = SimulationWallRuntimeHost {
        buildings,
        dirty_cells: &mut *dirty_cells,
        zone_grid: &mut *zone_grid_slot,
        path_grid: &mut *path_grid_slot,
        bridge_state,
        playfield_bounds,
    };
    damage_wall_overlay_with_runtime_host(
        grid,
        overlay_registry,
        resolved_terrain.as_mut(),
        target,
        damage,
        buildings.rules.adjacent_wall_damage(),
        &mut *rng,
        Some(&mut host),
        collapse_isolated_fences,
    )
    .destroyed_cells
}
