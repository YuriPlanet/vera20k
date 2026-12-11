// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! VERA20k client online and navigation layer (`vera20k-app-online`): online
//! shell owners, online shell renderers, shell slide transitions, quit
//! cascade, LAN lobby, network setup, WOL pages, cooperative round
//! continuation, and authored campaign stage result handling.
//!
//! Sits strictly above `vera20k-app-frontend`, `vera20k-app-services`,
//! `vera20k-app-menus`, `vera20k-app-presentation`, `vera20k-app-input`,
//! `vera20k-app-match`, and `vera20k-app-leaf` (`render`/`ui`/`audio`/`i18n`
//! and the engine crates up to `vera20k-sim` and `vera20k-net`), and strictly
//! below the root `Entry` shell (`vera20k`).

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

// Lower crates at the exact `crate::...` paths online-layer modules expect.
use vera20k_audio::audio;
#[cfg(any(test, feature = "test-support"))]
use vera20k_headless::headless_scenario;
use vera20k_i18n::i18n;
use vera20k_map::{map, rules, skirmish_modes};
use vera20k_net::net;
use vera20k_render::render;
use vera20k_rules::assets;
#[cfg(any(test, feature = "test-support"))]
use vera20k_rules::test_fixture;
use vera20k_sim::sim;
use vera20k_skirmish_launch::skirmish_launch;
use vera20k_ui::ui;
use vera20k_util::util;

#[path = ".."]
pub mod app {
    // Lower client layers re-exported at their exact `crate::app::...` paths.
    pub use vera20k_app_leaf::app::{
        PlatformState, app_bundle, audio_runtime, config, diagnostics, external_launch,
        map_library, map_picture, maps, mod_files, mods, movie_playback, process_assets,
        process_exit, process_random, recent_replays, renderer_state, restart, rmg_prep,
        saved_games_page, scenario_catalog, shell_route, shell_rules, startup, state, strings,
        types, ui_sound, web_link, worker,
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

    pub use vera20k_app_match::app::{match_audio, match_bootstrap, match_diagnostics, match_protocol};
    pub use vera20k_app_services::app::{lan_service, services_protocol, spawn_room};
    pub use vera20k_app_presentation::app::{presentation, window_ui_surface};
    pub use vera20k_app_menus::app::shell_saved_games;
    pub use vera20k_app_frontend::app::{
        campaign_victory_plan, loading, new_mod, persistence, shell_campaign, shell_load_saved_game,
        shell_main_menu, shell_maps, shell_menu, shell_mods, shell_movies_credits,
        shell_random_map, shell_saved_seeds, shell_skirmish, shell_skirmish_setups,
        shell_skirmish_team_menus,
    };
    #[cfg(any(
        windows,
        target_os = "macos",
        target_os = "linux",
        target_os = "android"
    ))]
    pub use vera20k_app_frontend::app::shell_mod_import;
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub use vera20k_app_frontend::app::updater;

    pub mod frontend {
        pub use vera20k_app_frontend::app::frontend::*;
        pub use vera20k_app_services::app::frontend::cncnet_spawn;

        pub mod online_owners;
        pub mod online_shell_render;
        pub mod quit_cascade;
        pub mod shell_transition;
        pub mod wol_welcome_render;
    }

    pub mod input {
        pub use vera20k_app_menus::app::input::*;

        pub mod coop_score;
        pub mod multiplayer_setup;
    }

    pub mod match_runtime {
        pub use vera20k_app_menus::app::match_runtime::*;

        pub mod stage_result;
    }

    pub mod cooperative_round;
    pub mod shell_lan;
    pub mod shell_network_setup;
    pub mod shell_wol;
}
