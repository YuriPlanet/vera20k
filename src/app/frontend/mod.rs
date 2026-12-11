//! Front-end owner (F12): launch boundary, map listing, skirmish
//! session/settings, every shell render surface, quit cascade, startup
//! options/splash, and shell slide transitions.

pub(crate) mod campaign_shell_render;
pub(crate) use vera20k_app_services::app::frontend::cncnet_spawn;
pub(crate) mod campaign_score_shell_render;
pub(crate) mod frontend_owners;
pub mod launch;
pub(crate) mod load_saved_game_render;
pub(crate) mod main_menu_shell_render;
pub(crate) mod menu_page_render;
pub(crate) mod mods_render;
pub(crate) mod movies_credits_render;
pub(crate) mod preview_zoom;
pub(crate) mod quit_cascade;
pub(crate) mod score_shell_render;
pub(crate) mod shell_chrome;
pub(crate) mod shell_cursor;
pub(crate) mod shell_transition;
pub(crate) mod skirmish;
pub(crate) mod skirmish_shell_render;
pub(crate) mod state;
pub(crate) mod status_screen;
pub(crate) mod wol_welcome_render;
pub use vera20k_app_leaf::app::frontend::startup_options;
pub(crate) use vera20k_app_leaf::app::frontend::{
    credits_roll, fullscreen_movie, movies_page, shell_art, shell_layout, shell_pass,
    skirmish_session, startup_splash,
};
