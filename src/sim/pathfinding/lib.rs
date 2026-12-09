// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Layered A* pathfinding, zone connectivity hierarchy, terrain speed, and
//! path smoothing (`vera20k-sim-pathfinding`).
//!
//! Sits cleanly between `vera20k-sim-base` and `vera20k-sim-bridge`/`vera20k-sim`,
//! preserving exact `src/sim/pathfinding/...` file paths and `sim::pathfinding`
//! module paths.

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

// Lower crates at the exact `crate::...` paths pathfinding modules expect.
use vera20k_map::map;
use vera20k_rules::{assets, rules};
use vera20k_util::util;

#[cfg(any(test, feature = "test-support"))]
use vera20k_rules::test_fixture;

#[path = ".."]
pub mod sim {
    pub use vera20k_sim_base::sim::{parallel, sim_geo};
    pub mod pathfinding;
}
