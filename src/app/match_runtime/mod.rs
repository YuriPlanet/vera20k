//! Match runtime owner (F12): the per-frame simulation advance transaction,
//! the local frame pacer, and the scenario exit cascade.

mod audio_pump;
pub(crate) use audio_pump::movie_owns_the_audio_pump;

pub(crate) mod beacons;
pub(crate) mod deferred_effects;
pub(crate) mod eva_producers;
mod frame_effects;
pub(crate) mod hud_message;
pub(crate) mod narrative_driver;
pub(crate) mod narrative_sync;
pub(crate) mod network_match;
pub(crate) mod network_match_driver;
pub(crate) mod network_quality;
pub(crate) mod network_failure;
pub(crate) use vera20k_app_leaf::app::match_runtime::{frame_pacer, redraw_gate};
pub(crate) mod scenario_exit;
pub(crate) mod scenario_pause;
pub(crate) mod session;
pub(crate) mod sim_host;
pub(crate) mod sim_tick;
pub(crate) mod sim_tick_driver;
pub(crate) mod sound_dispatch;
pub(crate) mod state;
mod super_selection;

pub(crate) mod restore;
pub(crate) mod startup;
pub(crate) mod stage_result;
pub(crate) mod watching;

#[cfg(feature = "telemetry-dashboard")]
pub use vera20k_app_leaf::app::match_runtime::telemetry;
