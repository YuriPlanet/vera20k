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

impl crate::sim::world::ObjectSubstrate {
    /// `Set_ArchiveTarget(NULL)` (`0x0070C610`), a plain store.
    pub fn team_member_clear_archive_target(&mut self, id: u64) {
        if let Some(entity) = self.entities.get_mut(id) {
            entity.set_archive_target(None);
        }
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
}
