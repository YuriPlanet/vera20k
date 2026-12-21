// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Shared command vocabulary, command queues and the network queue contract
//! (`vera20k-sim-command`).
//!
//! Sits below `vera20k-rules`, `vera20k-map`, `vera20k-sim-base`, the
//! simulation crates and `vera20k-net`. Command records carry only plain
//! values and constants owned here; the rules, map, simulation and ABI crates
//! re-export them at their old paths.

#![cfg_attr(
    all(feature = "test-support", not(test)),
    allow(
        dead_code,
        unused_imports,
        reason = "test-support compiles seams only higher crates' tests call"
    )
)]
#![cfg_attr(
    test_focus,
    allow(
        dead_code,
        unused_imports,
        reason = "a focused test build compiles only its group's tests"
    )
)]

#[cfg(all(target_arch = "wasm32", target_os = "unknown", not(feature = "wasm")))]
compile_error!("browser builds require --features wasm");

use vera20k_util::util;

#[cfg(any(test, feature = "test-support"))]
use vera20k_util::test_fixture;

mod game_options;
mod intern_id;
mod mission_type;
mod production_types;

#[path = ".."]
pub mod sim {
    pub mod command;
    pub mod command_queue;

    pub mod intern {
        pub use crate::intern_id::InternedId;
    }

    pub mod mission {
        pub use crate::mission_type::{MISSION_COUNT, MissionType};
    }

    pub mod game_options {
        pub use crate::game_options::*;
    }

    pub mod production {
        pub use crate::production_types::{BuildTypeId, ProductionCategory};
    }

    pub mod production_types {
        pub use crate::production_types::{BuildTypeId, ObjectCategory, ProductionCategory};
    }

    pub mod combat {
        pub mod target_kind;

        pub use target_kind::{NativeCellIdentity, TargetKind, TargetTerrain};
    }

    pub mod paid_super_weapon_selection;

    pub mod superweapon {
        pub use crate::sim::paid_super_weapon_selection::PaidSuperWeaponSelection;
    }

    /// Capacity supported by this engine's cell addressing.
    pub const MAX_CELL_SIDE: u16 = 1024;
    /// VERA seats up to thirty players in a network room.
    pub const NETWORK_PLAYER_SLOT_COUNT: usize = 30;
    /// Largest client message (RFC 15.4, `client_send_message`).
    pub const MAX_MESSAGE_BYTES: usize = 96;

    pub mod multiplayer_checksum {
        pub mod retail;

        pub use retail::{
            ChecksumObject, RTTI_ANIM, RetailChecksumAccumulator, SYNC_EXEMPT_ANIM_ID,
        };
    }

    pub mod world {
        pub mod network_queue;

        pub use network_queue::{
            NetworkInterruption, NetworkQueueContext, NetworkQueueError, NetworkQueuePass,
            NetworkQueues,
        };
    }
}
