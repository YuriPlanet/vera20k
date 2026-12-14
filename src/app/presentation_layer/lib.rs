// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! VERA20k client presentation layer (`vera20k-app-presentation`): in-game
//! render pipeline, entity/overlay instance builders, sidebar projection and
//! rendering, HUD overlays, client UI extension modules, radar movie, chrono
//! screen, commander feedback, mobile touch HUD, presentation chrome/tooltip/
//! layout/superweapon input, debug overlays, and `MatchPresentationState`.
//!
//! Sits strictly above `vera20k-app-input`, `vera20k-app-match`, and
//! `vera20k-app-leaf` (`render`/`ui`/`audio`/`i18n` and the engine crates up to
//! `vera20k-sim`, `vera20k-sim-ext`, and `vera20k-net`), and strictly below
//! every higher client layer (`Menus`, `Pages`, `Navigation`, `Entry`).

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

// Lower crates at the exact `crate::...` paths presentation-layer modules expect.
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
use vera20k_skirmish_launch::skirmish_launch;
use vera20k_ui::ui;
use vera20k_util::util;

#[cfg(any(
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
use vera20k_app_leaf::touch_hud;

// The simulation, with the module host's client reads that `ui_modules`
// draws from (`sim::ext_modules`, from `vera20k-sim-ext`).
mod sim {
    pub use vera20k_sim::sim::*;
    pub use vera20k_sim_ext::sim::ext_modules;
}

#[path = ".."]
pub mod app {
    // Lower client layers re-exported at their exact `crate::app::...` paths.
    pub use vera20k_app_leaf::app::{
        PlatformState, audio_runtime, config, frontend, movie_playback, movie_subtitles,
        outcome_banner_art, persistence, phobos_version, process_assets, process_random,
        renderer_state, shell_rules, state, strings, terrain_picture, types, ui_sound,
        window_ui_surface,
    };
    #[cfg(feature = "telemetry-dashboard")]
    pub use vera20k_app_leaf::app::telemetry_server;

    pub use vera20k_app_match::app::{
        match_audio, match_bootstrap, match_diagnostics, match_protocol,
    };

    #[cfg(feature = "debug-tools")]
    pub use vera20k_app_input::app::debug_tools;

    pub mod match_runtime {
        pub use vera20k_app_input::app::match_runtime::*;
    }

    pub mod diagnostics {
        #[cfg(feature = "telemetry-dashboard")]
        pub use vera20k_app_leaf::app::diagnostics::map_view;
        #[cfg(feature = "perf")]
        pub use vera20k_app_leaf::app::diagnostics::perf_recorder;
        pub use vera20k_app_leaf::app::diagnostics::{performance_overlay, state};

        pub mod debug_overlays;
    }

    pub mod input {
        pub use vera20k_app_input::app::input::*;

        pub mod chrome_input;
        pub mod layout_edit;
        pub mod superweapon_cameo;
        pub mod tooltips;
    }

    pub mod chrono_screen;
    pub mod commander_feedback;
    #[cfg(any(
        target_os = "android",
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    ))]
    pub mod mobile_hud;
    pub mod presentation;
    #[cfg(test)]
    pub(crate) use presentation::render;
    pub mod radar_movie;
    pub mod sidebar_projection;
    // The mirror contract belongs to the crate that owns the projection.
    #[cfg(all(test, any(tests_app_presentation_chrome, tests_app_presentation)))]
    mod cameo_mirror_tests;
    #[cfg(all(test, any(tests_app_presentation_chrome, tests_app_presentation)))]
    mod sidebar_projection_tests;
    pub mod ui_modules;
}
