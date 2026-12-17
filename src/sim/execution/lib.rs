// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Ordered worker operations and deterministic random streams. These run
//! without a game world, rules or map loader.

#![forbid(unsafe_code)]

#[cfg(all(target_arch = "wasm32", target_os = "unknown", not(feature = "wasm")))]
compile_error!("browser builds require --features wasm");

#[cfg(any(test, feature = "test-support"))]
use vera20k_util::test_fixture;
use vera20k_util::{rng_continuation, util};

#[path = ".."]
pub mod sim {
    #[cfg_attr(
        all(target_arch = "wasm32", not(feature = "wasm-threads")),
        path = "parallel_web.rs"
    )]
    pub mod parallel;
    #[cfg(all(
        test,
        tests_sim_execution,
        feature = "wasm",
        not(target_arch = "wasm32")
    ))]
    #[path = "parallel_web.rs"]
    mod parallel_web_tests;
    pub mod rng;
}
