// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! VERA20k render (`vera20k-render`): the wgpu renderer, which reads the
//! simulation's state and the menus' view models and never changes them.
//!
//! The crate holds one module, `render`, declared from this folder's
//! `mod.rs`, so its paths read `render::...` here and in the client, which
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
pub mod render;

#[cfg(all(feature = "wasm-threads", target_arch = "wasm32", target_os = "unknown"))]
#[path = "../web/sim_worker.rs"]
pub mod sim_worker;

// The layers below, as `crate::...` the way the client names them.
use vera20k_i18n::i18n;
use vera20k_map::{map, rules};
use vera20k_rules::assets;
mod sim {
    pub use vera20k_sim::sim::*;
    pub use vera20k_sim_snapshot::sim::{headless_scenario, replay, snapshot};
}
use vera20k_ui::ui;
use vera20k_util::util;

// Fixture files that library tests read from the checkout.
#[cfg(any(test, feature = "test-support"))]
use vera20k_headless::headless_scenario;
#[cfg(any(test, feature = "test-support"))]
use vera20k_rules::test_fixture;
