// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! VERA20k core — the GPU-free engine facade crate (`vera20k-core`).
//!
//! Re-exports the layered engine crates (`util`, `assets`, `rules`, `map`,
//! `skirmish_launch`, `sim`, `net`, `headless_scenario`, `play_cli`) and hosts
//! the standalone engine binaries (`sim-bench`, `parity-digest`, `vera20k-play`,
//! `snapshot-layout`, `lan-fault-proxy`).

#![cfg_attr(
    all(feature = "test-support", not(test)),
    allow(
        dead_code,
        unused_imports,
        reason = "test-support compiles seams only client tests call"
    )
)]

#[cfg(all(target_arch = "wasm32", target_os = "unknown", not(feature = "wasm")))]
compile_error!("browser builds require --features wasm");

// The instrumented game runs the same workloads as the standalone benchmark.
// Its modules refer to this facade by the package name in both builds.
#[cfg(vera20k_pgo_train)]
extern crate self as vera20k_core;
#[cfg(vera20k_pgo_train)]
#[path = "bin/sim-bench.rs"]
mod training;
#[cfg(vera20k_pgo_train)]
pub use training::run as run_pgo_training;

pub use vera20k_headless::headless_scenario;
#[cfg(any(test, feature = "test-support"))]
pub use vera20k_map::retail_battle_fixture;
pub use vera20k_map::{map, rng_continuation, rules, skirmish_modes};
pub use vera20k_net::net;
pub use vera20k_play_cli::play_cli;
pub use vera20k_rules::{GameAssetManager, assets};
#[cfg(any(test, feature = "test-support"))]
pub use vera20k_rules::test_fixture;
pub mod sim {
    pub use vera20k_sim::sim::*;
    pub use vera20k_sim_ext::sim::ext_modules;
    // Autoplay's match harness reads the concrete team VM; the world only
    // exposes it through the roster trait, which the facade must re-export
    // for the standalone binaries.
    pub use vera20k_sim_teams::sim::team_script_vm;
}
pub use vera20k_sim_commander as sim_commander;
pub use vera20k_sim_ext as sim_ext;
pub use vera20k_skirmish_launch::{bot_files, skirmish_launch};
pub use vera20k_util::util;

/// The drivers of VERA AI's commanders, the simulation modules and the team
/// scripts, for every match the client starts or loads (`SimHost::new`,
/// `StagedPlayerSave::load`).
pub use vera20k_headless::headless_scenario::{attach_snapshot_drivers, sim_drivers};
