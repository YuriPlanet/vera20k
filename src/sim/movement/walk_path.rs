//! Walk75AEC0's no-queue path request and its Infantry receivers.
//!
//! The caller arms its timer (0x75AF69..0x75AF8F) and enters the shared
//! `FootClass::Find_Path` owner (`foot_path.rs`). A failed search reaches the
//! Infantry receiver `+0x500` (0x0051DAF0) inside Find_Path, then the Walk
//! continuation 0x75AFD3 here. Original caller comparisons:
//! tools/spatial_oracle/walk_failed_path.

use super::foot_path::{FindPathResult, coord_cell};
use super::ground_pose;
use super::infantry_entry::InfantryEntryArgs;
use super::movement_tick::FootPathRequest;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::DriveCoord;
use crate::sim::deploy::infantry_pending_deploy_stop_callback;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::foot_path::foot_can_reach_navigation_cell;
use crate::sim::movement::foot_path::foot_path_zone_precheck;
use crate::sim::movement::infantry_action::apply_infantry_do_action;
use crate::sim::movement::navcom::locomotor_stop_moving;
use crate::sim::movement::track_path::assign_null_destination;
use crate::sim::movement::walk_admission::walk_failed_path_receiver;
use crate::sim::movement::walk_admission::walk_short_path_receiver;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::Simulation;
use crate::sim::world::WorldMap;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::infantry_can_enter;
use crate::sim::world::lifecycle::ObjectPlacementScope;

/// Infantry 0x51DAF6..0x51DB44: the action the failed-path receiver requests
/// from `Do_Action` before it tests the current cell.
pub(crate) fn failed_path_requested_action(doing: i32, prone: bool) -> i32 {
    if (27..=30).contains(&doing) {
        28
    } else if prone {
        2
    } else {
        0
    }
}

impl Simulation {
    /// Walk Stop75ADA0: clear destination, and only with no paid head clear
    /// both motion bytes then invoke the owner +54C before returning.
    /// Original Stop/callback controls: infantry_deploy_action.json. This
    /// dispatch also preserves Do_Action's zero-health synchronous re-entry.
    #[cfg(test)]
    pub(crate) fn walk_stop_moving(&mut self, id: u64, rules: &RuleSet) -> Result<(), String> {
        walk_stop_moving(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &mut self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &*self.team_script_vm,
            &self.houses,
            self.map.zone_grid.as_ref(),
            &self.map.path_grid,
            &self.map.resolved_terrain,
            &self.map.shared_cell_dummy,
            self.map.overlay_grid.as_ref(),
            &self.ares_firestorm,
            &self.trigger_runtime,
            id,
            rules,
        )
    }
}

/// Walk Stop75ADA0: clear destination, and only with no paid head clear
/// both motion bytes then invoke the owner +54C before returning.
/// Original Stop/callback controls: infantry_deploy_action.json. This
/// dispatch also preserves Do_Action's zero-health synchronous re-entry.
pub(crate) fn walk_stop_moving(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    teams: &dyn TeamRoster,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
) -> Result<(), String> {
    let actor = substrate
        .entities
        .get_mut(id)
        .ok_or("Walk Stop receiver retired")?;
    let invoke_callback = actor
        .locomotor
        .as_mut()
        .ok_or("Walk Stop requires a locomotor")?
        .stop_walk();
    if invoke_callback {
        infantry_pending_deploy_stop_callback(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            interner,
            terrain_objects,
            session,
            debug_tools,
            rng,
            fog,
            alliances,
            lifecycle_test_events,
            sounds,
            teams,
            houses,
            zone_grid,
            path_grid_slot,
            resolved_terrain,
            shared_cell_dummy,
            overlays,
            ares_firestorm,
            triggers,
            id,
            rules,
        )?;
    }
    Ok(())
}

impl Simulation {
    /// Synchronous75AFC5 -> Foot4D3920. A successful result resumes this same
    /// Process invocation; a failed result owns its cleanup and must never
    /// enter the arrival finalizer (which would snap the actor's exact XYZ).
    pub(crate) fn run_walk_path_request(
        &mut self,
        request: &FootPathRequest,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<bool, String> {
        let id = request.entity_id;
        let frame = self.session.binary_frame();
        //75AF69..8F arms the caller timer before Foot4D3920.
        self.substrate
            .entities
            .get_mut(id)
            .ok_or("retired Walk path requester")?
            .navigation
            .path_runtime_mut()
            .start_movement(frame, rules.general.path_delay_ticks());
        match self.foot_find_path(request, rules, registry, frame_effects)? {
            FindPathResult::Route => {
                //75B2DF..E2 is the success caller's retry reset. Existing
                //head production resumes at its ordinary shared owner.
                self.substrate
                    .entities
                    .get_mut(id)
                    .ok_or("retired Walk path requester")?
                    .navigation
                    .path_runtime_mut()
                    .reload_retries();
                walk_short_path_receiver(&self.substrate.entities, &self.interner, id, rules)?;
                Ok(true)
            }
            FindPathResult::Failed => {
                //75AFD5 clears +36 before anything else. The head is null on
                //this path (75AECD), so every failed exit's Stop clears it
                //again and nothing reads it in between. 75AFD3: after a
                //precheck refusal (no receiver) or a core failure (the
                //Infantry receiver already Stopped Walk), the locomotor's own
                //zone recheck reads the retained destination.
                if let Some(locomotor) = self
                    .substrate
                    .entities
                    .get_mut(id)
                    .and_then(|actor| actor.locomotor.as_mut())
                {
                    locomotor.stop_movement_animation();
                }
                let tail = finish_failed_walk_process(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &mut self.substrate,
                    &mut self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.debug_tools,
                    &self.object_placement_scope,
                    &mut self.scenario_rng,
                    &self.fog,
                    &self.house_alliances,
                    &mut self.lifecycle_test_events,
                    &mut self.sound_events,
                    &*self.team_script_vm,
                    &self.houses,
                    &self.map,
                    &self.ares_firestorm,
                    &self.ares_tunnels,
                    &self.trigger_runtime,
                    id,
                    rules,
                );
                self.apply_call_follow_ups(rules, frame_effects);
                tail?;
                Ok(false)
            }
        }
    }

    /// `InfantryClass::Stop_Driver`, Infantry vtable +0x500 = 0x0051DAF0,
    /// reached from the `Find_Path` failure at 0x4D4044, the Stun
    /// (`FootClass::Stun @ 0x004D5660`), the kill's Infantry arm
    /// (`0x005180FE`) and `Do_Action` 0x51D6F0 at zero health. Order:
    /// `Do_Action` request by Doing and the prone byte (+6DB), current-cell
    /// `Can_Enter_Cell` (+1AC) with the facing octant and the Techno height
    /// helper 0x5F5F00 (this+8C OnBridge plus the current cell's +11B level
    /// through vtable +0x1BC), the +6DC answer byte, then Foot 0x4D55C0 ->
    /// locomotor +0x48 ([`crate::sim::movement::navcom::locomotor_stop_moving`]): Walk's 0x75ADA0
    /// clears the destination and, with no paid head, the IsMoving byte; a
    /// Jumpjet's re-targets the nearest passable cell (a Scenario draw for
    /// Infantry placement); a Teleport's drops an armed warp.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn infantry_stop_driver(&mut self, id: u64, rules: &RuleSet) -> Result<(), String> {
        infantry_stop_driver(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &mut self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &*self.team_script_vm,
            &self.houses,
            self.map.zone_grid.as_ref(),
            &self.map.path_grid,
            &self.map.resolved_terrain,
            &self.map.shared_cell_dummy,
            self.map.overlay_grid.as_ref(),
            &self.ares_firestorm,
            &self.trigger_runtime,
            id,
            rules,
        )
    }
}

/// `InfantryClass::Stop_Driver`, Infantry vtable +0x500 = 0x0051DAF0,
/// reached from the `Find_Path` failure at 0x4D4044, the Stun
/// (`FootClass::Stun @ 0x004D5660`), the kill's Infantry arm
/// (`0x005180FE`) and `Do_Action` 0x51D6F0 at zero health. Order:
/// `Do_Action` request by Doing and the prone byte (+6DB), current-cell
/// `Can_Enter_Cell` (+1AC) with the facing octant and the Techno height
/// helper 0x5F5F00 (this+8C OnBridge plus the current cell's +11B level
/// through vtable +0x1BC), the +6DC answer byte, then Foot 0x4D55C0 ->
/// locomotor +0x48 ([`crate::sim::movement::navcom::locomotor_stop_moving`]): Walk's 0x75ADA0
/// clears the destination and, with no paid head, the IsMoving byte; a
/// Jumpjet's re-targets the nearest passable cell (a Scenario draw for
/// Infantry placement); a Teleport's drops an armed warp.
pub(crate) fn infantry_stop_driver(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    teams: &dyn TeamRoster,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
) -> Result<(), String> {
    let (actor, status) = substrate
        .entities
        .get_with_status(id)
        .ok_or("retired failed-path receiver")?;
    let facts = super::infantry_action::DoActionType::of(&*interner, actor.type_ref(), rules)
        .ok_or("failed-path receiver requires the Infantry type")?;
    let doing = actor
        .mission_leaf
        .as_infantry()
        .ok_or("failed-path receiver requires Infantry Doing")?
        .doing();
    let prone = actor
        .infantry
        .as_ref()
        .is_some_and(|infantry| infantry.is_prone());
    let on_bridge = status.on_bridge();
    let coord = ground_pose::position_world_coord(&actor.position);
    //0x51DB68..0x51DB7A: the 16-bit facing (+388) becomes an octant through
    //`((facing >> 12) + 1) >> 1 & 7`.
    let direction = i32::from(crate::util::direction_tables::dir_from_facing16(
        substrate
            .entities
            .body_facing_current(id, session.binary_frame())
            .unwrap_or(0),
    ));
    let requested = failed_path_requested_action(doing, prone);
    apply_infantry_do_action(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        session,
        debug_tools,
        rng,
        fog,
        alliances,
        lifecycle_test_events,
        sounds,
        teams,
        houses,
        zone_grid,
        path_grid_slot,
        resolved_terrain,
        shared_cell_dummy,
        overlays,
        ares_firestorm,
        triggers,
        id,
        requested,
        false,
        false,
        &facts,
        rules,
    )?;

    let terrain = resolved_terrain
        .as_ref()
        .ok_or("failed-path receiver requires map cells")?;
    let cells = NativeCellQuery::canonical(terrain);
    let cell = cells.lookup(coord_cell(coord));
    //0x5F5F00 (ECX = this Infantry, 0x51DB78): the current cell's signed
    //level byte (+11B via vtable +1BC) plus four when OnBridge (+8C).
    let height = ground_pose::query_object_cell_height(&cells, coord, on_bridge);
    // A Can_Enter_Cell input VERA lacks (a terrain without the owner's
    // speed row) leaves the +6DC byte as it was; the Stop below still runs,
    // as the native call always reaches it.
    let answer = infantry_can_enter(
        playfield_bounds,
        object_placement_scope_depth,
        &substrate.occupancy,
        &substrate.raw_cell_occupation,
        &substrate.entities, &substrate.slave_managers,
        &*interner,
        terrain_objects,
        session,
        debug_tools,
        fog,
        alliances,
        teams,
        houses,
        resolved_terrain.as_ref(),
        overlays,
        ares_firestorm,
        id,
        cell,
        InfantryEntryArgs {
            direction,
            height,
            previous_cell: None,
        },
        rules,
    );
    let actor = substrate
        .entities
        .get_mut(id)
        .ok_or("failed-path receiver actor retired during Can_Enter_Cell")?;
    match answer {
        //0x51DBAC stores the zero answer byte; 0x51DBBE stores 1 for any other.
        Ok(answer) => {
            actor
                .infantry
                .as_mut()
                .ok_or("failed-path receiver requires Infantry runtime state")?
                .record_cell_entry(answer.is_nonzero());
        }
        Err(cause) => log::debug!("infantry {id} Stop_Driver Can_Enter_Cell: {cause}"),
    }
    if actor.locomotor.is_none() {
        return Err("Stop_Driver requires a locomotor".into());
    }
    //0x4D55C0 -> ILocomotion +0x48.
    locomotor_stop_moving(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        session,
        debug_tools,
        rng,
        fog,
        alliances,
        lifecycle_test_events,
        sounds,
        teams,
        houses,
        zone_grid,
        path_grid_slot,
        resolved_terrain,
        shared_cell_dummy,
        overlays,
        ares_firestorm,
        triggers,
        id,
        rules,
    )
}

/// Which part of Walk's failed Find_Path tail
/// ([`finish_failed_walk_process`]) waits behind a call's notes
/// ([`CallFollowUp::FailedWalkTail`](crate::sim::world::CallFollowUp::FailedWalkTail)).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FailedWalkStage {
    /// What follows the failed path's receiver (`+0x4F4`, `0x0075AFEE`): the
    /// CloseEnough test on the live destination (`0x0075B004..0x0075B011`),
    /// the retry count or its exhaustion, then [`Self::Stop`].
    AfterReceiver,
    /// The speed 0 and Stop every failed exit ends with
    /// (`0x0075B2BC..0x0075B2DC`).
    Stop,
}

/// Walk's failed Find_Path tail (`0x0075AFD5..0x0075B2DC`): a failed zone
/// precheck takes a NULL destination (the `0x0075AFE3` arm, `0x0075B580`);
/// otherwise the failed path's receiver, then [`FailedWalkStage::AfterReceiver`];
/// either way [`FailedWalkStage::Stop`]. When a call leaves notes, which
/// gamemd makes inside the call, the rest waits behind them as
/// [`CallFollowUp::FailedWalkTail`](crate::sim::world::CallFollowUp::FailedWalkTail).
/// The caller applies the notes right after the call.
///
/// RESIDUAL: an error in a stage that waited (only a structural one: no
/// locomotor, a cell or zone the map lacks) goes to the log, as
/// [`CallFollowUp::FindPathFailureTail`](crate::sim::world::CallFollowUp::FindPathFailureTail)'s
/// does, where inline it stops the frame; the actor keeps what the stage
/// had not reached (a failed retry returns before the Stop).
fn finish_failed_walk_process(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    teams: &dyn TeamRoster,
    houses: &Houses,
    map: &WorldMap,
    ares_firestorm: &FirestormHouses,
    ares_tunnels: &AresTunnels,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
) -> Result<(), String> {
    //ESI points into the live Walk destination, not a copy retained before
    //FindPath. Infantry+500 can have cleared it, and House can replace it.
    let destination = substrate
        .entities
        .get(id)
        .and_then(|e| e.locomotor.as_ref())
        .and_then(|l| l.walk_destination())
        .unwrap_or(DriveCoord { x: 0, y: 0, z: 0 });
    if !foot_path_zone_precheck(
        playfield_bounds,
        playfield_size_height,
        &substrate.entities,
        &*interner,
        session,
        teams,
        map.zone_grid.as_ref(),
        map.resolved_terrain.as_ref(),
        id,
        destination,
        rules,
    )? {
        let left = substrate.call_follow_ups.len();
        assign_null_destination(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope.depth(),
            &mut *substrate,
            &mut *interner,
            terrain_objects,
            session,
            debug_tools,
            &mut *rng,
            fog,
            alliances,
            &mut *lifecycle_test_events,
            &mut *sounds,
            teams,
            houses,
            map.zone_grid.as_ref(),
            &map.path_grid,
            &map.resolved_terrain,
            &map.shared_cell_dummy,
            map.overlay_grid.as_ref(),
            ares_firestorm,
            ares_tunnels,
            triggers,
            id,
            rules,
        );
        if substrate.call_follow_ups.len() > left {
            wait_for_failed_walk_tail(&mut substrate.call_follow_ups, id, FailedWalkStage::Stop);
            return Ok(());
        }
        return finish_failed_walk_stop(
            playfield_bounds,
            playfield_size_height,
            substrate,
            interner,
            terrain_objects,
            session,
            debug_tools,
            object_placement_scope,
            rng,
            fog,
            alliances,
            lifecycle_test_events,
            sounds,
            teams,
            houses,
            map,
            ares_firestorm,
            triggers,
            id,
            rules,
        );
    }
    //75AFEE..75B083: +4F4 precedes a fresh read of physical+48 and
    //the live destination. CloseEnough is independent from code6's
    //radio/height/land guards; this arm tests Techno+418 tether only.
    let left = substrate.call_follow_ups.len();
    walk_failed_path_receiver(
        &substrate.entities,
        &mut substrate.call_follow_ups,
        &substrate.voxel_anims,
        &*interner,
        terrain_objects,
        session,
        alliances,
        houses,
        map.resolved_terrain.as_ref(),
        map.overlay_grid.as_ref(),
        id,
        rules,
    )?;
    if substrate.call_follow_ups.len() > left {
        wait_for_failed_walk_tail(
            &mut substrate.call_follow_ups,
            id,
            FailedWalkStage::AfterReceiver,
        );
        return Ok(());
    }
    finish_failed_walk_after_receiver(
        playfield_bounds,
        playfield_size_height,
        substrate,
        interner,
        terrain_objects,
        session,
        debug_tools,
        object_placement_scope,
        rng,
        fog,
        alliances,
        lifecycle_test_events,
        sounds,
        teams,
        houses,
        map,
        ares_firestorm,
        ares_tunnels,
        triggers,
        id,
        rules,
    )
}

impl Simulation {
    /// The applier's call of [`finish_failed_walk_tail`]
    /// ([`CallFollowUp::FailedWalkTail`](crate::sim::world::CallFollowUp::FailedWalkTail)),
    /// out of line: its owners would widen the applier's frame, which the
    /// 2 MB Tag chain test bounds in unoptimized builds.
    #[inline(never)]
    pub(crate) fn finish_failed_walk_tail(
        &mut self,
        id: u64,
        stage: FailedWalkStage,
        rules: &RuleSet,
    ) -> Result<(), String> {
        finish_failed_walk_tail(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &mut self.substrate,
            &mut self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &self.object_placement_scope,
            &mut self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &*self.team_script_vm,
            &self.houses,
            &self.map,
            &self.ares_firestorm,
            &self.ares_tunnels,
            &self.trigger_runtime,
            id,
            stage,
            rules,
        )
    }
}

/// The rest of the failed Find_Path tail from `stage`, behind the notes
/// the part before it left
/// ([`CallFollowUp::FailedWalkTail`](crate::sim::world::CallFollowUp::FailedWalkTail)).
pub(crate) fn finish_failed_walk_tail(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    teams: &dyn TeamRoster,
    houses: &Houses,
    map: &WorldMap,
    ares_firestorm: &FirestormHouses,
    ares_tunnels: &AresTunnels,
    triggers: &TriggerRuntime,
    id: u64,
    stage: FailedWalkStage,
    rules: &RuleSet,
) -> Result<(), String> {
    match stage {
        FailedWalkStage::AfterReceiver => finish_failed_walk_after_receiver(
            playfield_bounds,
            playfield_size_height,
            substrate,
            interner,
            terrain_objects,
            session,
            debug_tools,
            object_placement_scope,
            rng,
            fog,
            alliances,
            lifecycle_test_events,
            sounds,
            teams,
            houses,
            map,
            ares_firestorm,
            ares_tunnels,
            triggers,
            id,
            rules,
        ),
        FailedWalkStage::Stop => finish_failed_walk_stop(
            playfield_bounds,
            playfield_size_height,
            substrate,
            interner,
            terrain_objects,
            session,
            debug_tools,
            object_placement_scope,
            rng,
            fog,
            alliances,
            lifecycle_test_events,
            sounds,
            teams,
            houses,
            map,
            ares_firestorm,
            triggers,
            id,
            rules,
        ),
    }
}

/// Leave the rest of the failed Find_Path tail from `stage` for the
/// world caller, behind the notes the part before it left.
fn wait_for_failed_walk_tail(call_follow_ups: &mut CallFollowUps, id: u64, stage: FailedWalkStage) {
    call_follow_ups.push(crate::sim::world::CallFollowUp::FailedWalkTail { id, stage });
}

/// [`FailedWalkStage::AfterReceiver`].
fn finish_failed_walk_after_receiver(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    teams: &dyn TeamRoster,
    houses: &Houses,
    map: &WorldMap,
    ares_firestorm: &FirestormHouses,
    ares_tunnels: &AresTunnels,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
) -> Result<(), String> {
    let actor = substrate
        .entities
        .get(id)
        .ok_or("retired failed Walk actor")?;
    let current = ground_pose::position_world_coord(&actor.position);
    let destination = actor
        .locomotor
        .as_ref()
        .and_then(|loco| loco.walk_destination())
        .unwrap_or(DriveCoord { x: 0, y: 0, z: 0 });
    let close = crate::sim::cell_kernel::native_xyz_distance(
        current.x.wrapping_sub(destination.x),
        current.y.wrapping_sub(destination.y),
        current.z.wrapping_sub(destination.z),
    ) < rules.general.close_enough;
    if close && actor.seldom.tether.partner().is_none() {
        let left = substrate.call_follow_ups.len();
        assign_null_destination(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope.depth(),
            &mut *substrate,
            &mut *interner,
            terrain_objects,
            session,
            debug_tools,
            &mut *rng,
            fog,
            alliances,
            &mut *lifecycle_test_events,
            &mut *sounds,
            teams,
            houses,
            map.zone_grid.as_ref(),
            &map.path_grid,
            &map.resolved_terrain,
            &map.shared_cell_dummy,
            map.overlay_grid.as_ref(),
            ares_firestorm,
            ares_tunnels,
            triggers,
            id,
            rules,
        );
        if substrate.call_follow_ups.len() > left {
            wait_for_failed_walk_tail(&mut substrate.call_follow_ups, id, FailedWalkStage::Stop);
            return Ok(());
        }
    } else if actor.navigation.path_runtime().retries_left() != 0 {
        //The test is before the decrement: 1->0 does not run the
        //exhaustion tail until a later failed Process invocation.
        substrate
            .entities
            .get_mut(id)
            .unwrap()
            .navigation
            .path_runtime_mut()
            .decrement_retries_left();
    } else {
        let left = substrate.call_follow_ups.len();
        let retry = finish_exhausted_walk_retry(
            playfield_bounds,
            playfield_size_height,
            &mut *substrate,
            &mut *interner,
            terrain_objects,
            session,
            debug_tools,
            object_placement_scope,
            &mut *rng,
            fog,
            alliances,
            &mut *lifecycle_test_events,
            &mut *sounds,
            teams,
            houses,
            map,
            ares_firestorm,
            ares_tunnels,
            triggers,
            id,
            rules,
        );
        retry?;
        if substrate.call_follow_ups.len() > left {
            wait_for_failed_walk_tail(&mut substrate.call_follow_ups, id, FailedWalkStage::Stop);
            return Ok(());
        }
    }
    finish_failed_walk_stop(
        playfield_bounds,
        playfield_size_height,
        substrate,
        interner,
        terrain_objects,
        session,
        debug_tools,
        object_placement_scope,
        rng,
        fog,
        alliances,
        lifecycle_test_events,
        sounds,
        teams,
        houses,
        map,
        ares_firestorm,
        triggers,
        id,
        rules,
    )
}

/// [`FailedWalkStage::Stop`]; its notes are the caller's.
fn finish_failed_walk_stop(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    teams: &dyn TeamRoster,
    houses: &Houses,
    map: &WorldMap,
    ares_firestorm: &FirestormHouses,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
) -> Result<(), String> {
    let actor = substrate
        .entities
        .get_mut(id)
        .ok_or("retired failed Walk actor")?;
    //75B2BC..75B2DC: all failed-queue exits set speed0 then Stop;
    //Stop does not itself clear NavCom or retire the paid head.
    // Residual: the 75AFE3 arm above reaches 75B580 and calls only
    // vt+480(0, 1) there, so speed and Stop run once more here. Trigger:
    // a failed Find_Path whose zone precheck fails. Both writes repeat
    // what the null destination did, with no visible effect.
    actor
        .foot_speed
        .set_speed_fraction(crate::util::fixed_math::SIM_ZERO);
    walk_stop_moving(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope.depth(),
        &mut *substrate,
        &mut *interner,
        terrain_objects,
        session,
        debug_tools,
        &mut *rng,
        fog,
        alliances,
        &mut *lifecycle_test_events,
        &mut *sounds,
        teams,
        houses,
        map.zone_grid.as_ref(),
        &map.path_grid,
        &map.resolved_terrain,
        &map.shared_cell_dummy,
        map.overlay_grid.as_ref(),
        ares_firestorm,
        triggers,
        id,
        rules,
    )
}

///75B085..75B2BA, reached only with a preexisting zero retry count.
///The two Map56D100 calls share the Foot navigation/bridge-layer query
///owner but deliberately bypass+2CC's MZ/Cell0 early exits. No RNG draw.
///The optional ScoldSound and unconditional latch clear precede these reads.
fn finish_exhausted_walk_retry(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    teams: &dyn TeamRoster,
    houses: &Houses,
    map: &WorldMap,
    ares_firestorm: &FirestormHouses,
    ares_tunnels: &AresTunnels,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
) -> Result<(), String> {
    Simulation::play_foot_path_scold(&*substrate, &mut *sounds, id, rules);
    substrate
        .entities
        .get_mut(id)
        .ok_or("retired exhausted Walk actor")?
        .navigation
        .path_runtime_mut()
        .clear_scold_latch(); //75B0A9, even when the guard was zero.
    let (actor, status) = substrate
        .entities
        .get_with_status(id)
        .ok_or("retired exhausted Walk actor")?;
    let destination = actor
        .locomotor
        .as_ref()
        .and_then(|loco| loco.walk_destination())
        .unwrap_or(DriveCoord { x: 0, y: 0, z: 0 });
    if status.in_playfield()
        && !foot_can_reach_navigation_cell(
            playfield_bounds,
            playfield_size_height,
            &substrate.entities,
            &*interner,
            session,
            teams,
            map.zone_grid.as_ref(),
            map.resolved_terrain.as_ref(),
            id,
            destination,
            rules,
        )?
    {
        assign_null_destination(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope.depth(),
            &mut *substrate,
            &mut *interner,
            terrain_objects,
            session,
            debug_tools,
            &mut *rng,
            fog,
            alliances,
            &mut *lifecycle_test_events,
            &mut *sounds,
            teams,
            houses,
            map.zone_grid.as_ref(),
            &map.path_grid,
            &map.resolved_terrain,
            &map.shared_cell_dummy,
            map.overlay_grid.as_ref(),
            ares_firestorm,
            ares_tunnels,
            triggers,
            id,
            rules,
        );
    }
    // Sim-scale deviation (notes wait for the world caller): the null
    // setter's notes apply after the target checks below (0x0075B18A..); in
    // retail only a Wasm `DeployAllowed` deploy is among them.
    //75B18A asks a nonnull target's+4C even when3D5 will then be false.
    let target = substrate.entities.attack_target_of(id);
    if let Some(target) = target {
        let coordinate = super::navcom::nav_target_coordinate(
            target.into(),
            Some(id),
            &substrate.entities,
            &substrate.voxel_anims,
            terrain_objects,
            map.resolved_terrain.as_ref(),
            Some((rules, &*interner)),
        )?;
        let status = substrate
            .entities
            .status(id)
            .ok_or("retired exhausted Walk actor")?;
        if status.in_playfield()
            && substrate.entities.attack_target_of(id).is_some()
            && !foot_can_reach_navigation_cell(
                playfield_bounds,
                playfield_size_height,
                &substrate.entities,
                &*interner,
                session,
                teams,
                map.zone_grid.as_ref(),
                map.resolved_terrain.as_ref(),
                id,
                coordinate,
                rules,
            )?
        {
            crate::sim::mission::authority::leave_target_represented(
                &substrate.entities,
                &mut substrate.call_follow_ups,
                &substrate.voxel_anims,
                &*interner,
                terrain_objects,
                session,
                alliances,
                houses,
                map.resolved_terrain.as_ref(),
                map.overlay_grid.as_ref(),
                id,
                None,
                rules,
                false,
            )
            .map_err(|error| format!("{error:?}"))?;
        }
    }
    Ok(())
}

#[cfg(all(test, tests_sim_movement))]
mod tests {
    use super::*;

    #[test]
    fn receiver_action_follows_0x51daf6_selection() {
        for doing in 27..=30 {
            assert_eq!(failed_path_requested_action(doing, true), 28);
        }
        assert_eq!(failed_path_requested_action(0, true), 2);
        assert_eq!(failed_path_requested_action(-1, false), 0);
        assert_eq!(failed_path_requested_action(3, false), 0);
    }
}
