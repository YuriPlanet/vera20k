//! Locomotor movement and its shared Foot/coordinate owners.
//!
//! Native-frame visits execute the retained locomotor state: Drive/Ship use
//! their track hosts and Walk pays a polar step toward its accepted head.
//! Other locomotors run their own Process hosts. Coordinate and occupation
//! transactions publish the resulting whole-cell crossings.
//!
//! ## Coordinate update
//! Movement advances `rx`/`ry`/`sub_x`/`sub_y` only. Screen position is not
//! stored and not written here — `render::locomotor_visual::screen_position`
//! derives it from these leptons on read, which is what gives smooth sub-cell
//! movement without render interpolation.
//!
//! ## Facing
//! RA2 uses a 0-255 screen-relative DirStruct byte: 0=north on screen (iso -x,-y),
//! 64=east on screen (iso +x,-y), 128=south on screen (iso +x,+y),
//! 192=west on screen (iso -x,+y). The full 16-bit heading is the body
//! FacingClass (`GameEntity::body_facing`, `+0x388`), each Techno's only copy;
//! byte readers take its high byte.
//!
//! ## Sub-modules
//! - `movement_commands` — the class setters' shared Move_To tails; no order
//!   searches a route
//! - `foot_path` — the shared `FootClass::Find_Path` (0x4D3920) owner that a
//!   Walk or Drive/Ship no-queue Process request runs at Simulation level
//! - `walk_path` / `track_path` — the Walk and Drive/Ship continuations after
//!   Find_Path and the class receivers they reach
//! - `track_continuation` — the Drive/Ship Process continuing into
//!   Process_Movement and Process_Track(1) after a track ends in the same call
//! - `movement_tick` — per-tick ground movement state machine (the main loop)
//!
//! ## Dependency rules
//! - Part of sim/ — depends on sim/entity_store, sim/game_entity, sim/pathfinding.
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

use crate::map::entities::EntityCategory;
#[cfg(any(test, feature = "test-support"))]
use crate::map::houses::HouseAllianceMap;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::locomotor_type::{LocomotorKind, MovementZone, SpeedType};
use crate::sim::cell_rect::PlayfieldBounds;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::entity_store::EntityStore;
use crate::sim::pathfinding::PathGrid;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::pathfinding::terrain_speed::TerrainSpeedConfig;
use crate::sim::pathfinding::zone_map::ZoneGrid;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::rng::SimRng;

// --- Internal submodules ---
pub mod at_coord;
mod building_coordinate;
pub(crate) use building_coordinate::exit_coordinate as building_exit_coordinate;
pub(crate) use building_coordinate::{factory_exit_track_coordinate, war_factory_exit_cell};
mod cell_contact;
mod drive_locomotion;
mod foot_approach;
pub(crate) use foot_approach::{
    ApproachBatch, ApproachThreatMemoCache, answer_batched_approaches, approach_target_is_noop,
};
mod foot_coordinate;
pub mod foot_mark;
pub mod foot_path;
pub(crate) use foot_path::foot_can_reach_navigation_cell;
#[cfg(all(test, tests_sim_movement))]
mod foot_path_window_tests;
#[cfg(all(test, tests_sim_movement))]
mod navcom_threat_tests;
pub(crate) use drive_locomotion::drive_do_turn;
#[cfg(test)] // shared by test groups
pub(crate) mod approach_oracle_seam;
pub(crate) use foot_path::Code2Chain;
#[cfg(any(test, feature = "test-support"))]
pub use foot_path::FindPathResult;
#[cfg(test)]
pub(crate) use foot_path::FootPathOutcome;
pub use foot_path::coord_cell;
pub(crate) use track_fresh::{ProcessMovementArgs};
pub use track_fresh::BlockingObject;
mod foot_range_stop;
mod foot_speed;
pub mod ground_pose;
pub mod infantry_action;
pub use vera20k_sim_world::sim::movement::infantry_entry;
mod infantry_jumpjet_destination;
mod infantry_scatter;
pub(crate) mod locomotor_owner;
pub(crate) use vera20k_sim_world::sim::movement::locomotor_ready;
mod locomotor_turn;
pub(crate) use locomotor_turn::locomotor_do_turn;
#[cfg(any(test, feature = "test-support"))]
pub use locomotor_turn::locomotor_do_turn_for_test;
mod mech;
pub(crate) use mech::MechHead;
pub mod motion_query;
pub use vera20k_sim_world::sim::movement::movement_bridge;
pub(crate) mod movement_commands;
mod movement_path;
mod movement_step;
pub mod movement_tick;
mod nav_list;
pub mod navcom;
pub(crate) mod parallel_pass;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use navcom::set_walk_destination_coord;
pub use navcom::{building_dock_cell, building_dock_coordinate, nav_target_coordinate};
#[cfg(test)] // shared by test groups
pub(crate) mod fresh_oracle_seam;
pub mod path_batch;
pub use path_batch::PathBatchStats;
pub mod path_markers;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use path_markers::fixture_path_replay;
mod per_cell;
pub use per_cell::PerCellReason;
pub(crate) mod ready_producer;
mod scatter;
#[cfg(any(test, feature = "test-support"))]
pub use infantry_scatter::answered_process;
pub(crate) use scatter::{DamageRetaliation};
pub use scatter::ScatterFlags;
mod burrowing;
#[cfg(all(test, tests_sim_movement))]
mod burrowing_tests;
mod scatter_cell;
pub mod slope_transition;
mod track_continuation;
mod track_fresh;
use vera20k_sim_world::sim::movement::track_fresh_dispatch;
pub(crate) mod track_head;
mod track_host;
mod track_path;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use teleport_chrono::ChronoAnswer;
pub(crate) use teleport_chrono::ChronoWalk;
pub(crate) use track_path::SetterForceReassign;
pub(crate) use walk_path::FailedWalkStage;
pub mod track_process;
mod track_speed;
pub(crate) mod track_turn;
pub use vera20k_sim_world::sim::movement::tunnel_movement;
mod tunnel_process;
#[cfg(all(test, tests_sim_movement))]
mod tunnel_tests;
mod walk_admission;
pub(crate) mod walk_head;
mod walk_host;
mod walk_path;
mod walk_step;

// --- Movement-related modules (public API) ---
pub mod air_movement;
pub mod bump_crush;
pub mod drive_track;
pub use vera20k_sim_world::sim::movement::facing_class;
pub use vera20k_sim_world::sim::movement::fly_height;
pub use vera20k_sim_world::sim::movement::group_destination;
pub mod hover;
pub mod jumpjet_movement;
pub mod locomotion;
pub use vera20k_sim_world::sim::movement::locomotor;
#[cfg(all(test, tests_sim_movement))]
#[path = "locomotor_tests.rs"]
mod locomotor_tests;
pub mod parachute_descent;
pub use vera20k_sim_world::sim::movement::rocket_movement;
mod teleport_chrono;
pub mod teleport_movement;
pub mod tube_movement;
pub mod turret;

pub use facing_class::FacingClass;

#[cfg(any(test, feature = "test-support"))]
pub use drive_locomotion::{DriveLocomotionRuntime, ShipLocomotionRuntime};
#[cfg(any(test, feature = "test-support"))]
pub use foot_speed::owner_current_speed_from_fraction;
pub use foot_speed::owner_speed_bonus;
pub use foot_speed::{SpeedRules, owner_current_speed};

pub(crate) use foot_approach::approach_deploy_tail;
pub use movement_commands::DestinationTiming;
pub(crate) use movement_commands::can_accept_destination;
pub use movement_commands::movement_goal_cell;
#[cfg(test)]
pub(crate) use movement_commands::prepare_walk_destination;
pub use navcom::target_cell_coord;
#[cfg(any(test, feature = "test-support"))]
pub use navcom::track_stop_moving;
// Legacy batch tick used by focused movement fixtures.
pub(crate) use foot_approach::owns_foot_approach;
pub use foot_coordinate::foot_current_coordinate;
pub use foot_coordinate::foot_navigation_coordinate;
pub(crate) use foot_coordinate::foot_should_be_on_bridge;
#[cfg(any(test, feature = "test-support"))]
pub use foot_path::estimate_zone_cost;
pub(crate) use foot_path::estimate_zone_cost_in_query;
#[cfg(test)]
pub(crate) use foot_path::find_path_goal_for_answer;
pub use foot_path::foot_allows_outside_playfield;
pub(crate) use foot_path::foot_is_in_same_zone_as;
pub(crate) use foot_path::foot_path_request_runs;
#[cfg(any(test, feature = "test-support"))]
pub use foot_path::foot_path_zone_precheck;
pub(crate) use foot_path::foot_stop_driver;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use foot_speed::current_speed_for_test;
pub(crate) use infantry_scatter::infantry_destination_inputs_available;
pub(crate) use infantry_scatter::infantry_setter_receiver;
pub(crate) use infantry_scatter::set_infantry_null_destination;
pub(crate) use mech::process_mech_head;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use movement_tick::tick_movement_with_grids;
pub(crate) use nav_list::area_guard_navigation_head;
pub(crate) use nav_list::handle_navigation_list;
pub(crate) use nav_list::queue_navigation_list;
pub(crate) use scatter::foot_idle_scatter;
pub(crate) use scatter::receive_damage_scatter;
pub(crate) use scatter::scatter_cell_objects;
pub(crate) use scatter::scatter_target_cell_from;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use teleport_chrono::chrono_place;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use teleport_chrono::chrono_update_position;
pub(crate) use track_continuation::begin_track_end_continuation;
pub use track_fresh::find_blocking_object;
pub(crate) use track_fresh::scatter_cell_contacts;
pub(crate) use track_host::force_track;
pub(crate) use track_host::track_process_prefix;
pub(crate) use track_path::assign_null_destination;
pub(crate) use track_path::complete_pending_order;
pub(crate) use track_path::set_unit_null_destination;
pub(crate) use track_path::unit_setter_receiver;
pub(crate) use tunnel_process::tunnel_cell_allows_burrowing;
pub(crate) use tunnel_process::tunnel_move_to;
#[cfg(test)]
pub(crate) use walk_host::finish_walk_navigation;
pub(crate) use walk_host::run_walk_boundary;
pub(crate) use walk_path::infantry_stop_driver;
pub(crate) use walk_path::walk_stop_moving;

// ---------------------------------------------------------------------------
// Types — shared across movement submodules
// ---------------------------------------------------------------------------

/// Read-only grid/terrain environment for pathfinding and movement decisions.
#[derive(Clone, Copy)]
pub(super) struct PathfindingContext<'a> {
    pub path_grid: Option<&'a PathGrid>,
    pub zone_grid: Option<&'a ZoneGrid>,
    pub resolved_terrain: Option<&'a ResolvedTerrainGrid>,
    pub playfield_bounds: Option<PlayfieldBounds>,
    pub blocker_neighbor_counts: Option<&'a crate::sim::pathfinding::BlockerNeighborCounts>,
}

/// Snapshot of mover properties taken before the inner movement loop.
/// Avoids repeated `entities.get()` calls and survives across the mutable/immutable
/// borrow boundary (lines ~211–920 hold `&mut GameEntity`, lines ~920–1230 release
/// the borrow for `&EntityStore` lookups).
pub(super) struct MoverSnapshot {
    pub category: EntityCategory,
    pub speed_type: Option<SpeedType>,
    pub movement_zone: MovementZone,
    pub omni_crusher: bool,
    pub regular_crusher: bool,
    /// The installed locomotor's active kind.
    pub locomotor_kind: Option<LocomotorKind>,
    /// Native AStar hierarchy admission reads the stored TechnoClass+0x3D5
    /// byte. False under live MapClass authority bypasses hierarchy and runs
    /// the plain cell A*; headless fixtures without authority retain hierarchy.
    pub allow_zone_hierarchy: bool,
}

/// Per-tick movement diagnostics — returned by `tick_movement_with_grids`.
#[derive(Debug, Default, Clone, Copy)]
pub struct MovementTickStats {
    pub movers_total: u32,
    pub moved_steps: u32,
}

impl MovementTickStats {
    pub(crate) fn merge(&mut self, other: Self) {
        self.movers_total = self.movers_total.saturating_add(other.movers_total);
        self.moved_steps = self.moved_steps.saturating_add(other.moved_steps);
    }
}

// ---------------------------------------------------------------------------
// Public utilities
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Tick entry points (thin wrappers)
// ---------------------------------------------------------------------------

/// Run one ground movement visit for every entity, in id order.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn tick_movement(
    entities: &mut EntityStore,
    interner: &mut crate::sim::intern::StringInterner,
) {
    let empty_alliances: HouseAllianceMap = HouseAllianceMap::new();
    let mut rng: SimRng = SimRng::new(0);
    let mut empty_occupancy = crate::sim::occupancy::OccupancyGrid::new();
    let _ = tick_movement_with_grid(
        entities,
        None,
        &empty_alliances,
        &mut empty_occupancy,
        &mut rng,
        0, // sim_tick not available in test-only wrapper
        interner,
    );
}

/// Advance movement and perform deterministic blocked-cell recovery.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn tick_movement_with_grid(
    entities: &mut EntityStore,
    path_grid: Option<&PathGrid>,
    alliances: &HouseAllianceMap,
    occupancy: &mut crate::sim::occupancy::OccupancyGrid,
    rng: &mut SimRng,
    sim_tick: u64,
    interner: &mut crate::sim::intern::StringInterner,
) -> MovementTickStats {
    let mut sound_events: Vec<crate::sim::world::SimSoundEvent> = Vec::new();
    let mut raw_cell_occupation = crate::sim::occupancy::RawCellOccupationGrid::new();
    tick_movement_with_grids(
        entities,
        None,
        path_grid,
        alliances,
        occupancy,
        &mut raw_cell_occupation,
        rng,
        sim_tick,
        sim_tick as u32, // native-frame proxy (test-only wrapper: 1 frame/tick)
        None,            // No zone grid in legacy wrapper
        None,            // No resolved terrain in legacy wrapper
        None,            // No playfield bounds in legacy wrapper
        &TerrainSpeedConfig::default(),
        interner,
        None, // No RuleSet in legacy wrapper — crush sounds suppressed
        &mut sound_events,
    )
}

// ---------------------------------------------------------------------------
// Internal helpers — shared across movement submodules
// ---------------------------------------------------------------------------

#[cfg(all(test, tests_sim_movement))]
mod balloon_hover_tests;
#[cfg(any(test, feature = "test-support"))] // shared with the crates above
pub mod bridge_layer_fixture;
#[cfg(all(test, any(tests_sim_movement, tests_sim_h_o, tests_sim_combat_a_c)))]
pub(crate) mod bridge_layer_oracle_tests;
#[cfg(all(test, tests_sim_movement))]
mod ground_pose_tests;
#[cfg(all(test, tests_sim_movement))]
mod movement_tests;

#[cfg(all(test, tests_sim_movement))]
mod foot_timer_migration_tests;

#[cfg(all(test, tests_sim_movement))]
mod drop_as_bomb_oracle_tests;

#[cfg(all(test, tests_sim_movement))]
mod paratrooper_crush_tests;
