// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! VERA20k headless scenario loading with the simulation modules and drivers,
//! and the tests that need them (`vera20k-headless`).
//!
//! Sits above `vera20k-sim`, `vera20k-sim-commander`, `vera20k-sim-ext` and
//! `vera20k-sim-teams` without depending on `vera20k-net`, `vera20k-play-cli`,
//! or `app`.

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

use vera20k_map::rules;
#[cfg(test)]
use vera20k_map::{map, rng_continuation, skirmish_modes};
use vera20k_rules::assets;
pub(crate) mod sim {
    pub use vera20k_sim::sim::*;
    #[cfg(test)]
    pub use vera20k_sim_ext::sim::ext_modules;
    pub use vera20k_sim_snapshot::sim::{headless_scenario, replay, snapshot};
    #[cfg(test)]
    pub use vera20k_sim_teams::sim::team_script_vm;
}
#[cfg(test)]
use vera20k_skirmish_launch::bot_files;
use vera20k_skirmish_launch::skirmish_launch;
use vera20k_util::util;

#[cfg(any(test, feature = "test-support"))]
use vera20k_rules::test_fixture;

/// Headless retail-scenario loading for parity runs (no GPU, no window).
#[path = "mod.rs"]
pub mod headless_scenario;

// The rules' tests that run against the simulation and headless scenario.
#[cfg(all(test, tests_rules_in_core))]
#[path = "../rules_in_core/mod.rs"]
mod rules_in_core;

// The maps' tests that run against the simulation and headless scenario.
#[cfg(all(test, tests_map_in_core))]
#[path = "../map_in_core/mod.rs"]
mod map_in_core;
