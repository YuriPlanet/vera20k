// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Wasm extension module runtime (`vera20k-sim-ext`), layered above `vera20k-sim`.
//!
//! Owns Wasmtime / browser Wasm module execution, the `vera:sim@1.0` host
//! implementation, rules-stage `on_rules` loading (`PreparedExtModules`), INI
//! trigger compilation, and client read projections. `vera20k-sim` holds only
//! the pure state (`sim::ext_state`) and `vera20k-wasm-ext-abi` with zero
//! Wasm runtime or compiler dependencies.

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

// Lower crates at the exact `crate::...` paths the extension runtime expects.
use vera20k_map::{map, rules, skirmish_modes};
use vera20k_rules::assets;
use vera20k_skirmish_launch::{bot_files, skirmish_launch};
use vera20k_util::util;

#[path = "."]
pub mod sim {
    pub use vera20k_sim::sim::*;
    pub use vera20k_sim_snapshot::sim::{headless_scenario, replay, snapshot};

    #[path = "mod.rs"]
    pub mod ext_modules;
}

#[cfg(any(test, feature = "test-support"))]
pub use sim::ext_modules::ExtModulesSlotExt;
pub use sim::ext_modules::{self, SimExtModulesExt, driver, prepare_scenario_modules};
