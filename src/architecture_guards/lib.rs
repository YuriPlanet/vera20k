// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Source-level dependency, ownership, layering and determinism guards
//! (`vera20k-arch-guards`).
//!
//! Pure standard-library source scans with zero engine or client dependencies,
//! so simulation and CI validation run every architecture guard without
//! compiling `app`, `render`, `net` or `sim`.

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

// Source-level dependency guards for the domain-boundaries ledger.
#[cfg(all(test, tests_architecture_guards))]
#[path = "mod.rs"]
mod architecture_guards;
