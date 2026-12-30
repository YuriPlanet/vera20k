// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! VERA20k client offline frontend layer (`vera20k-app-frontend`): shell chrome
//! and offline page owners, offline shell and loading renderers, main menu,
//! campaign, movies/credits, load saved game, mods and mod import, skirmish,
//! map chooser, saved seeds, random map setup, and updater.
//!
//! Sits strictly above `vera20k-app-menus`, `vera20k-app-presentation`,
//! `vera20k-app-input`, `vera20k-app-match`, and `vera20k-app-leaf` (`render`/
//! `ui`/`audio`/`i18n` and the engine crates up to `vera20k-sim` and
//! `vera20k-net`), and strictly below the online layer and the root `Entry`
//! shell (`Navigation`, `Entry`).

#![cfg_attr(
    all(feature = "test-support", not(test)),
    allow(
        dead_code,
        unused_imports,
        reason = "test-support compiles seams only higher crates' tests call"
    )
)]
#![cfg_attr(
    test_focus,
    allow(
        dead_code,
        unused_imports,
        reason = "a focused test build compiles only its group's tests"
    )
)]

#[cfg(all(target_arch = "wasm32", target_os = "unknown", not(feature = "wasm")))]
compile_error!("browser builds require --features wasm");

// Lower crates at the exact `crate::...` paths frontend-layer modules expect.
use vera20k_audio::audio;
use vera20k_i18n::i18n;
use vera20k_map::{map, rng_continuation, rules, skirmish_modes};
use vera20k_net::net;
use vera20k_render::render;
use vera20k_rules::assets;
#[cfg(any(test, feature = "test-support"))]
use vera20k_rules::test_fixture;
use vera20k_sim::sim;
use vera20k_skirmish_launch::{bot_files, skirmish_launch};
use vera20k_ui::ui;
use vera20k_util::util;

#[path = ".."]
pub mod app {
    // Lower client layers re-exported at their exact `crate::app::...` paths.
    pub use vera20k_app_leaf::app::{
        PlatformState, app_bundle, audio_runtime, config, diagnostics, map_library, map_picture,
        maps, mod_files, mod_library, mods, movie_playback, play_profiles, process_assets,
        process_exit, process_random,
        recent_replays, renderer_state, restart, rmg_prep, saved_games_page, scenario_catalog,
        shell_route, shell_rules, startup, state, strings, types, ui_sound, web_link, worker,
    };
    #[cfg(any(
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"),
        target_os = "android"
    ))]
    pub use vera20k_app_leaf::app::keyboard_shim;
    #[cfg(any(
        windows,
        target_os = "macos",
        target_os = "linux",
        target_os = "android"
    ))]
    pub use vera20k_app_leaf::app::mod_import_picker;

    pub use vera20k_app_match::app::match_bootstrap;
    pub use vera20k_app_menus::app::{input, match_runtime, shell_saved_games};
    pub use vera20k_app_presentation::app::presentation;

    pub mod persistence {
        pub use crate::sim::snapshot::repository::{SaveEntry, SaveRepository};
        pub use vera20k_app_leaf::app::persistence::*;
        pub use vera20k_app_leaf::app::persistence::state::{PersistenceState, PreparedLoadError};
    }

    pub mod frontend {
        pub use vera20k_app_leaf::app::frontend::*;

        pub mod campaign_score_shell_render;
        pub mod campaign_shell_render;
        pub mod frontend_owners;
        pub mod load_saved_game_render;
        pub mod main_menu_shell_render;
        pub mod menu_page_render;
        pub mod mods_render;
        pub mod movies_credits_render;
        pub mod play_profiles_render;
        pub mod preview_zoom;
        pub mod score_shell_render;
        pub mod shell_chrome;
        pub mod shell_cursor;
        pub mod skirmish;
        pub mod skirmish_shell_render;
        pub mod status_screen;
    }

    pub mod loading {
        pub mod campaign_presentation;
        pub mod composition;
        pub mod progress_row;
        pub mod progress_state;
        pub mod render;
    }

    pub mod campaign_victory_plan;
    pub mod new_mod;
    pub mod shell_campaign;
    pub mod shell_get_mods;
    pub mod shell_load_saved_game;
    pub mod shell_main_menu;
    pub mod shell_maps;
    pub mod shell_menu;
    #[cfg(any(
        windows,
        target_os = "macos",
        target_os = "linux",
        target_os = "android"
    ))]
    pub mod shell_mod_import;
    pub mod shell_mix_mods;
    pub mod shell_mods;
    pub mod shell_movies_credits;
    pub mod shell_play_profiles;
    pub mod shell_random_map;
    pub mod shell_saved_seeds;
    pub mod shell_skirmish;
    pub mod shell_skirmish_setups;
    pub mod shell_skirmish_team_menus;
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub mod updater;
}
