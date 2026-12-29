// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! VERA20k client match layer (`vera20k-app-match`): the match session and its
//! siblings (simulation host, tick helpers, network match state, beacons,
//! narrative sync, scenario pause/exit, deferred effects, sound/EVA dispatch,
//! match audio, diagnostics, bootstrap, rules agreement, and network-setup
//! protocol vocabulary).
//!
//! Sits strictly above `vera20k-app-leaf` (`render`/`ui`/`audio`/`i18n` and
//! the engine crates up to `vera20k-sim` and `vera20k-net`), and strictly below
//! every higher client layer (`Services`, `Messages`, `Input`, `Presentation`,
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

// Lower crates at the exact `crate::...` paths match-layer modules expect.
use vera20k_audio::audio;
use vera20k_i18n::i18n;
#[cfg(any(test, feature = "test-support"))]
use vera20k_map::skirmish_modes;
use vera20k_map::{map, rules};
use vera20k_net::net;
use vera20k_render::render;
use vera20k_rules::assets;
use vera20k_sim::sim;
use vera20k_skirmish_launch::skirmish_launch;
use vera20k_ui::ui;
use vera20k_util::util;

#[cfg(any(test, feature = "test-support"))]
use vera20k_rules::test_fixture;

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
mod web {
    pub use vera20k_app_leaf::web::host;
    #[cfg(feature = "wasm-threads")]
    pub use vera20k_render::sim_worker;
}

#[path = ".."]
pub mod app {
    // Leaf modules re-exported at their exact `crate::app::...` paths.
    pub use vera20k_app_leaf::app::{
        PlatformState, audio_runtime, config, diagnostics, frontend, mod_additions, mod_files,
        mods, persistence, process_assets, recent_replays, scenario_catalog, session_types,
        strings, types,
    };

    pub mod match_audio;
    pub mod match_bootstrap;
    pub mod match_diagnostics;
    pub mod match_protocol;

    pub mod match_runtime {
        pub use vera20k_app_leaf::app::match_runtime::{frame_pacer, redraw_gate};
        #[cfg(feature = "telemetry-dashboard")]
        pub use vera20k_app_leaf::app::match_runtime::telemetry;

        pub mod audio_pump;
        pub mod beacons;
        pub mod deferred_effects;
        pub mod eva_producers;
        pub mod hud_message;
        pub mod narrative_sync;
        pub mod network_match;
        pub mod network_quality;
        pub mod scenario_exit;
        pub mod scenario_pause;
        pub mod session;
        pub mod sim_host;
        pub mod sim_tick;
        pub mod spatial_replica;
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        pub mod spatial_connection;
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        pub mod spatial_io;
        pub mod sound_dispatch;
        pub mod startup;
        pub mod tactical_queries;
    }

    pub mod shell_network_setup {
        pub mod agreement;
    }
}
