//! Spatial Federation primitives. No native game types, rules, global pool or I/O.
#![forbid(unsafe_code)]
pub mod cohorts;
pub mod ownership;
pub mod ownership_atlas;
pub mod access;
pub mod halo;
pub mod transaction;
pub mod column;
pub mod plane;
pub mod terrain_snapshot;
pub mod migration;
pub mod runtime;
pub mod topology;

#[cfg(test)]
mod tests;
