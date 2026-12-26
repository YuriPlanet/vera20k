// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Movement rules that need no `Simulation` (`vera20k-sim-movement-core`):
//! track geometry adapters and drive steps, track processing, path markers and
//! finishing, slopes and the coordinates movement reads.
//!
//! Sits above `vera20k-sim-world` and below `vera20k-sim-runtime`, which
//! re-exports each module at its old `sim::movement::...` path. Preserves exact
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

    pub mod movement {
        pub use vera20k_sim_world::sim::movement::*;

        // Test oracles the runtime's tests install and its movement consults.
        #[cfg(any(test, feature = "test-support"))]
        pub mod approach_oracle_seam;
        pub mod at_coord;
        pub mod drive_locomotion;
        pub mod drive_track;
        pub mod foot_coordinate_core;
        #[cfg(any(test, feature = "test-support"))]
        pub mod fresh_oracle_seam;
        pub mod locomotor_turn;
        pub mod movement_path;
        pub mod movement_step;
        pub mod path_markers;
        pub mod slope_transition;
        pub mod track_head;
        pub mod track_process;
    }
}
