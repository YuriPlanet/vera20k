//! The maps' tests that run against the engine above them: they drive the
//! simulation, its RNG or the headless scenario, so they build in this crate
//! rather than in `vera20k-map`. Each says which map module it tests.

mod actions_tests;
mod resolved_terrain_land_rows_tests;
mod resolved_terrain_load_fill_tests;
mod resolved_terrain_pavement_catalog_tests;
mod rng_continuation_tests;
