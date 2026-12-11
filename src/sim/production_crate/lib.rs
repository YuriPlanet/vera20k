// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Vertical production subsystem crate (`vera20k-sim-production`).
//!
//! Owns production queues, build-time calculation, cadence stepping, per-step
//! charging, queue revalidation, per-factory demand matching, rate refresh,
//! and completion scheduling. Houses remain the sole owner of credits; world
//! lifecycle remains the sole owner of entity construction and placement.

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

use vera20k_rules::rules;
use vera20k_util::util;

#[cfg(any(test, feature = "test-support"))]
use vera20k_rules::test_fixture;

#[path = ".."]
pub mod sim {
    pub use vera20k_sim_base::sim::{intern, rng, sim_geo, timer};

    #[path = "production"]
    pub mod production {
        pub use vera20k_sim_world::sim::production::{production_types, state};

        pub mod demand;
        pub mod factory;
        pub mod live_rules;
        pub mod routing;
        pub mod scheduler;

        pub use demand::{Demand, DemandQueue, normalize_scope};
        pub use factory::{
            ALL_FACTORY_KINDS, AbandonedObject, CancelOutcome, EnqueueOutcome, Factory,
            FactoryEdit, FactoryHolder, FactoryRegistry, FactoryView, HeldBuildDuration,
            PRODUCTION_STEPS, PendingObject, ProductionState, QueueEntry, STEP_RATE_MAX,
            STEP_RATE_MIN, StepOutcome, TimeToBuildInputs, ares_time_to_build,
            ares_type_build_time, build_step_rate, factory_kind_bit, time_to_build,
            type_base_build_time, type_build_time,
        };
        #[cfg(any(test, feature = "test-support"))]
        pub use factory::{CreditWalletTest, native_factory_cadence, native_time_to_build_inputs};
        pub use live_rules::{LiveProductionRules, LiveWrite};
        pub use production_types::*;
        pub use routing::{
            category_for_object, factory_category_for_building, is_production_factory,
            production_category_for_object,
        };
        pub use scheduler::{
            ActiveFactoryEligibility, CompletedFactoryProduct, CreditWallet, FactoryRateTarget,
            InstantBuildRequest, PendingStepCharge, ProductionFrameSweep, ProductionSweepSummary,
            PublishedCompletion, QueueUpdateCategories, QueueUpdateDecision,
            ReadyPerFactoryBuilding, ReadyPerFactoryMobile, StepPayment, StripRecheckCandidate,
            compute_time_to_build,
        };
        pub use state::{AiPlacementTimer, AiSellRepair, RepairByte};
    }
}
