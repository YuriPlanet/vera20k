// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! VERA20k client leaf layer (`vera20k-app-leaf`): one-job owners, settings,
//! platform/OS glue, renderer/audio/process-asset owners, and shared client
//! value vocabulary.
//!
//! Sits strictly above `vera20k-render`, `vera20k-audio`, `vera20k-ui`,
//! `vera20k-i18n` and the engine crates up to `vera20k-sim` and
//! `vera20k-net`, and strictly below every higher client
//! layer (`Match`, `Services`, `Messages`, `Input`, `Presentation`, `Menus`,
//! `Pages`, `Navigation`, `Entry`).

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

// Lower crates at the exact `crate::...` paths leaf modules expect.
#[cfg(all(test, not(all(target_arch = "wasm32", target_os = "unknown"))))]
use vera20k_asset_tools::asset_tools;
use vera20k_audio::audio;
use vera20k_i18n::i18n;
use vera20k_map::{map, rules, skirmish_modes};
use vera20k_net::net;
use vera20k_render::render;
use vera20k_rules::assets;
use vera20k_sim::sim;
use vera20k_skirmish_launch::{bot_files, skirmish_launch};
use vera20k_ui::ui;
use vera20k_util::util;

#[cfg(any(test, feature = "test-support"))]
use vera20k_rules::test_fixture;

#[path = ".."]
pub mod app {
    pub mod app_bundle;
    pub mod audio_runtime;
    pub mod cheat_panel;
    #[cfg(not(target_arch = "wasm32"))]
    pub mod cheat_rpc;
    pub mod config;

    pub mod diagnostics {
        pub mod core_load;
        #[cfg(feature = "telemetry-dashboard")]
        pub mod map_view;
        #[cfg(feature = "perf")]
        pub mod perf_recorder;
        pub mod performance_overlay;
        pub mod state;
        pub mod thread_load;
    }

    pub mod display_target;
    pub mod external_launch;

    pub mod frontend {
        pub mod credits_roll;
        pub mod fullscreen_movie;
        pub mod movies_page;
        pub mod shell_art;
        pub mod shell_layout;
        pub mod shell_pass;
        pub mod skirmish_session;
        pub mod startup_options;
        pub mod startup_splash;
    }

    pub mod game_data_check;

    pub mod input {
        pub mod hotkeys;
        #[cfg(target_os = "macos")]
        pub mod mac_pointer;
        pub mod sidebar_eva;
    }

    #[cfg(any(
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"),
        target_os = "android"
    ))]
    pub mod keyboard_shim;

    pub mod lobby_http;
    #[cfg(target_os = "macos")]
    pub mod mac_title_bar;
    pub mod map_library;
    pub mod map_picture;
    pub mod maps;

    pub mod match_runtime {
        pub mod frame_pacer;
        pub mod redraw_gate;
        #[cfg(feature = "telemetry-dashboard")]
        pub mod telemetry;
    }

    pub mod mod_additions;
    pub mod mod_files;
    #[cfg(any(
        windows,
        target_os = "macos",
        target_os = "linux",
        target_os = "android"
    ))]
    pub mod mod_import_picker;
    pub mod mod_library;
    pub mod mods;
    pub mod multi_mod;
    pub mod movie_playback;
    pub mod movie_subtitles;
    pub mod os_clipboard;
    pub mod outcome_banner_art;

    pub mod persistence {
        pub mod account;
        pub mod autosave;
        #[cfg(any(target_os = "android", test, feature = "test-support"))]
        pub mod chat_hint;
        #[cfg(target_os = "horizon")]
        pub mod controller;
        pub mod intro_play;
        pub mod keyboard;
        pub mod options;
        pub mod options_profile;
        pub mod phobos_settings;
        pub mod play_profiles;
        pub mod profile_file;
        pub mod rules_profile;
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        pub mod startup_backend;
        pub mod state;
        pub mod wol_profile;
    }

    pub mod play_profiles;

    pub mod presentation {
        pub mod sidebar_surface;
    }

    pub mod process_assets;
    pub mod process_exit;
    pub mod process_random;
    #[cfg(any(feature = "telemetry-dashboard", feature = "perf"))]
    pub mod process_stats;
    #[cfg(target_os = "macos")]
    pub mod quit_guard;
    pub mod recent_replays;
    pub mod renderer_state;
    #[cfg(feature = "video")]
    pub mod replay_audio;
    pub mod restart;
    pub mod rmg_prep;
    pub mod rules_parts;
    pub mod saved_games_page;
    pub mod scenario_catalog;
    pub mod session_types;
    pub mod shell_route;
    pub mod shell_rules;
    pub mod spawn_frame_cost;
    pub mod spawn_screen;
    pub mod startup;
    pub mod startup_timing;

    pub mod state {
        pub mod platform;
        pub mod platform_window;
        pub use platform::{CapturePresentation, PlatformState};
        pub use platform_window::PlatformWindow;
    }
    pub use state::PlatformState;

    pub mod strings;
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub mod system_dialog;
    #[cfg(feature = "telemetry-dashboard")]
    pub mod telemetry;
    #[cfg(feature = "telemetry-dashboard")]
    pub mod telemetry_audio;
    #[cfg(feature = "telemetry-dashboard")]
    pub mod telemetry_server;
    pub mod terrain_picture;
    pub mod types;
    pub mod ui_sound;
    pub mod web_link;
    pub mod window_icon;
    pub mod window_ui_surface;
    pub mod worker;
}

#[path = "../.."]
mod root_leaves {
    #[cfg(any(
        test,
        feature = "test-support",
        target_os = "android",
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    ))]
    pub mod touch_hud;
}

#[cfg(any(
    test,
    feature = "test-support",
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
pub use root_leaves::touch_hud;

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
#[path = "../../web"]
pub mod web {
    pub use crate::render::web_host::canvas;
    pub mod host;
    pub mod ime;
    pub mod mobile_hud;
    pub mod pointer_lock;
}

#[cfg(all(feature = "wasm", any(test, all(target_arch = "wasm32", target_os = "unknown"))))]
#[path = "../../web"]
mod web_protocols {
    pub mod ime_protocol;
    pub mod lifecycle;
}

#[cfg(all(feature = "wasm", any(test, all(target_arch = "wasm32", target_os = "unknown"))))]
pub use web_protocols::{ime_protocol as browser_ime, lifecycle as browser_lifecycle};
