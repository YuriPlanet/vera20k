//! Input owner (F12): tactical/menu input dispatch, hotkeys, context orders,
//! command scheduling, camera, cursor, entity picking, sidebar gadget input,
//! in-game options input, tooltips, and messages.

#[cfg(any(target_os = "android", test))]
pub mod android_back;
#[cfg(any(target_os = "android", test))]
pub mod android_mouse;
#[cfg(any(target_os = "android", test))]
pub mod android_stylus;
pub(crate) mod autoload;
pub(crate) mod smart_command;
pub(crate) mod build_repeat;
pub(crate) mod camera;
pub(crate) mod chat;
pub(crate) mod commands;
pub(crate) mod coop_score;
pub(crate) mod context_order;
pub(crate) mod cursor;
pub(crate) mod hardware_cursor;
pub(crate) mod connection;
pub(crate) mod dialog_page;
pub(crate) mod diplomacy;
pub(crate) mod briefing_diplomacy;
pub(crate) mod restate;
pub(crate) mod dispatch;
pub(crate) mod entity_pick;
pub(crate) mod auto_repair;
pub(crate) mod ferry;
pub(crate) mod guard_zone;
pub(crate) mod primary_rotation;
pub(crate) mod formation_line;
pub(crate) mod formation_lock;
pub(crate) mod chrome_input;
pub(crate) mod layout_edit;
pub(crate) use vera20k_app_leaf::app::input::hotkeys;
pub(crate) mod ime;
pub(crate) mod in_game_options;
pub(crate) mod messages;
pub(crate) mod pause_menu;
pub(crate) mod per_factory;
pub(crate) mod planning_mode;
pub(crate) mod precedence;
pub(crate) mod radar;
pub(crate) use vera20k_app_leaf::app::input::sidebar_eva;
pub(crate) mod state;
pub(crate) mod superweapon_cameo;
pub(crate) mod taunt;
pub(crate) mod beacon;
pub(crate) mod power_mode;
pub(crate) mod tooltips;
pub(crate) mod transport_orders;

pub(crate) mod abort;
pub(crate) mod ares_cursor;
pub(crate) mod surrender;
#[cfg(all(test, tests_app_input_a_c))]
mod bridge_click_tests;

pub(crate) mod sound;

pub(crate) mod keyboard;
#[cfg(target_os = "macos")]
pub(crate) use vera20k_app_leaf::app::input::mac_pointer;
pub(crate) mod multiplayer_setup;
pub(crate) mod campaign_input;
pub(crate) mod touch;
