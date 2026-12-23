// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Shared vehicle tracks. The movement host supplies its compass directions
//! and checks which turns the current locomotor can use.
#![forbid(unsafe_code)]

#[path = "."]
pub mod sim {
    pub mod geometry;
    pub mod progress;
}
