// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Lean ECS world and component data substrate (`vera20k-sim-world`).
//!
//! Sits cleanly above Layer 0 (`vera20k-sim-base`, `vera20k-sim-pathfinding`,
//! `vera20k-sim-bridge`) and below sibling phase/subsystem crates and the
//! `vera20k-sim` tick orchestrator. Preserves exact `src/sim/...` file paths
//! and `sim::...` module paths.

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
use vera20k_map::{map, rules};
use vera20k_skirmish_launch::skirmish_launch;
use vera20k_util::util;

#[cfg(any(test, feature = "test-support"))]
use vera20k_rules::test_fixture;

#[path = ".."]
pub mod sim {
    pub use vera20k_sim_base::sim::*;
    pub use vera20k_sim_bridge::sim::{bridge_specs, bridge_state, overlay_grid};
    pub use vera20k_sim_pathfinding::sim::pathfinding;

    #[cfg(any(test, feature = "test-support"))]
    pub mod ai_team_oracle_fixture;
    #[cfg(any(test, feature = "test-support"))]
    pub mod bridge_hierarchy_fixture;
    pub mod building_construction;
    pub mod command;
    pub mod command_queue;
    pub mod selection;

    pub mod combat {
        pub mod burst;
        pub mod inviso_scatter;
        pub mod rof;
        pub mod state;
        pub mod target_kind;
        pub mod threat_mask;

        pub use state::{
            BUNKER_AIR_WEAPON, BaseDefenseResponseState, BerserkState, CombatLightRequest,
            KillRecord, LastFireFrame, RetargetAfterStop, ScreenShakeUpdate, WeaponSlot,
        };
        pub use target_kind::TargetKind;
    }

    pub mod mission {
        pub mod control;
        pub mod leaf;
        pub mod state;
        pub mod timer;
        pub mod verb;

        pub use crate::rules::mission_data::{MISSION_COUNT, MissionType};
        pub use control::{MissionControl, MissionControlEntry};
        pub use leaf::MissionLeafState;
        pub use state::{MissionCom, MissionId};
        pub use timer::{MissionDispatchTimer, MissionTimer};
        pub const MISSION_STUB_FRAMES: i32 = 450;
    }

    pub mod movement {
        pub mod facing_class;
        pub mod group_destination;
        pub mod infantry_entry;
        pub mod locomotor_ready;
        pub mod track_fresh_dispatch;
    }

    pub mod production {
        pub mod live_rules;
        pub mod production_types;
        pub mod state;

        pub use production_types::ProductionCategory;
        pub use state::{AiPlacementTimer, AiSellRepair, RepairByte};
    }

    pub mod projectile {
        pub mod coord;

        pub use coord::ProjectileCoord;
    }

    pub mod snapshot {
        pub mod retired_driver;
        pub mod saved_ids;
    }

    pub mod superweapon {
        pub mod airstrike_tint;
        pub mod state;

        pub use state::{
            ChronoScreenCommand, ChronoScreenState, DropPodFlight, PaidSuperWeaponSelection,
        };
    }

    pub mod teams {
        pub mod house_creation;
        pub mod table;
    }

    pub mod world {
        pub mod frame_channel;
        #[cfg(feature = "unit-ai-split")]
        pub mod per_cell_profile;
    }
}
