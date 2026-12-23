// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! VERA20k util (`vera20k-util`): the shared utilities every engine and
//! client module uses, with no dependency on any of them.
//!
//! The crate holds one module, `util`, declared from this folder's `mod.rs`,
//! so its paths read `util::...` here and in the crates that re-export it
//! (`vera20k_core::util`, the client's `crate::util`).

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
pub mod util;

// Random maps hand their cursor to the simulation without either
// implementation depending on the other.
#[path = "../rng_continuation.rs"]
pub mod rng_continuation;

// Fixture files that library tests read from the checkout, as
// `crate::test_fixture` the way the other crates name it.
#[cfg(any(test, feature = "test-support"))]
pub use util::test_fixture;
