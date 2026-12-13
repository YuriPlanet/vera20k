//! Match runtime owner (F12): the per-frame simulation advance transaction,
//! the local frame pacer, and the scenario exit cascade.

pub(crate) use vera20k_app_match::app::match_runtime::audio_pump::movie_owns_the_audio_pump;
pub(crate) use vera20k_app_match::app::match_runtime::{
    beacons, deferred_effects, hud_message, narrative_sync, network_match, network_quality,
    scenario_exit, scenario_pause, session, sim_host, sim_tick, sound_dispatch, startup,
    tactical_queries,
};

// Autoplay fork's own session wrapper and EVA producer stay local: only the
// policy chain owns them, so no shell crate needs to see them.
pub(crate) mod autoplay_session;
pub(crate) mod eva_producers;
mod frame_effects;
pub(crate) mod narrative_driver;
pub(crate) use vera20k_app_menus::app::match_runtime::network_failure;
pub(crate) mod network_match_driver;
pub(crate) use vera20k_app_leaf::app::match_runtime::{frame_pacer, redraw_gate};
pub(crate) mod sim_tick_driver;
pub(crate) mod state;
pub(crate) use vera20k_app_input::app::match_runtime::{super_selection, watching};

pub(crate) mod restore;
pub(crate) use vera20k_app_online::app::match_runtime::stage_result;

#[cfg(feature = "telemetry-dashboard")]
pub use vera20k_app_leaf::app::match_runtime::telemetry;

#[cfg(all(test, tests_app_match_host))]
#[path = "selection_voice_tests.rs"]
mod selection_voice_tests;

#[cfg(all(test, tests_app_match_host))]
#[path = "sound_boundary_tests.rs"]
mod sound_boundary_tests;

#[cfg(all(test, tests_app_match_host))]
#[path = "building_death_sound_tests.rs"]
mod building_death_sound_tests;
