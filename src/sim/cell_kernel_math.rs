//! Pure cell-kernel distance and sub-cell selection math shared across
//! `vera20k-sim-world` and higher simulation crates.

pub use crate::sim::sim_geo::{CellCoordinate, WorldCoordinate, cell_center};

pub const CELL_CENTER_LEPTONS: i32 = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellQueryPoint {
    pub x: i32,
    pub y: i32,
}

/// 2D integer approximate distance used by cell queries.
pub fn native_xy_distance(dx: i32, dy: i32) -> i32 {
    crate::util::native_x87::sqrt_approx_length([dx, dy])
}

/// 3D integer approximate distance `(dz^2 + dy^2) + dx^2`.
pub fn native_xyz_distance(dx: i32, dy: i32, dz: i32) -> i32 {
    crate::util::native_x87::sqrt_approx_length([dz, dy, dx])
}

/// Preferred infantry sub-cell spot (0..=4) for an in-cell offset.
pub fn infantry_preferred_spot(point: CellQueryPoint) -> u8 {
    let x = point.x & 0xff;
    let y = point.y & 0xff;
    if crate::util::native_x87::sqrt_approx_length([
        x - CELL_CENTER_LEPTONS,
        y - CELL_CENTER_LEPTONS,
    ]) < 60
    {
        return 0;
    }
    let bits = u8::from(x > CELL_CENTER_LEPTONS) | (u8::from(y > CELL_CENTER_LEPTONS) << 1);
    if bits == 0 { 0 } else { bits + 1 }
}
