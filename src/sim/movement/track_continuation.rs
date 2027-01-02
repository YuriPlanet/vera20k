//! The Drive/Ship outer Process after Process_Track(0) returns false for an
//! active track (Drive 0x4B0583..0x4B0667, Ship 0x69FC93..0x69FD0E; twins
//! except the Drive-only re-aim). In the SAME Process call the host
//! (`world::object_turn`) runs:
//! 1. [`Simulation::begin_track_end_continuation`]: the gates 0x4B0583..
//!    0x4B05CA (live owner; selector retired; Is_Moving or a Foot+5E0 head;
//!    no Unit+6D1 unload latch), then the Drive Unit->Infantry NavCom re-aim
//!    0x4B05D0..0x4B063B. A class setter Rust deferred is finished before
//!    the gates read +34 (natively it ran before this Process);
//! 2. Process_Movement(&out, 1, 0) (0x4B0647 / 0x69FCEE) through the pending
//!    pass (`MoverReentry::AfterTrackEnd`);
//! 3. Process_Track(1) (0x4B0AAA / 0x6A0173): its budget is the retained
//!    residual alone (`TrackInvocation::retry`, 0x4B127A / 0x6A0942).
//!
//! A true Process_Track return (the terminal abort, `TrackPass::aborted`)
//! returns the whole Process first; the out byte or a dead owner skip the
//! Process_Track(1).
//!
//! Evidence: tools/spatial_oracle/track_outer_continuation (after-active
//! rows: gates, argument 1, the Drive re-aim and its Ship contrast; the
//! Process_Movement, Process_Track, Is_Moving and NavCom callees supplied)
//! and track_speed_native (argument-1 budget rows).

use super::track_process::TrackFamily;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::components::NavTargetRef;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::track_path::complete_pending_order;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::Simulation;

impl Simulation {
    /// 0x4B0583..0x4B063B / 0x69FC93..0x69FCDA after Process_Track(0)
    /// returned false. True: Process_Movement(&out, 1, 0) follows in this
    /// Process.
    #[cfg(test)]
    pub(crate) fn begin_track_end_continuation(
        &mut self,
        id: u64,
        family: TrackFamily,
        rules: &RuleSet,
    ) -> Result<bool, String> {
        begin_track_end_continuation(
            &mut self.substrate.entities,
            &self.substrate.miners,
            &mut self.substrate.call_follow_ups,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            id,
            family,
            rules,
        )
    }
}

/// 0x4B0583..0x4B063B / 0x69FC93..0x69FCDA after Process_Track(0)
/// returned false. True: Process_Movement(&out, 1, 0) follows in this
/// Process.
pub(crate) fn begin_track_end_continuation(
    entities: &mut EntityStore,
    miners: &crate::sim::miner::MinerStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    family: TrackFamily,
    rules: &RuleSet,
) -> Result<bool, String> {
    let blocks_landing = entities.flight_attitude(id).blocks_landing();
    let Some((entity, status)) = entities.get_with_status(id) else {
        return Ok(false);
    };
    // 4B0583..4B058C: a dead owner returns the Process.
    if !status.is_object_alive() {
        return Ok(false);
    }
    // 4B0592: a selector still set keeps its track (common tail 4B078C).
    let selector = entity
        .locomotor
        .as_ref()
        .and_then(|loco| loco.track_progress(family))
        .map(|p| p.turn_index());
    if selector.is_some_and(|selector| selector != -1) {
        return Ok(false);
    }
    // Rust bookkeeping: a class setter Rust deferred during this Process
    // (a mission restore's `Assign_Destination(saved, 1)` from a
    // callback) ran natively before these gates, so +34 and the path
    // head already follow NavCom when they read them.
    complete_pending_order(
        &mut *entities,
        &mut *call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        terrain,
        overlays,
        id,
        rules,
    );
    // Sim-scale deviation (notes wait for the world caller): an owed
    // setter the restore left (0x004D8F99) applies after Is_Moving and the
    // head are read below, so the unit can wait one Process before it moves
    // on.
    let Some(entity) = entities.get(id) else {
        return Ok(false);
    };
    // 4B059B..4B05AE: Is_Moving (4AFB80 / 69F290) or a Foot+5E0 head.
    if !super::motion_query::is_moving(entity, blocks_landing).unwrap_or(false)
        && entity
            .navigation
            .path_replay()
            .remaining_directions()
            .is_empty()
    {
        return Ok(false);
    }
    // 4B05B4..4B05CA: a Unit's +6D1 unload-active latch.
    if entity.category().is_unit()
        && miners.get(id).is_some_and(|miner| miner.unload_active())
    {
        return Ok(false);
    }
    if family == TrackFamily::Drive {
        reaim_drive_infantry_navcom(
            &mut *entities,
            voxel_anims,
            interner,
            terrain_objects,
            terrain,
            alliances,
            session.binary_frame(),
            id,
            rules,
        )?;
    }
    Ok(true)
}

/// Drive 0x4B05D0..0x4B063B (no Ship twin): a Unit whose NavCom is an
/// Infantry object (What_Am_I 0xF at 0x4B05F3)
/// asks it for its coordinate (vt+0x4C with the Foot as requester) and
/// calls the locomotor Move_To only when that differs from +34.
fn reaim_drive_infantry_navcom(
    entity_store: &mut EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    alliances: &HouseAlliances,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) -> Result<(), String> {
    let entities = &*entity_store;
    let Some(entity) = entities.get(id) else {
        return Ok(());
    };
    let target = entity.navigation.nav_com().filter(|target| {
        entity.category().is_unit()
            && match *target {
                NavTargetRef::Cell { .. } => false,
                NavTargetRef::Object { id } => entities
                    .get(id)
                    .is_some_and(|object| object.category().is_infantry()),
            }
    });
    let Some(target) = target else {
        return Ok(());
    };
    let coord = super::navcom::nav_target_coordinate(
        target,
        Some(id),
        &*entity_store,
        voxel_anims,
        terrain_objects,
        resolved_terrain,
        Some((rules, interner)),
    )?;
    let coord = crush_pursuit_coordinate(
        entities,
        interner,
        alliances,
        binary_frame,
        entity,
        target,
        coord,
        rules,
    );
    let terrain = resolved_terrain;
    let facts = entity_store.parasite_facts(id, binary_frame);
    if let Some((entity, status)) = entity_store.get_mut_with_status(id) {
        super::navcom::refresh_drive_destination_coord(
            entity,
            *status,
            coord,
            terrain,
            binary_frame,
            facts,
        );
    }
    Ok(())
}

/// Keep leading an infantry target until the tank actually reaches the
/// predicted cell. If the soldier is still outside it, steer toward the
/// soldier and let the next track completion check contact again.
pub(super) fn crush_pursuit_coordinate(
    entities: &EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    frame: u32,
    mover: &crate::sim::game_entity::GameEntity,
    target: NavTargetRef,
    predicted: crate::sim::components::DriveCoord,
    rules: &RuleSet,
) -> crate::sim::components::DriveCoord {
    let own_cell = (mover.position.rx(), mover.position.ry());
    if (predicted.x / 256, predicted.y / 256) != (i32::from(own_cell.0), i32::from(own_cell.1))
        || !mover.category().is_unit()
    {
        return predicted;
    }
    let Some(mover_slot) = entities.slot_of(mover.stable_id()) else {
        return predicted;
    };
    let mover_core = entities.core_at(mover_slot);
    let mover_facts = mover_core.mover_facts();
    let mover_mission = entities.mission_at(mover_slot);
    if mover_mission.effective().known() != Some(crate::sim::mission::MissionType::Move)
        || !(mover_facts.regular_crusher() || mover_facts.omni_crusher())
    {
        return predicted;
    }
    let victim_in_tube = target
        .object_id()
        .is_some_and(|id| entities.active_tube(id).is_some());
    let Some((victim, victim_status)) = target
        .object_id()
        .and_then(|id| entities.get_with_status(id))
    else {
        return predicted;
    };
    if victim.category().is_infantry()
        && victim_status.is_active()
        && !victim_status.in_limbo()
        && !victim.is_falling_down()
        && !victim_in_tube
        && victim_status.on_bridge() == mover_core.status().on_bridge()
        && victim.locomotor.as_ref().is_some_and(|loco| {
            loco.active_kind() == crate::rules::locomotor_type::LocomotorKind::Walk
        })
        && (victim.position.rx(), victim.position.ry()) != own_cell
        && super::foot_approach::object_crushable_by_unit(
            entities,
            interner,
            alliances,
            frame,
            mover.stable_id(),
            victim.stable_id(),
            rules,
        )
    {
        return super::ground_pose::position_world_coord(&victim.position);
    }
    predicted
}
