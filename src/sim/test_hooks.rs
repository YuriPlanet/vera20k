//! Test hooks for the crates above this one: free functions of this crate's
//! areas, for tests that reach the crate only through its public API.

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::object_type::ObjectType;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::combat::combat_targeting::AttackerSnapshot;
use crate::sim::combat::combat_targeting::GarrisonSnapshot;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::InternedId;
use crate::sim::mission::MissionId;
use crate::sim::pathfinding::PathGrid;
use crate::sim::superweapon::invulnerability::InvulnKind;
use crate::sim::terrain_object::TerrainObjectState;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectAiCtx;
use crate::sim::world::Simulation;
use crate::sim::world::damage_consequences::DamageCommitReceipt;
use std::collections::BTreeMap;

/// [`crate::sim::aircraft::dispatch_mission`].
pub fn dispatch_mission_for_test(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
) -> Option<DamageCommitReceipt> {
    crate::sim::aircraft::dispatch_mission(sim, id, rules, ctx)
}

/// [`crate::sim::docking::airfield_reload::mission_reload`].
pub fn airfield_reload_for_test(sim: &mut Simulation, airfield: u64, rules: &RuleSet) -> i32 {
    let mut effects = crate::sim::world::FrameEffects::default();
    crate::sim::docking::airfield_reload::mission_reload(sim, rules, airfield, &mut effects)
}

/// [`crate::sim::combat::combat_weapon::firing_occupant_id`].
pub fn firing_occupant_id_for_test(
    entities: &EntityStore,
    entity: &GameEntity,
    obj: &ObjectType,
) -> Option<u64> {
    crate::sim::combat::combat_weapon::firing_occupant_id(entities, entity, obj)
}

/// [`crate::sim::combat::build_attacker_snapshot`].
pub fn build_attacker_snapshot_for_test(
    entity: &GameEntity,
    body_facing: crate::sim::movement::FacingClass,
    mission: crate::sim::mission::MissionCom,
    target: TargetKind,
    garrison: Option<GarrisonSnapshot>,
) -> AttackerSnapshot {
    crate::sim::combat::build_attacker_snapshot(entity, body_facing, mission, target, garrison)
}

/// [`crate::sim::movement::ground_pose::ground_surface_z_at`].
pub fn ground_surface_z_at_for_test(
    world_xy: [i32; 2],
    on_bridge: bool,
    terrain: Option<&ResolvedTerrainGrid>,
    path_grid: Option<&PathGrid>,
) -> Option<i32> {
    crate::sim::movement::ground_pose::ground_surface_z_at(world_xy, on_bridge, terrain, path_grid)
}

/// [`crate::sim::mission::concrete_effects::assign_target_stored`].
pub fn assign_target_stored_for_test(
    entities: &EntityStore,
    terrain_objects: &BTreeMap<u64, TerrainObjectState>,
    receiver: u64,
    requested: Option<TargetKind>,
    types: Option<(
        &crate::rules::ruleset::RuleSet,
        &crate::sim::intern::StringInterner,
    )>,
) -> Option<TargetKind> {
    crate::sim::mission::concrete_effects::assign_target_stored(
        entities,
        terrain_objects,
        receiver,
        requested,
        types,
    )
}

/// [`crate::sim::mission::concrete_effects::represented_assign_target_admitted`].
pub fn represented_assign_target_admitted_for_test(
    entity: &mut crate::sim::game_entity::GameEntity,
    mission: crate::sim::mission::MissionCom,
    attack_target: &mut crate::sim::combat::TarCom,
    passive_scan: &mut crate::sim::world::PassiveScan,
    requested: Option<TargetKind>,
    stored: Option<TargetKind>,
    ares: bool,
    npatch: bool,
) -> bool {
    crate::sim::mission::concrete_effects::represented_assign_target_admitted(
        entity,
        mission,
        attack_target,
        passive_scan,
        requested,
        stored,
        ares,
        npatch,
    )
}

/// [`crate::sim::superweapon::invulnerability::techno_iron_curtain`].
pub fn techno_iron_curtain_for_test(
    entity: &mut GameEntity,
    object: Option<&crate::rules::object_type::ObjectType>,
    current_frame: u32,
    duration_frames: i32,
    kind: InvulnKind,
    ares: bool,
) {
    crate::sim::superweapon::invulnerability::techno_iron_curtain(
        entity,
        object,
        current_frame,
        duration_frames,
        kind,
        ares,
    )
}

/// [`crate::sim::superweapon::ai_fire::try_fire`].
pub fn try_fire_for_test(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) {
    crate::sim::superweapon::ai_fire::try_fire(sim, rules, owner, registry, frame_effects)
}

/// [`crate::sim::mission::authority::queue_entity_mission_deferred`].
pub fn queue_entity_mission_deferred_for_test(
    entity: &mut crate::sim::game_entity::GameEntity,
    mission: &mut crate::sim::mission::MissionCom,
    requested: MissionId,
) -> bool {
    crate::sim::mission::authority::queue_entity_mission_deferred(entity, mission, requested)
}

/// [`crate::sim::mission::authority::commence_entity_mission`].
pub fn commence_entity_mission_for_test(
    entity: &mut crate::sim::game_entity::GameEntity,
    mission: &mut crate::sim::mission::MissionCom,
    now: u32,
) -> bool {
    crate::sim::mission::authority::commence_entity_mission(entity, mission, now)
}

/// [`crate::sim::tiberium::test_support::overlay_registry_with_land`].
pub fn overlay_registry_with_land_for_test() -> &'static OverlayTypeRegistry {
    crate::sim::tiberium::test_support::overlay_registry_with_land()
}
