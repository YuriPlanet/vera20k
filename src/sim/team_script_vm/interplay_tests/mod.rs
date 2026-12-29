//! The world's systems with live teams: tests that moved here from the core
//! because they need the team scripts, which the core reaches only through
//! their driver. Each attaches the scripts (`team_script_vm::attach`) to the
//! world it builds or loads.

mod aircraft_leave_map_tests;
mod aircraft_patrol_mission_tests;
mod automatic_deploy_oracle_tests;
mod base_defense_response_oracle_tests;
mod base_defense_response_tests;
mod building_entry_tests;
mod building_sale_trigger_tests;
mod c4_plant_tests;
mod capture_manager_tests;
mod civilian_evacuation_tests;
mod combat_aoe_tests;
mod damage_response_tests;
mod fire_once_tests;
mod firesale_retail_tests;
mod foot_path_tests;
mod foot_path_threat_integration_tests;
mod grinder_tests;
mod ground_strike_tests;
mod headless_scenario_tests;
mod idle_animation_tests;
mod infantry_scatter_tests;
mod locomotor_lift_tests;
mod object_entry_tests;
mod packed_cell_tests;
mod passenger_entry_tests;
mod passenger_escape_oracle_tests;
mod per_cell_exit_tests;
mod playfield_membership_tests;
mod recorded_stuck_vehicle_tests;
mod result_tests;
mod scenario_actions_tests;
mod scout_houses_tests;
mod scout_tests;
mod slave_manager_reentrancy_tests;
mod snapshot_house_state_tests;
mod snapshot_references_tests;
mod spy_waypoint_tests;
mod steady_ai_tests;
mod team_strike_tests;
mod teardown_tests;
#[cfg(feature = "telemetry")]
mod telemetry_tests;
mod trigger_ai_activation_tests;
mod trigger_all_to_hunt_tests;
mod trigger_chrono_reinforcement_tests;
mod trigger_house_directive_tests;
mod trigger_mind_control_tests;
mod trigger_movement_event_tests;
mod trigger_native_tests;
mod trigger_talk_tests;
mod unit_damage_response_tests;
mod unit_entry_tests;
mod unit_repair_seek_tests;
mod world_team_tests;
