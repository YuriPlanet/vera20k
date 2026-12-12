// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! AI teams (`vera20k-sim-teams`), layered above `vera20k-sim-runtime`: TeamTypes,
//! TaskForces and the scripts their teams run, and the computer's team
//! creation.
//!
//! The world reaches its teams only through the roster trait it owns
//! (`vera20k_sim_runtime::sim::teams::TeamRoster`). [`driver`] is the team driver a
//! match starts with (`SimDrivers::teams`); [`attach`] plugs the team scripts
//! into one [`vera20k_sim_runtime::sim::world::Simulation`] for a test.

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

// Lower crates at the exact `crate::...` paths the team scripts expect.
use vera20k_map::{map, rules};
use vera20k_util::util;

#[cfg(test)]
use vera20k_rules::test_fixture;
#[cfg(test)]
use vera20k_skirmish_launch::skirmish_launch;
// The core's test loads, at the path the team tests use.
#[cfg(test)]
use vera20k_sim_snapshot::sim::headless_scenario::driverless as headless_scenario;

#[path = "."]
pub mod sim {
    pub use vera20k_sim_runtime::sim::ext_state as ext_modules;
    pub use vera20k_sim_runtime::sim::*;
    #[cfg(test)]
    pub use vera20k_sim_snapshot::sim::{headless_scenario, replay, snapshot};

    #[path = "mod.rs"]
    pub mod team_script_vm;

    #[path = "ai_team_creation.rs"]
    pub(crate) mod ai_team_creation;
}

#[cfg(any(test, feature = "test-support"))]
pub use sim::team_script_vm::attach;
pub use sim::team_script_vm::driver;
