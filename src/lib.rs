// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! VERA20k — client library root.
//!
//! Re-exports all modules so the game and the tool binaries in `src/bin/`
//! can access the engine's functionality. The binary entry point (main.rs)
//! delegates to this library for all logic.
//!
//! The GPU-free engine (assets, rules, map, sim, net, util and the headless
//! scenario) is the `vera20k-core` crate (`src/core_lib.rs`). Its modules are
//! re-exported here, so `crate::sim::...` and `vera20k::sim::...` keep naming
//! them.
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

pub use vera20k_core::{
    assets, headless_scenario, map, net, rules, sim, skirmish_launch, skirmish_modes, util,
};

// Opaque process-RNG cursor receipt shared by map generation and simulation.
use vera20k_core::rng_continuation;

// Headless asset browsing for automated callers — the `asset` binary.
// Sits above assets/ and rules/; never depends on sim/, ui/, audio/, or net/.
// Its own crate, `vera20k-asset-tools`; re-exported so `crate::asset_tools::...`
// paths are unchanged.
pub use vera20k_asset_tools::asset_tools;

// GPU rendering — wgpu-based sprite, terrain, voxel rendering.
// Reads from sim/ state but never mutates it. Its own crate, `vera20k-render`;
// re-exported so `crate::render::...` paths stay as they were.
pub use vera20k_render::render;

// Menus, dialogs and the in-game sidebar: layout and state, drawn by app/ and
// render/. Its own crate, `vera20k-ui`; re-exported so `crate::ui::...` paths
// stay as they were.
pub use vera20k_ui::ui;

// VERA's own localized text, layered over the retail CSF (`[VERA] Language=`).
// Its own crate, `vera20k-i18n`; re-exported so `crate::i18n::...` paths stay.
pub use vera20k_i18n::i18n;

// Sound/music via rodio. Its own crate, `vera20k-audio`; re-exported so
// `crate::audio::...` paths stay as they were.
pub use vera20k_audio::audio;

// The app orchestrator. Public for testing but not intended for direct use.
pub mod app;

/// Offline PNG contact sheets of movie subtitles, for reviewing issue 5381.
/// Enabled on native builds that have the GPU renderer; not part of the game.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub mod subtitle_preview;

// Process start-up shared by the desktop binary and the Android cdylib, which
// has no `main` of its own. The browser starts in `web` instead, and its build
// has neither the system dialogs nor the spawn-launch result this module uses.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub mod entry;

// Source-level dependency guards for the domain-boundaries ledger.
#[cfg(all(test, tests_root))]
mod architecture_guards;

// Fixture files that library tests read from the checkout.
#[cfg(test)]
use vera20k_core::test_fixture;

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
pub mod web;

// The touch overlay's transport; its tests run on the host.
#[cfg(any(
    test,
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
pub mod touch_hud;

// Browser protocol tests run on the host without linking JavaScript APIs.
#[cfg(all(feature = "wasm", any(test, all(target_arch = "wasm32", target_os = "unknown"))))]
#[path = "web/lifecycle.rs"]
mod browser_lifecycle;

#[cfg(all(feature = "wasm", any(test, all(target_arch = "wasm32", target_os = "unknown"))))]
#[path = "web/ime_protocol.rs"]
mod browser_ime;
