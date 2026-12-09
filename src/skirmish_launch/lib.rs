// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! VERA20k skirmish/multiplayer launch contract (`vera20k-skirmish-launch`).
//!
//! Shared between the shell/UI, lockstep networking, simulation bootstrap, and
//! headless scenario loading without depending on the full simulation or net.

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

#[path = "mod.rs"]
pub mod skirmish_launch;

// The Bots folder: bot modules players seat on computer seats (RFC 0001 6j).
pub mod bot_files;

use vera20k_map::skirmish_modes;
use vera20k_rules::rules;
use vera20k_sim_base::sim;
use vera20k_util::util;

#[cfg(any(test, feature = "test-support"))]
use vera20k_rules::test_fixture;
