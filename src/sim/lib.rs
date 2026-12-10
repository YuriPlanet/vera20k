// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! VERA20k deterministic simulation (`vera20k-sim`).
//!
//! Owns `sim` and frozen player-save validation (`sim::snapshot::release_save_tests`)
//! without depending on `net`, `headless_scenario`, `play_cli`, `render`, `ui`,
//! `audio`, or `app`.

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
use vera20k_map::{map, rng_continuation, rules, skirmish_modes};
use vera20k_rules::assets;
use vera20k_skirmish_launch::skirmish_launch;
use vera20k_util::util;

#[cfg(any(test, feature = "test-support"))]
use vera20k_rules::test_fixture;

#[path = "mod.rs"]
pub mod sim;

// This crate's tests load scenarios without the modules and drivers of the
// crates above it.
#[cfg(test)]
use sim::headless_scenario::driverless as headless_scenario;
