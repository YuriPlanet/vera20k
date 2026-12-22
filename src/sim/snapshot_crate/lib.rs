// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! VERA20k simulation snapshot, save migration, replay, and driverless headless
//! scenario loader (`vera20k-sim-snapshot`).
//!
//! Lives above `vera20k-sim-runtime` so `vera20k-sim-runtime` builds without save-layout
//! tracing, `VERA20K_SNAPSHOT_LAYOUT`, migration tables, gzip/zlib storage, or
//! frozen release-save tests. Leaf clients (`vera20k-net`, `vera20k-render`,
//! `vera20k-audio`, `vera20k-ui`) depend on narrower crates such as
//! `vera20k-sim-command`, `vera20k-sim-base` or `vera20k-sim-world`, and only
//! their tests on this crate or the `vera20k-sim` facade.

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

// Lower crates at the exact `crate::...` paths the snapshot/replay/scenario
// modules expect.
use vera20k_map::{map, rules, skirmish_modes};
use vera20k_rules::assets;
use vera20k_skirmish_launch::skirmish_launch;
use vera20k_util::util;

#[cfg(any(test, feature = "test-support"))]
use vera20k_rules::test_fixture;

#[path = ".."]
pub mod sim {
    pub use vera20k_sim_runtime::sim::*;

    pub mod headless_scenario;
    pub mod replay;
    pub mod snapshot;
}
