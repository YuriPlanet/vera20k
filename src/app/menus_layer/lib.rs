// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! VERA20k client menus layer (`vera20k-app-menus`): in-game modal dialogs
//! (pause menu, game controls, sound, diplomacy, mission briefing restate,
//! abort, surrender, connection wait, network failure), shared Keyboard
//! Options dialog, saved-games browser controller, in-game shell layout
//! geometry, and `MatchMenusState`.
//!
//! Sits strictly above `vera20k-app-presentation`, `vera20k-app-input`,
//! `vera20k-app-match`, and `vera20k-app-leaf` (`render`/`ui`/`audio`/`i18n`
//! and the engine crates up to `vera20k-sim` and `vera20k-net`), and strictly
//! below every higher client layer (`Pages`, `Navigation`, `Entry`).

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

// Lower crates at the exact `crate::...` paths menus-layer modules expect.
use vera20k_audio::audio;
use vera20k_i18n::i18n;
use vera20k_map::{map, rules, skirmish_modes};
use vera20k_net::net;
use vera20k_render::render;
#[cfg(any(test, feature = "test-support"))]
use vera20k_rules::test_fixture;
use vera20k_sim::sim;
use vera20k_ui::ui;
use vera20k_util::util;

#[path = ".."]
pub mod app {
    // Lower client layers re-exported at their exact `crate::app::...` paths.
    pub use vera20k_app_leaf::app::{
        PlatformState, audio_runtime, config, diagnostics, frontend, maps, mods, persistence,
        process_assets, renderer_state, saved_games_page, shell_route, shell_rules, state, strings,
        types, ui_sound, web_link,
    };
    #[cfg(any(
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"),
        target_os = "android"
    ))]
    pub use vera20k_app_leaf::app::keyboard_shim;

    pub use vera20k_app_match::app::{match_diagnostics, shell_network_setup};
    pub use vera20k_app_presentation::app::{presentation, ui_modules};

    pub mod match_runtime {
        pub use vera20k_app_input::app::match_runtime::*;

        pub mod network_failure;
    }

    pub mod input {
        pub use vera20k_app_presentation::app::input::*;

        pub mod abort;
        pub mod briefing_diplomacy;
        pub mod connection;
        #[cfg(target_os = "horizon")]
        pub mod controller;
        #[cfg(any(target_os = "horizon", all(test, tests_app_menus)))]
        mod controller_capture;
        pub mod dialog_page;
        pub mod diplomacy;
        pub mod in_game_options;
        pub mod in_game_shell_layout;
        pub mod keyboard;
        pub mod menus_state;
        pub mod pause_menu;
        pub mod restate;
        pub mod sound;
        pub mod surrender;
    }

    pub mod shell_saved_games;
}
