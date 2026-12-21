// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Layer-0 shared vocabulary (`vera20k-values`).
//!
//! Owns the plain values and constants that rules, map, command records, the
//! simulation and the Wasm ABI all need, so none of those crates has to depend
//! on a higher layer for them. The crates that expose them at their historical
//! `rules::...`, `map::...`, `sim::...` and `vera20k_wasm_ext_abi` paths
//! re-export them from here.

#[path = "mod.rs"]
pub mod values;
