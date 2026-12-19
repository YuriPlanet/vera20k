//! What the renderer reads of a running world, so that `vera20k-render`
//! depends on `vera20k-sim-world` alone. The runtime's `Simulation` and
//! `AnimObject` implement these reads; the renderer's atlas code is generic
//! over them.

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::anim_class::{AnimId, AnimRemap};
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::vision::FogState;

/// A live Anim as the sprite atlas sees it: its type, its colour remap and
/// the Houses whose colours it may draw in.
pub trait AnimLook {
    fn type_id(&self) -> InternedId;
    fn remap(&self) -> Option<AnimRemap>;
    fn owner_house(&self) -> Option<InternedId>;
    fn invoker_house(&self) -> Option<InternedId>;
}

/// The world reads the sprite atlas and its growth make: the objects and
/// Anims alive now, the images modules draw objects as, and the match's
/// House types.
pub trait AtlasWorld {
    type Anim: AnimLook;

    fn interner(&self) -> &StringInterner;
    /// `HouseClass::Player` — the match's current local player house, read
    /// read-only for palette selection (`IsVeins`).
    fn current_house(&self) -> Option<InternedId>;
    fn entities(&self) -> &EntityStore;
    fn fog(&self) -> &FogState;
    fn resolved_terrain(&self) -> Option<&ResolvedTerrainGrid>;
    /// Whether any object carries a harvester record.
    fn has_any_miner(&self) -> bool;
    /// The image a module draws object `id` as (`ImageOverride`).
    fn ext_module_image(&self, id: u64) -> Option<&str>;
    /// Every image a module draws some object as.
    fn ext_module_images(&self) -> impl Iterator<Item = &str>;
    fn anim(&self, id: AnimId) -> Option<&Self::Anim>;
    fn anims(&self) -> impl Iterator<Item = &Self::Anim>;
    /// The House type (country) of every House in the match.
    fn house_types(&self) -> impl Iterator<Item = InternedId>;
}

/// The House roster as the radar's object pixels ask it.
pub trait RadarHouses: Sync {
    /// `MultiplayPassive` of House `house`; `None` when there is no such House.
    fn multiplay_passive(&self, house: InternedId) -> Option<bool>;
}

/// The control queries the radar's object pixels and their sight make
/// (the runtime's `ControlProjection`).
pub trait RadarControl: Sync {
    /// Whether `owner` is the native player for `viewer`.
    fn native_player_on(&self, owner: InternedId, viewer: Option<InternedId>) -> bool;
    fn viewer_is_defeated(&self, viewer: Option<InternedId>) -> bool;
    /// Whether `viewer`'s radar needs its own sight of a cell.
    fn requires_local_sight(&self, viewer: InternedId) -> bool;
}
