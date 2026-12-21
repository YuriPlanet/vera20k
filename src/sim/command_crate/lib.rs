// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Shared command vocabulary, command queues and the network queue contract
//! (`vera20k-sim-command`).
//!
//! Sits above `vera20k-sim-base` and below `vera20k-sim-world`, which
//! re-exports every module at its old `sim::...` path. The network transport
//! depends on this crate alone for command records, queue timing and the
//! `NetworkQueues` trait; it does not pull in the ECS world or asset layers.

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

// Lower crates at the exact `crate::...` paths the simulation expects.
use vera20k_map::map;
use vera20k_rules::rules;
use vera20k_skirmish_launch::skirmish_launch;
use vera20k_util::util;

#[cfg(any(test, feature = "test-support"))]
use vera20k_rules::test_fixture;

#[path = ".."]
pub mod sim {
    pub use vera20k_sim_base::sim::*;

    pub mod command;
    pub mod command_queue;

    pub mod mission {
        pub use crate::rules::mission_data::MissionType;
    }

    pub mod production {
        pub use vera20k_sim_base::sim::production_types::*;
    }

    pub mod superweapon {
        pub use vera20k_sim_base::sim::paid_super_weapon_selection::PaidSuperWeaponSelection;
    }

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
