// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Lean ECS world and component data substrate (`vera20k-sim-world`).
//!
//! Sits cleanly above Layer 0 (`vera20k-sim-base`, `vera20k-sim-command`,
//! `vera20k-sim-pathfinding`, `vera20k-sim-bridge`) and below sibling
//! phase/subsystem crates and the `vera20k-sim` tick orchestrator. The command
//! vocabulary, command queues, retail checksum fold and network queue contract
//! live in `vera20k-sim-command` and are re-exported here at their original
//! `sim::...` paths; shared plain values (`TargetKind`, `NativeCellIdentity`)
//! live in `vera20k-values`, `PaidSuperWeaponSelection` in
//! `vera20k-sim-command`, and `NavTargetRef` in `vera20k-sim-base`. Preserves
//! exact `src/sim/...` file paths and `sim::...` module paths.

#![cfg_attr(
    all(feature = "test-support", not(test)),
    allow(
        dead_code,
        unused_imports,
        reason = "test-support compiles seams only higher crates' tests call"
    )
)]
#![cfg_attr(
    test_focus,
    allow(
        dead_code,
        unused_imports,
        reason = "a focused test build compiles only its group's tests"
    )
)]

#[cfg(all(target_arch = "wasm32", target_os = "unknown", not(feature = "wasm")))]
compile_error!("browser builds require --features wasm");

// Lower crates at the exact `crate::...` paths the simulation expects.
use vera20k_map::{map, rules, skirmish_modes};
use vera20k_skirmish_launch::skirmish_launch;
use vera20k_util::util;

#[cfg(any(test, feature = "test-support"))]
use vera20k_rules::test_fixture;

#[path = ".."]
pub mod sim {
    pub use vera20k_sim_base::sim::*;
    pub use vera20k_sim_bridge::sim::{bridge_specs, bridge_state, overlay_grid};
    pub use vera20k_sim_command::sim::{command, command_queue, multiplayer_checksum};
    pub use vera20k_sim_pathfinding::sim::pathfinding;
    pub use vera20k_sim_storage::sim::{paged_index, touch_log};

    #[cfg(any(test, feature = "test-support"))]
    pub mod ai_team_oracle_fixture;
    pub mod airstrike_state;
    pub mod ammo_state;
    pub mod animation_state;
    pub mod ares_firestorm_state;
    pub mod ares_garrison_state;
    pub mod ares_tiberium_storage_state;
    pub mod ares_transports_state;
    pub mod attach_effect_state;
    pub mod authority_tokens;
    pub mod auto_death_state;
    pub mod bomb_state;
    pub mod bounce;
    pub mod bounty_state;
    #[cfg(any(test, feature = "test-support"))]
    pub mod bridge_hierarchy_fixture;
    pub mod building_art_admission_state;
    pub mod building_art_state;
    pub mod building_construction;
    pub mod building_entry_state;
    pub mod building_power_state;
    pub mod building_upgrades_state;
    pub mod c4_plant_state;
    pub mod capture_manager_state;
    pub mod cell_kernel_math;
    pub mod cell_neighbors_state;
    pub mod cell_rect;
    pub mod cell_rect_state;
    pub mod cloak_disguise_state;
    pub mod components;
    pub mod credit_income_state;
    pub mod crew_survival_state;
    pub mod debug_event_log_state;
    pub mod deploy_state;
    pub mod find_nearby_cell;
    pub mod flashing_state;
    pub mod game_entity_state;
    pub mod gate_runtime_state;
    pub mod house_diplomacy_state;
    pub mod house_threat_state;
    pub mod house_tracking_state;
    pub mod hunter_seeker_state;
    pub mod infantry_state;
    pub mod kratos_attach_effect_state;
    pub mod limpet_state;
    pub mod locomotor_lift_state;
    pub mod map;
    pub mod mcv_deploy_state;
    pub mod native_identity_state;
    pub mod occupancy;
    pub mod occupancy_buckets;
    pub mod occupancy_state;
    pub mod passenger_state;
    pub mod power_system;
    pub mod power_system_state;
    pub mod powered_by_state;
    pub mod powered_unit_state;
    pub mod projectile;
    pub mod projectile_state;
    pub mod radar_jammer_state;
    pub mod radar_state;
    pub mod render_view;
    pub mod scenario_session_state;
    pub mod sensor_lifecycle_state;
    pub mod shield_state;
    pub mod slave_manager_state;
    pub mod smudge_grid;
    pub mod spawn_manager_state;
    pub mod spy_infiltration_state;
    pub mod temporal_state;
    pub mod terrain_object_state;
    pub mod tesla_charging_state;
    pub mod transport_unload_state;
    pub mod vehicle_theft_state;
    pub mod visceroid_state;

    pub mod anim_class {
        pub mod damage_fire_state;
        pub mod runtime_state;
        pub mod world_coord;

        /// An animation's stable id.
        pub type AnimId = u64;

        pub use runtime_state::{
            AnimDisplayState, AnimDrawRuntime, AnimRemap, AnimRuntime, COMBAT_EXPLOSION_DRAW_FLAGS,
            COMBAT_EXPLOSION_Z_ADJUST, DAMAGE_FIRE_SLOT_COUNT, TRAILER_DRAW_FLAGS,
        };
        pub use world_coord::AnimWorldCoord;
    }

    pub mod combat {
        pub mod burst;
        pub mod combat_state;
        pub mod damage_event;
        pub mod gattling_state;
        pub mod health_state;
        pub mod inviso_scatter;
        pub mod parasite_state;
        pub mod radiation_beam_state;
        pub mod rof;
        pub mod state;
        pub mod tar_com;
        pub mod threat_mask;
        pub mod veterancy_state;
        pub mod world_fire_state;

        pub use damage_event::{
            DamageWriteback, EntityDamageEvent, RAD_NO_ATTACKER, ReceiverCallFlags,
            TerrainDamageEvent,
        };
        pub use gattling_state::{GattlingState, Increase, Report, TurretAnimCounter};
        pub use health_state::{Health, health_category};
        pub use parasite_state::{
            CHRONO_WARP_SUPPRESSION_FRAMES, FORCED_RELEASE_SUPPRESSION_FRAMES, FootParasite,
            GrappleState, LAUNCH_LOCK_FRAMES, ParasiteState, owner_uses_grapple,
        };
        pub use state::{
            BUNKER_AIR_WEAPON, BaseDefenseResponseState, BerserkState, CombatLightRequest,
            KillRecord, LastFireFrame, LocalTacticalView, RetargetAfterStop, ScreenShakeUpdate,
            WeaponSlot,
        };
        pub use tar_com::TarCom;
        pub use vera20k_sim_base::sim::combat::{TargetKind, target_kind};
        pub use veterancy_state::{
            LEVEL_ELITE, LEVEL_ROOKIE, LEVEL_UNSAMPLED, LEVEL_VETERAN, Promotion, RANK_ELITE_U16,
            RANK_ROOKIE_U16, RANK_VETERAN_U16, Veterancy, VeterancyRank,
        };
    }

    pub mod crates {
        pub mod effects_state;
        pub mod state;

        pub use state::{
            CRATE_SLOT_CAPACITY, CrateAuthority, CrateSlot, CrateSlotUpdates, crate_timer_words,
        };
    }

    pub mod docking {
        pub mod airfield_reload_state;
        pub mod building_dock_state;
        pub mod bunker_install_state;
        pub mod bunker_link_state;
    }

    pub mod radio {
        pub mod contacts;
        pub mod tether;

        pub use contacts::Contacts;
        pub use tether::Tether;
    }

    pub mod mission {
        pub mod authority_state;
        pub mod control;
        pub mod leaf;
        pub mod mega_mission_state;
        pub mod state;
        pub mod timer;
        pub mod verb;

        pub use crate::rules::mission_data::{MISSION_COUNT, MissionType};
        pub use control::{MissionControl, MissionControlEntry};
        pub use leaf::MissionLeafState;
        pub use state::{MissionCom, MissionId};
        pub use timer::{MissionDispatchTimer, MissionTimer};
        pub const MISSION_STUB_FRAMES: i32 = 450;
    }

    pub mod movement {
        pub mod air_movement_state;
        pub mod drive_state;
        pub mod facing_class;
        pub mod fly_height;
        pub mod ground_pose_state;
        pub mod hover_state;
        pub mod infantry_action_state;
        pub mod infantry_entry;
        pub mod jumpjet_state;
        pub use jumpjet_state::jumpjet_flight;
        pub mod locomotion {
            pub mod piggyback;

            pub use piggyback::{BeginOutcome, LocomotorRuntimePayload, StashedLocomotor};
        }
        pub mod locomotor;
        pub mod movement_bridge;
        pub mod movement_state;
        pub mod nav_state;
        pub mod navcom_state;
        pub mod position;
        pub mod rocket_movement;
        pub mod slope_state;
        pub mod state;
        pub mod teleport_state;
        pub mod track_fresh_dispatch;
        pub mod track_state;
        pub mod tunnel_movement;

        pub use drive_state::{
            DriveLocomotionRuntime, DriveRuntime, ShipLocomotionRuntime, ShipRuntime, TrackMotion,
            TrackRuntime,
        };
        pub use facing_class::FacingClass;
        pub use hover_state::HoverRuntime;
        pub use jumpjet_state::{JumpjetOrderHost, JumpjetRuntime, MoveToOutcome, StopOutcome};
        pub use movement_bridge::{OnBridge, RuntimeBridgeTransitionState};
        pub use nav_state::NavigationState;
        pub use position::Position;
        pub use slope_state::{SLOPE_TRANSITION_FRAMES, SlopeRenderPhase, SlopeTransitionState};
        pub use state::{
            DestinationTiming, FlySlowFacts, FlySpeedFacts, InfantrySpot,
            LowBridgeTubeMovementState, MIN_CREEP_SPEED, OccupationEnable, ScatterFlags,
            SetterForceReassign, coord_cell, current_fly_speed, fly_may_slow,
        };
        pub use teleport_state::{
            ChronoWarp, ChronoWarpDelay, TeleportPhase, TeleportRuntime, TeleportState,
            WarpInExtraDelay,
        };
        pub use track_state::{TrackFamily, TrackInvocation, TrackProgress, invocation_budget};
    }

    pub mod production {
        pub use vera20k_sim_base::sim::production_types;
        pub mod state;

        pub use production_types::ProductionCategory;
        pub use state::{AiPlacementTimer, AiSellRepair, RepairByte};
    }

    pub mod replay {
        pub mod native_format;

        pub use native_format::*;
    }

    pub mod snapshot {
        pub mod retired_driver;
        pub mod saved_ids;
        pub mod static_sound;
    }

    pub mod superweapon {
        pub mod airstrike_tint;
        pub mod invulnerability_state;
        pub mod state;

        pub use state::{ChronoScreenCommand, ChronoScreenState, DropPodFlight};
        pub use vera20k_sim_command::sim::superweapon::PaidSuperWeaponSelection;
    }

    pub mod teams {
        pub mod house_creation;
        pub mod table;
    }

    pub mod house_tracking {
        pub mod phobos_state;
    }

    pub mod vision;

    pub mod aircraft {
        pub mod aircraft_state;
        pub mod carryall_state;
        pub mod kratos_attitude_state;
    }

    pub mod game_entity {
        pub mod attach_effect_state;
        pub mod distributed_fire_state;
        pub mod emp_state;
        pub mod foot_air_state;
        pub mod gunner_state;
        pub mod pip_fill_state;
        pub mod simple_deploy_state;
        pub mod voxel_recoil_state;
    }

    pub mod miner {
        pub mod miner_state;
        pub mod refinery_dock_state;
    }

    pub mod particles {
        pub mod spawn_state;
    }

    pub mod ext_state {
        pub mod ext_state_state;
        pub mod modifiers_state;
    }

    pub mod tiberium {
        pub mod tiberium_state;
    }

    pub mod rocking {
        pub mod rocking_state;
        // The pure impulse/ion owners are compiled here so the
        // store column can host their arms; the runtime crate
        // re-exports this crate's copies via `sim::rocking::mod`.
        pub use rocking_state::{RockingState, absolute, double, load, store};
        #[path = "../rocking/impulse.rs"]
        pub mod impulse;
        #[path = "../rocking/ion_blast.rs"]
        pub mod ion_blast;
    }

    pub mod attach_effect {
        pub mod stats_state;
        pub mod update_state;
    }

    pub mod entity_store;
    pub mod wave_state;

    pub mod world {
        pub mod ares_prism_forwarding_state;
        pub mod building_missions_state;
        pub mod construction_state;
        pub mod crash_state;
        pub mod foot_patrol_state;
        pub mod frame_channel;
        pub mod gap_generator_state;
        pub mod lifecycle_state;
        pub mod move_sound_state;
        pub mod mover_facts_state;
        pub mod passive_scan_state;
        #[cfg(feature = "unit-ai-split")]
        pub mod per_cell_profile;
        pub mod playfield_membership_state;
        pub mod selection_voice_state;
        pub mod sinking_state;
        pub mod sound_target;
        pub mod substrate_state;
        pub mod turret_rotate_state;
        pub mod unit_post_state;
        pub mod world_orders_state;
        pub mod world_spawn_state;
        pub mod world_state;

        pub use sound_target::TriggerSoundTarget;
        pub use vera20k_sim_command::sim::world::network_queue;
        pub use vera20k_sim_command::sim::world::{
            NetworkInterruption, NetworkQueueContext, NetworkQueueError, NetworkQueuePass,
            NetworkQueues,
        };
    }
}
