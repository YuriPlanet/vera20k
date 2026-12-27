pub use crate::map::entities::EntityCategory;
pub use crate::map::resolved_terrain::ResolvedTerrainGrid;
pub use crate::rules::locomotor_type::{LocomotorKind, MovementZone};
pub use crate::rules::ruleset::RuleSet;
pub use crate::sim::combat::TargetKind;
pub use crate::sim::combat::fire_error::FireError;
pub use crate::sim::game_entity::GameEntity;
pub use crate::sim::mission::{MissionId, MissionType};
pub use crate::sim::movement::locomotor::MovementLayer;
pub use crate::sim::vision;
pub use crate::sim::world::*;

#[cfg(all(test, tests_sim_headless_world))]
mod ai_captured_building_sale_tests;
#[cfg(all(test, tests_sim_headless_world))]
mod bounce_cliff_tests;
#[cfg(all(test, tests_sim_headless_world))]
mod bridge_concrete_damage_tests;
#[cfg(all(test, tests_sim_headless_world))]
mod bridge_fv_pursuit_tests;
#[cfg(all(test, tests_sim_headless_world))]
mod bridge_middle_publication_tests;
#[cfg(all(test, tests_sim_headless_world))]
mod bridge_moving_collapse_tests;
#[cfg(all(test, tests_sim_headless_world))]
mod bridge_pavement_publication_tests;
#[cfg(all(test, tests_sim_headless_world))]
pub(crate) use crate::headless_scenario::bridge_test_evidence;
#[cfg(all(test, tests_sim_headless_world))]
mod bridge_wood_damage_tests;
#[cfg(all(test, tests_sim_headless_world))]
mod bridge_wood_occupant_tests;
#[cfg(all(test, tests_sim_headless_world))]
mod dropship_option_retail_tests;
#[cfg(all(test, tests_sim_headless_world))]
mod ice_tests;
#[cfg(all(test, tests_sim_headless_world))]
mod jumpjet_cruise_retail_tests;
#[cfg(all(test, tests_sim_headless_world))]
pub(super) mod jumpjet_infantry_tests;
#[cfg(all(test, tests_sim_headless_world))]
mod jumpjet_playfield_retail_tests;
#[cfg(all(test, tests_sim_headless_world))]
mod move_sound_tests;
#[cfg(all(test, tests_sim_headless_world))]
mod ore_spread_oracle_tests;
#[cfg(all(test, tests_sim_headless_world))]
mod phobos_limbo_load_tests;
#[cfg(all(test, tests_sim_headless_world))]
mod rocket_flight_retail_tests;
#[cfg(all(test, tests_sim_headless_world))]
mod sight_cadence_tests;
#[cfg(all(test, tests_sim_headless_world))]
mod techno_ai;
#[cfg(all(test, tests_sim_headless_world))]
mod techno_ai_selfheal_tests;
#[cfg(all(test, tests_sim_headless_world))]
mod tree_cell_owner_tests;
#[cfg(all(test, tests_sim_headless_world))]
mod voxel_water_expiry_tests;
#[cfg(all(test, tests_sim_headless_world))]
mod wall_entry_tests;
