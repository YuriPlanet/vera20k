// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Deterministic storage primitives. Callers own the records and decide
//! what a mutation invalidates. This crate has no game or platform types.

#![forbid(unsafe_code)]

#[path = "."]
pub mod sim {
    pub mod dense_id_map;
    pub mod paged_index;
    pub mod slots;
    pub mod touch_log;
}
