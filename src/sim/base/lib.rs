// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Cycle-free simulation substrates (`vera20k-sim-base`): RNG, string interning,
//! parallel work pool, timers, game options, and low-level simulation primitives.
//!
//! Sits below `vera20k-skirmish-launch`, `vera20k-sim-pathfinding`, and
//! `vera20k-sim`, preserving exact `src/sim/...` file paths and `sim::...`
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

// Lower crates at the exact `crate::...` paths the simulation expects.
use vera20k_map::{map, rng_continuation};
use vera20k_rules::rules;
use vera20k_util::util;

#[cfg(any(test, feature = "test-support"))]
use vera20k_rules::test_fixture;

#[path = ".."]
pub mod sim {
    pub mod ai_buildable;
    pub mod base_plan;
    pub mod cell_map;
    #[path = "base/commander_state.rs"]
    pub mod commander_state;
    pub mod dirty_cells;
    pub mod door;
    pub mod estimated_health;
    pub mod game_options;
    #[cfg(any(test, feature = "test-support"))]
    pub mod health_ratio_fixture;
    pub mod intern;
    pub mod ion_blast_ripple;
    pub mod object_fall;
    #[cfg_attr(
        all(target_arch = "wasm32", not(feature = "wasm-threads")),
        path = "parallel_web.rs"
    )]
    pub mod parallel;
    #[cfg(all(test, tests_sim_base, feature = "wasm", not(target_arch = "wasm32")))]
    #[path = "parallel_web.rs"]
    mod parallel_web_tests;
    pub mod rng;
    #[path = "base/sim_geo.rs"]
    pub mod sim_geo;
    pub mod stage;
    pub use stage::StageClass;
    pub mod state_hasher;
    pub mod timer;
    pub mod touch_log;
    pub use touch_log::{Touched, live_read_check_enabled};
    pub mod type_handle_table;
    #[cfg(feature = "phobos")]
    pub mod warhead_anim;
}
