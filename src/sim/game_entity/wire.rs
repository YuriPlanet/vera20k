//! Snapshot wire adapter for [`GameEntity`] joined with its [`HotRow`] SoA components.
//!
//! Serializes and deserializes under the `"GameEntity"` wire struct name while
//! keeping hot per-frame component columns out of the in-memory `GameEntity` record.

use crate::map::entities::EntityCategory;
use crate::sim::animation_state::Animation;
use crate::sim::cloak_disguise_state::{CloakRuntime, StealthAbility};
use crate::sim::combat::{Health, TarCom};
use crate::sim::components::{NavigationState, Position};
use crate::sim::entity_store::{HotRow, HotStatus};
use crate::sim::intern::InternedId;
use crate::sim::mission::{MissionCom, MissionLeafState};
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::movement::state::LowBridgeTubeMovementState;
use crate::sim::object_fall::ObjectFallState;
use crate::sim::passenger_state::PassengerRole;
use crate::sim::superweapon::invulnerability_state::InvulnerabilityState;
use crate::sim::world::lifecycle_state::ObjectLifecycle;
use crate::util::sparse::Sparse;

use super::{
    BuildingPart, GameEntity, NamesUnread, RareEntityLinks, legacy_bomb_wire, legacy_manager_cache,
    legacy_miner_wire, legacy_slave_wire, legacy_spawn_wire, save_order,
};
use crate::sim::game_entity::voxel_recoil_state::VoxelRecoil;

/// Borrowed wire view of a stored entity + its SoA [`HotRow`], preserving the
/// `"GameEntity"` save layout without cloning the entity.
#[derive(serde::Serialize)]
#[serde(rename = "GameEntity")]
pub struct GameEntityWireRef<'a> {
    #[serde(serialize_with = "legacy_bomb_wire::serialize_stable_id")]
    stable_id: u64,
    emp: &'a Sparse<crate::sim::game_entity::emp_state::EmpState>,
    stage: crate::sim::stage::StageClass,
    position: &'a Position,
    body_facing: crate::sim::movement::FacingClass,
    body_frame_counter: crate::sim::animation_state::BodyFrameCounter,
    unit_firing_counter: crate::sim::animation_state::UnitFiringCounter,
    unit_death_counter: crate::sim::animation_state::UnitDeathCounter,
    owner: InternedId,
    health: Health,
    estimated_health: crate::sim::estimated_health::EstimatedHealth,
    type_ref: InternedId,
    category: EntityCategory,
    veterancy: &'a crate::sim::combat::veterancy_state::Veterancy,
    flashing: crate::sim::flashing_state::Flashing,
    is_voxel: bool,
    deactivated: crate::sim::powered_unit_state::Deactivation,
    lifecycle: ObjectLifecycle,
    in_playfield: crate::sim::world::playfield_membership_state::PlayfieldMembership,
    foot_air: crate::sim::game_entity::foot_air_state::FootAirState,
    locomotor: &'a Option<LocomotorState>,
    navigation: &'a NavigationState,
    foot_speed: &'a crate::sim::components::FootSpeedState,
    flight_attitude: &'a crate::sim::movement::fly_height::FlightAttitude,
    ion_blast_lift: i8,
    foot_occupation_enabled: crate::sim::movement::state::OccupationEnable,
    lift: &'a Sparse<crate::sim::locomotor_lift_state::LocomotorLift>,
    attack_target: TarCom,
    keep_target_on_move: bool,
    barrel_facing: &'a Option<crate::sim::movement::FacingClass>,
    turret_rotation_latch: crate::sim::world::unit_post_state::TurretRotationLatch,
    last_fire_frame: crate::sim::combat::state::LastFireFrame,
    turret_rotate_latch: crate::sim::world::turret_rotate_state::TurretRotateLatch,
    gattling: &'a Sparse<crate::sim::combat::gattling_state::GattlingState>,
    voxel_recoil: Option<&'a VoxelRecoil>,
    building: &'a Sparse<BuildingPart>,
    building_art: &'a Sparse<crate::sim::building_art_state::BuildingArt>,
    unit_delivery_no_base: bool,
    ares_super_weapon: Option<crate::sim::hunter_seeker_state::AttachedSuper>,
    ares_super_target: Option<(u16, u16)>,
    damage_fires: &'a Sparse<crate::sim::anim_class::damage_fire_state::DamageFires>,
    on_bridge: crate::sim::movement::movement_bridge::OnBridge,
    animation: Option<Animation>,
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
    cloak: Option<&'a CloakRuntime>,
    stealth_ability: &'a StealthAbility,
    low_bridge_tube_state: Option<&'a LowBridgeTubeMovementState>,
    #[serde(skip_serializing_if = "legacy_manager_cache::absent")]
    capture_manager: &'a Option<Box<crate::sim::capture_manager_state::CaptureManagerState>>,
    #[serde(
        rename = "spawn_manager",
        skip_serializing_if = "legacy_spawn_wire::absent",
        serialize_with = "legacy_spawn_wire::serialize"
    )]
    legacy_spawn_wire: legacy_spawn_wire::Slot,
    fall: &'a Sparse<ObjectFallState>,
    invulnerability: Option<&'a InvulnerabilityState>,
    airstrike_tint: crate::sim::superweapon::airstrike_tint::AirstrikeTintState,
    temporal: &'a Sparse<crate::sim::temporal_state::TemporalState>,
    being_warped_out: Option<bool>,
    #[serde(
        rename = "bomb",
        skip_serializing_if = "legacy_bomb_wire::absent",
        serialize_with = "legacy_bomb_wire::serialize"
    )]
    legacy_bomb_wire: legacy_bomb_wire::Slot,
    berserk: crate::sim::combat::BerserkState,
    pending_entry: &'a crate::sim::docking::building_dock_state::PendingEntry,
    mover_facts: crate::sim::world::mover_facts_state::MoverFacts,
    death: crate::sim::world::lifecycle_state::TerminalLifetime,
    move_sound: crate::sim::world::move_sound_state::MoveSoundState,
    crash: &'a crate::sim::world::crash_state::CrashLatch,
    sinking: &'a crate::sim::world::sinking_state::SinkingState,
    passenger_role: &'a Sparse<PassengerRole>,
    bunker: &'a Sparse<crate::sim::docking::bunker_link_state::BunkerLinks>,
    door: &'a crate::sim::door::DoorClass,
    behind_anim: Option<crate::sim::anim_class::AnimId>,
    infantry: &'a Option<crate::sim::infantry_state::InfantryRuntime>,
    rocking: Option<&'a crate::sim::rocking::rocking_state::RockingState>,
    mission: MissionCom,
    passive_scan: crate::sim::world::passive_scan_state::PassiveScan,
    mission_leaf: &'a MissionLeafState,
    produce_cash: crate::sim::credit_income_state::ProduceCash,
    drain: &'a Sparse<crate::sim::credit_income_state::Drain>,
    parasite: &'a crate::sim::combat::parasite_state::FootParasite,
    turret_anim_frame: crate::sim::combat::gattling_state::TurretAnimCounter,
    cached_spatial_threat: crate::sim::house_threat_state::SpatialThreat,
    seldom: save_order::SavedCold<'a>,
    kratos_aircraft_attitude:
        Option<&'a crate::sim::aircraft::kratos_attitude_state::KratosAircraftAttitude>,
}

impl<'a> GameEntityWireRef<'a> {
    pub fn from_parts(
        entity: &'a GameEntity,
        hot: HotRow,
        cloak: Option<&'a CloakRuntime>,
        damage_fires: &'a Sparse<crate::sim::anim_class::damage_fire_state::DamageFires>,
        voxel_recoil: Option<&'a VoxelRecoil>,
        rocking: Option<&'a crate::sim::rocking::rocking_state::RockingState>,
        berserk: crate::sim::combat::BerserkState,
        low_bridge_tube_state: Option<&'a LowBridgeTubeMovementState>,
        gattling: &'a Sparse<crate::sim::combat::gattling_state::GattlingState>,
        kratos_aircraft_attitude: Option<
            &'a crate::sim::aircraft::kratos_attitude_state::KratosAircraftAttitude,
        >,
        rare_links: &'a Sparse<RareEntityLinks>,
        invulnerability: Option<&'a InvulnerabilityState>,
        foot_air: Option<&'a crate::sim::game_entity::foot_air_state::FootAirState>,
        parasite: &'a crate::sim::combat::parasite_state::FootParasite,
        production_start_price: i32,
        nominal_survivor: bool,
        building_entry: crate::sim::building_entry_state::BuildingEntryLatches,
    ) -> Self {
        let status = hot.status();
        let attachments = entity.attachments();
        Self {
            stable_id: entity.stable_id,
            emp: &attachments.emp,
            stage: hot.stage(),
            position: &entity.position,
            body_facing: hot.body_facing(),
            body_frame_counter: hot.body_frame_counter(),
            unit_firing_counter: hot.unit_firing_counter(),
            unit_death_counter: hot.unit_death_counter(),
            owner: entity.owner,
            health: hot.health(),
            estimated_health: hot.estimated_health(),
            type_ref: entity.type_ref,
            category: entity.category,
            veterancy: &entity.veterancy,
            flashing: hot.flashing(),
            is_voxel: entity.is_voxel,
            deactivated: status.deactivated(),
            lifecycle: status.lifecycle(),
            in_playfield: status.playfield_membership(),
            foot_air: foot_air.copied().unwrap_or_else(|| {
                crate::sim::game_entity::foot_air_state::FootAirState::new(entity.stable_id)
            }),
            locomotor: &entity.locomotor,
            navigation: &entity.navigation,
            foot_speed: &entity.foot_speed,
            flight_attitude: &attachments.flight_attitude,
            ion_blast_lift: hot.ion_blast_lift_pixels(),
            foot_occupation_enabled: hot.foot_occupation_enabled(),
            lift: &attachments.lift,
            attack_target: hot.attack_target(),
            keep_target_on_move: entity.keep_target_on_move,
            barrel_facing: &entity.barrel_facing,
            turret_rotation_latch: hot.turret_rotation_latch(),
            last_fire_frame: hot.last_fire_frame(),
            turret_rotate_latch: hot.turret_rotate_latch(),
            gattling,
            voxel_recoil,
            building: &entity.building,
            building_art: &entity.building_art,
            unit_delivery_no_base: entity.unit_delivery_no_base,
            ares_super_weapon: rare_links.ares_super_weapon,
            ares_super_target: rare_links.ares_super_target,
            damage_fires,
            on_bridge: status.on_bridge_state(),
            animation: hot.animation(),
            legacy_miner_wire: legacy_miner_wire::Slot,
            legacy_slave_wire: legacy_slave_wire::Slot,
            cloak,
            stealth_ability: &entity.stealth_ability,
            low_bridge_tube_state,
            capture_manager: &attachments.capture_manager,
            legacy_spawn_wire: legacy_spawn_wire::Slot,
            fall: &attachments.fall,
            invulnerability,
            airstrike_tint: hot.airstrike_tint(),
            temporal: &attachments.temporal,
            being_warped_out: Some(status.is_warped_out()),
            legacy_bomb_wire: legacy_bomb_wire::Slot,
            berserk,
            pending_entry: &attachments.pending_entry,
            mover_facts: hot.mover_facts(),
            death: status.death(),
            move_sound: hot.move_sound(),
            crash: &entity.crash,
            sinking: &attachments.sinking,
            passenger_role: &attachments.passenger_role,
            bunker: &entity.bunker,
            door: &entity.door,
            behind_anim: rare_links.behind_anim,
            infantry: &entity.infantry,
            rocking,
            mission: hot.mission(),
            passive_scan: hot.passive_scan(),
            mission_leaf: &entity.mission_leaf,
            produce_cash: hot.produce_cash(),
            drain: &entity.drain,
            parasite,
            turret_anim_frame: hot.turret_anim_frame(),
            cached_spatial_threat: hot.cached_spatial_threat(),
            seldom: save_order::SavedCold(
                &entity.seldom,
                hot.rearm_timer(),
                hot.is_selected(),
                production_start_price,
                nominal_survivor,
                building_entry,
            ),
            kratos_aircraft_attitude,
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
    emp: Sparse<crate::sim::game_entity::emp_state::EmpState>,
    stage: crate::sim::stage::StageClass,
    position: Position,
    body_facing: crate::sim::movement::FacingClass,
    #[serde(default)]
    body_frame_counter: crate::sim::animation_state::BodyFrameCounter,
    #[serde(default)]
    unit_firing_counter: crate::sim::animation_state::UnitFiringCounter,
    #[serde(default)]
    unit_death_counter: crate::sim::animation_state::UnitDeathCounter,
    owner: InternedId,
    health: Health,
    estimated_health: crate::sim::estimated_health::EstimatedHealth,
    type_ref: InternedId,
    category: EntityCategory,
    #[serde(default)]
    veterancy: crate::sim::combat::veterancy_state::Veterancy,
    #[serde(default)]
    flashing: crate::sim::flashing_state::Flashing,
    is_voxel: bool,
    #[serde(default)]
    deactivated: crate::sim::powered_unit_state::Deactivation,
    #[serde(default)]
    lifecycle: ObjectLifecycle,
    #[serde(default)]
    in_playfield: crate::sim::world::playfield_membership_state::PlayfieldMembership,
    #[serde(default)]
    foot_air: crate::sim::game_entity::foot_air_state::FootAirState,
    locomotor: Option<LocomotorState>,
    #[serde(default)]
    navigation: NavigationState,
    #[serde(default)]
    foot_speed: crate::sim::components::FootSpeedState,
    #[serde(default)]
    flight_attitude: crate::sim::movement::fly_height::FlightAttitude,
    #[serde(default)]
    ion_blast_lift: i8,
    foot_occupation_enabled: crate::sim::movement::state::OccupationEnable,
    #[serde(default)]
    lift: Sparse<crate::sim::locomotor_lift_state::LocomotorLift>,
    attack_target: TarCom,
    #[serde(default)]
    keep_target_on_move: bool,
    barrel_facing: Option<crate::sim::movement::FacingClass>,
    #[serde(default)]
    turret_rotation_latch: crate::sim::world::unit_post_state::TurretRotationLatch,
    #[serde(default)]
    last_fire_frame: save_order::Firing,
    #[serde(default)]
    turret_rotate_latch: crate::sim::world::turret_rotate_state::TurretRotateLatch,
    #[serde(default)]
    gattling: Sparse<crate::sim::combat::gattling_state::GattlingState>,
    voxel_recoil: Option<Box<VoxelRecoil>>,
    #[serde(default)]
    building: Sparse<BuildingPart>,
    #[serde(default)]
    building_art: Sparse<crate::sim::building_art_state::BuildingArt>,
    #[serde(default)]
    unit_delivery_no_base: bool,
    #[serde(default)]
    ares_super_weapon: Option<crate::sim::hunter_seeker_state::AttachedSuper>,
    #[serde(default)]
    ares_super_target: Option<(u16, u16)>,
    #[serde(default)]
    damage_fires: Sparse<crate::sim::anim_class::damage_fire_state::DamageFires>,
    #[serde(default)]
    on_bridge: crate::sim::movement::movement_bridge::OnBridge,
    animation: Option<Animation>,
    #[expect(
        dead_code,
        reason = "serde deserialize_with hook captures legacy save layout"
    )]
    #[serde(
        rename = "miner",
        default,
        deserialize_with = "legacy_miner_wire::deserialize"
    )]
    legacy_miner_wire: legacy_miner_wire::Slot,
    #[expect(
        dead_code,
        reason = "serde deserialize_with hook captures legacy save layout"
    )]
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
    capture_manager: Option<Box<crate::sim::capture_manager_state::CaptureManagerState>>,
    #[expect(
        dead_code,
        reason = "serde deserialize_with hook captures legacy save layout"
    )]
    #[serde(
        rename = "spawn_manager",
        default,
        deserialize_with = "legacy_spawn_wire::deserialize"
    )]
    legacy_spawn_wire: legacy_spawn_wire::Slot,
    #[serde(default)]
    fall: Sparse<ObjectFallState>,
    #[serde(default)]
    invulnerability: Option<InvulnerabilityState>,
    #[serde(default)]
    airstrike_tint: crate::sim::superweapon::airstrike_tint::AirstrikeTintState,
    #[serde(default)]
    temporal: Sparse<crate::sim::temporal_state::TemporalState>,
    #[serde(default, deserialize_with = "save_order::read_warp")]
    being_warped_out: Option<bool>,
    #[expect(
        dead_code,
        reason = "serde deserialize_with hook captures legacy save layout"
    )]
    #[serde(
        rename = "bomb",
        default,
        deserialize_with = "legacy_bomb_wire::deserialize"
    )]
    legacy_bomb_wire: legacy_bomb_wire::Slot,
    #[serde(default)]
    berserk: crate::sim::combat::BerserkState,
    pending_entry: crate::sim::docking::building_dock_state::PendingEntry,
    mover_facts: crate::sim::world::mover_facts_state::MoverFacts,
    death: crate::sim::world::lifecycle_state::TerminalLifetime,
    #[serde(default)]
    move_sound: crate::sim::world::move_sound_state::MoveSoundState,
    #[serde(default)]
    crash: crate::sim::world::crash_state::CrashLatch,
    #[serde(default)]
    sinking: crate::sim::world::sinking_state::SinkingState,
    passenger_role: Sparse<PassengerRole>,
    #[serde(default)]
    bunker: Sparse<crate::sim::docking::bunker_link_state::BunkerLinks>,
    #[serde(default)]
    door: crate::sim::door::DoorClass,
    behind_anim: Option<crate::sim::anim_class::AnimId>,
    #[serde(default)]
    infantry: Option<crate::sim::infantry_state::InfantryRuntime>,
    #[serde(default)]
    rocking: Option<Box<crate::sim::rocking::rocking_state::RockingState>>,
    mission: MissionCom,
    #[serde(default)]
    passive_scan: crate::sim::world::passive_scan_state::PassiveScan,
    mission_leaf: MissionLeafState,
    #[serde(default)]
    produce_cash: crate::sim::credit_income_state::ProduceCash,
    #[serde(default)]
    drain: Sparse<crate::sim::credit_income_state::Drain>,
    #[serde(default)]
    parasite: crate::sim::combat::parasite_state::FootParasite,
    #[serde(default)]
    turret_anim_frame: crate::sim::combat::gattling_state::TurretAnimCounter,
    #[serde(default)]
    cached_spatial_threat: crate::sim::house_threat_state::SpatialThreat,
    seldom: save_order::LoadedCold,
    #[serde(default)]
    kratos_aircraft_attitude:
        Option<Box<crate::sim::aircraft::kratos_attitude_state::KratosAircraftAttitude>>,
}

impl GameEntityWire {
    pub fn into_parts(
        self,
    ) -> (
        GameEntity,
        HotRow,
        Option<Box<CloakRuntime>>,
        Sparse<crate::sim::anim_class::damage_fire_state::DamageFires>,
        Option<Box<VoxelRecoil>>,
        Option<Box<crate::sim::rocking::rocking_state::RockingState>>,
        crate::sim::combat::BerserkState,
        Option<Box<LowBridgeTubeMovementState>>,
        Sparse<crate::sim::combat::gattling_state::GattlingState>,
        Option<Box<crate::sim::aircraft::kratos_attitude_state::KratosAircraftAttitude>>,
        Sparse<RareEntityLinks>,
        Option<InvulnerabilityState>,
        Option<Box<crate::sim::game_entity::foot_air_state::FootAirState>>,
        crate::sim::combat::parasite_state::FootParasite,
        i32,
        bool,
        crate::sim::building_entry_state::BuildingEntryLatches,
    ) {
        let production_start_price = self.seldom.3;
        let nominal_survivor = self.seldom.4;
        let mut locomotor = self.locomotor;
        let cloak = self.cloak;
        let warped = self.being_warped_out.unwrap_or_else(|| {
            // Recover the common latch once for worlds saved before it existed.
            locomotor
                .as_mut()
                .and_then(|loco| loco.warp_teleport_mut())
                .and_then(|teleport| teleport.chrono_mut())
                .is_some_and(|warp| warp.take_legacy_warp_out())
                || self.temporal.chain_head().is_some()
                || self.seldom.0.ares.ares_chronoshifting
        });
        let status = HotStatus::from_parts(
            self.lifecycle,
            self.death,
            self.in_playfield,
            self.on_bridge,
            self.deactivated,
            warped,
        );
        let hot = HotRow::from_parts(
            self.body_frame_counter,
            self.unit_firing_counter,
            self.unit_death_counter,
            self.estimated_health,
            self.turret_rotation_latch,
            self.last_fire_frame.0,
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
            self.last_fire_frame.1.unwrap_or(self.seldom.1),
            self.body_facing,
            self.attack_target,
            status,
            self.health,
            self.mission,
            self.animation,
            self.seldom.2,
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
        let foot_air = (self.foot_air
            != crate::sim::game_entity::foot_air_state::FootAirState::new(self.stable_id))
        .then(|| Box::new(self.foot_air));
        let building_entry = self.seldom.5;
        // A rare state at its default keeps no storage, so an ordinary
        // object loads without attachments.
        // Loading a store column alone must leave attachments empty.
        // Rare links now live in the store column, so a rare-links-only
        // load installs no `Attachments` box.
        let linked = self.emp.is_stored()
            || self.passenger_role.is_stored()
            || self.pending_entry.get().is_some()
            || self.capture_manager.is_some()
            || self.flight_attitude != crate::sim::movement::fly_height::FlightAttitude::LEVEL
            || !self.sinking.is_default()
            || self.fall.is_stored()
            || self.lift.is_stored()
            || self.temporal.is_stored();
        let attachments = linked.then(|| {
            Box::new(super::Attachments {
                emp: self.emp,
                passenger_role: self.passenger_role,
                pending_entry: self.pending_entry,
                capture_manager: self.capture_manager,
                flight_attitude: self.flight_attitude,
                sinking: self.sinking,
                fall: self.fall,
                lift: self.lift,
                temporal: self.temporal,
            })
        });
        let entity = GameEntity {
            stable_id: self.stable_id,
            attachments,
            position: self.position,
            owner: self.owner,
            type_ref: self.type_ref,
            category: self.category,
            veterancy: self.veterancy,
            is_voxel: self.is_voxel,
            locomotor,
            navigation: self.navigation,
            foot_speed: self.foot_speed,
            keep_target_on_move: self.keep_target_on_move,
            barrel_facing: self.barrel_facing,
            building: self.building,
            building_art: self.building_art,
            unit_delivery_no_base: self.unit_delivery_no_base,
            stealth_ability: self.stealth_ability,
            crash: self.crash,
            bunker: self.bunker,
            infantry: self.infantry,
            mission_leaf: self.mission_leaf,
            drain: self.drain,
            names_unread: NamesUnread::default(),
            _kratos_aircraft_attitude: Default::default(),
            seldom: self.seldom.0,
            door: self.door,
            module_modifiers: None,
        };
        (
            entity,
            hot,
            cloak,
            self.damage_fires,
            self.voxel_recoil,
            self.rocking,
            self.berserk,
            self.low_bridge_tube_state,
            self.gattling,
            self.kratos_aircraft_attitude,
            rare_links,
            self.invulnerability,
            foot_air,
            self.parasite,
            production_start_price,
            nominal_survivor,
            building_entry,
        )
    }
}

#[cfg(all(test, tests_sim_world))]
mod tests {
    use super::*;
    use crate::util::save_codec;

    #[test]
    fn unloaded_controllers_need_no_storage_and_keep_wire_order() {
        let mut entity = GameEntity::test_default(17, "MTNK", "Americans", 8, 8);
        let hot = HotRow::constructed(0, 100);
        let encode = |e: &GameEntity,
                      parasite: &crate::sim::combat::parasite_state::FootParasite,
                      production_start_price: i32,
                      nominal_survivor: bool,
                      building_entry: crate::sim::building_entry_state::BuildingEntryLatches| {
            save_codec::serialize(&GameEntityWireRef::from_parts(
                e,
                hot,
                None,
                &Sparse::EMPTY,
                None,
                None,
                crate::sim::combat::BerserkState::CALM,
                None,
                &Sparse::EMPTY,
                None,
                &Sparse::EMPTY,
                None,
                None,
                parasite,
                production_start_price,
                nominal_survivor,
                building_entry,
            ))
            .unwrap()
        };
        let round_trip = |e: &GameEntity,
                          parasite: &crate::sim::combat::parasite_state::FootParasite,
                          production_start_price: i32,
                          nominal_survivor: bool,
                          building_entry: crate::sim::building_entry_state::BuildingEntryLatches| {
            let bytes = encode(
                e,
                parasite,
                production_start_price,
                nominal_survivor,
                building_entry,
            );
            let restored: GameEntityWire = save_codec::deserialize(&bytes).unwrap();
            let (
                loaded,
                _,
                _,
                _,
                _,
                _,
                _,
                _,
                _,
                _,
                _,
                _,
                _,
                loaded_parasite,
                loaded_production_start_price,
                loaded_nominal_survivor,
                loaded_building_entry,
            ) = restored.into_parts();
            assert_eq!(
                encode(
                    &loaded,
                    &loaded_parasite,
                    loaded_production_start_price,
                    loaded_nominal_survivor,
                    loaded_building_entry,
                ),
                bytes
            );
            (loaded, loaded_parasite)
        };

        // Empty updates and reads are common on ordinary ground units.
        entity.clear_capture_manager();
        entity.set_emp_remaining_for_test(0);
        entity.clear_pending_entry();
        assert!(entity.attachments.is_none());
        assert!(
            round_trip(
                &entity,
                &crate::sim::combat::parasite_state::FootParasite::UNLINKED,
                0,
                false,
                crate::sim::building_entry_state::BuildingEntryLatches::default(),
            )
            .0
            .attachments
            .is_none()
        );

        entity.set_pending_entry(Some(u64::MAX));
        entity.set_emp_remaining_for_test(23);
        let mut parasite = crate::sim::combat::parasite_state::FootParasite::UNLINKED;
        parasite.arm_paralysis(8, 9);
        parasite.arm_launch_lock(22);
        parasite.mark_limbo_reselect();
        parasite.attach_eater(0);
        parasite.allocate_class(36);
        let (mut loaded, loaded_parasite) = round_trip(
            &entity,
            &parasite,
            0,
            false,
            crate::sim::building_entry_state::BuildingEntryLatches::default(),
        );
        assert!(loaded_parasite.class().is_some());
        assert_eq!(loaded_parasite.eater(), Some(0));
        assert!(loaded_parasite.is_paralyzed(9));
        assert_eq!(loaded_parasite.launch_lock(), parasite.launch_lock());
        assert!(loaded_parasite.limbo_reselect());
        assert_eq!(loaded.emp_remaining(), 23);
        loaded.expire_pending_entry(1);
        assert_eq!(loaded.pending_entry(), Some(u64::MAX));
        loaded.expire_pending_entry(u64::MAX);
        assert_eq!(loaded.pending_entry(), None);
        assert_eq!(entity.pending_entry(), Some(u64::MAX));
    }

    /// Encode `entity`, decode the bytes and check that the loaded object
    /// encodes to the same bytes.
    fn round_trip_bytes(entity: &GameEntity) -> (Vec<u8>, GameEntity) {
        let hot = HotRow::constructed(0, 100);
        let encode = |e: &GameEntity| {
            save_codec::serialize(&GameEntityWireRef::from_parts(
                e,
                hot,
                None,
                &Sparse::EMPTY,
                None,
                None,
                crate::sim::combat::BerserkState::CALM,
                None,
                &Sparse::EMPTY,
                None,
                &Sparse::EMPTY,
                None,
                None,
                &crate::sim::combat::parasite_state::FootParasite::UNLINKED,
                0,
                false,
                crate::sim::building_entry_state::BuildingEntryLatches::default(),
            ))
            .unwrap()
        };
        let bytes = encode(entity);
        let restored: GameEntityWire = save_codec::deserialize(&bytes).unwrap();
        let (loaded, _, _, _, _, _, _, _, _, _, _, _, _, _, _, _, _) =
            restored.into_parts();
        assert_eq!(encode(&loaded), bytes);
        (bytes, loaded)
    }

    #[test]
    fn rare_states_left_at_their_defaults_need_no_storage() {
        use crate::sim::movement::fly_height::FlightAttitude;
        use crate::sim::temporal_state::TemporalState;
        use crate::sim::world::sinking_state::SinkingState;

        let mut entity = GameEntity::test_default(17, "MTNK", "Americans", 8, 8);
        // Writers that leave each rare state at its default.
        entity.set_temporal(TemporalState::default());
        assert!(entity.flight_attitude_if_stored_mut().is_none());
        assert!(entity.lift_if_stored_mut().is_none());
        assert!(entity.temporal_if_stored_mut().is_none());
        assert!(entity.attachments.is_none());

        // Readers see each default without storage.
        assert_eq!(*entity.flight_attitude(), FlightAttitude::LEVEL);
        assert_eq!(entity.sinking(), SinkingState::AFLOAT);
        assert!(!entity.is_falling_down() && !entity.was_dropped_as_bomb());
        assert!(!entity.attachments().lift.is_stored() && entity.lift().target().is_none());
        assert!(!entity.temporal_is_stored());
        assert_eq!(*entity.temporal(), TemporalState::default());
        assert!(entity.attachments.is_none());

        let (_, loaded) = round_trip_bytes(&entity);
        assert!(loaded.attachments.is_none());
    }

    #[test]
    fn each_rare_state_round_trips_through_attachments() {
        use crate::sim::temporal_state::TemporalState;

        let plain = GameEntity::test_default(17, "MTNK", "Americans", 8, 8);
        let (plain_bytes, _) = round_trip_bytes(&plain);
        // The store tests cover fields that have their own columns.
        let cases: [(&str, fn(&mut GameEntity)); 5] = [
            ("flight attitude", |e| {
                e.approach_flight_attitude_for_test(
                    1,
                    100,
                    crate::util::fixed_math::SimFixed::lit("0.5"),
                );
            }),
            ("sinking", |e| {
                *e.sinking_mut() =
                    crate::sim::world::sinking_state::SinkingState::active_for_test();
            }),
            ("fall", |e| e.begin_bomb_fall()),
            ("lift", |e| e.lift_mut().set_swap_active_for_test(true)),
            ("temporal", |e| {
                e.set_temporal(TemporalState::warped_by_for_test(5))
            }),
        ];
        for (name, write) in cases {
            let mut entity = plain.clone();
            write(&mut entity);
            assert!(entity.attachments.is_some(), "{name} is stored");
            let (bytes, loaded) = round_trip_bytes(&entity);
            assert_ne!(bytes, plain_bytes, "{name} reaches the wire");
            assert!(
                loaded.attachments.is_some(),
                "{name} is stored after a load"
            );
        }
    }

    #[test]

    fn threat_avoidance_coefficient_round_trips_through_nav_overflow() {
        use crate::sim::components::NavigationState;
        use crate::util::native_x87::NativeF64Bits;

        let mut nav = NavigationState::default();
        assert_eq!(nav.path_threat_coefficient(), NativeF64Bits::POSITIVE_ZERO);
        let plain_bytes = save_codec::serialize(&nav).unwrap();
        nav.retain_threat_avoidance_after_unlimbo(NativeF64Bits::POSITIVE_ZERO);
        assert_eq!(save_codec::serialize(&nav).unwrap(), plain_bytes);

        let non_zero = NativeF64Bits::from_bits(0.5_f64.to_bits());
        nav.retain_threat_avoidance_after_unlimbo(non_zero);
        assert_eq!(nav.path_threat_coefficient(), non_zero);
        let bytes = save_codec::serialize(&nav).unwrap();
        assert_ne!(bytes, plain_bytes);
        let restored: NavigationState = save_codec::deserialize(&bytes).unwrap();
        assert_eq!(restored.path_threat_coefficient(), non_zero);
        assert_eq!(save_codec::serialize(&restored).unwrap(), bytes);
    }

    #[cfg(all(
        target_pointer_width = "64",
        not(any(feature = "phobos", feature = "debug-tools"))
    ))]
    #[test]
    fn mobile_slots_keep_their_movement_fields_together() {
        use std::mem::{align_of, offset_of, size_of};
        // Rare states live in the attachments, and each slot is 384 B
        // (3 x 128 B cache lines) aligned to 128 B so hot movement fields do
        // not straddle cache-line boundaries across slots.
        assert_eq!(size_of::<GameEntity>(), 384);
        assert_eq!(size_of::<Option<GameEntity>>(), 384);
        assert_eq!(align_of::<Option<GameEntity>>(), 128);
        assert_eq!(offset_of!(GameEntity, position), 0);
        assert!(offset_of!(GameEntity, locomotor) + size_of::<Option<LocomotorState>>() <= 128);
        assert!(
            offset_of!(GameEntity, foot_speed)
                + size_of::<crate::sim::components::FootSpeedState>()
                <= 256
        );
    }

    #[test]
    fn firing_links_and_timers_round_trip() {
        let mut entity = GameEntity::test_default(19, "MTNK", "Americans", 8, 8);

        assert!(!entity.is_tethered());
        entity.attach_tether(42);
        assert!(entity.is_tethered());
        let (_, loaded) = round_trip_bytes(&entity);
        assert_eq!(loaded.seldom.tether.partner(), Some(42));
        entity.forget_tether(18);
        assert!(entity.is_tethered());
        entity.forget_tether(42);
        assert!(!entity.is_tethered());

        entity.set_slave_owner(Some(77));
        assert!(entity.is_enslaved());
        let (_, loaded) = round_trip_bytes(&entity);
        assert_eq!(loaded.seldom.slave.owner(), Some(77));
        entity.set_slave_owner(None);
        assert!(!entity.is_enslaved());

        let note = entity.note_names();
        entity.bind_fire_particle_system(Some(5), note);
        assert!(entity.has_live_fire_particles());
        assert!(entity.live_particles().fire);
        let (_, loaded) = round_trip_bytes(&entity);
        assert_eq!(loaded.seldom.fire_particle_system.system(), Some(5));
        entity.release_fire_particle_system();
        assert!(!entity.has_live_fire_particles());

        entity.start_ares_disable_weapons(10, 30);
        assert!(entity.ares_weapons_disabled(20));
        assert!(!entity.ares_weapons_disabled(45));
        let (_, loaded) = round_trip_bytes(&entity);
        assert!(loaded.ares_weapons_disabled(20));
    }

    #[test]
    fn kratos_aircraft_attitude_round_trips_through_the_entity_store_column() {
        use crate::sim::aircraft::kratos_attitude_state::KratosAircraftAttitude;
        use crate::sim::entity_store::EntityStore;

        let mut store = EntityStore::new();
        store.insert(GameEntity::test_default(17, "ORCA", "Americans", 8, 8));
        assert!(store.kratos_aircraft_attitude(17).is_none());
        assert!(!store.get(17).unwrap().has_attachments());

        let attitude = KratosAircraftAttitude::from_radians(0.25, -0.5, [11, 22, 33], 4);
        store.set_kratos_aircraft_attitude(17, attitude);
        let bytes = save_codec::serialize(&store).unwrap();
        let restored: EntityStore = save_codec::deserialize(&bytes).unwrap();
        assert_eq!(restored.kratos_aircraft_attitude(17), Some(attitude));
        // A kratos-only load materialises no `Attachments` box.
        assert!(!restored.get(17).unwrap().has_attachments());
        assert_eq!(save_codec::serialize(&restored).unwrap(), bytes);

        store.clear_kratos_aircraft_attitude(17);
        assert!(store.kratos_aircraft_attitude(17).is_none());
    }

    #[test]
    fn foot_air_round_trips_through_the_entity_store_column() {
        use crate::sim::entity_store::EntityStore;

        let mut store = EntityStore::new();
        store.insert(GameEntity::test_default(17, "SHAD", "Americans", 8, 8));
        assert_eq!(store.foot_air(17), None);
        assert!(!store.get(17).unwrap().has_attachments());

        store.set_air_membership(17, Some(5), 9);
        store.retain_air_tracker_cell(17, (6, 7));
        store.occupy_air_slot(17, (8, 9));
        let bytes = save_codec::serialize(&store).unwrap();
        let restored: EntityStore = save_codec::deserialize(&bytes).unwrap();
        assert_eq!(restored.air_spatial_bucket(17), Some(5));
        assert_eq!(restored.air_spatial_enter_order(17), 9);
        assert_eq!(restored.air_tracker_cell(17), (6, 7));
        assert_eq!(restored.air_slot_cell(17), (8, 9));
        // A foot-air-only load materialises no `Attachments` box.
        assert!(!restored.get(17).unwrap().has_attachments());
        assert_eq!(save_codec::serialize(&restored).unwrap(), bytes);

        // An unwritten row stays unwritten through a round trip.
        let mut plain = EntityStore::new();
        plain.insert(GameEntity::test_default(17, "SHAD", "Americans", 8, 8));
        let plain_bytes = save_codec::serialize(&plain).unwrap();
        let plain_restored: EntityStore = save_codec::deserialize(&plain_bytes).unwrap();
        assert_eq!(plain_restored.foot_air(17), None);
        assert_eq!(plain_restored.air_spatial_enter_order(17), 17);
        assert_eq!(save_codec::serialize(&plain_restored).unwrap(), plain_bytes);
    }

    #[test]
    fn nominal_survivor_round_trips_through_the_entity_store_column() {
        use crate::sim::entity_store::EntityStore;

        let mut store = EntityStore::new();
        store.insert(GameEntity::test_default(17, "E1", "Americans", 8, 8));
        assert!(!store.nominal_survivor(17));
        assert!(!store.get(17).unwrap().has_attachments());

        store.set_nominal_survivor_for_test(17, true);
        let bytes = save_codec::serialize(&store).unwrap();
        let restored: EntityStore = save_codec::deserialize(&bytes).unwrap();
        assert!(restored.nominal_survivor(17));
        assert!(restored.nominal_survivor_at(restored.slot_of(17).unwrap()));
        // A nominal-survivor-only load materialises no `Attachments` box.
        assert!(!restored.get(17).unwrap().has_attachments());
        assert_eq!(save_codec::serialize(&restored).unwrap(), bytes);

        // An unwritten row stays clear through a round trip.
        let mut plain = EntityStore::new();
        plain.insert(GameEntity::test_default(17, "E1", "Americans", 8, 8));
        let plain_bytes = save_codec::serialize(&plain).unwrap();
        let plain_restored: EntityStore = save_codec::deserialize(&plain_bytes).unwrap();
        assert!(!plain_restored.nominal_survivor(17));
        assert_eq!(save_codec::serialize(&plain_restored).unwrap(), plain_bytes);
    }
}
