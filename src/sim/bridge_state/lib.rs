// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Mutable per-cell overlay grid and destroyable bridge state machines
//! (`vera20k-sim-bridge`).
//!
//! Sits cleanly above `vera20k-sim-base` and `vera20k-sim-pathfinding`, and
//! below `vera20k-sim`, preserving exact `src/sim/...` file paths and
//! `sim::{overlay_grid, bridge_specs, bridge_state}` module paths.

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

// Lower crates at the exact `crate::...` paths overlay and bridge modules expect.
use vera20k_map::map;
use vera20k_rules::rules;
use vera20k_util::util;

#[cfg(any(test, feature = "test-support"))]
use vera20k_rules::test_fixture;

#[path = ".."]
pub mod sim {
    pub use vera20k_sim_base::sim::{dirty_cells, intern, rng, sim_geo, stage, timer};
    pub use vera20k_sim_pathfinding::sim::pathfinding;

    pub mod bridge_specs;
    pub mod bridge_state;
    pub mod overlay_grid;
}
