// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! VERA20k client messages and input layers (`vera20k-app-input`): in-game
//! chat, taunts, HUD message lane, camera, cursor, entity picking, context
//! orders, selection/control-group dispatch, planning mode, radar, touch and
//! Android input, debug tools, super-weapon selection tracking, and
//! `MatchInputState`.
//!
//! Sits strictly above `vera20k-app-match` and `vera20k-app-leaf` (`render`/
//! `ui`/`audio`/`i18n` and the engine crates up to `vera20k-sim` and
//! `vera20k-net`), and strictly below every higher client layer (`Presentation`,
//! `Menus`, `Pages`, `Navigation`, `Entry`).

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

// Lower crates at the exact `crate::...` paths messages/input-layer modules expect.
use vera20k_audio::audio;
#[cfg(test)]
use vera20k_headless::headless_scenario;
use vera20k_i18n::i18n;
use vera20k_map::{map, rules};
use vera20k_net::net;
use vera20k_render::render;
use vera20k_rules::assets;
#[cfg(any(test, feature = "test-support"))]
use vera20k_rules::test_fixture;
use vera20k_sim::sim;
#[cfg(any(test, feature = "test-support"))]
use vera20k_skirmish_launch::skirmish_launch;
use vera20k_ui::ui;
use vera20k_util::util;

#[cfg(any(
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
use vera20k_app_leaf::touch_hud;

#[path = ".."]
pub mod app {
    // Leaf and match modules re-exported at their exact `crate::app::...` paths.
    pub use vera20k_app_leaf::app::{
        PlatformState, audio_runtime, cheat_panel, config, diagnostics, frontend, persistence,
        presentation, process_assets, renderer_state, shell_rules, state, strings, types, ui_sound,
    };
    #[cfg(not(target_arch = "wasm32"))]
    pub use vera20k_app_leaf::app::cheat_rpc;
    #[cfg(feature = "telemetry-dashboard")]
    pub use vera20k_app_leaf::app::telemetry_server;


    pub use vera20k_app_match::app::{
        match_audio, match_bootstrap, match_diagnostics, match_protocol,
    };

    pub mod cheat_panel_runtime;
    #[cfg(feature = "debug-tools")]
    pub mod debug_tools;

    pub mod match_runtime {
        pub use vera20k_app_match::app::match_runtime::*;

        pub mod super_selection;
        pub mod watching;
    }

    pub mod input {
        pub use vera20k_app_leaf::app::input::{hotkeys, sidebar_eva};
        #[cfg(target_os = "macos")]
        pub use vera20k_app_leaf::app::input::mac_pointer;

        #[cfg(any(target_os = "android", test, feature = "test-support"))]
        pub mod android_back;
        #[cfg(any(target_os = "android", test, feature = "test-support"))]
        pub mod android_mouse;
        #[cfg(any(target_os = "android", test, feature = "test-support"))]
        pub mod android_stylus;

        pub mod ares_cursor;
        pub mod auto_repair;
        pub mod autoload;
        pub mod beacon;
        pub mod build_repeat;
        pub mod camera;
        pub mod campaign_input;
        pub mod chat;
        pub mod commands;
        pub mod context_order;
        pub mod cursor;
        pub mod dispatch;
        pub mod entity_pick;
        pub mod ferry;
        pub mod formation_line;
        pub mod formation_lock;
        pub mod guard_zone;
        pub mod hardware_cursor;
        pub mod messages;
        pub mod per_factory;
        pub mod planning_mode;
        pub mod power_mode;
        pub mod primary_rotation;
        pub mod radar;
        pub mod smart_command;
        pub mod state;
        pub mod taunt;
        pub mod touch;
        pub mod transport_orders;
    }
}
