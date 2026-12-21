//! Shared attack target values re-exported at their historical `sim::` path.
//!
//! The definitions and `TargetTerrain` behavior are owned by `vera20k-values`;
//! the map crate implements `TargetTerrain` without depending on a command or
//! simulation crate.

pub use vera20k_values::values::target_kind::{NativeCellIdentity, TargetKind, TargetTerrain};
