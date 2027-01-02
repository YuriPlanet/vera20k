//! Assemble the actor and its dense row from one set of initial values.

use super::*;
use crate::sim::entity_store::HotRow;
use crate::sim::world::world_spawn_state::SpawnIdentity;

/// One input for map placement, runtime creation and synthetic actors.
/// Only the spawn owner can supply an identity outside fixture builds.
pub struct ActorInit {
    pub identity: SpawnIdentity,
    pub cell: (u16, u16),
    pub z: u8,
    pub facing: u8,
    pub owner: InternedId,
    pub type_ref: InternedId,
    pub category: EntityCategory,
    pub health: Health,
    pub veterancy: u16,
    pub vision_range: u16,
    pub is_voxel: bool,
    pub frame: u32,
}

impl GameEntity {
    pub fn construct(init: ActorInit) -> (Self, HotRow) {
        let ActorInit {
            identity,
            cell: (rx, ry),
            z,
            facing,
            owner,
            type_ref,
            category,
            health,
            veterancy,
            vision_range,
            is_voxel,
            frame: construction_frame,
        } = init;
        let (stable_id, native_unique_id, techno_ctor_random_word) = identity.into_parts();
        let sub_cell = (category.is_infantry()).then_some(2);
        let (init_sub_x, init_sub_y) = crate::util::lepton::subcell_lepton_offset(sub_cell);
        let hot = HotRow::constructed_with_facing(construction_frame, health.current(), facing);
        let entity = Self {
            stable_id,
            position: Position::new(rx, ry, z, None, init_sub_x, init_sub_y),
            owner,
            type_ref,
            category,
            veterancy: crate::sim::combat::veterancy_state::Veterancy::new(veterancy),
            is_voxel,
            locomotor: None,
            navigation: NavigationState::at_frame(construction_frame),
            foot_speed: crate::sim::components::FootSpeedState::default(),
            keep_target_on_move: false,
            barrel_facing: None,
            building: {
                let mut building = Sparse::<BuildingPart>::default();
                if category.is_structure() {
                    building.building_body = Some(Default::default());
                }
                building
            },
            building_art: Default::default(),
            unit_delivery_no_base: false,
            stealth_ability: StealthAbility::default(),
            crash: crate::sim::world::crash_state::CrashLatch::default(),
            bunker: Default::default(),
            infantry: (category.is_infantry())
                .then(crate::sim::infantry_state::InfantryRuntime::new),
            mission_leaf: MissionLeafState::constructed(category, construction_frame as i32),
            drain: Sparse::default(),
            module_modifiers: None,
            door: crate::sim::door::DoorClass::at_frame(construction_frame),
            names_unread: NamesUnread::default(),
            _kratos_aircraft_attitude: Default::default(),
            // A new object holds every rare state at its default. Its
            // paralysis clock is zeroed rather than anchored at this frame:
            // a zero-length clock has no time left, whatever its anchor.
            attachments: None,
            seldom: Box::new(Seldom {
                fuel_starved: false,
                tracking_facts: Default::default(),
                house_tracking_latches: Default::default(),
                phobos_placement: Default::default(),
                wh_anim_remaining_creation_interval: Default::default(),
                #[cfg(feature = "debug-tools")]
                debug_log: None,
                native_unique_id,
                useless: false,
                wire_production_start_price: Default::default(),
                ares: Sparse::default(),
                saved_shield: None,
                phobos_attach_effects: Sparse::default(),
                kratos_attach_effects: Sparse::default(),
                techno_ctor_random_word,
                object_group: -1,
                local_control_group: None,
                discovery: Default::default(),
                suppress_deploy_voice: Default::default(),
                wire_rearm: Default::default(),
                barrel_elevation: crate::sim::movement::FacingClass::new(0, BARREL_ELEVATION_ROT),
                unit_follower: None,
                is_unit_follower: false,
                initial_owner: owner,
                type_facts: crate::sim::world::construction_state::TypeFacts::new(category),
                crate_multipliers: Sparse::default(),
                sight: crate::sim::vision::shroud_knowledge_state::SightFacts::new(vision_range),
                sight_refresh_timers:
                    crate::sim::vision::shroud_knowledge_state::SightRefreshTimers::at_construction(
                        construction_frame,
                    ),
                wire_selection: Default::default(),
                mission_only: Default::default(),
                on_carryall: Default::default(),
                removal_facts: Default::default(),
                kill_record: Default::default(),
                distributed_fire: Sparse::default(),
                patrol_post: Default::default(),
                drop_credit: Default::default(),
                setter_force_reassign: Default::default(),
                chrono_warp_delay: Default::default(),
                warp_in_extra_delay: Default::default(),
                turret_selection: gunner::TurretSelection::constructed(),
                radio_contacts: Sparse::default(),
                tether: TetherSlot::default(),
                ai_sell_repair: Default::default(),
                radar_combat_flash: crate::sim::timer::CdTimer::started(
                    construction_frame as i32,
                    0,
                ),
                weapon_burst: Default::default(),
                tesla_charger: Default::default(),
                runtime_bridge_transition: Default::default(),
                slave: SlaveSlot::default(),
                mega_mission: Default::default(),
                disguise: Some(DisguiseRuntime::new(construction_frame)),
                spawn_owner_id: Default::default(),
                airstrike: Sparse::default(),
                mind_control: Default::default(),
                building_entry: Default::default(),
                ammo: None,
                ammo_reload_timer: crate::sim::timer::CdTimer::started(
                    construction_frame as i32,
                    0,
                ),
                // Infantry get sub-cell 2 (first distinct position) at spawn so
                // they don't all pile up at cell center when multiple are created.
                sub_cell: crate::sim::movement::state::InfantrySpot::new(sub_cell),
                crushable_facts: Default::default(),
                native_crush_immunity: Default::default(),
                display_type_override: Default::default(),
                capture_infantry_type_index:
                    crate::sim::world::world_orders_state::CapturedInfantryType::constructed(),
                idle_wander: Default::default(),
                wire_nominal_survivor: Default::default(),
                deploy_attachment: Default::default(),
                mcv_deploy_pending: Default::default(),
                foot_retarget_after_stop: Default::default(),
                suspended_attack_target: Default::default(),
                base_defense_response: BaseDefenseResponseState::default(),
                spark_particle_system: ParticleSystemSlot::default(),
                fire_particle_system: ParticleSystemSlot::default(),
                railgun_particle_system: ParticleSystemSlot::default(),
                damage_smoke_system_id: Sparse::default(),
                transport_unload_keep_count: Default::default(),
                limpets: Default::default(),
                web: Default::default(),
                shield: None,
                auto_death_timer: Default::default(),
                should_be_dead: Default::default(),
                passenger_deletion_timer: Default::default(),
                phobos_revert_on_exit_latch: Default::default(),
                original_passenger_owner: None,
                can_cloak_during_rearm: false,
                phobos_last_weapon_type: None,
                phobos_drop_crate: -1,
                phobos_drop_crate_type: -1,
                tiberium_eater_timer: Default::default(),
            }),
        };
        (entity, hot)
    }
}
