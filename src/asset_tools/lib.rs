// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! VERA20k asset tools (`vera20k-asset-tools`): headless asset inspection
//! for automated callers, behind the `asset` program.
//!
//! The crate holds one module, `asset_tools`, declared from this folder's
//! `mod.rs`, so its paths read `asset_tools::...` here and in the client,
//! which re-exports it.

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
pub mod asset_tools;

// The layers below, as `crate::...` the way the client names them.
use vera20k_map::{map, rules, skirmish_modes};
use vera20k_render::render;
use vera20k_rules::assets;
use vera20k_util::util;

// Fixture files that library tests read from the checkout.
#[cfg(test)]
use vera20k_rules::test_fixture;
