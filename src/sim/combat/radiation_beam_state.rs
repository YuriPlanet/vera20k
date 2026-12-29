//! State that `combat::radiation_beam` owns.

use crate::sim::projectile::ProjectileCoord;
use crate::util::native_x87::NativeF64Bits;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RadiationBeamBirth {
    pub frame: i32,
    pub from: ProjectileCoord,
    pub to: ProjectileCoord,
    pub z_adjust: i32,
    pub color: [u8; 3],
    /// The House whose colour presentation substitutes for `color`, and
    /// which of its colours, before the beam is stored.
    pub house: Option<crate::sim::intern::InternedId>,
    pub house_color: BeamHouseColor,
    pub duration: i32,
    pub amplitude: NativeF64Bits,
    /// Registry kind2 (SpawnRadEruption), drawn by RadBeam659CA0; otherwise
    /// the straight kind1 copied modes.
    pub eruption: bool,
}

/// Which colour of [`RadiationBeamBirth::house`] replaces the copied one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BeamHouseColor {
    /// The copied colour stands.
    None,
    /// `Beam.IsHouseColor`: the House's laser colour (+0x56FC), used by
    /// Phobos and by an Ares Prism support weapon (`BuildingClass_FireLaser`).
    Laser,
    /// Ares `Beam.IsHouseColor`: the House colour (+0x56F9) that
    /// TechnoClass_FireRadBeam1 (Ares.dll 10056010, hook 0x6FD64A) stores.
    House,
}
