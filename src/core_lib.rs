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

pub use vera20k_headless::headless_scenario;
#[cfg(any(test, feature = "test-support"))]
pub use vera20k_map::retail_battle_fixture;
pub use vera20k_map::{map, rng_continuation, rules, skirmish_modes};
pub use vera20k_net::net;
pub use vera20k_play_cli::play_cli;
pub use vera20k_rules::{GameAssetManager, assets};
#[cfg(any(test, feature = "test-support"))]
pub use vera20k_rules::test_fixture;
pub use vera20k_sim::sim;
pub use vera20k_skirmish_launch::{bot_files, skirmish_launch};
pub use vera20k_util::util;
