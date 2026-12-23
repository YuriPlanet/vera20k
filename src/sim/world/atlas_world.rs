//! The renderer's reads of a running world (`vera20k-sim-world`'s
//! `render_view`), answered by the Simulation and its Anims.

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::anim_class::{AnimId, AnimObject, AnimRemap};
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::vision::FogState;
use crate::sim::world::Simulation;
use vera20k_sim_world::sim::render_view::{AnimLook, AtlasWorld, RadarControl, RadarHouses};

impl AnimLook for AnimObject {
    fn type_id(&self) -> InternedId {
        AnimObject::type_id(self)
    }

    fn remap(&self) -> Option<AnimRemap> {
        AnimObject::remap(self)
    }

    fn owner_house(&self) -> Option<InternedId> {
        AnimObject::owner_house(self)
    }

    fn invoker_house(&self) -> Option<InternedId> {
        AnimObject::invoker_house(self)
    }
}

impl AtlasWorld for Simulation {
    type Anim = AnimObject;

    fn interner(&self) -> &StringInterner {
        Simulation::interner(self)
    }

    fn current_house(&self) -> Option<InternedId> {
        Simulation::session(self).current_house()
    }

    fn entities(&self) -> &EntityStore {
        &self.substrate.entities
    }

    fn fog(&self) -> &FogState {
        Simulation::fog(self)
    }

    fn resolved_terrain(&self) -> Option<&ResolvedTerrainGrid> {
        Simulation::resolved_terrain(self)
    }

    fn has_any_miner(&self) -> bool {
        Simulation::has_any_miner(self)
    }

    fn ext_module_image(&self, id: u64) -> Option<&str> {
        Simulation::ext_module_image(self, id)
    }

    fn ext_module_images(&self) -> impl Iterator<Item = &str> {
        Simulation::ext_module_images(self)
    }

    fn anim(&self, id: AnimId) -> Option<&AnimObject> {
        self.substrate.anims.get(id)
    }

    fn anims(&self) -> impl Iterator<Item = &AnimObject> {
        Simulation::anims(self).map(|(_, anim)| anim)
    }

    fn house_types(&self) -> impl Iterator<Item = InternedId> {
        Simulation::houses(self)
            .values()
            .map(|house| house.house_type_id())
    }
}

impl RadarHouses for crate::sim::houses::Houses {
    fn multiplay_passive(&self, house: InternedId) -> Option<bool> {
        self.get(&house).map(|house| house.multiplay_passive())
    }
}

impl RadarControl for crate::sim::world::ControlProjection<'_> {
    fn native_player_on(&self, owner: InternedId, viewer: Option<InternedId>) -> bool {
        crate::sim::world::ControlProjection::native_player_on(self, owner, viewer)
    }

    fn viewer_is_defeated(&self, viewer: Option<InternedId>) -> bool {
        crate::sim::world::ControlProjection::viewer_is_defeated(self, viewer)
    }

    fn requires_local_sight(&self, viewer: InternedId) -> bool {
        crate::sim::world::ControlProjection::requires_local_sight(self, viewer)
    }
}
