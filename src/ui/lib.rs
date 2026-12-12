// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! VERA20k UI (`vera20k-ui`): menus, dialogs and the in-game sidebar, their
//! layout and state, which the renderer and the app draw.
//!
//! The crate holds one module, `ui`, declared from this folder's `mod.rs`, so
//! its paths read `ui::...` here and in the client, which re-exports it.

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
pub mod ui;

// The layers below, as `crate::...` the way the client names them.
use vera20k_i18n::i18n;
use vera20k_map::{map, rules, skirmish_modes};
use vera20k_rules::assets;
// The simulation's vocabulary the interface reads (ids, timers, options and the
// production, superweapon and saved-view records), from `vera20k-sim-base`
// below the simulation: an edit to the simulation does not rebuild this crate.
use vera20k_sim_base::sim;
use vera20k_skirmish_launch::{bot_files, skirmish_launch};
use vera20k_util::util;

// Fixture files that library tests read from the checkout.
#[cfg(any(test, feature = "test-support"))]
use vera20k_rules::test_fixture;
