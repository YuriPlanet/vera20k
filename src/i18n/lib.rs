// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! VERA20k i18n (`vera20k-i18n`): VERA's own localized text, layered over the
//! retail string table (`[VERA] Language=`).
//!
//! The crate holds one module, `i18n`, declared from this folder's `mod.rs`,
//! so its paths read `i18n::...` here and in the client, which re-exports it.
//! It needs only the utilities and the asset readers, so it builds beside the
//! engine rather than after it.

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
pub mod i18n;

// The layers below, as `crate::util` and `crate::assets` the way the other
// crates name them.
use vera20k_assets::assets;
use vera20k_util::util;

// The engine's rules and test-directory fixture, which tests read through.
#[cfg(test)]
use vera20k_core::{map, rules};
