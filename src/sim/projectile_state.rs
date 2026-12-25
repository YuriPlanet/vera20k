//! State that `projectile` owns.

use crate::sim::projectile::ProjectileCoord;
/// Native Bullet +E8/+F0/+F8 binary64 velocity, in leptons per frame.
///
/// Fire 468691 copies all six DWORDs, ordinary AI 467AB2 copies its scratch
/// doubles back, and Vertical 4672A3 scales this same persistent vector.
/// Integer coordinates are projections of this authority, never a second state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct ProjectileVelocity {
    pub x: crate::util::native_x87::NativeF64Bits,
    pub y: crate::util::native_x87::NativeF64Bits,
    pub z: crate::util::native_x87::NativeF64Bits,
}

impl ProjectileVelocity {
    pub const fn new(x: i32, y: i32, z: i32) -> Self {
        use crate::util::native_x87::NativeF64Bits;
        // Every signed i32 is exactly representable as binary64.
        Self {
            x: NativeF64Bits::from_bits((x as f64).to_bits()),
            y: NativeF64Bits::from_bits((y as f64).to_bits()),
            z: NativeF64Bits::from_bits((z as f64).to_bits()),
        }
    }

    pub const fn from_native(components: [crate::util::native_x87::NativeF64Bits; 3]) -> Self {
        Self {
            x: components[0],
            y: components[1],
            z: components[2],
        }
    }

    pub const fn native(self) -> [crate::util::native_x87::NativeF64Bits; 3] {
        [self.x, self.y, self.z]
    }

    pub fn integer_projection(self) -> ProjectileCoord {
        let [x, y, z] = ProjectileCollisionMotion::quantized(self.native());
        ProjectileCoord::new(x, y, z)
    }
}

/// Ordinary AI compares its binary64 candidate before ftol; the bridge and
/// cell lookups separately consume the integer coordinate (467494..4677D3).
#[derive(Debug, Clone, Copy)]
pub struct ProjectileCollisionMotion {
    pub candidate: [crate::util::native_x87::NativeF64Bits; 3],
    pub velocity: [crate::util::native_x87::NativeF64Bits; 3],
}

impl ProjectileCollisionMotion {
    pub fn from_coordinate(candidate: ProjectileCoord, velocity: ProjectileVelocity) -> Self {
        use crate::util::native_x87::NativeF64Bits;
        Self {
            candidate: [candidate.x, candidate.y, candidate.z]
                .map(|value| NativeF64Bits::from_bits(f64::from(value).to_bits())),
            velocity: velocity.native(),
        }
    }

    pub fn candidate_coord(&self) -> ProjectileCoord {
        let [x, y, z] = Self::quantized(self.candidate);
        ProjectileCoord::new(x, y, z)
    }

    pub fn quantized(values: [crate::util::native_x87::NativeF64Bits; 3]) -> [i32; 3] {
        use crate::util::native_x87::X87Chop53;
        values.map(|value| {
            X87Chop53::ftol_i64(X87Chop53::load_f64(value).expect("finite collision input"))
                .expect("representable collision coordinate") as i32
        })
    }
}
