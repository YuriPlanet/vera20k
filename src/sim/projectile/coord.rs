//! Lepton-space projectile coordinate shared across combat, effects, and
//! projectile storage.

/// Lepton-space position for an in-flight projectile.
///
/// Cells contain 256 leptons. Keeping the flight state in signed integer
/// leptons avoids float math and makes the serialized state independent of
/// render coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct ProjectileCoord {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

impl ProjectileCoord {
    pub const fn new(x: i32, y: i32, z: i32) -> Self {
        Self { x, y, z }
    }

    /// Distance squared between two coordinates using exact f64 differences.
    pub fn distance_from_squared(self, other: Self) -> f64 {
        let dx = f64::from(self.x.wrapping_sub(other.x));
        let dy = f64::from(self.y.wrapping_sub(other.y));
        let dz = f64::from(self.z.wrapping_sub(other.z));
        dx * dx + dy * dy + dz * dz
    }
}
