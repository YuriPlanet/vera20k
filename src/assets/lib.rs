// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! VERA20k assets (`vera20k-assets`): the readers of the retail and modded
//! asset formats, above `vera20k-util` and below the rules.
//!
//! The crate holds one module, `assets`, declared from this folder's
//! `mod.rs`, so its paths read `assets::...` here and in the crates that
//! re-export it (`vera20k_core::assets`, the client's `crate::assets`).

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
pub mod assets;

// The layer below, as `crate::util` the way the other crates name it.
use vera20k_util::util;

// Fixture files that library tests read from the checkout.
#[cfg(any(test, feature = "test-support"))]
use vera20k_util::test_fixture;
