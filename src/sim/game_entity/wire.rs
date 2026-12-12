//! Snapshot wire adapter for [`GameEntity`] joined with its [`HotRow`] SoA components.
//!
//! Serializes and deserializes under the exact `"GameEntity"` wire struct name and field
//! order expected by `save_codec` and historical snapshot migrations, while keeping hot
//! per-frame component columns out of the in-memory `GameEntity` record.

use crate::map::entities::EntityCategory;
use crate::sim::animation::Animation;
use crate::sim::cloak_disguise::{CloakRuntime, StealthAbility};
use crate::sim::combat::{Health, TarCom};
use crate::sim::components::{NavigationState, Position};
use crate::sim::entity_store::HotRow;
use crate::sim::intern::InternedId;
use crate::sim::mission::{MissionCom, MissionLeafState};
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::movement::tube_movement::LowBridgeTubeMovementState;
use crate::sim::object_fall::ObjectFallState;
use crate::sim::passenger::PassengerRole;
use crate::sim::superweapon::invulnerability::InvulnerabilityState;
use crate::sim::world::ObjectLifecycle;
use crate::util::sparse::Sparse;

use super::{
    BuildingPart, GameEntity, NamesUnread, RareEntityLinks, Seldom, emp, foot_air,
    legacy_bomb_wire, legacy_manager_cache, legacy_miner_wire, legacy_slave_wire, voxel_recoil,
};

/// Borrowed wire view of a stored entity + its SoA [`HotRow`], preserving the
/// exact `"GameEntity"` save layout without cloning the entity.
#[derive(serde::Serialize)]
#[serde(rename = "GameEntity")]
pub struct GameEntityWireRef<'a> {
    #[serde(serialize_with = "legacy_bomb_wire::serialize_stable_id")]
    stable_id: u64,
    emp: &'a Sparse<emp::EmpState>,
    stage: crate::sim::stage::StageClass,
    position: &'a Position,
    body_facing: &'a crate::sim::movement::FacingClass,
    body_frame_counter: crate::sim::animation::BodyFrameCounter,
    unit_firing_counter: crate::sim::animation::UnitFiringCounter,
    unit_death_counter: crate::sim::animation::UnitDeathCounter,
    owner: InternedId,
    health: &'a Health,
    estimated_health: crate::sim::estimated_health::EstimatedHealth,
    type_ref: InternedId,
    category: EntityCategory,
    veterancy: &'a crate::sim::combat::veterancy::Veterancy,
    flashing: crate::sim::flashing::Flashing,
    is_voxel: bool,
    deactivated: &'a crate::sim::powered_unit::Deactivation,
    lifecycle: &'a ObjectLifecycle,
    in_playfield: &'a crate::sim::world::PlayfieldMembership,
    foot_air: foot_air::FootAirState,
    locomotor: &'a Option<LocomotorState>,
    navigation: &'a NavigationState,
    foot_speed: &'a crate::sim::components::FootSpeedState,
    flight_attitude: &'a crate::sim::movement::fly_height::FlightAttitude,
    ion_blast_lift: i8,
    foot_occupation_enabled: crate::sim::movement::foot_mark::OccupationEnable,
    lift: &'a Sparse<crate::sim::locomotor_lift::LocomotorLift>,
    attack_target: &'a TarCom,
    keep_target_on_move: bool,
    barrel_facing: &'a Option<crate::sim::movement::FacingClass>,
    turret_rotation_latch: crate::sim::world::unit_post::TurretRotationLatch,
    last_fire_frame: crate::sim::combat::world_fire::LastFireFrame,
    turret_rotate_latch: crate::sim::world::TurretRotateLatch,
    gattling: &'a Sparse<crate::sim::combat::gattling::GattlingState>,
    voxel_recoil: Option<&'a voxel_recoil::VoxelRecoil>,
    building: &'a Sparse<BuildingPart>,
    building_art: &'a Sparse<crate::sim::building_art::BuildingArt>,
    unit_delivery_no_base: bool,
    ares_super_weapon: Option<crate::sim::hunter_seeker::AttachedSuper>,
    ares_super_target: Option<(u16, u16)>,
    damage_fires: &'a Sparse<crate::sim::anim_class::DamageFires>,
    on_bridge: &'a crate::sim::movement::movement_bridge::OnBridge,
    animation: &'a Option<Animation>,
    #[serde(
        rename = "miner",
        skip_serializing_if = "legacy_miner_wire::absent",
        serialize_with = "legacy_miner_wire::serialize"
    )]
    legacy_miner_wire: legacy_miner_wire::Slot,
    #[serde(
        rename = "slave_manager",
        skip_serializing_if = "legacy_slave_wire::absent",
        serialize_with = "legacy_slave_wire::serialize"
    )]
    legacy_slave_wire: legacy_slave_wire::Slot,
    #[serde(skip_serializing_if = "legacy_manager_cache::absent")]
    cloak: &'a Option<Box<CloakRuntime>>,
    stealth_ability: &'a StealthAbility,
    low_bridge_tube_state: Option<&'a LowBridgeTubeMovementState>,
    #[serde(skip_serializing_if = "legacy_manager_cache::absent")]
    capture_manager: &'a Option<Box<crate::sim::capture_manager::CaptureManagerState>>,
    #[serde(skip_serializing_if = "legacy_manager_cache::absent")]
    spawn_manager: &'a Option<Box<crate::sim::spawn_manager::SpawnManagerState>>,
    fall: &'a Sparse<ObjectFallState>,
    invulnerability: &'a Option<InvulnerabilityState>,
    airstrike_tint: crate::sim::superweapon::airstrike_tint::AirstrikeTintState,
    temporal: &'a Sparse<crate::sim::temporal::TemporalState>,
    being_warped_out: Option<bool>,
    #[serde(
        rename = "bomb",
        skip_serializing_if = "legacy_bomb_wire::absent",
        serialize_with = "legacy_bomb_wire::serialize"
    )]
    legacy_bomb_wire: legacy_bomb_wire::Slot,
    berserk: &'a crate::sim::combat::BerserkState,
    pending_entry: &'a crate::sim::docking::building_dock::PendingEntry,
    mover_facts: crate::sim::world::MoverFacts,
    death: &'a crate::sim::world::TerminalLifetime,
    move_sound: crate::sim::world::MoveSoundState,
    crash: &'a crate::sim::world::CrashLatch,
    sinking: &'a crate::sim::world::SinkingState,
    passenger_role: &'a Sparse<PassengerRole>,
    bunker: &'a Sparse<crate::sim::docking::bunker_link::BunkerLinks>,
    door: &'a crate::sim::door::DoorClass,
    behind_anim: Option<crate::sim::anim_class::AnimId>,
    infantry: &'a Option<crate::sim::infantry::InfantryRuntime>,
    rocking: Option<&'a crate::sim::rocking::RockingState>,
    mission: MissionCom,
    passive_scan: crate::sim::world::PassiveScan,
    mission_leaf: &'a MissionLeafState,
    produce_cash: crate::sim::credit_income::ProduceCash,
    drain: &'a Sparse<crate::sim::credit_income::Drain>,
    parasite: &'a crate::sim::combat::parasite::FootParasite,
    turret_anim_frame: crate::sim::combat::gattling::TurretAnimCounter,
    cached_spatial_threat: crate::sim::house_threat::SpatialThreat,
    seldom: &'a Seldom,
}

impl<'a> GameEntityWireRef<'a> {
    pub fn from_parts(entity: &'a GameEntity, hot: HotRow, owed_visits: u32) -> Self {
        let mut mission = entity.mission.clone();
        if owed_visits != 0 {
            mission.add_owed_ai_visits(owed_visits);
        }
        Self {
            stable_id: entity.stable_id,
            emp: &entity.emp,
            stage: hot.stage(),
            position: &entity.position,
            body_facing: &entity.body_facing,
            body_frame_counter: hot.body_frame_counter(),
            unit_firing_counter: hot.unit_firing_counter(),
            unit_death_counter: hot.unit_death_counter(),
            owner: entity.owner,
            health: &entity.health,
            estimated_health: hot.estimated_health(),
            type_ref: entity.type_ref,
            category: entity.category,
            veterancy: &entity.veterancy,
            flashing: hot.flashing(),
            is_voxel: entity.is_voxel,
            deactivated: &entity.deactivated,
            lifecycle: &entity.lifecycle,
            in_playfield: &entity.in_playfield,
            foot_air: entity
                .foot_air
                .as_deref()
                .copied()
                .unwrap_or_else(|| foot_air::FootAirState::new(entity.stable_id)),
            locomotor: &entity.locomotor,
            navigation: &entity.navigation,
            foot_speed: &entity.foot_speed,
            flight_attitude: &entity.flight_attitude,
            ion_blast_lift: hot.ion_blast_lift_pixels(),
            foot_occupation_enabled: hot.foot_occupation_enabled(),
            lift: &entity.lift,
            attack_target: &entity.attack_target,
            keep_target_on_move: entity.keep_target_on_move,
            barrel_facing: &entity.barrel_facing,
            turret_rotation_latch: hot.turret_rotation_latch(),
            last_fire_frame: hot.last_fire_frame(),
            turret_rotate_latch: hot.turret_rotate_latch(),
            gattling: &entity.gattling,
            voxel_recoil: entity.voxel_recoil.as_deref(),
            building: &entity.building,
            building_art: &entity.building_art,
            unit_delivery_no_base: entity.unit_delivery_no_base,
            ares_super_weapon: entity.rare_links.ares_super_weapon,
            ares_super_target: entity.rare_links.ares_super_target,
            damage_fires: &entity.damage_fires,
            on_bridge: &entity.on_bridge,
            animation: &entity.animation,
            legacy_miner_wire: legacy_miner_wire::Slot,
            legacy_slave_wire: legacy_slave_wire::Slot,
            cloak: &entity.cloak,
            stealth_ability: &entity.stealth_ability,
            low_bridge_tube_state: entity.low_bridge_tube_state.as_deref(),
            capture_manager: &entity.capture_manager,
            spawn_manager: &entity.spawn_manager,
            fall: &entity.fall,
            invulnerability: &entity.invulnerability,
            airstrike_tint: hot.airstrike_tint(),
            temporal: &entity.temporal,
            being_warped_out: entity.being_warped_out,
            legacy_bomb_wire: legacy_bomb_wire::Slot,
            berserk: &entity.berserk,
            pending_entry: &entity.pending_entry,
            mover_facts: hot.mover_facts(),
            death: &entity.death,
            move_sound: hot.move_sound(),
            crash: &entity.crash,
            sinking: &entity.sinking,
            passenger_role: &entity.passenger_role,
            bunker: &entity.bunker,
            door: &entity.seldom.door,
            behind_anim: entity.rare_links.behind_anim,
            infantry: &entity.infantry,
            rocking: entity.rocking.as_deref(),
            mission,
            passive_scan: hot.passive_scan(),
            mission_leaf: &entity.mission_leaf,
            produce_cash: hot.produce_cash(),
            drain: &entity.drain,
            parasite: &entity.parasite,
            turret_anim_frame: hot.turret_anim_frame(),
            cached_spatial_threat: hot.cached_spatial_threat(),
            seldom: &entity.seldom,
        }
    }
}

/// Owned wire form decoded by `EntityStore::deserialize` and split into the
/// cold [`GameEntity`] plus its dense SoA [`HotRow`].
#[derive(serde::Deserialize)]
#[serde(rename = "GameEntity")]
pub struct GameEntityWire {
    #[serde(deserialize_with = "legacy_bomb_wire::deserialize_stable_id")]
    stable_id: u64,
    #[serde(default)]
    emp: Sparse<emp::EmpState>,
    stage: crate::sim::stage::StageClass,
    position: Position,
    body_facing: crate::sim::movement::FacingClass,
    #[serde(default)]
    body_frame_counter: crate::sim::animation::BodyFrameCounter,
    #[serde(default)]
    unit_firing_counter: crate::sim::animation::UnitFiringCounter,
    #[serde(default)]
    unit_death_counter: crate::sim::animation::UnitDeathCounter,
    owner: InternedId,
    health: Health,
    estimated_health: crate::sim::estimated_health::EstimatedHealth,
    type_ref: InternedId,
    category: EntityCategory,
    #[serde(default)]
    veterancy: crate::sim::combat::veterancy::Veterancy,
    #[serde(default)]
    flashing: crate::sim::flashing::Flashing,
    is_voxel: bool,
    #[serde(default)]
    deactivated: crate::sim::powered_unit::Deactivation,
    #[serde(default)]
    lifecycle: ObjectLifecycle,
    #[serde(default)]
    in_playfield: crate::sim::world::PlayfieldMembership,
    #[serde(default)]
    foot_air: foot_air::FootAirState,
    locomotor: Option<LocomotorState>,
    #[serde(default)]
    navigation: NavigationState,
    #[serde(default)]
    foot_speed: crate::sim::components::FootSpeedState,
    #[serde(default)]
    flight_attitude: crate::sim::movement::fly_height::FlightAttitude,
    #[serde(default)]
    ion_blast_lift: i8,
    foot_occupation_enabled: crate::sim::movement::foot_mark::OccupationEnable,
    #[serde(default)]
    lift: Sparse<crate::sim::locomotor_lift::LocomotorLift>,
    attack_target: TarCom,
    #[serde(default)]
    keep_target_on_move: bool,
    barrel_facing: Option<crate::sim::movement::FacingClass>,
    #[serde(default)]
    turret_rotation_latch: crate::sim::world::unit_post::TurretRotationLatch,
    #[serde(default)]
    last_fire_frame: crate::sim::combat::world_fire::LastFireFrame,
    #[serde(default)]
    turret_rotate_latch: crate::sim::world::TurretRotateLatch,
    #[serde(default)]
    gattling: Sparse<crate::sim::combat::gattling::GattlingState>,
    voxel_recoil: Option<Box<voxel_recoil::VoxelRecoil>>,
    #[serde(default)]
    building: Sparse<BuildingPart>,
    #[serde(default)]
    building_art: Sparse<crate::sim::building_art::BuildingArt>,
    #[serde(default)]
    unit_delivery_no_base: bool,
    #[serde(default)]
    ares_super_weapon: Option<crate::sim::hunter_seeker::AttachedSuper>,
    #[serde(default)]
    ares_super_target: Option<(u16, u16)>,
    #[serde(default)]
    damage_fires: Sparse<crate::sim::anim_class::DamageFires>,
    #[serde(default)]
    on_bridge: crate::sim::movement::movement_bridge::OnBridge,
    animation: Option<Animation>,
    #[serde(
        rename = "miner",
        default,
        deserialize_with = "legacy_miner_wire::deserialize"
    )]
    legacy_miner_wire: legacy_miner_wire::Slot,
    #[serde(
        rename = "slave_manager",
        default,
        deserialize_with = "legacy_slave_wire::deserialize"
    )]
    legacy_slave_wire: legacy_slave_wire::Slot,
    #[serde(default, deserialize_with = "legacy_manager_cache::deserialize")]
    cloak: Option<Box<CloakRuntime>>,
    #[serde(default)]
    stealth_ability: StealthAbility,
    #[serde(default)]
    low_bridge_tube_state: Option<Box<LowBridgeTubeMovementState>>,
    #[serde(default, deserialize_with = "legacy_manager_cache::deserialize")]
    capture_manager: Option<Box<crate::sim::capture_manager::CaptureManagerState>>,
    #[serde(default, deserialize_with = "legacy_manager_cache::deserialize")]
    spawn_manager: Option<Box<crate::sim::spawn_manager::SpawnManagerState>>,
    #[serde(default)]
    fall: Sparse<ObjectFallState>,
    #[serde(default)]
    invulnerability: Option<InvulnerabilityState>,
    #[serde(default)]
    airstrike_tint: crate::sim::superweapon::airstrike_tint::AirstrikeTintState,
    #[serde(default)]
    temporal: Sparse<crate::sim::temporal::TemporalState>,
    #[serde(default)]
    being_warped_out: Option<bool>,
    #[serde(
        rename = "bomb",
        default,
        deserialize_with = "legacy_bomb_wire::deserialize"
    )]
    legacy_bomb_wire: legacy_bomb_wire::Slot,
    #[serde(default)]
    berserk: crate::sim::combat::BerserkState,
    pending_entry: crate::sim::docking::building_dock::PendingEntry,
    mover_facts: crate::sim::world::MoverFacts,
    death: crate::sim::world::TerminalLifetime,
    #[serde(default)]
    move_sound: crate::sim::world::MoveSoundState,
    #[serde(default)]
    crash: crate::sim::world::CrashLatch,
    #[serde(default)]
    sinking: crate::sim::world::SinkingState,
    passenger_role: Sparse<PassengerRole>,
    #[serde(default)]
    bunker: Sparse<crate::sim::docking::bunker_link::BunkerLinks>,
    #[serde(default)]
    door: crate::sim::door::DoorClass,
    behind_anim: Option<crate::sim::anim_class::AnimId>,
    #[serde(default)]
    infantry: Option<crate::sim::infantry::InfantryRuntime>,
    #[serde(default)]
    rocking: Option<Box<crate::sim::rocking::RockingState>>,
    mission: MissionCom,
    #[serde(default)]
    passive_scan: crate::sim::world::PassiveScan,
    mission_leaf: MissionLeafState,
    #[serde(default)]
    produce_cash: crate::sim::credit_income::ProduceCash,
    #[serde(default)]
    drain: Sparse<crate::sim::credit_income::Drain>,
    #[serde(default)]
    parasite: crate::sim::combat::parasite::FootParasite,
    #[serde(default)]
    turret_anim_frame: crate::sim::combat::gattling::TurretAnimCounter,
    #[serde(default)]
    cached_spatial_threat: crate::sim::house_threat::SpatialThreat,
    seldom: Box<Seldom>,
}

impl GameEntityWire {
    pub(in crate::sim) fn into_parts(self) -> (GameEntity, HotRow) {
        let hot = HotRow::from_parts(
            self.body_frame_counter,
            self.unit_firing_counter,
            self.unit_death_counter,
            self.estimated_health,
            self.turret_rotation_latch,
            self.last_fire_frame,
            self.turret_rotate_latch,
            self.airstrike_tint,
            self.mover_facts,
            self.move_sound,
            self.passive_scan,
            self.produce_cash,
            self.turret_anim_frame,
            self.cached_spatial_threat,
            self.foot_occupation_enabled,
            self.ion_blast_lift,
            self.flashing,
            self.stage,
        );
        let mut rare_links = Sparse::<RareEntityLinks>::default();
        if self.ares_super_weapon.is_some()
            || self.ares_super_target.is_some()
            || self.behind_anim.is_some()
        {
            rare_links.ares_super_weapon = self.ares_super_weapon;
            rare_links.ares_super_target = self.ares_super_target;
            rare_links.behind_anim = self.behind_anim;
        }
        let foot_air = (self.foot_air != foot_air::FootAirState::new(self.stable_id))
            .then(|| Box::new(self.foot_air));
        let mut seldom = self.seldom;
        seldom.door = self.door;
        let entity = GameEntity {
            stable_id: self.stable_id,
            emp: self.emp,
            position: self.position,
            body_facing: self.body_facing,
            owner: self.owner,
            health: self.health,
            type_ref: self.type_ref,
            category: self.category,
            veterancy: self.veterancy,
            is_voxel: self.is_voxel,
            deactivated: self.deactivated,
            lifecycle: self.lifecycle,
            in_playfield: self.in_playfield,
            foot_air,
            locomotor: self.locomotor,
            navigation: self.navigation,
            foot_speed: self.foot_speed,
            flight_attitude: self.flight_attitude,
            lift: self.lift,
            attack_target: self.attack_target,
            keep_target_on_move: self.keep_target_on_move,
            barrel_facing: self.barrel_facing,
            gattling: self.gattling,
            voxel_recoil: self.voxel_recoil,
            building: self.building,
            building_art: self.building_art,
            unit_delivery_no_base: self.unit_delivery_no_base,
            rare_links,
            damage_fires: self.damage_fires,
            on_bridge: self.on_bridge,
            animation: self.animation,
            legacy_miner_wire: legacy_miner_wire::Slot,
            legacy_slave_wire: self.legacy_slave_wire,
            cloak: self.cloak,
            stealth_ability: self.stealth_ability,
            low_bridge_tube_state: self.low_bridge_tube_state,
            capture_manager: self.capture_manager,
            spawn_manager: self.spawn_manager,
            fall: self.fall,
            invulnerability: self.invulnerability,
            temporal: self.temporal,
            being_warped_out: self.being_warped_out,
            legacy_bomb_wire: self.legacy_bomb_wire,
            berserk: self.berserk,
            pending_entry: self.pending_entry,
            death: self.death,
            crash: self.crash,
            sinking: self.sinking,
            passenger_role: self.passenger_role,
            bunker: self.bunker,
            infantry: self.infantry,
            rocking: self.rocking,
            mission: self.mission,
            mission_leaf: self.mission_leaf,
            drain: self.drain,
            parasite: self.parasite,
            names_unread: NamesUnread::default(),
            seldom,
        };
        (entity, hot)
    }
}
