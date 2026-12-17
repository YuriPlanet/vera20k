//! State that `vision::fog_objects` owns.

use crate::sim::components::DriveCoord;
use crate::sim::intern::InternedId;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FoggedDrawKind {
    Building,
    Animation,
}

/// The meaningful fields of one native 16-byte drawing record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FoggedDrawRecord {
    pub kind: FoggedDrawKind,
    pub type_ref: InternedId,
    pub frame: i32,
    pub no_zshape: bool,
    pub z_adjust: i32,
}

/// Snapshot geometry is independent of any live entity or camera.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FrozenBuilding {
    pub owner: InternedId,
    pub location: DriveCoord,
    pub level: i32,
    pub visible: bool,
    pub records: Vec<FoggedDrawRecord>,
}
