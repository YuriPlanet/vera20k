//! What crates below the runtime may ask of `terrain_object`.

/// The terrain objects a reader below the runtime asks about. The runtime's
/// `TerrainObjectStore` answers it, so a function generic over it compiles
/// to the same direct read.
pub trait TerrainObjectIds {
    /// Whether a live terrain object has this stable id.
    fn contains_terrain_object(&self, stable_id: u64) -> bool;
}
