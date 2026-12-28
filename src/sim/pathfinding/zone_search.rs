//! Zone-aware pathfinding — zone connectivity for fast unreachability detection
//! and hierarchical search-space reduction.
//!
//! ## What gamemd does
//!
//! `AStar_pathfind_search` @ `0x0042C900` is the single entrypoint, and the
//! hierarchical/regular split is one boolean it computes for itself:
//!
//! 1. Source zone from `MapClass::GetZoneID` with the mover's `Foot+0x8C`
//!    on-bridge flag; destination zone with the goal cell's `Flags & 0x100`.
//! 2. `MapClass::ResolvePathCoord_BridgeAware` projects both endpoints to
//!    logical coordinates. The projection feeds `Zone_precheck`, the playfield
//!    test below and the three failure logs — but **not** the search:
//!    `AStar_main_loop` @ `0x00429A90` receives the raw endpoints.
//! 3. `allowHS` = `GetTechnoType()->[+0xC94] == 0` **and** `mover->[+0x3D5] != 0`
//!    **and** `[mover vtable+0x320]()` (`0x004DA1D0`) `== 0` **and** both
//!    projected endpoints pass `MapClass::Is_Cell_In_Playfield(cell, 1)`
//!    (`0x0042CAC2` through `0x0042CB22`).
//! 4. **Zones equal** → if `allowHS`, run `Zone_precheck` @ `0x0042C290`; on
//!    failure log "Hierarchical findpath failure", clear `allowHS`, and run the
//!    A* anyway. **Zones differ** → if `allowHS`, return 0 with no A* at all;
//!    otherwise fall through to the A*.
//! 5. `AStar_main_loop` receives `allowHS` as its last argument, and it **is** a
//!    corridor filter: `Zone_precheck` stamps every zone on the coarse route
//!    into the level-0 array at `PathfinderClass+0x40` with the search serial
//!    from `+0x28`, and the neighbour loop at `0x00429EB1` skips any cell whose
//!    zone is unstamped unless the cell itself carries `CellClass+0x122`.
//!    [`super::core::HierarchyGate`] is that rule, with `BlockerNeighborCounts`
//!    standing in for `+0x122`. There is a **second exemption**: the whole skip
//!    is reached only when the layer byte at `[ESP+0x60]` is non-zero, and
//!    `0x00429E54`-`0x00429E7A` computes that byte as `1` *unless* the
//!    neighbour carries `Flags & 0x100` **and**
//!    `|PathfinderClass+0x30 − cell[+0x11B]| > 1`. A bridge-layer neighbour at a
//!    differing height therefore jumps from `0x00429EAF` straight to
//!    `0x00429F04` and is expanded regardless of the corridor stamp, the
//!    `+0x122` byte and `allowHS`.
//! 6. Retry budget is `maxSteps != -1 ? 1 : 5` (`0x0042CB8B..0x0042CBA1`),
//!    and both callers pass -1. A cell A* that fails with `allowHS` set
//!    (`0x0042CC13..0x0042CC19`) calls
//!    `PathfinderClass::UpdateHierarchicalEdges` @ `0x0042CCD0` and the reset
//!    `0x0042A5B0` (open lists emptied, search serial `+0x28` bumped), then
//!    re-reads `allowHS` from `PathfinderClass+0x38`. With tries left it
//!    re-runs `Zone_precheck`, whose failure ends the loop, or with `allowHS`
//!    clear the plain A*, which runs once.
//!
//! ## What VERA does, and the remaining recorded gaps
//!
//! A windowed ground route goes from a coarse zone corridor straight to
//! cell A*. It can widen to any legal cell. A strict route, including an
//! approach to a bridge, descends through every zone level before cell A*
//! and keeps that ladder for the retries. A failed precheck falls back to
//! plain A* only if the endpoint zones match.
//!
//! - **Without blocker counts there is no hierarchy search.** The one
//!   production search, the live Foot search in `movement_tick`, supplies
//!   blocker counts, and every `ZoneGrid` carries levels 0/1/2. A caller
//!   without counts gets the plain cell A* once the zone test passes, where
//!   gamemd would run the hierarchy-marked search. No live trigger is
//!   established here.
//! - **The retry keeps whole routes.** `Zone_precheck` writes each level's
//!   route into 500 words with no bound (`0x0042C8A0..0x0042C8CE`), level 0
//!   last, so a level-0 route over 500 zones overwrites level 1's, which a
//!   split at level 1 hands `InvalidateZoneEdge`. VERA keeps each route
//!   whole. Trigger: a failed corridor search after a precheck route of more
//!   than 500 level-0 zones, each within one 2x2 block, so a route winding
//!   for hundreds of cells. Effect: native may exclude other level-1 edges
//!   or clear `+0x38`. Frequency: unmeasured, rare at retail map sizes.
//!   [`super::core::HierarchyGate`] records the route-progress residuals.
//! - **Without resolved terrain there is no retry.** The flood reads map
//!   cells, so a failed corridor search without them ends with
//!   `CellEntryUnavailable`. Every loaded map has them; fixtures may not.
//! - **The JumpJet infantry precheck row is not ported.** For an Infantry
//!   (`WhatAmI` 0xF) whose type sets `JumpJet=` (`+0xD94` through `+0x6C0`),
//!   `0x0042CA43..0x0042CA69` hands `Zone_precheck` row 7 (Infantry) instead
//!   of the type's row, then reads its locomotor's `IPersist::GetClassID`
//!   (`0x0042CA7A..0x0042CAB5`) into a local nothing uses. VERA passes the
//!   type's row. Trigger: such an infantry reaching `FootClass::Find_Path`.
//!   No retail case does: Find_Path's callers are the Drive, Walk, Ship,
//!   Hover and Mech locomotors, and both retail `JumpJet=` infantry, the
//!   Rocketeer (`JUMPJET`) and the Cosmonaut (`LUNR`), move by the Jumpjet
//!   locomotor.
//!
//! ## Dependency rules
//! - Part of sim/ — depends on sim/zone_map, sim/pathfinding, sim/locomotor.
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

pub mod native_path_entry;
mod precheck_retry;

#[cfg(any(test, feature = "test-support"))]
use super::MoverSearchFacts;
use super::{BlockerView, RouteProgress, SearchMarkerOverlay};

use super::zone_hierarchy::{
    ThreatPrecheckMemo, ZoneHierarchy, ZoneLevelGraph, ZonePrecheckExclusions, ZonePrecheckOutcome,
    ZonePrecheckResult, ZonePrecheckThreat, zone_precheck,
};
use super::zone_map::{ZoneGrid, ZoneId};
use super::{HierarchyGate, LayeredPathStep, PathGrid, find_layered_path_marker_with};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::tube_facts::TubeSource;
use crate::rules::locomotor_type::MovementZone;
use crate::sim::sim_geo::MovementLayer;
use crate::sim::sim_geo::PlayfieldBounds;
use crate::util::native_x87::NativeF64Bits;
use native_path_entry::{NativePathEntry, prepare_native_path_entry};

/// Provenance of a returned path failure. The Foot wrapper must not turn
/// unavailable caches or compatibility-only rejection into a native core NULL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathSearchFailure {
    ///Required live Foot inputs are unavailable; never a native NULL route.
    CellEntryUnavailable(String),
    ///42CB22 rejected unequal native raw labels before cell A*.
    NativeEntryRejected,
    ///A required hierarchy cell had no represented native topology.
    MissingHierarchyCell,
    ///The reduced compatibility graph rejected without native raw evidence.
    CompatibilityZoneRejected,
    ///AStar returned no route: its cell search ran out, or never ran because
    ///the start cell and height are the goal's (0x429BF3..0x429C0A).
    CellSearchExhausted,
    /// VERA-only: the receiver stopped the cell search
    /// ([`super::SearchFootEntry::keeps_searching`]). Only the path batch
    /// stops a search, one whose answer it drops.
    Stopped,
}

/// Whether the path entry may answer reachability from the zone ladder before
/// running A*.
///
/// `AStar_pathfind_search` (`0x0042C900`) takes the row from the type's
/// `MovementZone=` (`+0x5B4`, `0x0042C963..0x0042C96D`), compares the raw
/// labels (`0x0042CB22`) and runs `Zone_precheck` (`0x0042C290`) for every
/// row, Water and WaterBeach included. Only the Foot's `+0x2CC` (`0x004D3810`,
/// `foot_path_zone_precheck`) skips a row: `-1`, at `0x004D3825`.
///
/// `Invalid` (`-1`) stays exempt, VERA-internal: past `+0x2CC`, `0x0042C900`
/// reads row `-1`, before its label and passability tables, which Rust does
/// not reproduce. Trigger: a type whose `MovementZone=` names no row; no
/// retail type has one. Effect: VERA runs the plain cell A*.
fn can_use_reduced_zone_precheck(movement_zone: Option<MovementZone>) -> bool {
    movement_zone != Some(MovementZone::Invalid)
}

fn can_reach_same_or_zoned(
    zg: &ZoneGrid,
    mz: MovementZone,
    from: (u16, u16),
    from_layer: MovementLayer,
    to: (u16, u16),
    to_layer: MovementLayer,
) -> bool {
    from == to || zg.can_reach(mz, from, from_layer, to, to_layer)
}

fn can_reach_through_explicit_tube(
    zg: &ZoneGrid,
    mz: MovementZone,
    start: (u16, u16),
    start_layer: MovementLayer,
    goal: (u16, u16),
    resolved_terrain: Option<&ResolvedTerrainGrid>,
) -> bool {
    let Some(terrain) = resolved_terrain else {
        return false;
    };
    terrain.tube_facts().iter().any(|tube| {
        tube.source == TubeSource::ExplicitMap
            && tube.path_len() > 0
            && tube.exit != (0, 0)
            && can_reach_same_or_zoned(
                zg,
                mz,
                start,
                start_layer,
                tube.entry,
                MovementLayer::Ground,
            )
            && can_reach_same_or_zoned(
                zg,
                mz,
                tube.exit,
                MovementLayer::Ground,
                goal,
                MovementLayer::Ground,
            )
    })
}

/// The precheck's route and the cell search's progress along it.
struct HierarchyCorridor<'a> {
    route_level: usize,
    route_zones: &'a ZoneLevelGraph,
    blocker_neighbor_counts: BlockerView<'a>,
    /// The chosen zones at each visited level, in travel order.
    routes: ZonePrecheckResult,
    /// Written by the search, read by the retry after it fails.
    progress: RouteProgress,
}

impl HierarchyCorridor<'_> {
    /// The search's gate, and the progress it writes.
    fn gate(&mut self) -> (HierarchyGate<'_>, &mut RouteProgress) {
        (
            HierarchyGate {
                route_zones: self.route_zones,
                marked_zones: self.routes.marked(self.route_level),
                blocker_neighbor_counts: self.blocker_neighbor_counts,
                zone_route: self.routes.route(self.route_level),
            },
            &mut self.progress,
        )
    }
}

/// One search's `Zone_precheck` (`0x0042C290`, called at `0x0042CB58` and by
/// each retry at `0x0042CCB3`): the hierarchy, the projected endpoints'
/// level-0 zones, the row and the Foot's threat coefficient, all fixed for
/// the search.
struct CorridorPrecheck<'a> {
    zone_grid: &'a ZoneGrid,
    hierarchy: &'a ZoneHierarchy,
    route_level: usize,
    route_zones: &'a ZoneLevelGraph,
    blocker_neighbor_counts: BlockerView<'a>,
    start_zone: ZoneId,
    goal_zone: ZoneId,
    movement_zone: MovementZone,
    threat_coefficient: NativeF64Bits,
    threat_memo: Option<&'a ThreatPrecheckMemo>,
}

impl<'a> CorridorPrecheck<'a> {
    /// The corridor the precheck marks for a cell search from `start` while
    /// `exclusions` hold, or `None` when it fails.
    fn run(
        &self,
        exclusions: &ZonePrecheckExclusions,
        foot_entry: &dyn super::SearchFootEntry,
        start: (u16, u16),
    ) -> Result<Option<HierarchyCorridor<'a>>, PathSearchFailure> {
        let padded_lookup = |index| foot_entry.hierarchy_house_threat(index);
        let threat = ZonePrecheckThreat::new(self.threat_coefficient, &padded_lookup);
        let outcome = zone_precheck(
            self.route_level,
            self.hierarchy,
            self.start_zone,
            self.goal_zone,
            self.movement_zone,
            exclusions,
            Some(threat),
            self.threat_memo,
        )
        .map_err(PathSearchFailure::CellEntryUnavailable)?;
        let ZonePrecheckOutcome::Passed(routes) = outcome else {
            return Ok(None);
        };
        Ok(Some(HierarchyCorridor {
            route_level: self.route_level,
            route_zones: self.route_zones,
            blocker_neighbor_counts: self.blocker_neighbor_counts,
            routes,
            progress: RouteProgress {
                index: 0,
                cell: start,
            },
        }))
    }
}

/// The cell searches one path search may run. `AStar_pathfind_search`
/// allows `maxSteps != -1 ? 1 : 5` (`0x0042CB8B..0x0042CBA1`), and both its
/// callers pass -1 (`0x004CBC1E`, `0x00504D9B`), the limit the cell search
/// reads as [`super::MAX_SEARCH_NODES`]. `0x005048A0`, the second caller,
/// has no caller of its own and no port.
const CELL_SEARCH_TRIES: usize = 5;

/// The cell searches a bounded search may run (see
/// [`super::SearchFootEntry::bounded_search`]). Its expansion limit spans
/// every try, so it gives up on its zone route sooner than a direct search
/// and leaves the rest of its turn to other requests.
const BOUNDED_CELL_SEARCH_TRIES: usize = 2;

/// The endpoints one search asks the zone ladder about: the mover's OnBridge
/// layer (`Foot+0x8C`, `0x0042C973`) and the goal's live `Flags & 0x100`
/// (`0x0042C9B7`).
struct ZoneLadderQuery<'e> {
    start: (u16, u16),
    start_layer: MovementLayer,
    goal: (u16, u16),
    goal_layer: MovementLayer,
    entry: &'e NativePathEntry,
    route_level: usize,
}

/// Zone admission for one path search, after `prepare_native_path_entry`:
/// `Ok(None)` runs the plain cell A*, `Ok(Some(..))` the hierarchy-marked one
/// with the precheck its retries run again, and `Err` no cell A* at all.
fn admit_zone_search<'a>(
    zone_grid: Option<&'a ZoneGrid>,
    mz: MovementZone,
    movement_zone: Option<MovementZone>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    blocker_neighbor_counts: Option<BlockerView<'a>>,
    query: &ZoneLadderQuery<'_>,
    foot_entry: &dyn super::SearchFootEntry,
    threat_memo: Option<&'a ThreatPrecheckMemo>,
) -> Result<Option<(CorridorPrecheck<'a>, HierarchyCorridor<'a>)>, PathSearchFailure> {
    let entry = query.entry;
    if !can_use_reduced_zone_precheck(movement_zone) {
        return Ok(None);
    }
    let Some(zg) = zone_grid.filter(|_| entry.endpoints_in_playfield) else {
        return Ok(None);
    };
    let Some(zone_map) = zg.map_for(mz) else {
        return Ok(None);
    };
    // Raw results were captured before retained-cell projection/playfield.
    let zones_match = entry.raw_equal.unwrap_or_else(|| {
        zone_map.zone_at(query.start.0, query.start.1, query.start_layer)
            == zone_map.zone_at(query.goal.0, query.goal.1, query.goal_layer)
    });

    if let Some(blocker_neighbor_counts) = blocker_neighbor_counts
        && let Some(hierarchy) = zg.hierarchy_for(mz)
        && let Some(route_zones) = hierarchy.level(query.route_level)
    {
        //42CB22..42CB3F rejects unequal native base labels before precheck.
        if !zones_match {
            return Err(if entry.raw_equal.is_some() {
                PathSearchFailure::NativeEntryRejected
            } else {
                PathSearchFailure::CompatibilityZoneRejected
            });
        }
        let start_zone = zg
            .hierarchy_zone_at_native(0, entry.hierarchy_start)
            .ok_or(PathSearchFailure::MissingHierarchyCell)?;
        let goal_zone = zg
            .hierarchy_zone_at_native(0, entry.hierarchy_goal)
            .ok_or(PathSearchFailure::MissingHierarchyCell)?;
        let precheck = CorridorPrecheck {
            zone_grid: zg,
            hierarchy,
            route_level: query.route_level,
            route_zones,
            blocker_neighbor_counts,
            start_zone,
            goal_zone,
            movement_zone: movement_zone.unwrap_or(mz),
            threat_coefficient: foot_entry
                .finishing_threat_coefficient()
                .map_err(PathSearchFailure::CellEntryUnavailable)?,
            threat_memo,
        };
        // The zones match, so a failed precheck clears allowHS and still
        // runs the cell A*. The exclusions start empty (0x42C912..0x42C925).
        return Ok(precheck
            .run(&ZonePrecheckExclusions::default(), foot_entry, query.start)?
            .map(|corridor| (precheck, corridor)));
    }

    // Same-zone precheck failures still run cell A*; a cross-zone one aborts
    // unless an explicit tube joins the endpoints.
    if zg.can_reach(
        mz,
        query.start,
        query.start_layer,
        query.goal,
        query.goal_layer,
    ) || zones_match
        || can_reach_through_explicit_tube(
            zg,
            mz,
            query.start,
            query.start_layer,
            query.goal,
            resolved_terrain,
        )
    {
        return Ok(None);
    }
    log::trace!(
        "zone_search: unreachable {:?} ({:?} layer={:?} -> {:?}), skipping A*",
        mz,
        query.start,
        query.start_layer,
        query.goal,
    );
    Err(PathSearchFailure::CompatibilityZoneRejected)
}

/// [`find_layered_path_zoned_marker_detailed`] asking [`super::WalkableEntry`].
#[cfg(any(test, feature = "test-support"))]
pub fn find_layered_path_zoned_marker(
    grid: &PathGrid,
    start: (u16, u16),
    start_layer: MovementLayer,
    goal: (u16, u16),
    zone_grid: Option<&ZoneGrid>,
    mz: MovementZone,
    movement_zone: Option<MovementZone>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    marker_overlay: Option<&SearchMarkerOverlay>,
    blocker_neighbor_counts: Option<BlockerView<'_>>,
    allow_zone_hierarchy: bool,
    playfield_bounds: Option<PlayfieldBounds>,
) -> Option<Vec<LayeredPathStep>> {
    find_layered_path_zoned_marker_detailed(
        grid,
        start,
        start_layer,
        goal,
        zone_grid,
        mz,
        movement_zone,
        resolved_terrain,
        marker_overlay,
        blocker_neighbor_counts,
        MoverSearchFacts {
            urgency: 0,
            foot_entry: &super::WalkableEntry::new(grid),
        },
        allow_zone_hierarchy,
        playfield_bounds,
    )
    .ok()
}

#[cfg(any(test, feature = "test-support"))]
pub fn find_layered_path_zoned_marker_detailed(
    grid: &PathGrid,
    start: (u16, u16),
    start_layer: MovementLayer,
    goal: (u16, u16),
    zone_grid: Option<&ZoneGrid>,
    mz: MovementZone,
    movement_zone: Option<MovementZone>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    marker_overlay: Option<&SearchMarkerOverlay>,
    blocker_neighbor_counts: Option<BlockerView<'_>>,
    facts: MoverSearchFacts<'_>,
    allow_zone_hierarchy: bool,
    playfield_bounds: Option<PlayfieldBounds>,
) -> Result<Vec<LayeredPathStep>, PathSearchFailure> {
    find_layered_path_zoned_marker_detailed_with(
        grid,
        start,
        start_layer,
        goal,
        zone_grid,
        mz,
        movement_zone,
        resolved_terrain,
        marker_overlay,
        blocker_neighbor_counts,
        facts.urgency,
        facts.foot_entry,
        allow_zone_hierarchy,
        playfield_bounds,
        None,
    )
}

#[allow(
    clippy::too_many_arguments,
    reason = "mirrors native zoned pathfinder entry signature"
)]
pub fn find_layered_path_zoned_marker_detailed_with<E: super::SearchFootEntry + ?Sized>(
    grid: &PathGrid,
    start: (u16, u16),
    start_layer: MovementLayer,
    goal: (u16, u16),
    zone_grid: Option<&ZoneGrid>,
    mz: MovementZone,
    movement_zone: Option<MovementZone>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    marker_overlay: Option<&SearchMarkerOverlay>,
    blocker_neighbor_counts: Option<BlockerView<'_>>,
    urgency: u8,
    foot_entry: &E,
    allow_zone_hierarchy: bool,
    playfield_bounds: Option<PlayfieldBounds>,
    threat_memo: Option<&ThreatPrecheckMemo>,
) -> Result<Vec<LayeredPathStep>, PathSearchFailure> {
    // AStar_pathfind_search 0x0042CACC..0x0042CAEC bypasses the
    // hierarchy for trains, an unset Techno+0x3D5 byte or a Foot that may
    // leave the playfield. The Foot search supplies that decision.
    let entry = prepare_native_path_entry(
        zone_grid,
        resolved_terrain,
        movement_zone.unwrap_or(mz),
        start,
        start_layer == MovementLayer::Bridge,
        goal,
        allow_zone_hierarchy,
        playfield_bounds,
    );
    find_layered_path_after_entry_with(
        grid,
        start,
        start_layer,
        goal,
        &entry,
        zone_grid,
        mz,
        movement_zone,
        resolved_terrain,
        marker_overlay,
        urgency,
        foot_entry,
        blocker_neighbor_counts,
        playfield_bounds,
        threat_memo,
    )
}

/// The search after `prepare_native_path_entry`: the zone ladder over `entry`,
/// then the cell A* from `start_layer`, tried again while it fails
/// (`0x0042CB8B..0x0042CCCB`).
///
/// A failed corridor search runs `UpdateHierarchicalEdges` from its
/// progress cell, which excludes zone pairs or clears `+0x38`
/// ([`precheck_retry`]). With tries left, a cleared `+0x38` runs the plain
/// cell A* once more, whatever it returns (`0x0042CC9B` -> `0x0042CBA5`), and
/// otherwise `Zone_precheck` runs again under the exclusions; a failed one
/// ends the search. The exclusions, `+0x38` and the routes live for this one
/// search: native resets them as it starts (`0x0042C909`, `0x0042C912`) and
/// each passed precheck rewrites the routes. The reset `0x0042A5B0` after
/// each update (`0x0042CC80`) gives the next precheck and cell search fresh
/// marks, as each run here builds its own. The debug logs at `0x0042CBDE`
/// and `0x0042CC65` are not ported.
#[cfg(any(test, feature = "test-support"))]
#[allow(
    clippy::too_many_arguments,
    reason = "mirrors native zoned pathfinder entry signature"
)]
pub fn find_layered_path_after_entry(
    grid: &PathGrid,
    start: (u16, u16),
    start_layer: MovementLayer,
    goal: (u16, u16),
    entry: &NativePathEntry,
    zone_grid: Option<&ZoneGrid>,
    mz: MovementZone,
    movement_zone: Option<MovementZone>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    marker_overlay: Option<&SearchMarkerOverlay>,
    facts: MoverSearchFacts<'_>,
    blocker_neighbor_counts: Option<BlockerView<'_>>,
    playfield_bounds: Option<PlayfieldBounds>,
) -> Result<Vec<LayeredPathStep>, PathSearchFailure> {
    find_layered_path_after_entry_with(
        grid,
        start,
        start_layer,
        goal,
        entry,
        zone_grid,
        mz,
        movement_zone,
        resolved_terrain,
        marker_overlay,
        facts.urgency,
        facts.foot_entry,
        blocker_neighbor_counts,
        playfield_bounds,
        None,
    )
}

#[allow(
    clippy::too_many_arguments,
    reason = "mirrors native zoned pathfinder entry signature"
)]
fn find_layered_path_after_entry_with<E: super::SearchFootEntry + ?Sized>(
    grid: &PathGrid,
    start: (u16, u16),
    start_layer: MovementLayer,
    goal: (u16, u16),
    entry: &NativePathEntry,
    zone_grid: Option<&ZoneGrid>,
    mz: MovementZone,
    movement_zone: Option<MovementZone>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    marker_overlay: Option<&SearchMarkerOverlay>,
    urgency: u8,
    foot_entry: &E,
    blocker_neighbor_counts: Option<BlockerView<'_>>,
    playfield_bounds: Option<PlayfieldBounds>,
    threat_memo: Option<&ThreatPrecheckMemo>,
) -> Result<Vec<LayeredPathStep>, PathSearchFailure> {
    let layer = |bridge: bool| {
        if bridge {
            MovementLayer::Bridge
        } else {
            MovementLayer::Ground
        }
    };
    let foot_entry_dyn: &dyn super::SearchFootEntry = &foot_entry;
    // A driver keeps its crossing lane if the next window ends short.
    // The full ladder stays available to searches that may retry a blocked edge.
    let windowed = !entry.goal_bridge
        && foot_entry.corridor_window().is_some_and(|window| {
            window > 0
                && (start_layer == MovementLayer::Ground
                    || (start_layer == MovementLayer::Bridge
                        && foot_entry.corridor_driver()
                        && start.0.abs_diff(goal.0).max(start.1.abs_diff(goal.1)) > window))
        });
    // The XY-only corridor can assign an intersection to the other bridge.
    // Use the ordinary unrestricted search for maps with explicit spans.
    let admitted = if resolved_terrain.is_some_and(|t| t.bridge_spans().is_some()) {
        None
    } else {
        admit_zone_search(
            zone_grid,
            mz,
            movement_zone,
            resolved_terrain,
            blocker_neighbor_counts,
            &ZoneLadderQuery {
                start,
                start_layer: layer(start_layer == MovementLayer::Bridge),
                goal,
                goal_layer: layer(entry.goal_bridge),
                entry,
                route_level: if windowed { 1 } else { 0 },
            },
            foot_entry_dyn,
            threat_memo,
        )?
    };
    let search = |hierarchy: Option<(HierarchyGate<'_>, &mut RouteProgress)>| {
        find_layered_path_marker_with(
            grid,
            start,
            start_layer,
            goal,
            hierarchy,
            resolved_terrain,
            marker_overlay,
            urgency,
            foot_entry,
        )
    };
    let Some((precheck, mut corridor)) = admitted else {
        return search(None);
    };
    if windowed {
        // The soft corridor can release every boundary edge, including a
        // detour around a moving queue. It needs no exclusion flood or retry.
        return super::core::astar_search_along_route_in::<_, true>(
            grid,
            start,
            start_layer,
            goal,
            foot_entry,
            marker_overlay,
            urgency,
            Some(corridor.gate().0),
            resolved_terrain,
            None,
        );
    }
    let tries_allowed = if foot_entry.bounded_search() {
        BOUNDED_CELL_SEARCH_TRIES
    } else {
        CELL_SEARCH_TRIES
    };
    let mut exclusions = ZonePrecheckExclusions::default();
    let mut tries = 0;
    loop {
        match search(Some(corridor.gate())) {
            Err(PathSearchFailure::CellSearchExhausted) => {}
            found => return found,
        }
        tries += 1;
        let retry = precheck_retry::RetryInputs {
            zone_grid: precheck.zone_grid,
            hierarchy: precheck.hierarchy,
            terrain: resolved_terrain.ok_or_else(|| {
                PathSearchFailure::CellEntryUnavailable(
                    "the hierarchy retry floods map cells".into(),
                )
            })?,
            bounds: playfield_bounds,
            movement_zone: precheck.movement_zone,
            foot_entry: foot_entry_dyn,
        };
        let hierarchy_usable = precheck_retry::update_hierarchical_edges(
            &retry,
            &corridor.routes,
            corridor.progress.cell,
            &mut exclusions,
        )?;
        if tries >= tries_allowed {
            return Err(PathSearchFailure::CellSearchExhausted);
        }
        if !hierarchy_usable {
            return search(None);
        }
        corridor = precheck
            .run(&exclusions, foot_entry_dyn, start)?
            .ok_or(PathSearchFailure::CellSearchExhausted)?;
    }
}
