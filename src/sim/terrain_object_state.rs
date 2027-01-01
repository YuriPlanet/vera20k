//! What crates below the runtime may ask of `terrain_object`.

/// The terrain objects a reader below the runtime asks about. The runtime's
/// `TerrainObjectStore` answers it, so a function generic over it compiles
/// to the same direct read.
pub trait TerrainObjectIds {
    /// Whether a live terrain object has this stable id.
    fn contains_terrain_object(&self, stable_id: u64) -> bool;

    /// The cell a live terrain object occupies (`TerrainClass::GetCell`), when
    /// the owner can answer it. Fixture-only implementations leave it unknown
    /// so cell eligibility is skipped.
    fn terrain_object_cell(&self, _stable_id: u64) -> Option<(u16, u16)> {
        None
    }

    /// `TerrainClass::GetCoords` world coordinates (`x`, `y`, `z` leptons)
    /// when the owner can answer it, for Phobos `ForceWeapon.InRange` distance.
    fn terrain_object_world_coord(&self, _stable_id: u64) -> Option<(i32, i32, i32)> {
        None
    }
}
