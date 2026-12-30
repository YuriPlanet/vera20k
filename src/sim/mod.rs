//! Deterministic game state, object lifecycle and ordered simulation systems.
//!
//! Positions commonly use fixed-point arithmetic. Mechanisms whose native
//! semantics require floating point retain their documented numeric behavior
//! (for example `bounce` and `voxel_anim`); deterministic behavior depends on
//! preserving each mechanism's operations, widths and RNG order.
//!
//! RuleSet supplies authored rules/art data. Native hardcoded rules and
//! constants carry evidence near their implementation; see AGENTS.md.
//!
//! ## Key types
//! - `world::Simulation` owns mutable gameplay state and object lifecycle.
//! - `runtime::SimRuntime` binds that state to match rules and map resources.
//! - `game_entity::GameEntity` holds one techno's components and runtime state.
//! - Systems include movement, combat, harvesting, production and pathfinding.
//!
//! ## Dependency rules
//! - sim/ may depend on rules/, map/ and util/.
//! - sim/ never depends on render/, ui/, audio/ or net/.
//! - Commands enter and outputs leave through simulation APIs; presentation
//!   consumes state without becoming a gameplay authority.

// --- Core types: entity storage, components, commands, RNG, interning ---
pub(crate) mod abduction; // Ares Abductor= weapons (conductAbduction 10054A80)
pub(crate) mod ai_base_building;
pub(crate) mod ai_base_defense;
pub mod ai_tower_caps; // VERA AI TowerCaps= base defenses held to the threat seen
pub(crate) mod ai_base_site;
pub(crate) mod ai_ore_sites; // VERA AI RefineryAtOre= refinery sites
pub(crate) mod ai_tech_sites; // VERA AI TechSiting=/TechWalls= tech building sites
pub mod ammo;
pub mod anim_class;
#[cfg(any(test, feature = "test-support"))]
pub mod arena_fixture;
#[cfg(any(test, feature = "test-support"))]
pub use vera20k_sim_world::sim::bridge_hierarchy_fixture;
pub(crate) mod ares_degrade; // Ares low-power degrading (DamageDelay 100247A0)
pub(crate) mod ares_firestorm; // Ares firestorm walls (UpdateFirewall 10013280)
pub(crate) mod ares_garrison; // Ares urban combat and raidable garrisons
pub(crate) mod ares_make_stuff_up; // Ares CanMakeStuffUp (100677B0, 100680F0)
pub(crate) mod ares_rubble; // Ares advanced rubble (SwitchRubble 1000F2B0)
pub(crate) mod ares_tiberium; // Ares tiberium damage and heal (10049280, 10014BA0)
pub(crate) mod ares_tiberium_storage; // Ares refinery storage (GiveTiberium 10024290)
pub(crate) mod ares_toggle_power; // Ares computer power balancing (100228A0)
pub(crate) mod ares_transports; // Ares InitialPayload (10043C10), Hospital eviction (10012920)
pub(crate) mod ares_tunnel; // Ares building tunnels (TunnelTypes.cpp, 100097D0)
pub(crate) mod ares_veterancy; // Ares UpdateVeterancy 10046AF0 and academies
#[cfg(any(test, feature = "test-support"))]
pub use vera20k_sim_base::sim::health_ratio_fixture;
pub use vera20k_sim_base::sim::warhead_anim;
pub use vera20k_sim_base::sim::{
    StageClass, ai_buildable, ai_observation, base_plan, dirty_cells, door, game_options, intern,
    ion_blast_ripple, live_read_check_enabled, parallel, rng, timer, type_handle_table,
};
pub(crate) use vera20k_sim_base::sim::{
    cell_map, estimated_health, object_fall, sim_geo, stage,
};
pub(crate) use vera20k_sim_storage::sim::touch_log;
pub use vera20k_sim_storage::sim::{paged_index, touch_log::Touched};

pub mod attach_effect;
pub(crate) mod base_plan_generation;
pub mod bomb;
pub mod bounty;
pub mod build_site;
pub mod building_art;
pub use vera20k_sim_world::sim::building_construction;
#[cfg(test)] // shared by test groups
pub(crate) mod building_construction_tests;
pub(crate) mod building_entry;
pub(crate) mod building_power;
pub(crate) mod building_upgrades;
pub(crate) mod c4_plant;
pub mod campaign_carry_over; // the record 0x008A38E0 one campaign mission hands to the next start
pub mod capture_manager;
pub mod cheats;
pub mod cloak_disguise;
pub use vera20k_sim_command::sim::command;
pub use vera20k_sim_command::sim::command_queue;
pub use vera20k_sim_world::sim::components;
pub mod control_authority;
pub(crate) mod conversion_health;
pub mod crates; // scenario-start crate placement (Post_Map_Init step 3)
pub mod credit_income; // oil-derrick ProduceCash + Floating Disc money drain (object-loop money)
pub(crate) mod crew_survival; // building SpawnSurvivors and vehicle crew escape
#[cfg(feature = "debug-tools")]
pub mod debug_event_log;
pub mod economy; // per-house wallet/storage/statistics value-type (production+economy substrate)
pub use vera20k_sim_world::sim::entity_store;
#[cfg(all(test, tests_sim_c_g))]
mod entity_store_world_tests;
pub(crate) mod factory_owners;
pub(crate) mod flashing;
pub mod frame_profile;
pub mod game_entity;
// `headless_scenario`, `replay`, and `snapshot` live above `vera20k-sim` in `vera20k-sim-snapshot`.
pub(crate) mod house_threat;
pub(crate) mod hunter_seeker;
pub(crate) mod kamikaze; // missiles out of their launcher's control (0x00ABC5F8)
pub mod light_sources;
pub(crate) mod limpet; // Tiberian Sun limpets (Firestorm 2.0 Fire_At 0x006301A0)
pub mod locomotor_lift; // the Magnetron's IsLocomotor= lift (ImbueLocomotor 0x00710000)
pub mod multiplayer_checksum;
pub mod native_identity;
pub(crate) mod powered_by; // Ares PoweredBy= power sources (PoweredUnitClass 1006A6F0)
pub mod powered_unit; // Robot Tanks offline without a PowersUnit= building (Deactivate 0x0070FC90)
pub(crate) mod radar_jammer; // Ares RadarJamRadius= jammers (JammerClass 10068500)
pub(crate) mod reverse_engineering; // Ares grinder reverse engineering (10022360)
pub mod scenario_bootstrap;
pub mod scenario_post_map;
pub mod scenario_services;
pub mod scenario_session; // app->sim launch descriptor (per-match seed pipeline)
pub mod score;
pub(crate) mod secret_lab;
pub mod sensor_lifecycle;
pub(crate) mod side_records;
pub mod spy_infiltration; // BuildingClass::Infiltrate (a spy's effects on the building it enters)
#[cfg(feature = "telemetry")]
pub mod telemetry;
pub mod temporal;
pub mod tesla_charging;
#[cfg(any(test, feature = "test-support"))] // the crates above
pub mod test_hooks;
pub(crate) mod vehicle_theft;

// --- Pure read-only deterministic engine-data services (gamemd-exact lookup tables) ---

// --- Subsystem folders (multi-file subsystems with internal mod.rs) ---
pub use vera20k_sim_world::sim::bounce;
pub mod combat; // targeting, weapons, AOE, fire gates, damage resolution
pub mod miner; // harvester state machine, dock sequences, ore delivery
pub mod production; // build queue, placement, economy, tech tree, selling
pub mod voxel_anim;
pub mod world; // Simulation orchestrator, command dispatch, spawn, hash

// --- Mission scheduler substrate + radio contact RPC vocabulary ---
pub mod mission; // MissionType, MissionTimer, MissionControl (INI table)
pub(crate) mod ra2_all02_diagnostic; // -ra2-only ALL02S owner/count trace -> logs/ra2.log
pub mod radio; // RadioMessage / RadioResponse / RadioPayload

// --- Movement: ground pathing, speed ramping, cell transitions,
//     special locomotors, drive tracks, turret rotation ---
pub mod movement;
pub use vera20k_sim_pathfinding::sim::pathfinding; // A* search, zone connectivity, terrain speed, path smoothing
pub use vera20k_sim_world::sim::projectile; // serialized BulletClass-style flight state and detonation handoff
#[cfg(all(test, tests_sim_p_s))]
mod projectile_world_tests;
pub mod psychic_detection;
pub mod wave; // serialized WaveClass-style display registrations and lifetime

// --- Docking: repair depots and airfield landing pads ---
pub mod docking;

// --- Aircraft mission state machines (attack runs, guard, RTB, idle) ---
pub mod aircraft;

// --- Vision, fog of war, power ---
pub mod house_eva; // HouseClass::Update EVA advice timers (funds nag, low power)
#[path = "power_system_world.rs"]
pub mod power_system;
#[cfg(all(test, tests_sim_p_s))]
mod power_system_world_tests;
pub mod superweapon;
pub use vera20k_sim_world::sim::vision;
#[cfg(all(test, tests_sim_t_z))]
#[path = "vision/cell_reveal_world_tests.rs"]
mod vision_cell_reveal_world_tests;
#[cfg(any(test, feature = "test-support"))]
pub mod vision_fixtures;
#[cfg(all(test, tests_sim_t_z))]
#[path = "vision/tracked_cells_tests.rs"]
mod vision_tracked_cells_tests;
#[cfg(all(test, tests_sim_t_z))]
#[path = "vision/vision_world_tests.rs"]
mod vision_world_tests;

// --- Animation, building overlays, bridge state ---
pub mod animation;
pub use vera20k_sim_bridge::sim::{bridge_specs, bridge_state, overlay_grid};

// --- Infantry deploy-fire state machine ---
pub mod deploy;
pub mod gate_runtime;
pub mod infantry;
pub(crate) mod mcv_deploy;
pub(crate) mod unit_simple_deploy;
pub(crate) mod visceroid; // UnitClass::UpdateVisceroid

// --- Persistent cell occupancy ---
pub mod cell_kernel;
#[path = "cell_rect_world.rs"]
pub mod cell_rect;
#[cfg(all(test, tests_sim_c_g))]
mod cell_rect_world_tests;
#[path = "find_nearby_cell_world.rs"]
pub mod find_nearby_cell;
#[cfg(all(test, tests_sim_c_g))]
mod find_nearby_cell_world_tests;
#[path = "occupancy_world.rs"]
pub mod occupancy;
#[cfg(all(test, tests_sim_h_o))]
mod occupancy_world_tests;

// --- Map/cell substrate (read-only services over the canonical cell store) ---
pub use vera20k_sim_world::sim::map; // bridge topology service (first member of the map/cell-substrate workstream)

// --- Mutable per-cell overlay state (ore density, wall damage, bridge frames) ---
pub mod cell_neighbors;
pub(crate) mod overlay_mark_host; // the live Simulation's host of OverlayClass::Mark

// --- Mutable per-cell smudge state (craters, scorches, pre-placed map decals) ---
pub use vera20k_sim_world::sim::smudge_grid;

// --- Per-cell radiation field (sites, spread/decay; damage applied by combat) ---
pub use vera20k_sim_radiation::sim::radiation;

// --- Phobos DigitalDisplay: read-only numeric projections ---
pub mod digital_display;
// Tiberian Sun dropship loadout: scenario keys, House loadouts, delivery.
pub mod dropship_loadout;
// --- Phobos Shields: per-object shield points, absorption and recovery ---
pub mod shield;

// --- Passengers, transport, slaves ---
pub(crate) mod auto_death;
pub mod parity_digest;
pub mod passenger;
pub(crate) mod passenger_deletion;
pub(crate) mod slave_deposit;
pub mod slave_manager;
pub mod spawn_manager;
pub mod transport_unload;

// --- Economy, map resources ---
pub mod ore_growth;
pub(crate) mod ore_twinkle;
pub mod radar;
pub mod rocking;
pub(crate) mod terrain_fire; // Ares terrain fire (Catch_Fire 0x71C5B0, 1004F530)
pub mod terrain_object;
pub mod terrain_spawn;
pub mod veinhole; // Phobos Veinholes & Weeds: TS monster growth, shrink, attack anim
pub mod tiberium;
mod tiberium_germinate;

// --- Per-match settings, per-player state ---
pub mod house_diplomacy; // ally graph: install, MakeAlly/MakeEnemy, Computer_Paranoid
pub mod house_state;
pub(crate) mod house_strategy;
pub mod house_tracking;
pub mod houses;
pub mod self_heal; // Phobos GainedSelfHeal shared house counts

// --- Trigger runtime (map trigger evaluation during gameplay) ---
pub mod teams; // what the world may ask of its teams
pub mod trigger_runtime;
// Wasm extension modules: pure state, ABI data types, and runtime hook slots
// (RFC 0001). The Wasm execution runtime lives above `vera20k-sim` in `vera20k-sim-ext`.
pub mod ext_state;
pub(crate) use ext_state as ext_modules;

// --- AI, replay, debug ---
pub mod ai_build_need;
#[cfg(any(test, feature = "test-support"))] // the team scripts' tests above
pub use vera20k_sim_world::sim::ai_team_oracle_fixture;
pub mod ai_unit_choice;
pub use vera20k_sim_base::sim::commander_state;
pub mod commander_bridge;
pub mod computer_inputs;
pub mod drivers;
pub(crate) mod naval_base_placement;
pub mod runtime;
pub mod skirmish_cheats;

// These unit tests build their own Simulation with private state. Use the same
// player as sim-snapshot without introducing a dependency back to that crate.
#[cfg(all(
    test,
    any(
        tests_sim_p_s,
        tests_sim_production,
        tests_sim_trigger,
        tests_sim_world_p_s
    )
))]
pub mod replay {
    mod player;
    pub use player::*;

    /// Only sim-snapshot reads a CnCNet client's recording, so here the
    /// player never holds one.
    mod recording {
        use crate::sim::runtime::SimRuntime;
        use crate::sim::world::{FrameEffects, SimFrameOutput};

        #[derive(Clone)]
        pub enum RecordingPlayback {}

        #[derive(serde::Serialize)]
        pub enum RecordingRun {}

        impl RecordingPlayback {
            pub fn run(&self) -> &RecordingRun {
                match *self {}
            }
            pub fn frames(&self) -> usize {
                match *self {}
            }
            pub fn storage(&self) -> usize {
                match *self {}
            }
            pub fn advance(
                &mut self,
                _: &mut SimRuntime,
                _: &mut FrameEffects<'_>,
            ) -> anyhow::Result<Option<SimFrameOutput>> {
                match *self {}
            }
        }
    }
}

// --- Snapshot restoration seams (outer GameSnapshot envelope lives in vera20k-sim-snapshot) ---
pub mod snapshot_restore;
#[cfg(test)] // shared by test groups
mod snapshot_test_shim;
#[cfg(test)]
pub(crate) use snapshot_test_shim::snapshot_shim as snapshot;

// --- Particle systems (visual + damage particle effects: smoke, gas, fire) ---
pub mod particles;

#[cfg(all(
    test,
    any(
        tests_sim_c_g,
        tests_sim_h_o,
        tests_sim_world_techno,
        tests_sim_world_t_z
    )
))]
#[path = "deploy_tests.rs"]
mod deploy_tests;

pub(crate) mod airstrike;
