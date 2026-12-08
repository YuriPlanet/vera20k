// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! VERA20k core — the GPU-free engine crate (`vera20k-core`).
//!
//! Asset parsing, rules, maps, the simulation, lockstep and headless scenario
//! loading. It never depends on rendering, windowing, audio playback or the
//! app; the client crate (`src/lib.rs`) re-exports these modules, so
//! `crate::sim::...` paths read the same in both crates.

// The client's tests build this crate with `test-support` but without
// cfg(test), so test-only code there lacks its in-crate test callers; the
// normal and cfg(test) builds keep the dead-code and unused-import lints.
#![cfg_attr(
    all(feature = "test-support", not(test)),
    allow(
        dead_code,
        unused_imports,
        reason = "test-support compiles seams only client tests call"
    )
)]

// A focused test build leaves out the other test groups, and with them the
// callers of test-only helpers outside the group (tools/README.md, "Test groups").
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

// Asset parsers — .mix, .shp, .vxl, .pal, .tmp, .hva, .csf, .aud — with the
// game's store, which binds the rules' room INIs, as
// `asset_manager::AssetManager`. The readers are their own crate,
// `vera20k-assets`, and the game's store is the rules crate's; re-exported so
// `crate::assets::...` paths stay as they were.
pub use vera20k_rules::{GameAssetManager, assets};

// Game data from rules.ini and art.ini.
// Defines every unit type, building, weapon, warhead. Its own crate,
// `vera20k-rules`, re-exported so `crate::rules::...` paths stay as they were,
// with the retail Battle fixtures that load a stock map, which need `map/`.
pub mod rules {
    pub use vera20k_rules::rules::*;

    /// The rules' retail INI fixtures, and the Battle fixtures that load a
    /// stock map (`retail_battle_fixture`).
    #[cfg(any(test, feature = "test-support"))]
    pub mod retail_ini_fixture {
        pub use crate::retail_battle_fixture::*;
        pub use vera20k_rules::rules::retail_ini_fixture::*;
    }
}

// The retail Battle fixtures behind `rules::retail_ini_fixture`.
#[cfg(any(test, feature = "test-support"))]
pub mod retail_battle_fixture;

// The rules' tests that run against the engine above them (maps, the
// simulation, the skirmish modes), so they live in this crate.
#[cfg(all(test, tests_rules_in_core))]
mod rules_in_core;

// Opaque process-RNG cursor receipt shared by map generation and simulation.
// Neither owner depends on the other's implementation through this DTO. The
// map crate's, re-exported.
pub use vera20k_map::rng_continuation;

// Game simulation — EntityStore, fixed-point math, deterministic logic.
// NEVER depends on render/, ui/, audio/, net/.
pub mod sim;

// Map loading, terrain tiles, theater system.
// Its own crate, `vera20k-map`, with the skirmish modes and the map
// generator's RNG receipt; re-exported so `crate::map::...` paths stay as they
// were.
pub use vera20k_map::map;

// The maps' tests that run against the engine above them (the simulation, the
// headless scenario), so they live in this crate.
#[cfg(all(test, tests_map_in_core))]
mod map_in_core;

// Multiplayer — deterministic lockstep command transport.
pub mod net;

// Shared utilities — config, fixed-point math, color helpers. Its own crate,
// `vera20k-util`; re-exported so `crate::util::...` paths stay as they were.
pub use vera20k_util::util;

/// Headless retail-scenario loading for parity runs (no GPU, no window).
pub mod headless_scenario;

// App-level skirmish startup contract shared by the menu shell and map loader.
pub mod skirmish_launch;
pub use vera20k_map::skirmish_modes;

// JSON Lines control of one GPU-free skirmish (src/play_cli/README.md). A tool
// module beside the engine: it reads the simulation's own owners and issues
// its commands through them, and changes no gameplay.
pub mod play_cli;

// Fixture files that library tests read from the checkout, with the helpers
// that need the rules; client tests reach them through the `test-support`
// feature. The rules crate's, re-exported.
#[cfg(any(test, feature = "test-support"))]
pub use vera20k_rules::test_fixture;
