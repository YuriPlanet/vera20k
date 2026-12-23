// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Persistent simulation order. The turn list, drawing layers and pending
//! deletions share stable IDs but have independent membership rules.
//! Only the engine resolves IDs against live stores and runs callbacks.

#![forbid(unsafe_code)]

use vera20k_util::util;

#[path = "."]
pub mod sim {
    pub mod deferred_delete;
    pub mod display_layers;
    pub mod logic_vector;

    /// Shared IDs start at one. Local effects occupy a separate range so
    /// drawing them never changes the order or IDs seen by another peer.
    pub const LOCAL_ANIM_ID_BASE: u64 = 1 << 56;

    pub const fn is_local_anim_id(id: u64) -> bool {
        id >= LOCAL_ANIM_ID_BASE
    }

    // Declare the lookup order and eligibility for individual turns together.
    // Probe individual particles last because their systems own them.
    macro_rules! object_kinds {
        ($($kind:ident => $joins:literal,)+) => {
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub enum ObjectKind { $($kind,)+ }

            impl ObjectKind {
                pub const ALL: [Self; [$(Self::$kind),+].len()] = [$(Self::$kind),+];

                pub const fn joins_logic(self) -> bool {
                    match self { $(Self::$kind => $joins,)+ }
                }
            }
        };
    }

    object_kinds! {
        Entity => true,
        Anim => true,
        VoxelAnim => true,
        Spotlight => true,
        ParticleSystem => true,
        Terrain => true,
        Projectile => true,
        Wave => true,
        Smudge => false,
        Particle => false,
    }
}
