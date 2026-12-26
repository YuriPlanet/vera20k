// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Saved one-use superweapon selection shared by commands and state.

use crate::sim::intern::InternedId;
use serde::{Deserialize, Serialize};

/// Saved, owner-scoped one-use selection for money-bearing two-click powers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PaidSuperWeaponSelection {
    pub source: InternedId,
    pub destination: InternedId,
    pub sequence: u64,
}
