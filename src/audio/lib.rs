// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! VERA20k audio (`vera20k-audio`): sound effects, music and voices, played
//! through rodio.
//!
//! The crate holds one module, `audio`, declared from this folder's
//! `mod.rs`, so its paths read `audio::...` here and in the client, which
//! re-exports it.

// Other crates' tests build this crate with `test-support` but without
// cfg(test), so test-only code here lacks its in-crate test callers; the
// normal and cfg(test) builds keep the dead-code and unused-import lints.
#![cfg_attr(
    all(feature = "test-support", not(test)),
    allow(
        dead_code,
        unused_imports,
        reason = "test-support compiles seams only other crates' tests call"
    )
)]
// A focused test build leaves out the other test groups, and with them the
// callers of test-only helpers outside the group (tools/README.md, "Test groups").
#![cfg_attr(
    test_focus,
    allow(
        dead_code,
        unused_imports,
        reason = "a focused test build compiles only its group's tests"
    )
)]

#[path = "mod.rs"]
pub mod audio;

// The engine's layers, as `crate::...` the way the client names them.
#[cfg(test)]
use vera20k_map::rules;
use vera20k_rules::assets;
#[cfg(not(test))]
use vera20k_rules::rules;
// The simulation's data the audio reads (sound targets, anim and drive
// coordinates, the saved static sounds) from `vera20k-sim-world`, at the same
// paths the whole simulation re-exports them, which the tests drive.
#[cfg(test)]
use vera20k_sim::sim;
#[cfg(not(test))]
use vera20k_sim_world::sim;
use vera20k_util::util;

// Fixture files that library tests read from the checkout.
#[cfg(test)]
use vera20k_rules::test_fixture;
