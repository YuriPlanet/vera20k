// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Shared simulation values, clocks and names. The deterministic streams
//! and parallel workers are re-exported from `vera20k-sim-execution`.
//!
//! Sits above the neutral `vera20k-values` crate and below
//! `vera20k-skirmish-launch`, `vera20k-sim-pathfinding`, and
//! `vera20k-sim`, preserving exact `src/sim/...` file paths and `sim::...`
//! module paths. The shared plain values (`combat::TargetKind`,
//! `combat::target_kind::NativeCellIdentity`,
//! `production_types::{ObjectCategory, ProductionCategory, BuildTypeId}` and
//! `intern::InternedId`) are owned by `vera20k-values` and re-exported here at
//! their old paths.
//! `nav_target_ref::NavTargetRef` stays here because
//! its pointer comparison reads the map terrain grid. The other records the
//! client's interface reads (`radar_event_type`, `saved_local_view`,
//! `superweapon_view`) sit at `sim::` here, and `vera20k-sim` re-exports them
//! at their old paths.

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
use vera20k_util::util;

#[cfg(any(test, feature = "test-support"))]
use vera20k_rules::test_fixture;

#[path = ".."]
pub mod sim {
    pub mod ai_buildable;
    #[path = "base/ai_observation.rs"]
    pub mod ai_observation;
    pub mod base_plan;
    pub mod cell_map;
    pub mod regional_cohorts;
    #[path = "base/commander_state.rs"]
    pub mod commander_state;
    pub mod combat {
        pub use vera20k_values::values::target_kind;
        pub use vera20k_values::values::target_kind::{
            NativeCellIdentity, TargetKind, TargetTerrain,
        };
    }
    pub mod dirty_cells;
    pub mod door;
    pub mod estimated_health;
    pub mod game_options;
    #[cfg(any(test, feature = "test-support"))]
    pub mod health_ratio_fixture;
    pub mod intern;
    pub mod ion_blast_ripple;
    pub mod nav_target_ref;
    pub mod object_fall;
    pub use vera20k_sim_execution::sim::{parallel, rng};
    // The production and superweapon views, the radar event types and the
    // saved local view the client's interface (`vera20k-ui`) reads: plain
    // data the simulation fills, kept below it so an edit to the simulation
    // does not rebuild the interface. `vera20k-sim` re-exports each at its
    // old path.
    #[path = "production/production_types.rs"]
    pub mod production_types;
    #[path = "base/radar_event_type.rs"]
    pub mod radar_event_type;
    #[path = "snapshot/saved_local_view.rs"]
    pub mod saved_local_view;
    #[path = "base/sim_geo.rs"]
    pub mod sim_geo;
    pub mod stage;
    pub use stage::StageClass;
    #[path = "base/superweapon_view.rs"]
    pub mod superweapon_view;
    pub mod timer;
    pub use crate::util::debug_checks::live_read_check_enabled;
    pub mod type_handle_table;
    pub mod warhead_anim;
}
