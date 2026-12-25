//! Front-end owner (F12): launch boundary, map listing, skirmish
//! session/settings, every shell render surface, quit cascade, startup
//! options/splash, and shell slide transitions.

pub(crate) use vera20k_app_services::app::frontend::spawn_ini;
pub mod launch;
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
pub(crate) mod desktop_options;
pub(crate) use vera20k_app_online::app::frontend::{
    online_owners, online_shell_render, quit_cascade, shell_transition, wol_welcome_render,
};
pub(crate) mod state;
pub(crate) use vera20k_app_frontend::app::frontend::{
    campaign_score_shell_render, campaign_shell_render, frontend_owners, load_saved_game_render,
    main_menu_shell_render, menu_page_render, mods_render, movies_credits_render,
    play_profiles_render, preview_zoom,
    score_shell_render, shell_chrome, shell_cursor, skirmish, skirmish_shell_render, status_screen,
};
pub use vera20k_app_leaf::app::frontend::startup_options;
pub(crate) use vera20k_app_leaf::app::frontend::{
    credits_roll, fullscreen_movie, movies_page, shell_art, shell_layout, shell_pass,
    skirmish_session, startup_splash,
};
