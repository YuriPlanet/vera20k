// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! VERA20k maps (`vera20k-map`): map files, terrain, theaters, triggers and
//! the random map generator, on the rules, the asset readers and the shared
//! utilities.
//!
//! The crate holds the `map` module, declared from this folder's `mod.rs`, and
//! two small modules beside it in `src/`: the skirmish modes the map list
//! filters by and the map generator's RNG receipt the simulation continues
//! from. Their paths read `map::...`, `skirmish_modes::...` and
//! `rng_continuation::...` here, in the engine and in the client, which
//! re-export them.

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

// Map loading, terrain tiles, theater system.
#[path = "mod.rs"]
pub mod map;

// The skirmish modes (`MPModesMD.ini`) the map list and the launch select.
#[path = "../skirmish_modes.rs"]
pub mod skirmish_modes;

// Opaque process-RNG cursor receipt shared by map generation and simulation.
// Neither owner depends on the other's implementation through this DTO.
#[path = "../rng_continuation.rs"]
pub mod rng_continuation;

// The retail Battle fixtures that load a stock map (`rules::retail_ini_fixture`
// re-exports them above `map`).
#[cfg(any(test, feature = "test-support"))]
#[path = "../retail_battle_fixture.rs"]
pub mod retail_battle_fixture;

// The layers below, as `crate::...` the way the engine names them.
use vera20k_rules::assets;
use vera20k_util::util;

// Rules re-exported with the retail Battle fixtures (which load stock maps)
// so higher crates can write `use vera20k_map::rules;` without duplicating the shim.
pub mod rules {
    pub use vera20k_rules::rules::*;

    #[cfg(any(test, feature = "test-support"))]
    pub mod retail_ini_fixture {
        pub use crate::retail_battle_fixture::*;
        pub use vera20k_rules::rules::retail_ini_fixture::*;
    }
}

// Fixture files that library tests read from the checkout.
#[cfg(any(test, feature = "test-support"))]
use vera20k_rules::test_fixture;
