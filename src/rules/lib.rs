// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! VERA20k rules (`vera20k-rules`): the retail INI files, their layers and the
//! types they define, on the asset readers and the shared utilities.
//!
//! The crate holds one module, `rules`, declared from this folder's `mod.rs`,
//! so its paths read `rules::...` here, in the engine and in the client, which
//! re-export it. The game's asset store binds the rules' room INIs, so it is
//! defined here too, as `assets::asset_manager::AssetManager`.

// Other crates' tests build this crate with `test-support` but without
// cfg(test), so test-only code here lacks its in-crate test callers; the
// normal and cfg(test) builds keep the dead-code and unused-import lints.
#![cfg_attr(
    all(feature = "test-support", not(test)),
    allow(
        dead_code,
        unused_imports,
        reason = "test-support compiles seams only other crates' tests call"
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
#[path = "mod.rs"]
pub mod rules;

// The shared utilities, as `crate::util::...` the way the engine names them.
use vera20k_util::util;

// Fixture files that library tests read from the checkout, and the helpers
// that need the rules; the engine's and the client's tests reach them through
// the `test-support` feature.
#[cfg(any(test, feature = "test-support"))]
#[path = "../test_fixture.rs"]
pub mod test_fixture;
