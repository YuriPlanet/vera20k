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

// Asset parsers — .mix, .shp, .vxl, .pal, .tmp, .hva, .csf, .aud
// No dependencies on game modules. Its own crate, `vera20k-assets`,
// re-exported so `crate::assets::...` paths stay as they were, with the
// game's store, which binds the rules' room INIs, as
// `asset_manager::AssetManager`.
pub mod assets {
    pub use vera20k_assets::assets::*;

    /// The asset store, and the game's store bound to the rules' room INIs.
    pub mod asset_manager {
        pub use vera20k_assets::assets::asset_manager::*;

        pub use crate::GameAssetManager as AssetManager;
    }
}
/// The game asset store, including the gameplay INIs bound to an online room.
pub type GameAssetManager = assets::asset_manager::AssetStore<rules::room_inis::BoundRoomInis>;

// Game data from rules.ini and art.ini.
// Defines every unit type, building, weapon, warhead.
pub mod rules;

// Opaque process-RNG cursor receipt shared by map generation and simulation.
// Neither owner depends on the other's implementation through this DTO.
pub mod rng_continuation;

// Game simulation — EntityStore, fixed-point math, deterministic logic.
// NEVER depends on render/, ui/, audio/, net/.
pub mod sim;

// Map loading, terrain tiles, theater system.
pub mod map;

// Multiplayer — deterministic lockstep command transport.
pub mod net;

// Shared utilities — config, fixed-point math, color helpers. Its own crate,
// `vera20k-util`; re-exported so `crate::util::...` paths stay as they were.
pub use vera20k_util::util;

/// Headless retail-scenario loading for parity runs (no GPU, no window).
pub mod headless_scenario;

// App-level skirmish startup contract shared by the menu shell and map loader.
pub mod skirmish_launch;
pub mod skirmish_modes;

// JSON Lines control of one GPU-free skirmish (src/play_cli/README.md). A tool
// module beside the engine: it reads the simulation's own owners and issues
// its commands through them, and changes no gameplay.
pub mod play_cli;

// Fixture files that library tests read from the checkout; client tests reach
// them through the `test-support` feature.
#[cfg(any(test, feature = "test-support"))]
pub mod test_fixture;
