pub use crate::sim::ext_modules::*;

#[cfg(all(test, tests_sim_ext_modules))]
#[path = "ext_modules_action_tests.rs"]
mod action_tests;
#[cfg(all(test, tests_sim_ext_modules))]
#[path = "ext_modules_bot_tests.rs"]
mod bot_tests;
#[cfg(all(test, tests_sim_ext_modules))]
#[path = "ext_modules_bridge_tests.rs"]
mod bridge_tests;
#[cfg(all(test, tests_sim_ext_modules))]
#[path = "ext_modules_claim_tests.rs"]
mod claim_tests;
#[cfg(all(test, tests_sim_ext_modules))]
#[path = "ext_modules_combat_api_tests.rs"]
mod combat_api_tests;
#[cfg(all(test, tests_sim_ext_modules))]
#[path = "ext_modules_control_tests.rs"]
mod control_tests;
#[cfg(all(test, tests_sim_ext_modules))]
#[path = "copilot_host_tests.rs"]
mod copilot_host_tests;
#[cfg(all(test, tests_sim_ext_modules))]
#[path = "ext_modules_death_tests.rs"]
mod death_tests;
#[cfg(all(test, tests_sim_ext_modules))]
#[path = "ext_modules_decide_tests.rs"]
mod decide_tests;
#[cfg(all(test, tests_sim_ext_modules))]
#[path = "ext_modules_drive_tests.rs"]
mod drive_tests;
#[cfg(all(test, tests_sim_ext_modules))]
#[path = "ext_modules_event_tests.rs"]
mod event_tests;
#[cfg(all(test, tests_sim_ext_modules))]
#[path = "ext_modules_flight_tests.rs"]
mod flight_tests;
#[cfg(all(test, tests_sim_ext_modules))]
#[path = "ext_modules_ini_register_tests.rs"]
mod ini_register_tests;
#[cfg(all(test, tests_sim_ext_modules))]
#[path = "ext_modules_ini_trigger_tests.rs"]
mod ini_trigger_tests;
#[cfg(all(test, tests_sim_ext_modules))]
#[path = "ext_modules_message_tests.rs"]
mod message_tests;
#[cfg(all(test, tests_sim_ext_modules))]
#[path = "ext_modules_movement_tests.rs"]
mod movement_tests;
#[cfg(all(test, tests_sim_ext_modules))]
#[path = "ext_modules_on_map_tests.rs"]
mod on_map_tests;
#[cfg(all(test, tests_sim_ext_modules))]
#[path = "ext_modules_order_tests.rs"]
mod order_tests;
#[cfg(all(test, tests_sim_ext_modules))]
#[path = "ext_modules_production_tests.rs"]
mod production_tests;
#[cfg(all(test, tests_sim_ext_modules))]
#[path = "ext_modules_random_tests.rs"]
mod random_tests;
#[cfg(all(test, tests_sim_ext_modules))]
#[path = "skylyn_scale_tests.rs"]
mod skylyn_scale_tests;
#[cfg(all(test, tests_sim_ext_modules))]
#[path = "ext_modules_tests.rs"]
pub(super) mod tests;
#[cfg(all(test, tests_sim_ext_modules))]
#[path = "ext_modules_trigger_tests.rs"]
mod trigger_tests;
#[cfg(all(test, tests_sim_ext_modules))]
#[path = "ext_modules_unit_ai_tests.rs"]
mod unit_ai_tests;
#[cfg(all(test, tests_sim_ext_modules))]
#[path = "ext_modules_waypoint_tests.rs"]
mod waypoint_tests;
