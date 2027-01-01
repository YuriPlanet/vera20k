//! Movement path management — the Foot's core path search for the movement
//! tick.
//!
//! Every `FootClass::Find_Path` (`0x004D3920`) reaches one core search, for
//! every Foot class: `FootClass::Run_AStar` (`0x004CBBA0`), then
//! `AStar_pathfind_search` (`0x0042C900`) from the Foot's OnBridge layer.
//! [`find_move_path`] runs it and the native finishing passes.

use crate::rules::locomotor_type::MovementZone;
use crate::sim::movement::locomotor::MovementLayer;
#[path = "path_finishing.rs"]
mod path_finishing;
use crate::sim::pathfinding::SearchMarkerOverlay;
use crate::sim::pathfinding::zone_hierarchy::ThreatPrecheckMemo;
use crate::sim::pathfinding::zone_search;

use crate::sim::movement::movement_state::PathfindingContext;

/// Internal request failures retain the layer where the return originated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MovePathFailure {
    MissingGrid,
    /// A malformed retained direction or tube index that 429780 would read
    /// beyond the represented direction table or tube registry.
    UnrepresentedPrefix,
    Search(zone_search::PathSearchFailure),
}

/// The core search of `FootClass::Find_Path` (`0x004D3920`) for every Foot
/// class: `FootClass::Run_AStar` (`0x004CBBA0`, called only at `0x004D3E4B`)
/// runs `AStar_pathfind_search` (`0x0042C900`) once, from `start_layer`, the
/// Foot's OnBridge layer (`+0x8C`). Nothing on that chain picks a search by
/// locomotor. The search's own class tests are the Aircraft heights
/// (`0x00429AF9`, `0x00429B2A`), the JumpJet infantry precheck row
/// (`0x0042CA43`) and the A*'s Passive Unit test (`0x00429D2F`, ported as
/// `is_passive_unit`). Neither an Aircraft nor a JumpJet infantry reaches
/// Find_Path in retail (`astar_search` and `zone_search` record both).
#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn find_move_path(
    ctx: PathfindingContext<'_>,
    start: (u16, u16),
    start_layer: MovementLayer,
    goal: (u16, u16),
    zone_mz: MovementZone,
    movement_zone: Option<MovementZone>,
    marker_overlay: Option<&SearchMarkerOverlay>,
    urgency: u8,
    allow_zone_hierarchy: bool,
    foot_entry: &dyn crate::sim::pathfinding::SearchFootEntry,
) -> Result<Vec<i32>, MovePathFailure> {
    find_move_path_with(
        ctx,
        start,
        start_layer,
        goal,
        zone_mz,
        movement_zone,
        marker_overlay,
        urgency,
        allow_zone_hierarchy,
        foot_entry,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn find_move_path_with<E: crate::sim::pathfinding::SearchFootEntry + ?Sized>(
    ctx: PathfindingContext<'_>,
    start: (u16, u16),
    start_layer: MovementLayer,
    goal: (u16, u16),
    zone_mz: MovementZone,
    movement_zone: Option<MovementZone>,
    marker_overlay: Option<&SearchMarkerOverlay>,
    urgency: u8,
    allow_zone_hierarchy: bool,
    foot_entry: &E,
    threat_memo: Option<&ThreatPrecheckMemo>,
) -> Result<Vec<i32>, MovePathFailure> {
    let grid = ctx.path_grid.ok_or(MovePathFailure::MissingGrid)?;
    let zone_grid = ctx.zone_grid;
    let path = zone_search::find_layered_path_zoned_marker_detailed_with(
        grid,
        start,
        start_layer,
        goal,
        zone_grid,
        zone_mz,
        movement_zone,
        ctx.resolved_terrain,
        marker_overlay,
        ctx.blocker_neighbor_counts,
        urgency,
        foot_entry,
        allow_zone_hierarchy,
        ctx.playfield_bounds,
        threat_memo,
    )
    .map_err(MovePathFailure::Search)?;
    log::trace!(
        "find_move_path: A* succeeded ({:?}→{:?}), {} steps",
        start,
        goal,
        path.len(),
    );
    // The queue owns the copy limit. A refined corridor may end on an
    // intermediate cell, leaving the original destination in place.
    path_finishing::finish(path, ctx, grid, &foot_entry, marker_overlay).map_err(|cause| {
        MovePathFailure::Search(zone_search::PathSearchFailure::CellEntryUnavailable(cause))
    })
}

#[cfg(all(test, tests_sim_movement_core))]
mod tests {
    use super::*;

    use crate::sim::pathfinding::{PathGrid, SearchEntryQuery, SearchFootEntry};

    #[test]
    fn finished_directions_can_cross_the_represented_grid_border() {
        // Reproduce the supplied descriptor chain of the native 0x42A406 tail.
        // The A* may expand only NE, SE, N. The finishing Unit admits its
        // queries, including the Dummy at (32, 9), as in the native run.
        struct BorderEntry;
        impl SearchFootEntry for BorderEntry {
            fn classify(&self, query: SearchEntryQuery) -> Result<u8, String> {
                let allowed = match query.from {
                    Some((29, 11)) => query.direction == 1,
                    Some((30, 10)) => query.direction == 3,
                    Some((31, 11)) => query.direction == 0,
                    None => true,
                    _ => false,
                };
                Ok(if allowed { 0 } else { 7 })
            }

            fn is_passive_unit(&self) -> bool {
                true // do not end the search at the first refused approach to the goal
            }

            fn finishing_threat_coefficient(
                &self,
            ) -> Result<crate::util::native_x87::NativeF64Bits, String> {
                Ok(crate::util::native_x87::NativeF64Bits::POSITIVE_ZERO)
            }

            fn finishing_house_threat(&self, _: (i16, i16)) -> Result<i32, String> {
                Ok(0)
            }
        }

        let terrain = crate::map::resolved_terrain::test_flat_ground_grid(32);
        let grid = PathGrid::from_resolved_terrain(&terrain);
        let path = find_move_path(
            PathfindingContext {
                path_grid: Some(&grid),
                zone_grid: None,
                resolved_terrain: Some(&terrain),
                playfield_bounds: None,
                blocker_neighbor_counts: None,
            },
            (29, 11),
            MovementLayer::Ground,
            (31, 10),
            MovementZone::Normal,
            Some(MovementZone::Normal),
            None,
            0,
            true,
            &BorderEntry,
        )
        .expect("the finished route reaches the Foot");
        let mut queue = crate::sim::components::FootPathQueue::default();
        queue.install_directions(&path, false);
        assert_eq!(queue.remaining_directions(), &[2, 1, 1]);
    }

    #[test]
    fn gsi_04_12_layered_failure_does_not_retry_flat_ground_path() {
        // Foot `0x004D9C60` refuses a step from deck height down to a plain
        // ground neighbour (a height difference of four without the target's
        // `0x300` flags). This receiver answers that refusal for every step
        // from a nonzero height and admits the rest.
        struct DeckStepRefused;
        impl SearchFootEntry for DeckStepRefused {
            fn classify(&self, query: SearchEntryQuery) -> Result<u8, String> {
                Ok(if query.path_height == 0 { 0 } else { 7 })
            }
            fn finishing_threat_coefficient(
                &self,
            ) -> Result<crate::util::native_x87::NativeF64Bits, String> {
                Ok(crate::util::native_x87::NativeF64Bits::POSITIVE_ZERO)
            }
            fn finishing_house_threat(&self, _coord: (i16, i16)) -> Result<i32, String> {
                Ok(0)
            }
        }
        let mut grid = PathGrid::test_all_passable(3, 1);
        // Start on a non-transition bridge deck. The A* from the deck cannot
        // descend directly to the ground-only neighbor, while a search from
        // the ground plane of the same coordinate finds (0..=2, 0).
        grid.set_cell_for_test(0, 0, 0, true, false);
        assert!(grid.is_walkable(2, 0), "goal must remain ground-walkable");

        let ground = find_move_path(
            PathfindingContext {
                path_grid: Some(&grid),
                zone_grid: None,
                resolved_terrain: None,
                playfield_bounds: None,
                blocker_neighbor_counts: None,
            },
            (0, 0),
            MovementLayer::Ground,
            (2, 0),
            MovementZone::Normal,
            Some(MovementZone::Normal),
            None,
            0,
            true,
            &DeckStepRefused,
        )
        .expect("fixture must prove a ground-plane search could succeed");
        assert_eq!(ground, [2, 2]);

        let deck = find_move_path(
            PathfindingContext {
                path_grid: Some(&grid),
                zone_grid: None,
                resolved_terrain: None,
                playfield_bounds: None,
                blocker_neighbor_counts: None,
            },
            (0, 0),
            MovementLayer::Bridge,
            (2, 0),
            MovementZone::Normal,
            Some(MovementZone::Normal),
            None,
            0,
            true,
            &DeckStepRefused,
        );

        assert!(
            deck.is_err(),
            "a failed deck search must remain failed instead of launching a second ground A*"
        );
    }
}
