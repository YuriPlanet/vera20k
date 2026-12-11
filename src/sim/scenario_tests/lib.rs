// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Heavy retail scenario and cross-system simulation integration test crate
//! (`vera20k-sim-scenario-tests`).
//!
//! Lives above `vera20k-sim-runtime` so edits inside `vera20k-sim-runtime` do not recompile
//! the scenario, pathfinding/bridge integration, and cross-system suites.

#![cfg_attr(
    all(feature = "test-support", not(test)),
    allow(
        dead_code,
        unused_imports,
        reason = "test-support compiles seams only test targets call"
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

#[cfg(test)]
use vera20k_map::{map, rules};
#[cfg(test)]
use vera20k_rules::{assets, test_fixture};
#[cfg(test)]
use vera20k_skirmish_launch::skirmish_launch;
#[cfg(test)]
use vera20k_util::util;

#[cfg(test)]
use sim::headless_scenario::driverless as headless_scenario;

#[path = "."]
pub mod sim {
    #[cfg(test)]
    pub use vera20k_sim_runtime::sim::*;
    #[cfg(test)]
    pub use vera20k_sim_base::sim::estimated_health;
    #[cfg(test)]
    pub use vera20k_sim_snapshot::sim::{headless_scenario, replay, snapshot};

    #[cfg(all(test, tests_sim_cross_system))]
    #[path = "../ai_buildable_parent_tests.rs"]
    mod ai_buildable_parent_tests;

    #[cfg(all(test, tests_sim_cross_system))]
    #[path = "../ares_anim_type_tests.rs"]
    mod ares_anim_type_tests;

    #[cfg(all(test, tests_sim_cross_system))]
    #[path = "../ares_bugfixes_buffer_tests.rs"]
    mod ares_bugfixes_buffer_tests;

    #[cfg(all(test, tests_sim_cross_system))]
    #[path = "../ares_bugfixes_tests.rs"]
    mod ares_bugfixes_tests;

    #[cfg(all(test, tests_sim_cross_system))]
    #[path = "../world/bridge_parity_harness_tests.rs"]
    mod bridge_parity_harness_tests;

    #[cfg(all(test, tests_sim_bridge_sim))]
    #[path = "../bridge_sim_tests/mod.rs"]
    mod bridge_sim_tests;

    #[cfg(all(test, tests_sim_cross_system))]
    #[path = "../estimated_health_tests.rs"]
    mod estimated_health_tests;

    #[cfg(all(test, tests_sim_cross_system))]
    #[path = "../world/global_parity_harness_tests.rs"]
    mod global_parity_harness_tests;

    #[cfg(all(test, tests_sim_cross_system))]
    #[path = "../world/mastermind_overload_tests.rs"]
    mod mastermind_overload_tests;

    #[cfg(all(test, tests_sim_pathfinding_sim))]
    #[path = "../pathfinding_sim_tests/mod.rs"]
    mod pathfinding_sim_tests;

    #[cfg(all(test, tests_sim_cross_system))]
    #[path = "../world/production_shadow_tests.rs"]
    mod production_shadow_tests;

    #[cfg(all(test, tests_sim_cross_system))]
    #[path = "../world/radiation_overlap_tests.rs"]
    mod radiation_overlap_tests;

    #[cfg(all(test, tests_sim_cross_system))]
    #[path = "../replay_determinism_tests.rs"]
    mod replay_determinism_tests;

    #[cfg(all(
        test,
        any(
            tests_sim_headless_retail,
            tests_sim_headless_movement,
            tests_sim_headless_world
        )
    ))]
    #[path = "mod.rs"]
    mod scenario_tests;

    #[cfg(all(test, tests_sim_cross_system))]
    #[path = "../world/slice6_retask_tests.rs"]
    mod slice6_retask_tests;

    #[cfg(all(test, tests_sim_cross_system))]
    #[path = "../stable_identity_tests.rs"]
    mod stable_identity_tests;
}
