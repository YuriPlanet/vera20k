//! Ground movement tick — the per-tick state machine for all ground/bridge entities.
//!
//! Prepares and resumes one production object visit: rotation, speed inputs
//! and fresh head selection.
//! Retained Drive/Ship tracks execute through track_host. The batch entry
//! points are test adapters.
//!
//! Pass preparation is separate from ordinary mover advancement: entry work
//! executes once and returns owned scheduling/cache state. Point callbacks need
//! their own continuation inside the movement call, without repeating entry work.
//! Geometry, admission and occupation remain with their dedicated modules.
//!
//! ## Dependency rules
//! - Internal to sim/movement — called via re-export in mod.rs.

#[cfg(any(test, feature = "test-support"))]
use crate::map::houses::HouseAllianceMap;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::locomotor_type::{LocomotorKind, MovementZone};
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::entity_store::EntityStore;
use crate::sim::infantry;
use crate::sim::pathfinding::PathGrid;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::pathfinding::terrain_speed::TerrainSpeedConfig;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::pathfinding::zone_map::ZoneGrid;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::rng::SimRng;

pub use super::blockers::MovementPassCache;
use super::locomotor::MovementLayer;
use super::movement_step;
use super::{MovementTickStats, MoverSnapshot, PathfindingContext};
#[cfg(any(test, feature = "test-support"))]
use crate::sim::occupancy::{OccupancyGrid, RawCellOccupationGrid};

/// Build a read-only snapshot of the mover's properties before entering the
/// inner movement loop. This avoids repeated `entities.get()` calls and keeps
/// the data available across the mutable/immutable borrow boundary.
///
/// VERA-only: a per-visit copy of the mover's class, locomotor kind,
/// MovementZone and playfield facts. Nothing writes
/// it back; the entity's records stay the source of truth.
pub(super) fn snapshot_mover(
    entities: &EntityStore,
    entity_id: u64,
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
) -> Option<MoverSnapshot> {
    let (slot, e) = entities.get_in_hot_slot(entity_id)?;
    let status = entities.status_at(slot);
    Some(MoverSnapshot {
        category: e.category(),
        movement_zone: e
            .locomotor
            .as_ref()
            .map(|l| l.movement_zone())
            .unwrap_or(MovementZone::Normal),
        locomotor_kind: e.locomotor.as_ref().map(|l| l.active_kind()),
        allow_zone_hierarchy: playfield_bounds.is_none() || status.in_playfield(),
    })
}

/// The map inputs a movement pass reads. Its searches run at the Simulation
/// (`FootPathRequest`), which brings its own search context current.
#[derive(Clone, Copy)]
struct PassGrids<'a> {
    path_grid: Option<&'a PathGrid>,
    resolved_terrain: Option<&'a ResolvedTerrainGrid>,
    playfield_bounds: Option<PlayfieldBounds>,
}

/// Owned one-time mover inputs retained across a synchronous Foot path request.
/// Resuming does not repeat the Process timer/preparation prefix or count a new
/// mover visit. These are stack continuation values, not another path owner.
struct OrdinaryMoverVisit {
    snap: MoverSnapshot,
    walk_position_before_step: Option<crate::sim::components::Position>,
    prone_crawls: Option<bool>,
    /// Phobos `ProneSpeed` for the same prone infantryman.
    prone_multiplier: Option<f64>,
    /// Walk75AEC0 argument1: the outer call may retry a refused head once.
    walk_retry_allowed: bool,
}

/// Synchronous Walk fresh-head request: the tube word (75B302) and then
/// Can_Enter_Cell (75B690). The pending pass releases the mutable mover
/// before either, since both need the whole live Foot. A tube word or a
/// clear answer finishes fresh-head selection in that same Process; a
/// recursive refusal reuses the retained visit through FootPathRequest.
pub(crate) struct WalkAdmissionRequest {
    pub(crate) entity_id: u64,
    visit: OrdinaryMoverVisit,
}

impl WalkAdmissionRequest {
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn for_response_test(
        entities: &EntityStore,
        entity_id: u64,
        allow_retry: bool,
    ) -> Option<Self> {
        let mut request = FootPathRequest::track(
            entities,
            entity_id,
            crate::sim::components::DriveCoord { x: 0, y: 0, z: 0 },
            0,
            None,
        )?;
        request.visit.walk_retry_allowed = allow_retry;
        Some(Self {
            entity_id,
            visit: request.visit,
        })
    }

    pub(super) fn allows_retry(&self) -> bool {
        self.visit.walk_retry_allowed
    }

    pub(super) fn into_path_request(
        self,
        destination: crate::sim::components::DriveCoord,
        urgency: u8,
    ) -> FootPathRequest {
        let mut visit = self.visit;
        visit.walk_retry_allowed = false;
        FootPathRequest {
            entity_id: self.entity_id,
            destination,
            urgency,
            retain_head: false,
            visit,
        }
    }
}

pub struct FootPathRequest {
    pub(crate) entity_id: u64,
    pub(crate) destination: crate::sim::components::DriveCoord,
    /// Find_Path's third argument: 0 for an ordinary request, 1 or 2 from the
    /// Drive/Ship code-2 ladder (0x4B3A0E), read by the edge cost (+3C).
    pub(crate) urgency: u8,
    /// Drive/Ship's last train word: preserve one step and extend the path
    /// from its endpoint (Find_Path argument 2 at 0x004B3F07).
    pub(super) retain_head: bool,
    visit: OrdinaryMoverVisit,
}

/// The start and goal cells of `actor`'s core search toward `goal`
/// ([`FootPathRequest::search`]). Run_AStar `0x004CBBA0` starts at the cell of
/// Foot vt+0x4C (`0x004DBDF0`), the live head before the Foot's own
/// coordinates. A train continuation then walks its retained direction from
/// this cell. Walk searches with no head, Drive and Ship at a head they have
/// reached, and only a Hover (Process `0x0051448A`) can still be short of its.
pub(super) fn core_search_cells(
    actor: &crate::sim::game_entity::GameEntity,
    active_tube: Option<vera20k_sim_world::sim::movement::state::LowBridgeTubeMovementState>,
    goal: crate::sim::components::DriveCoord,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> ((u16, u16), (u16, u16)) {
    let start = super::foot_path::coord_cell(
        super::foot_coordinate::navigation_coordinate(actor, active_tube, terrain)
            .expect("a path requester has its active locomotor"),
    );
    (
        (start.0 as u16, start.1 as u16),
        ((goal.x / 256) as u16, (goal.y / 256) as u16),
    )
}

/// The retained no-queue request of a live Walk Foot with no paid head, whose
/// Foot+5E0 head is empty (native -1): `WalkLocomotionClass::ProcessMovement`
/// (`0x0075AEC0`), whose request is the call at `0x0075AFC5`. Drive/Ship
/// requests are made inside their Process_Movement (`track_fresh`).
fn no_queue_path_request(
    entity: &crate::sim::game_entity::GameEntity,
) -> Option<crate::sim::components::DriveCoord> {
    if !entity
        .navigation
        .path_replay()
        .remaining_directions()
        .is_empty()
    {
        return None;
    }
    let loco = entity.locomotor.as_ref()?;
    match loco.active_kind() {
        LocomotorKind::Walk | LocomotorKind::Mech if loco.step_head().is_none() => {
            loco.walk_destination()
        }
        _ => None,
    }
}

impl FootPathRequest {
    /// Resume the retained recursive visit in the decoder corpus after its
    ///supplied Find_Path. Production resumes through PendingMovementPass.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn into_walk_admission_for_test(self) -> WalkAdmissionRequest {
        WalkAdmissionRequest {
            entity_id: self.entity_id,
            visit: self.visit,
        }
    }

    /// A Drive/Ship `Find_Path(cell, append, urgency)` issued inside
    /// Process_Movement (`track_fresh`): the no-queue arm, the code-2 ladder
    /// and the last-word extension.
    pub fn track(
        entities: &EntityStore,
        entity_id: u64,
        destination: crate::sim::components::DriveCoord,
        urgency: u8,
        playfield_bounds: Option<PlayfieldBounds>,
    ) -> Option<Self> {
        let snap = snapshot_mover(entities, entity_id, playfield_bounds)?;
        Some(Self {
            entity_id,
            destination,
            urgency,
            retain_head: false,
            visit: OrdinaryMoverVisit {
                snap,
                walk_position_before_step: None,
                prone_crawls: None,
                prone_multiplier: None,
                walk_retry_allowed: true,
            },
        })
    }

    /// The mover facts this request's search reads, as snapshotted.
    pub(super) fn snapshot(&self) -> &MoverSnapshot {
        &self.visit.snap
    }

    /// Whether this Walk request runs with its Process argument 0: the
    /// recursion of a refused step's retry (0x75B716, 0x75BABB, 0x75BC04),
    /// whose next refusal takes the argument-0 arms instead of retrying.
    pub(super) fn walk_retry_spent(&self) -> bool {
        !self.visit.walk_retry_allowed
    }

    /// Resume as that recursion would: the batched answer of a waiting
    /// recursion (`path_batch`).
    pub(super) fn spend_walk_retry(&mut self) {
        self.visit.walk_retry_allowed = false;
    }

    /// Find_Path's core search (`Simulation::foot_core_search`) calls this
    /// between its Mark0/Mark1, or before Mark0 for a batched path search
    /// whose `foot_entry` emulates the lift (`foot_path::MoverLift`). The
    /// context's blocker plane is current; this reuses the single existing
    /// search. `foot_entry` answers every class question and walks every
    /// code-2 chain. `allow_zone_hierarchy` is the mover's half of AStar's
    /// allowHS, [`Simulation::foot_search_allows_hierarchy`].
    ///
    /// [`Simulation::foot_search_allows_hierarchy`]: crate::sim::world::Simulation::foot_search_allows_hierarchy
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn search(
        &self,
        goal: crate::sim::components::DriveCoord,
        entities: &EntityStore,
        ctx: PathfindingContext<'_>,
        foot_entry: &dyn crate::sim::pathfinding::SearchFootEntry,
        allow_zone_hierarchy: bool,
    ) -> Result<Vec<i32>, super::movement_path::MovePathFailure> {
        self.search_with(goal, entities, ctx, foot_entry, allow_zone_hierarchy, None)
    }

    pub(super) fn search_with<E: crate::sim::pathfinding::SearchFootEntry + ?Sized>(
        &self,
        goal: crate::sim::components::DriveCoord,
        entities: &EntityStore,
        ctx: PathfindingContext<'_>,
        foot_entry: &E,
        allow_zone_hierarchy: bool,
        threat_memo: Option<&crate::sim::pathfinding::zone_hierarchy::ThreatPrecheckMemo>,
    ) -> Result<Vec<i32>, super::movement_path::MovePathFailure> {
        use super::movement_path::MovePathFailure;
        let snap = &self.visit.snap;
        let active_tube = entities.active_tube(self.entity_id);
        let (actor, status) = entities
            .get_with_status(self.entity_id)
            .expect("live suspended mover");
        let (mut start, goal) = core_search_cells(actor, active_tube, goal, ctx.resolved_terrain);
        if self.retain_head {
            // Run_AStar @ 0x004CBBA0 walks Find_Path's retained prefix
            // from the live navigation coordinate before starting at 42C900.
            let terrain = ctx.resolved_terrain.ok_or(MovePathFailure::MissingGrid)?;
            let first = actor
                .navigation
                .path_replay()
                .remaining_directions()
                .first()
                .map_or(-1, |&d| i32::from(d));
            start = terrain
                .walk_native_path(start, &[first])
                .map_err(|_| MovePathFailure::UnrepresentedPrefix)?;
        }
        // AStar 0x00429A90 takes the start height from the Foot's OnBridge
        // byte (+0x8C): the cell level, +4 on a bridge. No path layer.
        let layer = if status.on_bridge() {
            MovementLayer::Bridge
        } else {
            MovementLayer::Ground
        };
        debug_assert!(
            ctx.blocker_neighbor_counts.is_some() == ctx.path_grid.is_some(),
            "path build on a pass that skipped the blocker plane; see pass_may_build_paths"
        );
        let _area = crate::sim::frame_profile::area(crate::sim::frame_profile::phase::PATHFINDING);
        super::movement_path::find_move_path_with(
            ctx,
            start,
            layer,
            goal,
            snap.movement_zone,
            Some(snap.movement_zone),
            None,
            //The admitted search prepares markers and applies native42AECA
            //urgency downgrade through the live Foot provider.
            self.urgency,
            allow_zone_hierarchy,
            foot_entry,
            threat_memo,
        )
    }
}

/// Effects accumulated until the pass tail. Keeping these together preserves
/// crushed-victim exclusions across mover visits.
#[derive(Default)]
struct MovementPassEffects {
    stats: MovementTickStats,
    native_track: Option<super::track_process::TrackInvocation>,
    walk_per_cell: Option<(u64, crate::sim::components::DriveCoord)>,
    walk_boundary: Option<(u64, crate::sim::components::DriveCoord)>,
    foot_path_request: Option<FootPathRequest>,
    walk_admission_request: Option<WalkAdmissionRequest>,
    /// A Drive/Ship Foot's Process_Movement(&out, 1, 0), which the host runs
    /// at the Simulation (`track_fresh`).
    track_movement: Option<(u64, super::track_process::TrackFamily)>,
}

/// Where a mover visit enters [`advance_ordinary_mover`].
enum VisitEntry {
    /// The object turn's Process: the active-track dispatch (Drive 0x4B055A /
    /// Ship 0x69FC6A), else its Process_Movement.
    Process,
    /// Process_Movement(&out, 1, 0) again in the same Process after
    /// Process_Track(0) ended the track (Drive 0x4B0647 / Ship 0x69FCEE):
    /// no active-track dispatch and no new mover visit.
    AfterTrackEnd,
    /// Below the no-queue request, after Find_Path resumed head selection.
    FootPathResume(OrdinaryMoverVisit),
}

/// Run one ordinary mover visit. An early return ends this visit, including
/// its deferred-effect tail, exactly as the former outer-loop continue did.
/// Track callback suspension will resume below the one-time mover preparation,
/// rather than invoke this complete visit again.
fn advance_ordinary_mover(
    entities: &mut EntityStore,
    entity_id: u64,
    grids: PassGrids<'_>,
    native_frame: u32,
    interner: &crate::sim::intern::StringInterner,
    rules: &crate::rules::ruleset::RuleSet,
    houses: &crate::sim::houses::Houses,
    effects: &mut MovementPassEffects,
    pace: Option<&super::path_batch::PathBatch>,
    entry: VisitEntry,
) {
    let PassGrids {
        path_grid,
        resolved_terrain,
        playfield_bounds,
    } = grids;
    let MovementPassEffects {
        stats,
        native_track,
        walk_per_cell,
        walk_boundary,
        foot_path_request,
        walk_admission_request,
        track_movement,
        ..
    } = effects;
    if matches!(entry, VisitEntry::Process) {
        let continuation = entities
            .get(entity_id)
            .is_some_and(|entity| super::track_head::active_track_family(entity).is_some());
        if continuation {
            // Drive4B055A..0576 dispatches an active descriptor directly to
            // Process_Track. An exhausted route cannot route it back through
            // fresh selection/rotation and strand its cursor.
            let entity = entities.get(entity_id).expect("live retained track");
            *native_track = Some(super::track_process::TrackInvocation {
                entity_id,
                family: if entity
                    .locomotor
                    .as_ref()
                    .is_some_and(|l| l.active_kind() == LocomotorKind::Ship)
                {
                    super::track_process::TrackFamily::Ship
                } else {
                    super::track_process::TrackFamily::Drive
                },
                active_gate: true,
                retry: false,
            });
            stats.movers_total = stats.movers_total.saturating_add(1);
            return;
        }
    }
    let resumed_path_request = matches!(entry, VisitEntry::FootPathResume(_));
    let counts_visit = matches!(entry, VisitEntry::Process);
    let visit = if let VisitEntry::FootPathResume(visit) = entry {
        visit
    } else {
        if counts_visit {
            stats.movers_total = stats.movers_total.saturating_add(1);
        }
        // Drive4B0A79 / Ship6A0142 (and the track-end continuation 4B0647):
        // Process_Movement runs at the Simulation; see `track_fresh`.
        // Drive4B0A79 / Ship6A0142 call Process_Movement for the linked
        // Foot. Infantry and Unit dispatch through the same locomotor slot.
        if let Some(family) = entities
            .get(entity_id)
            .and_then(|actor| actor.locomotor.as_ref())
            .and_then(|loco| super::track_process::TrackFamily::from_kind(loco.active_kind()))
        {
            debug_assert!(track_movement.is_none(), "scoped Process has one request");
            *track_movement = Some((entity_id, family));
            return;
        }
        // The rest of this visit is the Walk Process.
        if !entities
            .get(entity_id)
            .and_then(|entity| entity.locomotor.as_ref())
            .is_some_and(|locomotor| {
                matches!(
                    locomotor.active_kind(),
                    LocomotorKind::Walk | LocomotorKind::Mech
                )
            })
        {
            return;
        }

        // Snapshot mover data before entering the inner loop so we can release the
        // mutable borrow on `entities` when needed for crush/bump immutable lookups.
        let Some(snap) = snapshot_mover(entities, entity_id, playfield_bounds) else {
            return;
        };
        // Walk tests CanEnter at 0x75B690 before its paid SetCoords calls
        // (0x75BDC0/0x75C12E). A refused prospective step keeps exact XY.
        let walk_position_before_step = (snap.locomotor_kind == Some(LocomotorKind::Walk))
            .then(|| entities.get(entity_id).map(|entity| entity.position))
            .flatten();
        // The prone arm of `InfantryClass::GetMovementSpeed @ 0x00521D80`
        // reads the type's `Crawls=` and, under Phobos, its `ProneSpeed`.
        let prone_type = entities
            .get(entity_id)
            .filter(|entity| infantry::is_prone_for_damage(entity))
            .and_then(|entity| interner.object_type(entity.type_ref(), rules));
        let prone_crawls = prone_type.map(|obj| obj.crawls);
        let prone_multiplier = prone_type.and_then(|obj| rules.prone_speed_for(obj));
        OrdinaryMoverVisit {
            snap,
            walk_position_before_step,
            prone_crawls,
            prone_multiplier,
            walk_retry_allowed: true,
        }
    };
    if !resumed_path_request
        && let Some(destination) = entities.get(entity_id).and_then(no_queue_path_request)
    {
        let entity = entities.get(entity_id).expect("same mover request");
        //Walk75AF3C..55 observes a frame-anchored exact-zero remainder. No
        //search, debt, occupancy preparation or second mover visit on this
        //wait: 75AF57..75AF66 calls the owner's vt+0x548 and returns.
        if !entity
            .navigation
            .path_runtime()
            .movement_timer()
            .expired(native_frame as i32)
        {
            if let Some(entity) =
                entities.get_mut_if(entity_id, super::walk_admission::walk_doing_to_clear)
            {
                super::walk_admission::clear_walk_doing(entity);
            }
            return;
        }
        debug_assert!(
            foot_path_request.is_none(),
            "scoped Process has one path request"
        );
        *foot_path_request = Some(FootPathRequest {
            entity_id,
            destination,
            urgency: 0,
            retain_head: false,
            visit,
        });
        return;
    }
    let OrdinaryMoverVisit {
        snap,
        walk_position_before_step,
        prone_crawls,
        prone_multiplier,
        walk_retry_allowed,
    } = visit;
    let Some((entity, mut hot)) = entities.hot_slot_mut(entity_id) else {
        return;
    };
    let on_bridge = hot.status().on_bridge();
    let body_facing = hot.body_facing_mut();
    if entity
        .locomotor
        .as_ref()
        .is_some_and(|l| l.step_head().is_none())
    {
        //75B302 (the tube word) and 75B690 (Can_Enter_Cell) require the
        //whole live Foot owner. Suspending here releases this entity's
        //mutable borrow before either. Canonical Clear goes straight to
        //75C240, never through the grid/cliff/occupancy adapters below.
        debug_assert!(walk_admission_request.is_none());
        *walk_admission_request = Some(WalkAdmissionRequest {
            entity_id,
            visit: OrdinaryMoverVisit {
                snap,
                walk_position_before_step,
                prone_crawls,
                prone_multiplier,
                walk_retry_allowed,
            },
        });
        return;
    }

    // Steering / rotation: rotate in place, then move. ROT=0 means an
    // instant turn.
    if !snap.category.is_infantry() {
        match movement_step::handle_vehicle_rotation(body_facing, native_frame) {
            movement_step::RotationResult::StillRotating => return,
            movement_step::RotationResult::ReadyToMove => {}
        }
    }

    if let Some(loco) = entity.locomotor.as_mut() {
        loco.begin_walk_motion();
    }
    let object = interner.object_type(entity.type_ref(), rules);
    let adjusted_speed =
        super::foot_speed::adjusted_speed(entity, object, rules.general.veteran_speed, houses);
    let speed_limit = super::path_batch::group_pace::walk_limit(pace, entity_id);
    let current_speed = rules.phobos().then(|| {
        super::walk_step::walk_speed(
            entity,
            entity.foot_speed.native_applied_fraction(),
            adjusted_speed,
            speed_limit,
            prone_crawls,
            prone_multiplier,
        )
    });
    if let Some(head) =
        movement_step::completed_walk_head(&entity.position, &entity.locomotor, current_speed)
    {
        *walk_per_cell = Some((entity_id, head));
        return;
    }
    // Firestorm 2.0 Walk `Internal_Process` `0x0066DC8A..0x0066DCAA` (gamemd
    // 0x75BF85..0x75BFA6): with the head still 17 leptons or more away, an
    // immobilized owner clears the moving byte and Foot's scold latch and
    // returns without stepping, keeping its path. Only Firestorm's web term
    // is ported; the EMP term stays the residual in `walk_step`.
    if entity.is_webbed(native_frame as i32)
        && entity.locomotor.as_ref().is_some_and(|loco| {
            loco.active_kind() == crate::rules::locomotor_type::LocomotorKind::Walk
        })
    {
        if let Some(loco) = entity.locomotor.as_mut() {
            loco.stop_movement_animation();
        }
        entity.navigation.path_runtime_mut().clear_scold_latch();
        return;
    }
    super::walk_step::advance(
        entity,
        on_bridge,
        body_facing,
        adjusted_speed,
        speed_limit,
        prone_crawls,
        prone_multiplier,
        native_frame,
        resolved_terrain,
        path_grid,
    );
    if let Some(coord) = movement_step::walk_boundary_crossing(&entity.position) {
        entity.position.copy_from(
            *walk_position_before_step
                .as_ref()
                .expect("only Walk can suspend a boundary"),
        );
        *walk_boundary = Some((entity_id, coord));
        return;
    }
    // Walk clears the blocked latch when it makes a paid coordinate
    // step (0x75BFCD), not merely when FindPath succeeds.
    if let Some(before) = walk_position_before_step.as_ref()
        && super::ground_pose::position_world_xy(before)
            != super::ground_pose::position_world_xy(&entity.position)
    {
        entity.navigation.path_runtime_mut().clear_blockage();
        // SetLocation (0x75C20F) precedes SetHeight (0x75C21C), so a parasite
        // gets the new XY at the old Z.
        if rules.parasite_follows_inside_a_cell()
            && let Some(eater) = entity.parasite().eater()
        {
            let mut coord = super::ground_pose::position_world_coord(&entity.position);
            coord.z = super::ground_pose::position_world_coord(before).z;
            super::ground_pose::parasite_follow(entities, eater, coord, rules, interner);
        }
    }
}

/// The visit's entry work, run once before the ordinary mover advances.
/// Resuming after a world callback must not repeat it: it runs the idle
/// Walk tail. Returns whether the object still advances as an ordinary
/// mover.
fn prepare_movement_visit(entities: &mut EntityStore, entity_id: u64) -> bool {
    let Some((entity, status)) = entities.get_with_status(entity_id) else {
        return false;
    };
    // Walk75AEC0 is the Process of every live Foot (FootClass::AI
    // 0x004DA806..0x004DA877) and branches on its own head (+0x28) and
    // destination (+0x1C): either one runs its step, neither the idle tail
    // 75BCE3 (Walk75AEC3..75AF10).
    let walk_route = entity.locomotor.as_ref().is_some_and(|loco| {
        matches!(
            loco.active_kind(),
            LocomotorKind::Walk | LocomotorKind::Mech
        ) && (loco.step_head().is_some() || loco.walk_destination().is_some())
    });
    let idle_tail = status.is_active() && !walk_route;
    // A Drive or Ship got here through the outer Process gates
    // (`track_turn`: Drive 0x4B08D1..0x4B0A69 / Ship 0x69FF98..0x6A0131),
    // which admit Process_Movement (0x4B0A79 / 0x6A0142) for a moving class
    // or a live path word.
    let track_route = entity.locomotor.as_ref().is_some_and(|loco| {
        super::track_process::TrackFamily::from_kind(loco.active_kind()).is_some()
    });
    // The idle tail writes only speed and the scold latch, which neither
    // route nor layer reads.
    if idle_tail
        && let Some(entity) = entities.get_mut_if(entity_id, super::walk_step::finish_idle_writes)
    {
        super::walk_step::finish_idle(entity);
    }
    // Foot AI dispatches the installed class (4DA877). A grounded
    // Jumpjet can install Walk (51B0CC); Walk::In_Which_Layer (75C7E0)
    // returns Ground even when the displaced controller cached Air.
    walk_route || track_route
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn tick_movement_with_grids(
    entities: &mut EntityStore,
    live_order: Option<&[u64]>,
    path_grid: Option<&PathGrid>,
    alliances: &HouseAllianceMap,
    occupancy: &mut OccupancyGrid,
    raw_cell_occupation: &mut RawCellOccupationGrid,
    rng: &mut SimRng,
    sim_tick: u64,
    native_frame: u32,
    zone_grid: Option<&ZoneGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    playfield_bounds: Option<PlayfieldBounds>,
    terrain_speed_config: &TerrainSpeedConfig,
    interner: &mut crate::sim::intern::StringInterner,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    sound_events: &mut Vec<crate::sim::world::SimSoundEvent>,
) -> MovementTickStats {
    // This adapter owns only fixture assembly and result transfer. Runtime
    // state is moved, not mirrored; every entity reaches the production host.
    let mut sim = crate::sim::world::Simulation::new();
    sim.substrate.entities = std::mem::take(entities);
    sim.substrate.occupancy = std::mem::take(occupancy);
    sim.substrate.raw_cell_occupation = std::mem::take(raw_cell_occupation);
    sim.interner = std::mem::take(interner);
    sim.scenario_rng = rng.clone();
    sim.session.set_tick_for_test(sim_tick);
    sim.session.set_binary_frame_for_test(native_frame);
    *sim.house_alliances_mut_for_test() = alliances.clone();
    sim.map.path_grid = path_grid.cloned().map(std::sync::Arc::new);
    sim.map.zone_grid = zone_grid.cloned().map(Into::into);
    sim.map.resolved_terrain = resolved_terrain.cloned();
    sim.set_playfield_bounds_for_test(playfield_bounds);
    sim.set_terrain_speed_config_for_test(terrain_speed_config.clone());
    let order = live_order
        .map(<[u64]>::to_vec)
        .unwrap_or_else(|| sim.substrate.entities.keys_sorted());
    let mut stats = MovementTickStats::default();
    for id in order {
        stats.merge(
            sim.process_ground_locomotor_stats_for_test(id, rules, None)
                .expect("fixture reached an unsupported production movement receiver"),
        );
    }
    *entities = sim.substrate.entities;
    *occupancy = sim.substrate.occupancy;
    *raw_cell_occupation = sim.substrate.raw_cell_occupation;
    *interner = sim.interner;
    *rng = sim.scenario_rng;
    sound_events.extend(sim.sound_events.take_for_test());
    stats
}

pub(crate) struct PendingMovementPass {
    effects: MovementPassEffects,
}

/// Where the Process host re-enters the pending pass for the same mover.
pub(crate) enum MoverReentry {
    /// Find_Path resumed head selection (Walk after 0x75AFC5, Drive 0x4B32A1,
    /// Ship 0x6A28F1).
    FootPath(FootPathRequest),
    /// Process_Movement after Process_Track(0) ended the track in the same
    /// Process (Drive 0x4B0647 / Ship 0x69FCEE).
    AfterTrackEnd(u64),
}

impl PendingMovementPass {
    pub(crate) fn active_track(
        id: u64,
        family: super::track_process::TrackFamily,
        moved: u32,
    ) -> Self {
        let mut effects = MovementPassEffects::default();
        effects.stats.movers_total = 1;
        effects.stats.moved_steps = moved;
        effects.native_track = Some(super::track_process::TrackInvocation {
            entity_id: id,
            family,
            active_gate: true,
            retry: false,
        });
        Self { effects }
    }

    pub(crate) fn take_foot_path_request(&mut self) -> Option<FootPathRequest> {
        self.effects.foot_path_request.take()
    }

    pub(crate) fn take_walk_admission_request(&mut self) -> Option<WalkAdmissionRequest> {
        self.effects.walk_admission_request.take()
    }

    pub(crate) fn request_foot_path(&mut self, request: FootPathRequest) {
        debug_assert!(self.effects.foot_path_request.is_none());
        self.effects.foot_path_request = Some(request);
    }

    pub(crate) fn take_track_movement(
        &mut self,
    ) -> Option<(u64, super::track_process::TrackFamily)> {
        self.effects.track_movement.take()
    }

    /// A Drive/Ship Process_Movement that returned without head selection
    /// still reaches the outer Process_Track (0x4B0AAA / 0x6A0173).
    pub(crate) fn record_native_track(
        &mut self,
        invocation: super::track_process::TrackInvocation,
    ) {
        self.effects.native_track = Some(invocation);
    }

    /// Re-enter this pass for the same mover of its Process (see
    /// `MoverReentry`), reading the Simulation's current grids and state.
    pub(crate) fn reenter_mover(
        &mut self,
        playfield_bounds: Option<PlayfieldBounds>,
        entities: &mut EntityStore,
        interner: &crate::sim::intern::StringInterner,
        houses: &crate::sim::houses::Houses,
        path_grid: Option<&PathGrid>,
        terrain: Option<&ResolvedTerrainGrid>,
        binary_frame: u32,
        reentry: MoverReentry,
        rules: &crate::rules::ruleset::RuleSet,
        pace: Option<&super::path_batch::PathBatch>,
    ) {
        let grids = PassGrids {
            path_grid,
            resolved_terrain: terrain,
            playfield_bounds,
        };
        let (entity_id, entry) = match reentry {
            MoverReentry::FootPath(request) => {
                (request.entity_id, VisitEntry::FootPathResume(request.visit))
            }
            MoverReentry::AfterTrackEnd(entity_id) => (entity_id, VisitEntry::AfterTrackEnd),
        };
        advance_ordinary_mover(
            &mut *entities,
            entity_id,
            grids,
            binary_frame,
            interner,
            rules,
            houses,
            &mut self.effects,
            pace,
            entry,
        );
    }

    pub(crate) fn take_walk_boundary(
        &mut self,
    ) -> Option<(u64, crate::sim::components::DriveCoord)> {
        self.effects.walk_boundary.take()
    }

    pub(crate) fn take_walk_per_cell(
        &mut self,
    ) -> Option<(u64, crate::sim::components::DriveCoord)> {
        self.effects.walk_per_cell.take()
    }

    pub(crate) fn take_native_track(&mut self) -> Option<super::track_process::TrackInvocation> {
        self.effects.native_track.take()
    }
    pub(crate) fn record_track_movement(&mut self, moved: u32) {
        self.effects.stats.moved_steps = self.effects.stats.moved_steps.saturating_add(moved);
    }
}

/// One object's ground movement visit, up to its first world callback.
pub(crate) fn begin_movement(
    entities: &mut EntityStore,
    entity_id: u64,
    path_grid: Option<&PathGrid>,
    native_frame: u32,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    playfield_bounds: Option<PlayfieldBounds>,
    interner: &crate::sim::intern::StringInterner,
    rules: &crate::rules::ruleset::RuleSet,
    houses: &crate::sim::houses::Houses,
    pace: Option<&super::path_batch::PathBatch>,
) -> PendingMovementPass {
    let grids = PassGrids {
        path_grid,
        resolved_terrain,
        playfield_bounds,
    };
    let mut effects = MovementPassEffects::default();
    // Drive/Ship enter the pass only to hand Process_Movement or its retained
    // track to the Simulation. Ask their locomotor once here instead of
    // running Walk's idle-tail preparation and the ordinary-mover dispatch,
    // which would look the same entity up twice more and find no Walk work.
    if let Some(actor) = entities.get(entity_id)
        && let Some(family) = actor
            .locomotor
            .as_ref()
            .and_then(|loco| super::track_process::TrackFamily::from_kind(loco.active_kind()))
    {
        if super::track_head::active_track_family(actor).is_some() {
            return PendingMovementPass::active_track(entity_id, family, 0);
        }
        effects.stats.movers_total = 1;
        effects.track_movement = Some((entity_id, family));
        return PendingMovementPass { effects };
    }
    let ordinary_mover = prepare_movement_visit(entities, entity_id);
    if ordinary_mover {
        advance_ordinary_mover(
            entities,
            entity_id,
            grids,
            native_frame,
            interner,
            rules,
            houses,
            &mut effects,
            pace,
            VisitEntry::Process,
        );
    }
    PendingMovementPass { effects }
}

pub(crate) fn finish_movement_pass(pending: PendingMovementPass) -> MovementTickStats {
    pending.effects.stats
}

#[cfg(all(test, tests_sim_movement))]
#[path = "track_chain_migration_tests.rs"]
mod track_chain_migration_tests;
