// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Combat rules that need no `Simulation` (`vera20k-sim-combat-core`).
//!
//! Sits above `vera20k-sim-world` and below `vera20k-sim-runtime`, which
//! re-exports each module at its old `sim::combat::...` path. Preserves exact
//! `src/sim/...` file paths and `sim::...` module paths.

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

// Lower crates at the exact `crate::...` paths the simulation expects.
use vera20k_map::{map, rules};
use vera20k_util::util;

#[cfg(any(test, feature = "test-support"))]
use vera20k_rules::test_fixture;

#[path = ".."]
pub mod sim {
    pub use vera20k_sim_world::sim::*;

    pub mod combat {
        pub use vera20k_sim_world::sim::combat::*;

        pub mod cell_spread;
        pub mod combat_weapon;
        pub mod fire_error;
        pub mod line_of_fire;
        pub mod threat_posed;
        pub mod threat_range;
        pub mod veterancy;
    }
}
