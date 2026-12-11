// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! VERA20k client tactical-capture and replay-video layer
//! (`vera20k-app-tactical-capture`): hidden tactical radar/map-observation
//! capture harness and replay-to-video recorder.
//!
//! Sits strictly above `vera20k-app-frontend`, `vera20k-app-menus`,
//! `vera20k-app-presentation`, `vera20k-app-input`, `vera20k-app-match`, and
//! `vera20k-app-leaf` (and `render`/`ui`/`audio`/`i18n`/`core`), independent
//! of `vera20k-app-services` and `vera20k-app-online`, and strictly below the
//! root `Entry` shell (`vera20k`).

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

// Lower crates at the exact `crate::...` paths capture modules expect.
use vera20k_audio::audio;
use vera20k_core::{map, net, rules, sim, skirmish_launch, skirmish_modes, util};
#[cfg(any(test, feature = "test-support"))]
use vera20k_core::{assets, test_fixture};
use vera20k_render::render;
use vera20k_ui::ui;

#[path = ".."]
pub mod app {
    // Lower client layers re-exported at their exact `crate::app::...` paths.
    pub use vera20k_app_leaf::app::{
        PlatformState, audio_runtime, cheat_panel, config, maps, process_assets, process_random,
        renderer_state, shell_route, shell_rules, state, strings, types,
    };
    #[cfg(feature = "video")]
    pub use vera20k_app_leaf::app::replay_audio;

    pub use vera20k_app_match::app::{match_audio, match_bootstrap, match_diagnostics};
    pub use vera20k_app_input::app::cheat_panel_runtime;
    pub use vera20k_app_presentation::app::{presentation, ui_modules};
    pub use vera20k_app_menus::app::{input, match_runtime};
    pub use vera20k_app_frontend::app::{frontend, persistence, shell_random_map};

    #[path = "diagnostics"]
    pub mod diagnostics {
        pub use vera20k_app_leaf::app::diagnostics::{performance_overlay, state};
        #[cfg(feature = "telemetry-dashboard")]
        pub use vera20k_app_leaf::app::diagnostics::map_view;
        #[cfg(feature = "perf")]
        pub use vera20k_app_leaf::app::diagnostics::perf_recorder;
        pub use vera20k_app_presentation::app::diagnostics::debug_overlays;

        #[cfg(feature = "video")]
        pub mod replay_video;
        pub mod tactical_capture;
    }
}
