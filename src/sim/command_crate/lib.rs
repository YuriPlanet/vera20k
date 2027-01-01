// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Shared command records, command queues and the network queue contract
//! (`vera20k-sim-command`).
//!
//! Sits above the neutral Layer-0 `vera20k-values` and `vera20k-util` crates
//! and below `vera20k-net` and `vera20k-sim-world`, beside `vera20k-sim-base`;
//! `vera20k-rules` and `vera20k-map` use `vera20k-values` directly and do not
//! depend on this crate. Plain shared values and constants are owned by
//! `vera20k-values`; this crate re-exports them at their historical `sim::...`
//! paths alongside the command-owned records and queues, and the Wasm ABI
//! re-exports the shared message limit from the same owner.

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

#[path = ".."]
pub mod sim {
    pub mod command;
    pub mod command_queue;

    pub mod intern {
        pub use vera20k_values::values::intern_id::InternedId;
    }

    pub mod mission {
        pub use vera20k_values::values::mission_type::{MISSION_COUNT, MissionType};
    }

    pub mod game_options {
        pub use vera20k_values::values::game_options::*;
    }

    pub mod production {
        pub use vera20k_values::values::production_types::{BuildTypeId, ProductionCategory};
    }

    pub mod production_types {
        pub use vera20k_values::values::production_types::{
            BuildTypeId, ObjectCategory, ProductionCategory,
        };
    }

    pub mod combat {
        pub use vera20k_values::values::target_kind;
        pub use vera20k_values::values::target_kind::{
            NativeCellIdentity, TargetKind, TargetTerrain,
        };
    }

    pub mod paid_super_weapon_selection;

    pub mod superweapon {
        pub use crate::sim::paid_super_weapon_selection::PaidSuperWeaponSelection;
    }

    pub use vera20k_values::values::{MAX_CELL_SIDE, MAX_MESSAGE_BYTES, NETWORK_PLAYER_SLOT_COUNT};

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
