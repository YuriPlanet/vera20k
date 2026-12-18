//! The GameEntity methods of `world::world_spawn::construction`.

use super::GameEntity;
use crate::map::entities::EntityCategory;
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::sim::authority_tokens::TypeProjectionWrite;
use crate::sim::world::construction_state::CrushableFacts;

impl GameEntity {
    /// The live type store's write (`type_conversion`): the new type and its
    /// voxel flag, the Kratos attitude a type change drops, then the type
    /// projection ([`Self::refresh_after_type_store`]).
    pub fn store_live_type(
        &mut self,
        token: crate::sim::authority_tokens::LiveTypeStore,
        new_type: crate::sim::intern::InternedId,
        destination: &crate::rules::object_type::ObjectType,
        rules: &crate::rules::ruleset::RuleSet,
    ) {
        self.type_ref = new_type;
        self.is_voxel = Self::object_uses_voxel(&destination.id, destination, rules);
        self.clear_kratos_aircraft_attitude();
        self.refresh_after_type_store(token, destination, rules);
    }

    pub fn refresh_after_type_store(
        &mut self,
        _: crate::sim::authority_tokens::LiveTypeStore,
        destination: &ObjectType,
        rules: &RuleSet,
    ) {
        self.refresh_type_projection(TypeProjectionWrite::issue(), destination, rules);
    }

    /// Derived reads of the live Type pointer. Construction, native bare type
    /// stores and Ares conversion10043740 share these caches without replaying constructors,
    /// manager allocation, passenger setup or discovery-history writes.
    pub fn refresh_type_projection(
        &mut self,
        token: TypeProjectionWrite,
        object: &ObjectType,
        rules: &RuleSet,
    ) {
        self.stamp_scoring_flags(token, object, rules);
        self.seldom.sight.stamp_type_sight(object.sight);
        self.seldom.crushable_facts = CrushableFacts::stamp(object);
        self.seldom.removal_facts.stamp_occupier(object.occupier);
        // Keep the building part sparse for units without a spotlight.
        if self.building.building_light.spotlight_capable() != object.has_spotlight {
            self.building.building_light.stamp(object.has_spotlight);
        }
        let category = self.category();
        self.seldom.type_facts.stamp(category, object);
    }

    /// Whether `barrel_facing` models the `+0x3A0` Secondary: a turreted
    /// unit's turret and every aircraft's Secondary. A building aims its
    /// `+0x388`, and `barrel_facing.is_some()` means "has a turret" to its
    /// readers, so every other object keeps none.
    pub fn type_has_secondary_facing(object: &ObjectType, category: EntityCategory) -> bool {
        (object.has_turret && category != EntityCategory::Structure)
            || category == EntityCategory::Aircraft
    }
}
