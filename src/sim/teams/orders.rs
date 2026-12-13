//! The member virtuals `TeamClass` calls, each through its class's port.
//!
//! They change the member, which is the world's, so they are the core's;
//! team code orders its members only through these: `Queue_Mission`
//! (`vt+0x1E8`), `Ready_To_Commence`/`Commence` (`vt+0x200`/`vt+0x1EC`),
//! `Assign_Target` (`vt+0x3C8`), `Set_Destination` (`vt+0x480`),
//! `Enter_Idle_Mode` (`vt+0x484`, [`crate::sim::world::enter_idle_mode`])
//! and `Set_ArchiveTarget` (`0x0070C610`).

use crate::rules::ruleset::RuleSet;
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::{MissionId, MissionType};

use super::TeamTarget;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::leave_destination_represented;
use crate::sim::mission::authority::leave_target_represented;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::authority::mission_ready_to_commence;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUps;

/// `vt+0x1E8` `Queue_Mission(mission, 0)`: `MissionClass::Queue_Mission
/// @ 0x005B35E0`, behind the Aircraft filter `0x0041BA90`.
pub fn team_member_queue_mission(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    miners: &crate::sim::miner::MinerStore,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    mission: MissionType,
    rules: &RuleSet,
) {
    team_member_queue_mission_mode(
        occupancy,
        entities,
        miners,
        interner,
        houses,
        terrain,
        binary_frame,
        id,
        MissionId::from_known(mission),
        0,
        rules,
    );
}

/// `vt+0x1E8` `Queue_Mission(mission, 1)`: the same queue write, then the
/// readiness check and `Commence` (`start_mission=true`). `Mission_Move`'s
/// underwater arm uses this for `QueueMission(Area_Guard, true)`.
pub fn team_member_queue_mission_starting(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    miners: &crate::sim::miner::MinerStore,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    mission: MissionType,
    rules: &RuleSet,
) {
    team_member_queue_mission_mode(
        occupancy,
        entities,
        miners,
        interner,
        houses,
        terrain,
        binary_frame,
        id,
        MissionId::from_known(mission),
        1,
        rules,
    );
}

/// [`Self::team_member_queue_mission`] with a raw mission (script
/// action 11's argument).
pub fn team_member_queue_mission_id(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    miners: &crate::sim::miner::MinerStore,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    mission: MissionId,
    rules: &RuleSet,
) {
    team_member_queue_mission_mode(
        occupancy,
        entities,
        miners,
        interner,
        houses,
        terrain,
        binary_frame,
        id,
        mission,
        0,
        rules,
    );
}

fn team_member_queue_mission_mode(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    miners: &crate::sim::miner::MinerStore,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    mission: MissionId,
    commence_now: i32,
    rules: &RuleSet,
) {
    let now = binary_frame;
    let readiness = LiveReadyInputProvider { rules };
    let _ = mission_queue_exact(
        occupancy,
        entities,
        miners,
        interner,
        houses,
        terrain,
        binary_frame,
        id,
        mission,
        commence_now,
        now,
        &readiness,
    );
}

/// `vt+0x200` then `vt+0x1EC`: the queued mission commences at once when
/// the member is ready for it.
pub fn team_member_commence(
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) {
    if mission_ready_to_commence(
        &substrate.occupancy,
        &substrate.entities,
        &substrate.miners,
        interner,
        houses,
        terrain,
        binary_frame,
        id,
        rules,
    ) {
        let now = binary_frame;
        let _ = substrate.mission_commence_exact(id, now);
    }
}

/// `vt+0x3C8` `Assign_Target(NULL)`: `TechnoClass::Assign_Target @
/// 0x006FCDB0`, Infantry's `0x0051B1F0`.
pub fn team_member_clear_target(
    entities: &EntityStore,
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
    rules: &RuleSet,
) {
    let _ = leave_target_represented(
        entities,
        call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        terrain,
        overlays,
        id,
        None,
        rules,
        true,
    );
}

/// `vt+0x3C8` `Assign_Target(target)`.
pub fn team_member_assign_target(
    entities: &EntityStore,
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
    target: TeamTarget,
    rules: &RuleSet,
) {
    let _ = leave_target_represented(
        entities,
        call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        terrain,
        overlays,
        id,
        Some(target.target_kind()),
        rules,
        false,
    );
}

/// `vt+0x480` `Set_Destination(target, 1)` through the class setters
/// ([`Simulation::assign_destination_represented`]).
pub fn team_member_set_destination(
    entities: &EntityStore,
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
    target: Option<TeamTarget>,
    rules: &RuleSet,
) {
    team_member_set_destination_mode(
        entities,
        call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        terrain,
        overlays,
        id,
        target,
        rules,
        false,
    );
}

/// `SetDestination(cell, true)`: keep the queued `Move` that precedes it.
pub fn team_member_set_destination_keeping_queue(
    entities: &EntityStore,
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
    target: Option<TeamTarget>,
    rules: &RuleSet,
) {
    team_member_set_destination_mode(
        entities,
        call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        terrain,
        overlays,
        id,
        target,
        rules,
        true,
    );
}

#[allow(clippy::too_many_arguments)]
fn team_member_set_destination_mode(
    entities: &EntityStore,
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
    target: Option<TeamTarget>,
    rules: &RuleSet,
    keep_queue: bool,
) {
    let requested = target.map(|target| match target {
        TeamTarget::Cell { x, y } => crate::sim::components::NavTargetRef::cell(x as u16, y as u16),
        TeamTarget::Object(id) => crate::sim::components::NavTargetRef::object(id),
    });
    let _ = leave_destination_represented(
        entities,
        call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        terrain,
        overlays,
        id,
        requested,
        rules,
        keep_queue,
    );
}

/// Script actions 19 and 41 on one member: `Panic` (Foot vt+0x518) or
/// `UnPanic` (vt+0x51C). Nothing for a member without a type.
pub fn team_member_panic(
    entities: &mut EntityStore,
    interner: &StringInterner,
    id: u64,
    panic: bool,
    rules: &RuleSet,
) {
    let Some(entity) = entities.get_mut(id) else {
        return;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    if panic {
        crate::sim::infantry::apply_panic_force(object, entity);
    } else {
        crate::sim::infantry::apply_unpanic_force(object, entity);
    }
}

/// Ares' script actions 64 and 67 on one member, before its seek of an
/// occupiable object (Foot vt+0x34C): whether it seeks a vehicle to drive.
pub fn team_member_set_vehicle_seek(entities: &mut EntityStore, id: u64, seek: bool) {
    if let Some(entity) = entities.get_mut(id) {
        entity.seldom.ares.vehicle_driver.set_vehicle_seek(seek);
    }
}

/// A member's speed fraction set to 1.0, as the tunnel reinforcement placement
/// stores it before its Move_To.
pub fn team_member_set_full_speed(entities: &mut EntityStore, id: u64) {
    if let Some(entity) = entities.get_mut(id) {
        entity
            .foot_speed
            .set_speed_fraction_native_bits(crate::util::native_x87::NativeF64Bits::ONE.bits());
    }
}

/// `Set_ArchiveTarget` (`0x0070C610`), a plain store.
pub fn team_member_set_archive_target(
    entities: &mut EntityStore,
    id: u64,
    target: Option<crate::sim::combat::TargetKind>,
) {
    if let Some(entity) = entities.get_mut(id) {
        entity.set_archive_target(target);
    }
}

/// A standing member's turn to `desired` through its locomotor
/// (`ILocomotion+0x4C`), as script action 42 asks it.
pub fn team_member_turn(entities: &mut EntityStore, binary_frame: u32, id: u64, desired: u16) {
    if let Some((entity, body_facing)) = entities.get_mut_with_body_facing(id) {
        crate::sim::movement::locomotor_do_turn(entity, body_facing, desired, binary_frame);
    }
}

/// The member virtuals above for code that holds the whole world.
impl crate::sim::world::Simulation {
    /// [`team_member_queue_mission`] over this world.
    pub fn team_member_queue_mission(&mut self, id: u64, mission: MissionType, rules: &RuleSet) {
        team_member_queue_mission(
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &self.substrate.miners,
            &self.interner,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            id,
            mission,
            rules,
        )
    }

    /// [`team_member_queue_mission_starting`] over this world.
    pub fn team_member_queue_mission_starting(
        &mut self,
        id: u64,
        mission: MissionType,
        rules: &RuleSet,
    ) {
        team_member_queue_mission_starting(
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &self.substrate.miners,
            &self.interner,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            id,
            mission,
            rules,
        )
    }

    /// [`team_member_queue_mission_id`] over this world.
    pub fn team_member_queue_mission_id(&mut self, id: u64, mission: MissionId, rules: &RuleSet) {
        team_member_queue_mission_id(
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &self.substrate.miners,
            &self.interner,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            id,
            mission,
            rules,
        )
    }

    /// [`team_member_commence`] over this world.
    pub fn team_member_commence(&mut self, id: u64, rules: &RuleSet) {
        team_member_commence(
            &mut self.substrate,
            &self.interner,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            id,
            rules,
        )
    }

    /// [`team_member_clear_target`] over this world.
    pub fn team_member_clear_target(&mut self, id: u64, rules: &RuleSet) {
        team_member_clear_target(
            &self.substrate.entities,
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
            rules,
        )
    }

    /// [`team_member_assign_target`] over this world.
    pub fn team_member_assign_target(&mut self, id: u64, target: TeamTarget, rules: &RuleSet) {
        team_member_assign_target(
            &self.substrate.entities,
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
            target,
            rules,
        )
    }

    /// [`team_member_set_destination`] over this world.
    pub fn team_member_set_destination(
        &mut self,
        id: u64,
        target: Option<TeamTarget>,
        rules: &RuleSet,
    ) {
        team_member_set_destination(
            &self.substrate.entities,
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
            target,
            rules,
        )
    }

    /// [`team_member_set_destination_keeping_queue`] over this world.
    pub fn team_member_set_destination_keeping_queue(
        &mut self,
        id: u64,
        target: Option<TeamTarget>,
        rules: &RuleSet,
    ) {
        team_member_set_destination_keeping_queue(
            &self.substrate.entities,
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
            target,
            rules,
        )
    }

    /// [`team_member_panic`] over this world.
    pub fn team_member_panic(&mut self, id: u64, panic: bool, rules: &RuleSet) {
        team_member_panic(
            &mut self.substrate.entities,
            &self.interner,
            id,
            panic,
            rules,
        )
    }

    /// [`team_member_set_vehicle_seek`] over this world.
    pub fn team_member_set_vehicle_seek(&mut self, id: u64, seek: bool) {
        team_member_set_vehicle_seek(&mut self.substrate.entities, id, seek)
    }

    /// [`team_member_set_full_speed`] over this world.
    pub fn team_member_set_full_speed(&mut self, id: u64) {
        team_member_set_full_speed(&mut self.substrate.entities, id)
    }

    /// [`team_member_set_archive_target`] over this world.
    pub fn team_member_set_archive_target(
        &mut self,
        id: u64,
        target: Option<crate::sim::combat::TargetKind>,
    ) {
        team_member_set_archive_target(&mut self.substrate.entities, id, target)
    }

    /// [`team_member_turn`] over this world.
    pub fn team_member_turn(&mut self, id: u64, desired: u16) {
        team_member_turn(
            &mut self.substrate.entities,
            self.session.binary_frame(),
            id,
            desired,
        )
    }

    /// [`crate::sim::world::ObjectSubstrate::mission_assign_exact`] over this
    /// world: a team's `Assign_Mission` on a member.
    pub fn mission_assign_exact(
        &mut self,
        receiver: u64,
        requested: crate::sim::mission::MissionId,
        now: u32,
    ) -> Result<(), crate::sim::mission::authority::MissionAuthorityError> {
        self.substrate
            .mission_assign_exact(receiver, requested, now)
    }

    /// [`crate::sim::world::ObjectSubstrate::mission_commence_exact`] over
    /// this world: a team's `Commence` on a member.
    pub fn mission_commence_exact(
        &mut self,
        receiver: u64,
        now: u32,
    ) -> Result<bool, crate::sim::mission::authority::MissionAuthorityError> {
        self.substrate.mission_commence_exact(receiver, now)
    }
}
