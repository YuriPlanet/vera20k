// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! VERA20k multiplayer lockstep transport (`vera20k-net`).
//!
//! Sits above `vera20k-sim-command`, `vera20k-util`, and
//! `vera20k-relay-protocol`, and reaches the neutral `vera20k-values`
//! vocabulary through `vera20k-sim-command`; its tests drive the whole
//! simulation (`vera20k-sim-runtime`).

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

// The shared command vocabulary, command queues and NetworkQueues trait from
// `vera20k-sim-command`, at the same paths the simulation runtime re-exports
// them, which the tests drive.
#[cfg(not(test))]
use vera20k_sim_command::sim;
#[cfg(test)]
use vera20k_sim_runtime::sim;
use vera20k_util::util;

#[cfg(test)]
use vera20k_map::{map, rules};
#[cfg(test)]
use vera20k_rules::test_fixture;

use vera20k_sim_command::sim::NETWORK_PLAYER_SLOT_COUNT;

#[path = "mod.rs"]
pub mod net;
