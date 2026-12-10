pub use crate::rules::ruleset::RuleSet;
pub use crate::rules::terrain_rules::LandType;
pub use crate::sim::anim_class::AnimWorldCoord;
pub use crate::sim::combat::*;
pub use crate::sim::intern::InternedId;
pub use crate::sim::movement::ground_pose::position_world_coord;
pub use crate::sim::world::Simulation;

#[cfg(all(test, tests_sim_headless_retail))]
mod bridge_live_chain_tests;
#[cfg(all(test, tests_sim_headless_retail))]
mod destruction_effects_tests;
#[cfg(all(test, tests_sim_headless_retail))]
mod open_topped_fire_tests;
