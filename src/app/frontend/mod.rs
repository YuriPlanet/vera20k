//! Front-end owner (F12): launch boundary, map listing, skirmish
//! session/settings, every shell render surface, quit cascade, startup
//! options/splash, and shell slide transitions.

pub(crate) use vera20k_app_services::app::frontend::cncnet_spawn;
pub mod launch;
pub(crate) mod online_owners;
pub(crate) mod online_shell_render;
pub(crate) mod quit_cascade;
pub(crate) mod shell_transition;
pub(crate) mod state;
pub(crate) mod wol_welcome_render;
pub(crate) use vera20k_app_frontend::app::frontend::{
    campaign_score_shell_render, campaign_shell_render, frontend_owners, load_saved_game_render,
    main_menu_shell_render, menu_page_render, mods_render, movies_credits_render, preview_zoom,
    score_shell_render, shell_chrome, shell_cursor, skirmish, skirmish_shell_render, status_screen,
};
pub use vera20k_app_leaf::app::frontend::startup_options;
pub(crate) use vera20k_app_leaf::app::frontend::{
    credits_roll, fullscreen_movie, movies_page, shell_art, shell_layout, shell_pass,
    skirmish_session, startup_splash,
};
