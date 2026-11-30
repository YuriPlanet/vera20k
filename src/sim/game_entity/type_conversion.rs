//! Ares 3.0p1 ConvertToType 10044130 keeps the actor, team and cargo. An
//! active temporal chain reaches its normal leave-target owner first.

use super::GameEntity;
use crate::map::entities::EntityCategory;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_type::DeliveryType;
use crate::sim::components::DriveCoord;
use crate::sim::conversion_health::ConversionHealth;
use crate::sim::house_tracking::HouseTracking;
use crate::sim::movement::ground_pose;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::world::{FrameEffects, Simulation, UninitContext};

/// Only the live type store can request a fresh projection for a registered actor.
pub(in crate::sim) struct LiveTypeStore(());

impl Simulation {
    /// Installed Ares TechnoClass_Update1004B320..1004B39C, hooked at6F9E50:
    /// sample Object+8C before GetCell5F6960 and Cell+EC, then reuse the one
    /// in-place conversion owner. A self pointer must not reset health,
    /// attachments, spotlight or tracking on every AI visit.
    pub(crate) fn update_ares_surface_conversion(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(actor) = self.substrate.entities.get(id) else {
            return;
        };
        let Some(source) = self.entity_object_type(actor, rules) else {
            return;
        };
        if source.surface_conversion(true).is_none() && source.surface_conversion(false).is_none() {
            return;
        }
        let water = if actor.on_bridge() {
            false
        } else {
            let Some(terrain) = self.resolved_terrain.as_ref() else {
                // Map-less component scenes have no CellClass to sample.
                return;
            };
            let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
            let location = ground_pose::object_location(actor, Some(terrain));
            let cell = ground_pose::query_object_cell(&cells, location);
            matches!(cells.land_type(cell), 2 | 6)
        };
        let Some(target) = source.surface_conversion(water) else {
            return;
        };
        let Some(destination) = rules.object_in_category(target.category, &target.id) else {
            return;
        };
        if std::ptr::eq(source, destination) {
            return;
        }
        let target = target.clone();
        self.convert_techno_type(id, &target, rules, effects);
    }

    /// A bare Type store (Unit `+0x6C4`), unlike [`Self::convert_techno_type`]:
    /// team script actions 44 and 45 (`0x006E94AA`, `0x006E9511`) write
    /// nothing else, and Ares' visceroid merge
    /// (`UnitClass_UpdatePosition_Visceroid @ 1004C530`) only Health besides.
    /// The Type facts VERA caches, which native reads from the Type, follow
    /// ([`Self::replace_live_type`]), the locomotor's included; the locomotor
    /// object itself, house tracking and Health are left as native leaves
    /// them.
    pub(crate) fn store_techno_type(&mut self, id: u64, destination: &ObjectType, rules: &RuleSet) {
        self.replace_live_type(id, destination, rules);
    }

    /// Publish a registered actor's new type and refresh the facts read from
    /// it, the locomotor's type caches included
    /// ([`LocomotorState::rebind_type_caches`]).
    fn replace_live_type(
        &mut self,
        id: u64,
        destination: &ObjectType,
        rules: &RuleSet,
    ) -> Option<&mut GameEntity> {
        let actor = self.substrate.entities.get(id)?;
        let carrier = actor.passenger_role().inside_transport_id();
        if let Some(carrier) = carrier.and_then(|id| self.substrate.entities.get_mut(id))
            && let Some(cargo) = carrier.passenger_role_mut().cargo_mut()
        {
            // CargoTotalSize 473483 reads the rider's currently bound Type.
            cargo.rider_changed_size(id, destination.size);
        }

        let new_type = self.interner.intern(&destination.id);
        // The new type is a new look for the presentation's atlas check.
        self.substrate.entities.note_look(id);
        let actor = self.substrate.entities.get_mut(id)?;
        actor.type_ref = new_type;
        actor.is_voxel = GameEntity::object_uses_voxel(&destination.id, destination, rules);
        actor.bind_foot_model_animation(actor.is_voxel);
        actor.refresh_after_type_store(LiveTypeStore(()), destination, rules);
        if let Some(locomotor) = actor.locomotor.as_mut() {
            locomotor.rebind_type_caches(destination);
        }
        Some(actor)
    }

    pub(crate) fn convert_techno_type(
        &mut self,
        id: u64,
        target: &DeliveryType,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(actor) = self.substrate.entities.get(id) else {
            return false;
        };
        // P1 10044150..100441A7 admits Infantry 15 / Type 16, Unit 1 /
        // Type 40 and Aircraft 2 / Type 3 before any writes.
        if !matches!(
            actor.category(),
            EntityCategory::Infantry | EntityCategory::Unit | EntityCategory::Aircraft
        ) || ObjectCategory::from(actor.category()) != target.category
        {
            return false;
        }
        let Some(destination) = rules.object_in_category(target.category, &target.id) else {
            return false;
        };
        let old_type = actor.type_ref();
        let Some(source) = self.entity_object_type(actor, rules) else {
            return false;
        };
        let old_locomotor = source.locomotor;
        if actor.temporal.is_warping_someone() {
            self.temporal_clear_linked_list(id, rules, effects);
        }
        if self
            .substrate
            .entities
            .get(id)
            .is_some_and(|actor| !actor.lifecycle.in_limbo())
        {
            self.house_removed_from_game(id, rules, effects);
        }
        HouseTracking::unregister_object(&mut self.substrate, &mut self.houses, id);

        let Some(actor) = self.substrate.entities.get(id) else {
            return false;
        };
        let health = ConversionHealth::capture_in_place(actor, source, destination);
        let Some(actor) = self.replace_live_type(id, destination, rules) else {
            return false;
        };
        // P1 10044220 replaces Type without re-running Init_Managers. Current
        // gunner selection, recoil, passengers and independent shield survive.
        if destination.passengers > 0 || actor.passenger_role().cargo().is_some() {
            actor
                .passenger_role_mut()
                .install_hold(destination.passengers.max(0) as u32, destination.size_limit);
        }
        crate::sim::miner::Miner::change_type_binding(&mut actor.miner, destination);
        health.apply(actor);
        HouseTracking::register_object(&mut self.substrate, &mut self.houses, id);
        if self
            .substrate
            .entities
            .get(id)
            .is_some_and(|actor| !actor.lifecycle.in_limbo())
        {
            self.house_added_to_game(id, rules);
        }
        if let Some(owner) = self.substrate.entities.owner_of(id)
            && let Some(house) = self.houses.get_mut(&owner)
        {
            house.request_tech_recheck();
        }

        // Ext+9D is IsOperated's no-operator fast-path cache (10045440),
        // not Deactivated or DriverKilled. VERA has no such cache to clear.
        self.reset_self_attach_effect_for_type_change(id, old_type, rules);
        if let Some(actor) = self.substrate.entities.get_mut(id) {
            actor.recompute_ares_attached_stats(rules, &self.interner);
        }
        self.destroy_spotlight_for_parent(id, UninitContext::new(rules).with_effects(effects));
        self.construct_spotlight(id, rules);
        let frame = self.session.binary_frame();
        let Some(actor) = self.substrate.entities.get_mut(id) else {
            return false;
        };
        if let Some(ammo) = actor.ammo_mut() {
            ammo.change_type_capacity(destination.ammo);
        }
        // Conversion writes both native FacingClass rates, even on Infantry;
        // the constructor's special Infantry ROT127 does not run here.
        actor.body_facing.set_rot(destination.turret_rot);
        // P1 10044319 updates +0x3B4 while the current direction and turn
        // timer survive, including a turreted-to-turretless round trip.
        let uses_secondary = GameEntity::type_has_secondary_facing(destination, actor.category());
        if uses_secondary
            || actor.retained_secondary_facing().is_some()
            || actor.category() == EntityCategory::Unit
        {
            actor.rebind_secondary_facing(uses_secondary, destination.secondary_turn_rate());
        }
        if let Some(locomotor) = actor.locomotor.as_mut() {
            locomotor.change_type_binding(old_locomotor, destination, frame);
        } else {
            // Legacy zero-Speed actors may lack their native Foot instance.
            // Reuse the same constructor/link owner rather than fabricate one.
            actor.locomotor = Some(LocomotorState::from_object_type(destination, frame));
        }
        let coords = ground_pose::object_get_coords(actor, self.resolved_terrain.as_ref());
        if destination.balloon_hover
            && destination.deploy_to_land
            && destination.locomotor == LocomotorKind::Jumpjet
            && old_locomotor != LocomotorKind::Jumpjet
        {
            self.jumpjet_move_to(
                id,
                DriveCoord {
                    x: coords.x,
                    y: coords.y,
                    z: coords.z,
                },
                rules,
            );
        }
        true
    }
}
