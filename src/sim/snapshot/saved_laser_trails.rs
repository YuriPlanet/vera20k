//! Neutral saved Phobos LaserTrail history.
//!
//! Phobos `LaserTrailClass::Serialize` (`New/Entity/LaserTrailClass.cpp`)
//! writes `Type`, `Visible`, `Cloaked`, `FLH`, `IsOnTurret`, `CurrentColor`,
//! `LastLocation` and `Intrinsic` for every trail owned by a Techno
//! (`TechnoExt::Serialize`), Bullet (`BulletExt::Serialize`) or VoxelAnim
//! (`VoxelAnimExt::Serialize`). Native player-load construction skips the
//! Construct/Unlimbo hooks, so the saved trail vector and its last segment
//! point come back as stored rather than being rebuilt from scratch.
//!
//! This record is VERA's neutral transport for that presentation state; the
//! app presentation owner validates it and hydrates its runtime. No renderer
//! or app type enters the simulation snapshot layout.

use serde::{Deserialize, Serialize};

use crate::sim::intern::InternedId;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum SavedLaserTrailOwnerKind {
    Techno,
    Projectile,
    VoxelAnim,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SavedLaserTrailOwnerKey {
    pub kind: SavedLaserTrailOwnerKind,
    pub id: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SavedLaserTrailOrigin {
    Intrinsic,
    AttachEffect { attach_type_index: u32 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedLaserTrail {
    pub type_index: u32,
    pub origin: SavedLaserTrailOrigin,
    pub flh: [i32; 3],
    pub on_turret: bool,
    /// Phobos `Nullable<CoordStruct> LastLocation`: `None` is unset.
    pub last_location: Option<[i32; 3]>,
    pub visible: bool,
    pub cloaked: bool,
    pub current_color: [u8; 3],
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedLaserTrailOwner {
    pub key: SavedLaserTrailOwnerKey,
    pub object_type: Option<InternedId>,
    pub projectile_type: Option<InternedId>,
    pub owner_house: Option<InternedId>,
    pub in_tunnel: bool,
    pub on_drop_pod: bool,
    pub droppod_intrinsics_removed: bool,
    pub suppressed_attach_droppod: Vec<(u32, u32)>,
    pub trails: Vec<SavedLaserTrail>,
}

/// Saved trail owners in a stable key order, outside the simulation hash.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedLaserTrails {
    pub owners: Vec<SavedLaserTrailOwner>,
}
