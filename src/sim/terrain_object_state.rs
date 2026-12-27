//! What crates below the runtime may ask of `terrain_object`.

/// The terrain objects a reader below the runtime asks about. The runtime's
/// `TerrainObjectStore` answers it, so a function generic over it compiles
/// to the same direct read.
pub trait TerrainObjectIds {
    /// Whether a live terrain object has this stable id.
    fn contains_terrain_object(&self, stable_id: u64) -> bool;

    /// World coordinate in leptons of a live terrain object, for target
    /// distance queries. The runtime store answers it; lighter test doubles
    /// leave it unknown.
    fn terrain_object_world_coord(&self, stable_id: u64) -> Option<[i32; 3]> {
        let _ = stable_id;
        None
    }
}
