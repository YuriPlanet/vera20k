// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Client-facing simulation facade: the snapshot crate combines the live
//! runtime with saves, replays and scenario loading under the original module
//! paths. Leaf clients that need only shared values, the command contract or
//! world state depend on `vera20k-sim-base`, `vera20k-sim-command` or
//! `vera20k-sim-world` directly instead of this facade.

pub use vera20k_sim_snapshot::sim;
