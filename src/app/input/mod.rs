//! Input owner (F12): tactical/menu input dispatch, hotkeys, context orders,
//! command scheduling, camera, cursor, entity picking, sidebar gadget input,
//! in-game options input, tooltips, and messages.
//!
//! `Layer::Messages` and `Layer::Input` modules live in `vera20k-app-input`
//! and are re-exported here; `Presentation`, `Menus`, `Pages` and `Entry`
//! input modules stay in the root crate until their layers extract.

#[cfg(target_os = "android")]
pub use vera20k_app_input::app::input::{android_back, android_mouse, android_stylus};
#[cfg(any(
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
pub(crate) use vera20k_app_input::app::input::touch;

pub(crate) use vera20k_app_input::app::input::{
    ares_cursor, auto_repair, beacon, build_repeat, camera, campaign_input, chat, commands,
    context_order, cursor, dispatch, entity_pick, ferry, guard_zone, hardware_cursor, messages,
    per_factory, planning_mode, power_mode, primary_rotation, radar, smart_command, state, taunt,
};
pub(crate) use vera20k_app_leaf::app::input::{hotkeys, sidebar_eva};

// Presentation-layer input modules (re-exported from `vera20k-app-presentation`)
pub(crate) use vera20k_app_presentation::app::input::{
    chrome_input, layout_edit, superweapon_cameo, tooltips,
};

// Menus-layer input modules
pub(crate) mod abort;
pub(crate) mod briefing_diplomacy;
pub(crate) mod connection;
pub(crate) mod dialog_page;
pub(crate) mod diplomacy;
pub(crate) mod in_game_options;
pub(crate) mod in_game_shell_layout;
pub(crate) mod keyboard;
pub(crate) mod menus_state;
pub(crate) mod pause_menu;
pub(crate) mod restate;
pub(crate) mod sound;
pub(crate) mod surrender;

// Pages-layer input modules
pub(crate) mod coop_score;
pub(crate) mod multiplayer_setup;

// Entry-layer input modules
pub(crate) mod ime;
pub(crate) mod precedence;

// Host integration tests combining `vera20k-app-input` with root `presentation` / `persistence`
#[cfg(all(test, tests_app_input_a_c))]
mod bridge_click_tests;

#[cfg(all(test, tests_app_input_a_c))]
#[path = "dispatch/control_group_tests.rs"]
mod control_group_tests;

#[cfg(all(test, tests_app_input_d_z))]
#[path = "entity_pick_presentation_tests.rs"]
mod entity_pick_presentation_tests;

#[cfg(all(test, tests_app_input_d_z))]
mod local_owner_tests;

#[cfg(all(test, tests_app_input_d_z))]
#[path = "ready_building_placement_tests.rs"]
mod ready_building_placement_tests;
