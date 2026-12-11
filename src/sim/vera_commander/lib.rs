// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! VERA AI's commander (`vera20k-sim-commander`), layered above `vera20k-sim-runtime`.
//!
//! Call [`attach`] on a [`vera20k_sim_runtime::sim::world::Simulation`] (or
//! [`attach_snapshot`] on a [`vera20k_sim_snapshot::sim::snapshot::GameSnapshot`] before
//! restore) to plug the commander tick driver into the simulation.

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

// Lower crates at the exact `crate::...` paths the commander expects.
use vera20k_map::{map, rules};

#[cfg(any(test, feature = "test-support"))]
use vera20k_rules::test_fixture;

#[path = "."]
pub mod sim {
    pub use vera20k_sim_runtime::sim::ext_state as ext_modules;
    pub use vera20k_sim_runtime::sim::*;
    #[cfg(test)]
    pub use vera20k_sim_snapshot::sim::{headless_scenario, replay, snapshot};

    #[path = "mod.rs"]
    pub mod vera_commander;
}

pub use sim::vera_commander::{CommanderState, driver, run_vera_commanders};
