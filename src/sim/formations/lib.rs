// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Cohesive group movement, independent of world storage and pathfinding.
//! The caller supplies entry results and optional bridge landing slots.

#![forbid(unsafe_code)]

use vera20k_util::util;

#[path = "."]
pub mod sim {
    pub mod group_destination;
}
