//! Snapshot wire adapter for [`GameEntity`] joined with its [`HotRow`] SoA components.
//!
//! Serializes and deserializes under the `"GameEntity"` wire struct name while
//! keeping hot per-frame component columns out of the in-memory `GameEntity` record.

use crate::map::entities::EntityCategory;
use crate::sim::animation::Animation;
use crate::sim::cloak_disguise::{CloakRuntime, StealthAbility};
use crate::sim::combat::{Health, TarCom};
use crate::sim::components::{NavigationState, Position};
use crate::sim::entity_store::{HotRow, HotStatus};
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
    BuildingPart, GameEntity, NamesUnread, RareEntityLinks, emp, foot_air, legacy_bomb_wire,
    legacy_manager_cache, legacy_miner_wire, legacy_slave_wire, legacy_spawn_wire, save_order,
    voxel_recoil,
};

/// Borrowed wire view of a stored entity + its SoA [`HotRow`], preserving the
/// `"GameEntity"` save layout without cloning the entity.
#[derive(serde::Serialize)]
#[serde(rename = "GameEntity")]
pub struct GameEntityWireRef<'a> {
    #[serde(serialize_with = "legacy_bomb_wire::serialize_stable_id")]
    stable_id: u64,
    emp: &'a Sparse<emp::EmpState>,
    stage: crate::sim::stage::StageClass,
    position: &'a Position,
    body_facing: crate::sim::movement::FacingClass,
    body_frame_counter: crate::sim::animation::BodyFrameCounter,
    unit_firing_counter: crate::sim::animation::UnitFiringCounter,
    unit_death_counter: crate::sim::animation::UnitDeathCounter,
    owner: InternedId,
    health: Health,
    estimated_health: crate::sim::estimated_health::EstimatedHealth,
    type_ref: InternedId,
    category: EntityCategory,
    veterancy: &'a crate::sim::combat::veterancy::Veterancy,
    flashing: crate::sim::flashing::Flashing,
    is_voxel: bool,
    deactivated: crate::sim::powered_unit::Deactivation,
    lifecycle: ObjectLifecycle,
    in_playfield: crate::sim::world::PlayfieldMembership,
    foot_air: foot_air::FootAirState,
    locomotor: &'a Option<LocomotorState>,
    navigation: &'a NavigationState,
    foot_speed: &'a crate::sim::components::FootSpeedState,
    flight_attitude: &'a crate::sim::movement::fly_height::FlightAttitude,
    ion_blast_lift: i8,
    foot_occupation_enabled: crate::sim::movement::foot_mark::OccupationEnable,
    lift: &'a Sparse<crate::sim::locomotor_lift::LocomotorLift>,
    attack_target: TarCom,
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
    on_bridge: crate::sim::movement::movement_bridge::OnBridge,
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
    #[serde(
        rename = "spawn_manager",
        skip_serializing_if = "legacy_spawn_wire::absent",
        serialize_with = "legacy_spawn_wire::serialize"
    )]
    legacy_spawn_wire: legacy_spawn_wire::Slot,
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
    death: crate::sim::world::TerminalLifetime,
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
    seldom: save_order::SavedCold<'a>,
    kratos_aircraft_attitude:
        Option<&'a crate::sim::aircraft::kratos_attitude::KratosAircraftAttitude>,
}

impl<'a> GameEntityWireRef<'a> {
    pub fn from_parts(entity: &'a GameEntity, hot: HotRow) -> Self {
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
            foot_air: attachments
                .foot_air
                .as_deref()
                .copied()
                .unwrap_or_else(|| foot_air::FootAirState::new(entity.stable_id)),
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
            gattling: &attachments.gattling,
            voxel_recoil: attachments.voxel_recoil.as_deref(),
            building: &entity.building,
            building_art: &entity.building_art,
            unit_delivery_no_base: entity.unit_delivery_no_base,
            ares_super_weapon: attachments.rare_links.ares_super_weapon,
            ares_super_target: attachments.rare_links.ares_super_target,
            damage_fires: &attachments.damage_fires,
            on_bridge: status.on_bridge_state(),
            animation: &entity.animation,
            legacy_miner_wire: legacy_miner_wire::Slot,
            legacy_slave_wire: legacy_slave_wire::Slot,
            cloak: &attachments.cloak,
            stealth_ability: &entity.stealth_ability,
            low_bridge_tube_state: attachments.low_bridge_tube_state.as_deref(),
            capture_manager: &attachments.capture_manager,
            legacy_spawn_wire: legacy_spawn_wire::Slot,
            fall: &attachments.fall,
            invulnerability: &attachments.invulnerability,
            airstrike_tint: hot.airstrike_tint(),
            temporal: &attachments.temporal,
            being_warped_out: Some(status.is_warped_out()),
            legacy_bomb_wire: legacy_bomb_wire::Slot,
            berserk: &attachments.berserk,
            pending_entry: &attachments.pending_entry,
            mover_facts: hot.mover_facts(),
            death: status.death(),
            move_sound: hot.move_sound(),
            crash: &entity.crash,
            sinking: &attachments.sinking,
            passenger_role: &attachments.passenger_role,
            bunker: &entity.bunker,
            door: &entity.seldom.door,
            behind_anim: attachments.rare_links.behind_anim,
            infantry: &entity.infantry,
            rocking: attachments.rocking.as_deref(),
            mission: hot.mission(),
            passive_scan: hot.passive_scan(),
            mission_leaf: &entity.mission_leaf,
            produce_cash: hot.produce_cash(),
            drain: &entity.drain,
            parasite: &attachments.parasite,
            turret_anim_frame: hot.turret_anim_frame(),
            cached_spatial_threat: hot.cached_spatial_threat(),
            seldom: save_order::SavedCold(&entity.seldom, hot.rearm_timer()),
            kratos_aircraft_attitude: entity.kratos_aircraft_attitude(),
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
    last_fire_frame: save_order::Firing,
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
    capture_manager: Option<Box<crate::sim::capture_manager::CaptureManagerState>>,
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
    temporal: Sparse<crate::sim::temporal::TemporalState>,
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
    seldom: save_order::LoadedCold,
    #[serde(default)]
    kratos_aircraft_attitude:
        Option<Box<crate::sim::aircraft::kratos_attitude::KratosAircraftAttitude>>,
}

impl GameEntityWire {
    pub(in crate::sim) fn into_parts(self) -> (GameEntity, HotRow) {
        let mut locomotor = self.locomotor;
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
        let mut seldom = self.seldom.0;
        seldom.door = self.door;
        // A rare state at its default keeps no storage, so an ordinary
        // object loads without attachments.
        let linked = self.emp.is_stored()
            || foot_air.is_some()
            || self.voxel_recoil.is_some()
            || rare_links.is_stored()
            || self.passenger_role.is_stored()
            || self.pending_entry.get().is_some()
            || self.cloak.is_some()
            || self.capture_manager.is_some()
            || !self.parasite.is_unlinked()
            || self.invulnerability.is_some()
            || self.berserk != crate::sim::combat::BerserkState::CALM
            || self.flight_attitude != crate::sim::movement::fly_height::FlightAttitude::LEVEL
            || !self.sinking.is_default()
            || self.fall.is_stored()
            || self.lift.is_stored()
            || self.gattling.is_stored()
            || self.low_bridge_tube_state.is_some()
            || self.temporal.is_stored()
            || self.damage_fires.is_stored()
            || self.rocking.is_some()
            || self.kratos_aircraft_attitude.is_some();
        let attachments = linked.then(|| {
            Box::new(super::Attachments {
                emp: self.emp,
                foot_air,
                voxel_recoil: self.voxel_recoil,
                rare_links,
                passenger_role: self.passenger_role,
                pending_entry: self.pending_entry,
                cloak: self.cloak,
                capture_manager: self.capture_manager,
                parasite: self.parasite,
                invulnerability: self.invulnerability,
                berserk: self.berserk,
                flight_attitude: self.flight_attitude,
                sinking: self.sinking,
                fall: self.fall,
                lift: self.lift,
                gattling: self.gattling,
                low_bridge_tube_state: self.low_bridge_tube_state,
                temporal: self.temporal,
                damage_fires: self.damage_fires,
                rocking: self.rocking,
                kratos_aircraft_attitude: self.kratos_aircraft_attitude,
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
            animation: self.animation,
            stealth_ability: self.stealth_ability,
            crash: self.crash,
            bunker: self.bunker,
            infantry: self.infantry,
            mission_leaf: self.mission_leaf,
            drain: self.drain,
            names_unread: NamesUnread::default(),
            _kratos_aircraft_attitude: (),
            seldom,
        };
        (entity, hot)
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;
    use crate::util::save_codec;

    #[test]
    fn unloaded_controllers_need_no_storage_and_keep_wire_order() {
        let mut entity = GameEntity::test_default(17, "MTNK", "Americans", 8, 8);
        let hot = HotRow::constructed(0, 100);
        let encode =
            |e: &GameEntity| save_codec::serialize(&GameEntityWireRef::from_parts(e, hot)).unwrap();
        let round_trip = |e: &GameEntity| {
            let bytes = encode(e);
            let restored: GameEntityWire = save_codec::deserialize(&bytes).unwrap();
            let (loaded, _) = restored.into_parts();
            assert_eq!(encode(&loaded), bytes);
            loaded
        };

        // Empty updates and reads are common on ordinary ground units.
        entity.clear_capture_manager();
        entity.install_cloak(None);
        entity.set_emp_remaining_for_test(0);
        entity.clear_pending_entry();
        entity.update_voxel_recoil();
        assert!(entity.behind_anim().is_none());
        assert!(entity.attachments.is_none());
        assert!(round_trip(&entity).attachments.is_none());

        entity.set_pending_entry(Some(u64::MAX));
        entity.set_emp_remaining_for_test(23);
        entity.parasite_mut().arm_paralysis(8, 9);
        entity.parasite_mut().arm_launch_lock(22);
        entity.parasite_mut().mark_limbo_reselect();
        entity.parasite_mut().attach_eater(0);
        entity.parasite_mut().allocate_class(36);
        let mut loaded = round_trip(&entity);
        assert!(loaded.parasite().class().is_some());
        assert_eq!(loaded.parasite().eater(), Some(0));
        assert!(loaded.parasite().is_paralyzed(9));
        assert_eq!(
            loaded.parasite().launch_lock(),
            entity.parasite().launch_lock()
        );
        assert!(loaded.parasite().limbo_reselect());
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
        let encode =
            |e: &GameEntity| save_codec::serialize(&GameEntityWireRef::from_parts(e, hot)).unwrap();
        let bytes = encode(entity);
        let restored: GameEntityWire = save_codec::deserialize(&bytes).unwrap();
        let (loaded, _) = restored.into_parts();
        assert_eq!(encode(&loaded), bytes);
        (bytes, loaded)
    }

    #[test]
    fn rare_states_left_at_their_defaults_need_no_storage() {
        use crate::sim::combat::BerserkState;
        use crate::sim::combat::gattling::GattlingState;
        use crate::sim::movement::fly_height::FlightAttitude;
        use crate::sim::temporal::TemporalState;
        use crate::sim::world::SinkingState;

        let mut entity = GameEntity::test_default(17, "MTNK", "Americans", 8, 8);
        // Writers that leave each rare state at its default.
        entity.set_invulnerability(None);
        entity.set_low_bridge_tube_state(None);
        entity.set_rocking(None);
        entity.set_gattling(GattlingState::default());
        entity.set_temporal(TemporalState::default());
        entity.with_rocking_slot(|slot| assert!(slot.is_none()));
        assert!(entity.take_rocking().is_none());
        assert!(entity.take_low_bridge_tube_state().is_none());
        assert!(entity.parasite_if_stored_mut().is_none());
        assert!(entity.parasite_class_mut().is_none());
        assert!(entity.invulnerability_mut().is_none());
        assert!(entity.berserk_if_stored_mut().is_none());
        assert!(entity.flight_attitude_if_stored_mut().is_none());
        assert!(entity.sinking_if_stored_mut().is_none());
        assert!(entity.lift_if_stored_mut().is_none());
        assert!(entity.gattling_if_stored_mut().is_none());
        assert!(entity.low_bridge_tube_state_mut().is_none());
        assert!(entity.temporal_if_stored_mut().is_none());
        assert!(entity.rocking_if_stored_mut().is_none());
        assert!(entity.attachments.is_none());

        // Readers see each default without storage.
        assert!(entity.parasite().is_unlinked());
        assert!(!entity.parasite().is_paralyzed(0));
        assert!(entity.invulnerability().is_none());
        assert_eq!(entity.berserk(), BerserkState::CALM);
        assert_eq!(*entity.flight_attitude(), FlightAttitude::LEVEL);
        assert_eq!(entity.sinking(), SinkingState::AFLOAT);
        assert!(!entity.is_falling_down() && !entity.was_dropped_as_bomb());
        assert!(!entity.lift_is_stored() && entity.lift().target().is_none());
        assert!(!entity.gattling_is_stored());
        assert_eq!(*entity.gattling(), GattlingState::default());
        assert!(entity.low_bridge_tube_state().is_none());
        assert!(!entity.temporal_is_stored());
        assert_eq!(*entity.temporal(), TemporalState::default());
        assert!(!entity.damage_fires_is_stored() && !entity.damage_fires().is_active());
        assert!(entity.rocking().is_none());
        assert!(entity.attachments.is_none());

        let (_, loaded) = round_trip_bytes(&entity);
        assert!(loaded.attachments.is_none());
    }

    #[test]
    fn each_rare_state_round_trips_through_attachments() {
        use crate::sim::combat::gattling::GattlingState;
        use crate::sim::superweapon::invulnerability::InvulnKind;
        use crate::sim::temporal::TemporalState;
        use crate::sim::timer::CdTimer;

        let plain = GameEntity::test_default(17, "MTNK", "Americans", 8, 8);
        let (plain_bytes, _) = round_trip_bytes(&plain);
        let cases: [(&str, fn(&mut GameEntity)); 13] = [
            ("paralysis", |e| e.parasite_mut().arm_paralysis(8, 9)),
            ("parasite class", |e| e.parasite_mut().allocate_class(36)),
            ("invulnerability", |e| {
                e.set_invulnerability(Some(InvulnerabilityState::new(
                    CdTimer::started(4, 90),
                    InvulnKind::IronCurtain,
                )));
            }),
            ("berserk", |e| {
                e.berserk_mut().start(30);
            }),
            ("flight attitude", |e| {
                e.approach_flight_attitude_for_test(
                    1,
                    100,
                    crate::util::fixed_math::SimFixed::lit("0.5"),
                );
            }),
            ("sinking", |e| {
                *e.sinking_mut() = crate::sim::world::SinkingState::active_for_test();
            }),
            ("fall", |e| e.begin_bomb_fall()),
            ("lift", |e| e.lift_mut().set_swap_active_for_test(true)),
            ("gattling", |e| {
                e.set_gattling(GattlingState::from_fields(2, 50, false))
            }),
            ("tunnel", |e| {
                e.set_low_bridge_tube_state(LowBridgeTubeMovementState::entered(
                    crate::map::tube_facts::TubeId(3),
                    crate::sim::components::DriveCoord {
                        x: 256,
                        y: 512,
                        z: 0,
                    },
                ));
            }),
            ("temporal", |e| {
                e.set_temporal(TemporalState::warped_by_for_test(5))
            }),
            ("damage fires", |e| {
                e.damage_fires_mut().set_slot_for_test(2, Some(77))
            }),
            ("rocking", |e| {
                e.set_rocking(Some(crate::sim::rocking::RockingState::default()));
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
    fn ordinary_ground_units_keep_attachments_none_through_movement_and_combat() {
        use crate::rules::ini_parser::IniFile;
        use crate::rules::ruleset::RuleSet;
        use crate::sim::arena_fixture::{clear_ground_ini, discover, own, rival_arena};
        use crate::sim::combat::BerserkState;
        use crate::sim::command::{Command, CommandEnvelope};
        use crate::sim::movement::fly_height::FlightAttitude;
        use crate::sim::world::SinkingState;

        let ini: IniFile = clear_ground_ini(
            "[InfantryTypes]\n0=E1\n1=E2\n\
             [VehicleTypes]\n0=MTNK\n1=HTNK\n2=FV\n\
             [Warheads]\n0=PlainWH\n\
             [PlainWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [PlainBullet]\nInviso=yes\n\
             [PlainRifle]\nDamage=10\nROF=10\nRange=6\nProjectile=PlainBullet\nWarhead=PlainWH\n\
             [PlainCannon]\nDamage=20\nROF=12\nRange=6\nProjectile=PlainBullet\nWarhead=PlainWH\n\
             [E1]\nStrength=200\nArmor=none\nSpeed=4\nSight=6\nPrimary=PlainRifle\n\
             [E2]\nStrength=200\nArmor=none\nSpeed=4\nSight=6\nPrimary=PlainRifle\n\
             [MTNK]\nStrength=300\nArmor=heavy\nSpeed=7\nSight=8\nTurret=yes\nPrimary=PlainCannon\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n\
             [HTNK]\nStrength=400\nArmor=heavy\nSpeed=6\nSight=8\nTurret=yes\nPrimary=PlainCannon\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n\
             [FV]\nStrength=200\nArmor=light\nSpeed=10\nSight=8\nTurret=yes\nPassengers=1\nPrimary=PlainRifle\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n",
        );
        let rules = RuleSet::from_ini(&ini).expect("ordinary ground unit rules");
        let mut sim = rival_arena(&rules, 7);
        let allies = sim.intern("Americans");
        let soviets = sim.intern("Russians");

        let gi = sim
            .spawn_object("E1", "Americans", 8, 10, 0, &rules)
            .expect("GI");
        let grizzly = sim
            .spawn_object("MTNK", "Americans", 8, 12, 0, &rules)
            .expect("Grizzly");
        let ifv = sim
            .spawn_object("FV", "Americans", 8, 14, 0, &rules)
            .expect("IFV");
        let conscript = sim
            .spawn_object("E2", "Russians", 13, 10, 0, &rules)
            .expect("Conscript");
        let rhino = sim
            .spawn_object("HTNK", "Russians", 13, 12, 0, &rules)
            .expect("Rhino");

        for id in [gi, grizzly, ifv] {
            own(&mut sim, id);
            discover(&mut sim, id);
        }
        for id in [conscript, rhino] {
            discover(&mut sim, id);
        }

        let assert_moved_states_unstored = |entity: &GameEntity, label: &str| {
            assert!(
                entity.parasite().is_unlinked(),
                "{label}: parasite unlinked"
            );
            assert!(
                entity.invulnerability().is_none(),
                "{label}: invulnerability none"
            );
            assert_eq!(
                entity.berserk(),
                BerserkState::CALM,
                "{label}: berserk calm"
            );
            assert_eq!(
                *entity.flight_attitude(),
                FlightAttitude::LEVEL,
                "{label}: flight level"
            );
            assert_eq!(entity.sinking(), SinkingState::AFLOAT, "{label}: afloat");
            assert!(!entity.is_falling_down(), "{label}: not falling");
            assert!(!entity.lift_is_stored(), "{label}: lift unstored");
            assert!(!entity.gattling_is_stored(), "{label}: gattling unstored");
            assert!(
                entity.low_bridge_tube_state().is_none(),
                "{label}: tube none"
            );
            assert!(!entity.temporal_is_stored(), "{label}: temporal unstored");
            assert!(
                !entity.damage_fires_is_stored(),
                "{label}: damage_fires unstored"
            );
            assert!(entity.rocking().is_none(), "{label}: rocking none");
        };

        // Immediately after construction: non-transport ground units allocate no Attachments.
        for (label, id) in [
            ("GI", gi),
            ("Grizzly", grizzly),
            ("Conscript", conscript),
            ("Rhino", rhino),
        ] {
            let entity = sim.substrate.entities.get(id).expect("spawned unit");
            assert!(
                entity.attachments.is_none(),
                "{label} must not allocate Attachments on construction"
            );
            assert_moved_states_unstored(entity, label);
        }
        // IFV allocates Attachments only for its cargo hold; all 12 moved rare states stay unstored.
        assert_moved_states_unstored(sim.substrate.entities.get(ifv).expect("IFV"), "IFV");

        let grizzly_start = sim.substrate.entities.get(grizzly).unwrap().position;
        let rhino_start_hp = sim.substrate.entities.health(rhino).unwrap().current();
        let orders = [
            CommandEnvelope::new(
                allies,
                0,
                Command::Move {
                    entity_id: grizzly,
                    target_rx: 10,
                    target_ry: 12,
                },
            ),
            CommandEnvelope::new(
                allies,
                0,
                Command::Attack {
                    attacker_id: gi,
                    target_id: conscript,
                },
            ),
            CommandEnvelope::new(
                allies,
                0,
                Command::Attack {
                    attacker_id: ifv,
                    target_id: rhino,
                },
            ),
            CommandEnvelope::new(
                soviets,
                0,
                Command::Attack {
                    attacker_id: rhino,
                    target_id: grizzly,
                },
            ),
        ];
        sim.advance_tick(&orders, Some(&rules), None, None, 67);
        for _ in 0..25 {
            sim.advance_tick(&[], Some(&rules), None, None, 67);
        }

        // Confirm real movement and combat actually occurred during those ticks.
        let grizzly_end = sim.substrate.entities.get(grizzly).unwrap().position;
        assert_ne!(
            (
                grizzly_start.rx(),
                grizzly_start.ry(),
                grizzly_start.sub_x(),
                grizzly_start.sub_y()
            ),
            (
                grizzly_end.rx(),
                grizzly_end.ry(),
                grizzly_end.sub_x(),
                grizzly_end.sub_y()
            ),
            "Grizzly should have moved during ticks"
        );
        let rhino_end_hp = sim.substrate.entities.health(rhino).unwrap().current();
        assert!(
            rhino_end_hp < rhino_start_hp,
            "Rhino should have taken combat damage ({rhino_end_hp} vs {rhino_start_hp})"
        );

        // After movement and combat: ordinary ground units still hold attachments == None.
        for (label, id) in [
            ("GI", gi),
            ("Grizzly", grizzly),
            ("Conscript", conscript),
            ("Rhino", rhino),
        ] {
            if let Some(entity) = sim.substrate.entities.get(id) {
                assert!(
                    entity.attachments.is_none(),
                    "{label} must keep Attachments == None during normal movement and combat"
                );
                assert_moved_states_unstored(entity, label);
                let (_, loaded) = round_trip_bytes(entity);
                assert!(
                    loaded.attachments.is_none(),
                    "{label} stays None after wire round-trip"
                );
            }
        }
        if let Some(entity) = sim.substrate.entities.get(ifv) {
            assert_moved_states_unstored(entity, "IFV after combat");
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
    fn kratos_aircraft_attitude_round_trips_in_the_optional_attachment_state() {
        use crate::sim::aircraft::kratos_attitude::KratosAircraftAttitude;

        let mut entity = GameEntity::test_default(17, "ORCA", "Americans", 8, 8);
        assert!(entity.attachments.is_none());
        assert!(entity.kratos_aircraft_attitude().is_none());

        let attitude = KratosAircraftAttitude {
            pitch: 0.25,
            target: -0.5,
            location: [11, 22, 33],
            type_ref: 4,
        };
        entity.set_kratos_aircraft_attitude(attitude);
        let (_, loaded) = round_trip_bytes(&entity);
        assert_eq!(loaded.kratos_aircraft_attitude(), Some(&attitude));

        entity.clear_kratos_aircraft_attitude();
        assert!(entity.kratos_aircraft_attitude().is_none());
    }
}
