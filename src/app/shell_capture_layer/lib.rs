// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! VERA20k client shell-capture layer (`vera20k-app-shell-capture`): hidden
//! shell, campaign, skirmish, score, LAN, and WOL capture harnesses.
//!
//! Sits strictly above `vera20k-app-online`, `vera20k-app-frontend`,
//! `vera20k-app-menus`, `vera20k-app-presentation`, `vera20k-app-input`,
//! `vera20k-app-services`, `vera20k-app-match`, and `vera20k-app-leaf` (and the
//! direct engine/render/ui/audio/i18n crates), independent of
//! `vera20k-app-tactical-capture` and `vera20k-core`, and strictly below the
//! root `Entry` shell (`vera20k`).

#![cfg_attr(
    any(all(feature = "test-support", not(test)), test_focus),
    allow(
        dead_code,
        unused_imports,
        reason = "test-support and focused test builds compile a subset of items"
    )
)]

#[cfg(all(target_arch = "wasm32", target_os = "unknown", not(feature = "wasm")))]
compile_error!("browser builds require --features wasm");

// Lower crates at the exact `crate::...` paths capture modules expect.
use vera20k_audio::audio;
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
    // Lower client layers re-exported internally at their exact `crate::app::...` paths.
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    pub(crate) use vera20k_app_frontend::app::shell_mod_import;
    pub(crate) use vera20k_app_frontend::app::{
        persistence, shell_campaign, shell_get_mods, shell_load_saved_game, shell_main_menu,
        shell_mods, shell_movies_credits, shell_random_map, shell_saved_seeds, shell_skirmish,
    };
    pub(crate) use vera20k_app_leaf::app::{
        PlatformState, audio_runtime, cheat_panel, config, maps, mod_library, mods, process_assets,
        process_exit, process_random, recent_replays, renderer_state, saved_games_page,
        scenario_catalog, shell_route, shell_rules, strings, ui_sound,
    };
    pub(crate) use vera20k_app_match::app::{
        match_audio, match_bootstrap, match_diagnostics, match_protocol,
    };
    pub(crate) use vera20k_app_online::app::{
        frontend, input, match_runtime, shell_lan, shell_network_setup, shell_wol,
    };
    pub(crate) use vera20k_app_presentation::app::{presentation, ui_modules};
    pub(crate) use vera20k_app_services::app::{lan_service, services_protocol};

    #[path = "diagnostics"]
    pub mod diagnostics {
        pub(crate) use vera20k_app_leaf::app::diagnostics::state;

        pub mod shell_capture;
    }
}
