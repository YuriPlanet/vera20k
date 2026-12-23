//! Authoritative body rocking: Techno70B280 impulses and70B570 updates.
//!
//! The four retained native binary32 words are the sole simulation state.
//! Keeping tiny nonzero rates matters: native damping can amplify them on the
//! next visit. Quantizing them to I16F16 first loses that gameplay branch.
//! Arithmetic uses the existing deterministic x87 numeric owners, not host
//! floating-point arithmetic. Native controls: unit_rocker_impulse.json and
//! unit_rocking_update.json. Drive/Ship slope state remains locomotor-owned.

pub mod impulse;
pub(crate) mod ion_blast;
pub mod rocking_system;
pub mod self_destruct;

#[cfg(all(test, tests_sim_p_s))]
#[path = "rocking_tests.rs"]
mod rocking_tests;

pub use impulse::{RockerImpulse, apply_rocker_impulse};
pub(crate) use rocking_system::{update, updates};

pub use vera20k_sim_world::sim::rocking::rocking_state::RockingState;
pub(super) use vera20k_sim_world::sim::rocking::rocking_state::{absolute, double};
pub(super) use vera20k_sim_world::sim::rocking::rocking_state::{load, store};
