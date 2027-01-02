//! Same-object Ares ConvertTechno10043650..10043960, from installed Ares
//! instructions. The same actor, linked team membership and cargo survive;
//! an active temporal chain is released through its normal idle owner first.

use super::GameEntity;
use crate::map::entities::EntityCategory;
use crate::rules::attach_effect::DiscardOn;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_type::DeliveryType;
use crate::sim::components::DriveCoord;
use crate::sim::conversion_health::ConversionHealth;
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::modifiers::set_body_rot;
use crate::sim::game_entity::attach_effect::reset_self_attach_effect_for_type_change;
use crate::sim::house_tracking::HouseTracking;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::jumpjet_movement::jumpjet_move_to;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::movement::{FacingClass, ground_pose};
use crate::sim::spawn_manager::convert_spawn_manager;
use crate::sim::temporal::temporal_clear_linked_list;
use crate::sim::world::WorldMap;
use crate::sim::world::begin_house_removed_from_game;
use crate::sim::world::entity_object_type;
use crate::sim::world::finish_house_removed_from_game;
use crate::sim::world::house_added_to_game;
use crate::sim::world::{FrameEffects, Simulation, UninitContext};

/// Only the live type store can request a fresh projection for a registered actor.
pub(in crate::sim) use vera20k_sim_world::sim::authority_tokens::LiveTypeStore;

/// Installed Ares TechnoClass_Update1004B320..1004B39C, hooked at6F9E50:
/// sample Object+8C before GetCell5F6960 and Cell+EC, then reuse the one
/// in-place conversion owner. A self pointer must not reset health,
/// attachments, spotlight or tracking on every AI visit. Answers the Type
/// to convert into; the caller converts ([`Simulation::convert_techno_type`]).
#[must_use = "convert into it (convert_techno_type)"]
pub(crate) fn ares_surface_conversion(
    entities: &EntityStore,
    interner: &StringInterner,
    map: &WorldMap,
    id: u64,
    rules: &RuleSet,
) -> Option<DeliveryType> {
    let (actor, status) = entities.get_with_status(id)?;
    let source = entity_object_type(interner, actor, rules)?;
    if source.surface_conversion(true).is_none() && source.surface_conversion(false).is_none() {
        return None;
    }
    let water = if status.on_bridge() {
        false
    } else {
        // Map-less component scenes have no CellClass to sample.
        let terrain = map.resolved_terrain.as_ref()?;
        let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
        let location = ground_pose::object_location(actor, status.on_bridge(), Some(terrain));
        let cell = ground_pose::query_object_cell(&cells, location);
        matches!(cells.land_type(cell), 2 | 6)
    };
    let target = source.surface_conversion(water)?;
    let destination = rules.object_in_category(target.category, &target.id)?;
    (!std::ptr::eq(source, destination)).then(|| target.clone())
}

/// A bare Type store (Unit `+0x6C4`), unlike [`Self::convert_techno_type`]:
/// team script actions 44 and 45 (`0x006E94AA`, `0x006E9511`) write
/// nothing else, and Ares' visceroid merge
/// (`UnitClass_UpdatePosition_Visceroid @ 1004C530`) only Health besides.
/// The Type facts VERA caches, which native reads from the Type, follow
/// ([`Self::replace_live_type`]), the locomotor's included; the locomotor
/// object itself, house tracking and Health are left as native leaves
/// them.
pub(crate) fn store_techno_type(
    entities: &mut EntityStore,
    interner: &mut StringInterner,
    id: u64,
    destination: &ObjectType,
    rules: &RuleSet,
) {
    replace_live_type(entities, interner, id, destination, rules);
}

/// Publish a registered actor's new type and refresh the facts read from
/// it, the locomotor's type caches included
/// ([`LocomotorState::rebind_type_caches`]).
fn replace_live_type<'w>(
    entities: &'w mut EntityStore,
    interner: &'w mut StringInterner,
    id: u64,
    destination: &ObjectType,
    rules: &RuleSet,
) -> Option<&'w mut GameEntity> {
    let new_type = interner.intern(&destination.id);
    // The new type is a new look for the presentation's atlas check.
    entities.note_look(id);
    if let Some(mover_facts) = entities.mover_facts_mut(id) {
        *mover_facts = crate::sim::world::MoverFacts::stamp(destination);
    }
    // One hand-out, one wake: the Kratos attitude clear rides the same
    // borrow as the type write and its refresh, inside
    // `store_live_type`'s caller, not a second `clear_…(id)` call.
    let Some((actor, attitude)) = entities.get_mut_with_kratos_aircraft_attitude(id) else {
        return None;
    };
    actor.store_live_type(LiveTypeStore::issue(), new_type, destination, rules);
    *attitude = None;
    if let Some(locomotor) = actor.locomotor.as_mut() {
        locomotor.rebind_type_caches(destination);
    }
    Some(actor)
}

impl Simulation {
    /// Ares ConvertTechno: object `id` becomes `target` in place, keeping
    /// its team, cargo and identity. Whether it converted.
    pub fn convert_techno_type(
        &mut self,
        id: u64,
        target: &DeliveryType,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(actor) = self.substrate.entities.get(id) else {
            return false;
        };
        //1004366B..100436C7 admits Infantry15/type16, Unit1/type40 and
        //Aircraft2/type3, and rejects cross-class pointers before any writes.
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
        let Some(source) = entity_object_type(&self.interner, actor, rules) else {
            return false;
        };
        // Phobos `TechnoExt::ConvertToType` returns false when the source and
        // destination are the same type, before any conversion side effects.
        if std::ptr::eq(source, destination) || source.id.eq_ignore_ascii_case(&destination.id) {
            return false;
        }
        let old_locomotor = source.locomotor;
        let source_was_aircraft = source.category == ObjectCategory::Aircraft;
        let source_was_infantry = source.category == ObjectCategory::Infantry;
        if actor.temporal().is_warping_someone() {
            temporal_clear_linked_list(&mut self.substrate, id, rules, effects);
            self.apply_call_follow_ups(rules, effects);
        }
        if self
            .substrate
            .entities
            .status(id)
            .is_some_and(|status| !status.in_limbo())
            && let Some((owner, structure)) = begin_house_removed_from_game(
                &mut self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.interner,
                &mut self.houses,
                &mut self.power_states,
                id,
                rules,
            )
        {
            self.apply_call_follow_ups(rules, effects);
            finish_house_removed_from_game(
                &mut self.substrate.entities,
                &self.interner,
                &mut self.houses,
                &mut self.power_states,
                id,
                owner,
                structure,
                rules,
            );
        }
        HouseTracking::unregister_object(&mut self.substrate, &mut self.houses, id);

        let Some(source_health) = self.substrate.entities.health(id) else {
            return false;
        };
        let health = ConversionHealth::capture_in_place(source_health, source, destination);
        replace_live_type(
            &mut self.substrate.entities,
            &mut self.interner,
            id,
            destination,
            rules,
        )
        .expect("retained conversion actor");
        // Phobos `FootExt::UpdateTypeData` (`Ext/Foot/Body.cpp:888-890`): a
        // conversion away from `AutoTargetOwnPosition=` clears the target, as
        // the `SetTarget(nullptr)` call does.
        if source.auto_target_own_position_enabled(rules.phobos())
            && !destination.auto_target_own_position_enabled(rules.phobos())
        {
            let _ = self.assign_target_represented(id, None, rules, effects);
        }
        if let Some(actor) = self.substrate.entities.get_mut(id) {
            if actor.passenger_role().is_transport() || destination.passengers > 0 {
                actor
                    .passenger_role_mut()
                    .install_hold(destination.passengers.max(0) as u32, destination.size_limit);
            }
        }
        let carrier_id = self
            .substrate
            .entities
            .get(id)
            .and_then(|actor| actor.passenger_role().inside_transport_id());
        if let Some(carrier_id) = carrier_id
            && let Some(carrier) = self.substrate.entities.get_mut(carrier_id)
            && let Some(cargo) = carrier.passenger_role_mut().cargo_mut()
        {
            cargo.update_passenger_size(id, destination.size);
        }
        // Phobos `FootExt::UpdateTypeData` (`Ext/Foot/Body.cpp:219-221`,
        // called from `TechnoClass::ChangeType` at `Ext/Techno/Body.cpp:366`):
        // a running countdown is dropped when the new type has no timed
        // AutoDeath. The untimed type then never re-arms it.
        if let Some(actor) = self.substrate.entities.get_mut(id) {
            if actor.auto_death_timer().start_frame() != crate::sim::timer::PAUSED_START_FRAME
                && destination.phobos_auto_death().after_delay <= 0
            {
                *actor.auto_death_timer_mut() = crate::sim::timer::CdTimer::default();
            }
        }
        // `FootExt::UpdateTypeData` (`Ext/Foot/Body.cpp:227-232`) removes a
        // converted object whose new type no longer sets `AutoDeath.Behavior=`.
        if source.phobos_auto_death().behavior.is_some()
            && destination.phobos_auto_death().behavior.is_none()
        {
            self.auto_death_objects.remove(id);
        }
        // Phobos `FootExt::UpdateTypeData` (`Ext/Foot/Body.cpp:252-257`):
        // drop the reloader registration when a reloader's new type turns
        // `ReloadInTransport` off.
        let old_reloader = source.ammo > 0
            && source
                .reload_in_transport()
                .unwrap_or(rules.phobos_globals.reload_in_transport);
        let new_reloader = destination
            .reload_in_transport()
            .unwrap_or(rules.phobos_globals.reload_in_transport);
        if rules.phobos() && old_reloader && !new_reloader {
            self.transport_reloaders.remove(id);
        }
        // Phobos `FootExt::UpdateTypeData` (`Ext/Foot/Body.cpp:223-225`): the
        // passenger-deletion countdown stops when the new type configures a
        // PassengerDeletion with `Rate <= 0`. A type with no config at all
        // leaves the clock running, as native does.
        if let Some(actor) = self.substrate.entities.get_mut(id) {
            if actor.passenger_deletion_timer().start_frame()
                != crate::sim::timer::PAUSED_START_FRAME
                && destination
                    .phobos_passenger_deletion()
                    .is_some_and(|settings| settings.rate <= 0)
            {
                actor
                    .passenger_deletion_timer_mut()
                    .start(crate::sim::timer::PAUSED_START_FRAME, 0);
            }
        }
        // RESIDUAL: construction alone builds some Type-derived state, and
        // nothing here refreshes the SHP vehicle Animation component, the
        // gunner weapon and voxel recoil. Trigger: an Ares Convert.Script,
        // Convert.Water or Convert.Land between types that differ in them
        // (retail sets none); the surface keys fire on each shoreline crossing.
        // Effect: the object keeps the old type's values. Of what Phobos also
        // updates, the temporal and airstrike managers, the parasite, the
        // locomotor target, the bomb sight and the move sound stay the old
        // type's too. The capture manager is rebuilt by `convert_mind_control`;
        // without `Convert.ResetMindControl=` it keeps the old limit, as Phobos
        // does.
        self.substrate.change_miner_type(id, destination);
        health.apply_in_store(&mut self.substrate.entities, id);
        let shield_idle_anim = crate::sim::shield::convert_shield_for_type_change(
            &mut self.substrate.entities,
            self.session.binary_frame() as i32,
            id,
            rules,
            destination.shield_type(),
        );
        if let Some(anim) = shield_idle_anim {
            self.scalar_delete_anim(anim);
        }
        HouseTracking::register_object(&mut self.substrate, &mut self.houses, id);
        if self
            .substrate
            .entities
            .status(id)
            .is_some_and(|status| !status.in_limbo())
        {
            house_added_to_game(
                &mut self.substrate.entities,
                &self.interner,
                &mut self.houses,
                &mut self.power_states,
                id,
                rules,
            );
        }
        if let Some(owner) = self.substrate.entities.owner_of(id)
            && let Some(house) = self.houses.get_mut(&owner)
        {
            house.request_tech_recheck();
        }

        // Ext+9D is IsOperated's no-operator fast-path cache (10045440),
        // not Deactivated or DriverKilled. VERA has no such cache to clear.
        reset_self_attach_effect_for_type_change(
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &self.building_upgrade_art_names,
            &mut self.terrain_objects,
            &self.ore_growth_config,
            &mut self.ore_growth_state,
            &self.session,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &mut self.fog,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &mut self.projectiles,
            &mut self.waves,
            &mut self.expiry_listeners,
            &mut self.map.resolved_terrain,
            &self.map.shared_cell_dummy,
            &mut self.map.overlay_grid,
            &mut self.map.smudge_grid,
            &mut self.dirty_cells,
            &self.power_states,
            &mut self.alpha_shapes,
            id,
            old_type,
            rules,
        );
        if let Some(actor) = self.substrate.entities.get_mut(id) {
            actor.recompute_ares_attached_stats(rules, &self.interner);
        }
        self.destroy_spotlight_for_parent(id, UninitContext::new(rules).with_effects(effects));
        self.construct_spotlight(id, rules);
        let frame = self.session.binary_frame();
        // Conversion writes both native FacingClass rates, even on Infantry;
        // the constructor's special Infantry ROT127 does not run here. The
        // body's goes through a module `ROTMultiplier`.
        set_body_rot(
            &mut self.substrate.entities,
            &mut self.ext_modules,
            id,
            destination.turret_rot,
        );
        let body_facing_dest = self
            .substrate
            .entities
            .body_facing(id)
            .map_or(0, |facing| facing.destination());
        let Some((actor, actor_status)) = self.substrate.entities.get_mut_with_status(id) else {
            return false;
        };
        let on_bridge = actor_status.on_bridge();
        if let Some(ammo) = actor.ammo_mut() {
            ammo.change_type_capacity(destination.ammo);
        }
        // 10043839 writes +0x3B4 unconditionally, but only a turreted Unit or
        // an Aircraft reads its Secondary. Keep construction's rule so a
        // turretless destination aims its body, not a phantom turret.
        if GameEntity::type_has_secondary_facing(destination, actor.category()) {
            let seed = body_facing_dest;
            actor
                .barrel_facing
                .get_or_insert_with(|| FacingClass::new(seed, 0))
                .set_rot(destination.secondary_turn_rate());
        } else {
            actor.barrel_facing = None;
        }
        if let Some(locomotor) = actor.locomotor.as_mut() {
            locomotor.change_type_binding(old_locomotor, destination, frame);
        } else {
            // Legacy zero-Speed actors may lack their native Foot instance.
            // Reuse the same constructor/link owner rather than fabricate one.
            actor.locomotor = Some(LocomotorState::from_object_type(destination, frame));
        }
        let coords =
            ground_pose::object_get_coords(actor, on_bridge, self.map.resolved_terrain.as_ref());
        let rx = actor.position.rx();
        let ry = actor.position.ry();
        let in_air = actor.lift().source().is_none()
            && crate::sim::movement::air_movement::current_fly_height(
                actor,
                on_bridge,
                self.map.resolved_terrain.as_ref(),
            ) > 0;
        // Phobos `FootExt::UpdateTypeData` (`Ext/Foot/Body.cpp:722-792`):
        // an in-air object converted to a type that is neither Fly nor Hover
        // starts a free fall unless its locomotor is a jumpjet. `abs !=
        // Aircraft` excludes an Aircraft source. The locomotor Phobos tests is
        // the live one, which the conversion above has already bound to the
        // destination: a jumpjet turned into a ground type falls, and a
        // ground type turned into a jumpjet keeps flying.
        let free_fall = rules.phobos()
            && !source_was_aircraft
            && destination.locomotor != LocomotorKind::Jumpjet
            && !matches!(
                destination.locomotor,
                LocomotorKind::Fly | LocomotorKind::Hover
            )
            && in_air;
        if free_fall {
            let landing = crate::sim::movement::parachute_descent::falling_landing_cell_state(
                &self.map,
                &self.substrate.raw_cell_occupation,
                rx,
                ry,
                destination.speed_type,
                destination.movement_zone,
            );
            if let Some((actor, status)) = self.substrate.entities.get_mut_with_status(id) {
                if landing.blocked {
                    // Phobos `Foot/Body.cpp:774-779`: an impassable landing
                    // cell grants the crash death instead of a parachute.
                    actor.begin_bomb_fall();
                } else {
                    // `Foot/Body.cpp:770`: IsFallingDown, then
                    // `Foot/Body.cpp:783-784`: OnBridge is the landing cell's
                    // deck and OnParachuted suppresses the custom landing hit.
                    actor.begin_free_fall();
                    status.on_bridge_mut().store(landing.on_bridge);
                    actor.mark_on_parachuted();
                }
            }
            if source_was_infantry {
                // `Foot/Body.cpp:787-791`: an Infantry source also plays the
                // Paradrop sequence.
                let _ = self.infantry_do_action(
                    id,
                    crate::sim::movement::infantry_action::DO_PARADROP,
                    true,
                    rules,
                );
            }
        }
        if destination.balloon_hover
            && destination.deploy_to_land
            && destination.locomotor == LocomotorKind::Jumpjet
            && old_locomotor != LocomotorKind::Jumpjet
            && !free_fall
        {
            jumpjet_move_to(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &mut self.substrate,
                &self.interner,
                &self.terrain_objects,
                &mut self.scenario_rng,
                &self.houses,
                self.map.zone_grid.as_ref(),
                &self.map.path_grid,
                &self.map.resolved_terrain,
                self.map.overlay_grid.as_ref(),
                self.session.binary_frame(),
                id,
                DriveCoord {
                    x: coords.x,
                    y: coords.y,
                    z: coords.z,
                },
                rules,
            );
        }
        // Phobos `FootExt::UpdateTypeData` runs once Ares' conversion is
        // done; Ares alone leaves the slaves, the spawn pool and the Phobos
        // AttachEffects the old type gave. The effects come last here: an
        // expire weapon they fire can destroy the object. One that an earlier
        // conversion's weapon killed stays stored until the frame's deletes
        // and takes nothing from its new type.
        if rules.phobos()
            && !std::ptr::eq(source, destination)
            && self.substrate.entities.is_object_alive(id)
        {
            self.convert_slave_manager(id, destination, rules, effects);
            convert_spawn_manager(self, id, destination, rules, effects);
            self.convert_mind_control(id, source, destination, rules, effects);
            self.convert_phobos_attach_effects(id, source, destination, rules, effects);
        }
        true
    }

    /// Phobos `FootExt::UpdateTypeData`'s mind-control branch, run after the
    /// new type is applied. It scans all 18 weapon slots for a
    /// `MindControl=yes` warhead: the largest `Damage=` is the new control
    /// limit and any `InfiniteMindControl=yes` weapon keeps the manager
    /// infinite. A type with positive capacity but no manager gains one
    /// unconditionally. When the *old* type sets `Convert.ResetMindControl=`,
    /// an existing manager adopts the new limit; a finite one releases nodes
    /// from the new limit upward (newest first) when the destination's
    /// effective controlled count exceeds it, and a destination without
    /// positive capacity releases every node and removes the manager.
    fn convert_mind_control(
        &mut self,
        id: u64,
        source: &ObjectType,
        destination: &ObjectType,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some((max_control, infinite, has_manager)) =
            self.substrate.entities.get(id).map(|entity| {
                let (max_control, infinite) =
                    crate::sim::capture_manager::mind_control_capacity(entity, destination, rules);
                (max_control, infinite, entity.capture_manager().is_some())
            })
        else {
            return;
        };
        let reset = rules.convert_reset_mind_control_for(source);
        if max_control > 0 {
            if !has_manager {
                if let Some(entity) = self.substrate.entities.get_mut(id) {
                    entity.install_capture_manager(Box::new(
                        crate::sim::capture_manager::CaptureManagerState::constructed(
                            max_control,
                            infinite,
                        ),
                    ));
                }
                return;
            }
            if !reset {
                return;
            }
            let excess = !infinite
                && crate::sim::capture_manager::capture_effective_count(
                    &self.substrate.entities,
                    &self.interner,
                    id,
                    rules,
                )
                .is_some_and(|count| count > max_control);
            if excess {
                let keep = usize::try_from(max_control).unwrap_or(usize::MAX);
                let victims: Vec<u64> = self
                    .substrate
                    .entities
                    .get(id)
                    .and_then(|entity| entity.capture_manager())
                    .map(|manager| {
                        manager
                            .nodes()
                            .iter()
                            .enumerate()
                            .filter(|(index, _)| *index >= keep)
                            .map(|(_, node)| node.victim())
                            .rev()
                            .collect()
                    })
                    .unwrap_or_default();
                for victim in victims {
                    self.free_unit(id, victim, rules, None, effects);
                }
            }
            if !self.substrate.entities.is_object_alive(id) {
                return;
            }
            self.substrate
                .entities
                .update_capture_manager(id, |manager| {
                    manager.reconfigure_control_limit(max_control, infinite);
                });
        } else if has_manager && reset {
            self.free_all_captures(id, rules, None, effects);
            if !self.substrate.entities.is_object_alive(id) {
                return;
            }
            if let Some(entity) = self.substrate.entities.get_mut(id) {
                entity.clear_capture_manager();
            }
        }
    }

    /// Phobos `TechnoClass_Captured_UpdateTracking @ 0x7015C9`'s Foot arm
    /// (`Ext/House/Hooks.cpp:203-300`): on a human<->computer owner change,
    /// when the old type sets `AutoDeath.Behavior=`, carries an active
    /// attached effect with `DiscardOn=OwnerChange`, or resolves either
    /// `Convert.*` target, convert through the old type's
    /// `Convert.HumanToComputer` / `Convert.ComputerToHuman`, then run the
    /// mission fix when the old owner was computer-controlled. The caller
    /// invokes this before the house swap, with the old owner still installed.
    pub(crate) fn phobos_convert_on_owner_change(
        &mut self,
        id: u64,
        new_owner: InternedId,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(entity) = self.substrate.entities.get(id) else {
            return;
        };
        if entity.category() == EntityCategory::Structure {
            return;
        }
        let old_owner = entity.owner();
        let policy = self.session.rule_policy();
        let old_human = self
            .houses
            .get(&old_owner)
            .is_some_and(|house| house.is_controlled_by_human(policy));
        let new_human = self
            .houses
            .get(&new_owner)
            .is_some_and(|house| house.is_controlled_by_human(policy));
        if old_human == new_human {
            return;
        }
        let Some(object) = entity_object_type(&self.interner, entity, rules) else {
            return;
        };
        // `Ext/House/Hooks.cpp:208-215`: `humanAndComputer` starts false and
        // only becomes true when `AutoDeath.Behavior` is set, an active
        // attached effect has `DiscardOn=OwnerChange`, or either `Convert.*`
        // key resolves to a type. Without that outer gate neither the
        // conversion nor `ChangeOwnerMissionFix` runs.
        let convert_resolves = |name: &Option<String>| {
            name.as_deref()
                .is_some_and(|name| rules.object(name).is_some())
        };
        let has_convert = convert_resolves(&object.phobos_convert.human_to_computer)
            || convert_resolves(&object.phobos_convert.computer_to_human);
        let has_auto_death = object.phobos_auto_death().behavior.is_some();
        let has_owner_change_discardables =
            entity
                .phobos_attach_effects()
                .instances()
                .iter()
                .any(|instance| {
                    instance.is_active(instance.is_self_owned())
                        && rules
                            .attach_effect_types()
                            .types()
                            .get(instance.type_index())
                            .is_some_and(|effect| {
                                effect.discard_on.contains(DiscardOn::OWNER_CHANGE)
                            })
                });
        if !(has_convert || has_auto_death || has_owner_change_discardables) {
            return;
        }
        let target_name = if old_human {
            object.phobos_convert.human_to_computer.clone()
        } else {
            object.phobos_convert.computer_to_human.clone()
        };
        // The mission fix reads the OLD type's fields, as native passes the
        // pre-conversion `pType` (`Ext/House/Hooks.cpp:291`).
        let old_resource_gatherer = object.resource_gatherer;
        let old_default_to_guard_area = object.default_to_guard_area;
        if let Some(name) = target_name
            && let Some(target) = rules.object(&name)
        {
            let target = DeliveryType {
                category: target.category,
                id: target.id.clone(),
            };
            self.convert_techno_type(id, &target, rules, effects);
        }
        if !old_human {
            self.phobos_change_owner_mission_fix(
                id,
                old_resource_gatherer,
                old_default_to_guard_area,
                rules,
                effects,
            );
        }
    }

    /// Phobos `TechnoExt::ChangeOwnerMissionFix`
    /// (`Ext/Techno/Body.Internal.cpp:234-260`): clear `ShouldScanForTarget`
    /// (Foot `+0x68A`, [`FootPathRuntime::scold_latch_raw`]) and the
    /// `+0x68F`/`+0x690`/`+0x691` entry seeks, then unless the Foot still has
    /// a radio link or the old type gathers resources or sits on
    /// Harvest/Sleep/Harmless/Repair, override it to Guard, mark the next
    /// scan to drop its target and queue `AreaGuard`/`Guard` with the
    /// immediate flag.
    ///
    /// [`FootPathRuntime::scold_latch_raw`]: crate::sim::components::FootPathRuntime::scold_latch_raw
    fn phobos_change_owner_mission_fix(
        &mut self,
        id: u64,
        old_resource_gatherer: bool,
        old_default_to_guard_area: bool,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(has_links) = self
            .substrate
            .entities
            .get(id)
            .map(|entity| entity.seldom.radio_contacts.iter_live().next().is_some())
        else {
            return;
        };
        let mission = self
            .substrate
            .entities
            .mission(id)
            .and_then(|mission| mission.effective().known());
        if let Some(entity) = self.substrate.entities.get_mut(id) {
            entity.seldom.building_entry.clear_mission_fix_seeks();
            entity.navigation.path_runtime_mut().clear_scold_latch();
        }
        if has_links || old_resource_gatherer {
            return;
        }
        if matches!(
            mission,
            Some(
                MissionType::Harvest
                    | MissionType::Sleep
                    | MissionType::Harmless
                    | MissionType::Repair
            )
        ) {
            return;
        }
        let now = self.session.binary_frame();
        let _ = self.mission_override_represented(
            id,
            crate::sim::mission::authority::OverridePacket {
                mission: MissionId::from_known(MissionType::Guard),
                combat_target: None,
                destination: None,
            },
            rules,
            effects,
        );
        if let Some(scan) = self.substrate.entities.passive_scan_mut(id) {
            scan.ares_lose_target_now();
        }
        let guard = if old_default_to_guard_area {
            MissionType::AreaGuard
        } else {
            MissionType::Guard
        };
        let _ = self.mission_queue_exact(
            id,
            MissionId::from_known(guard),
            1,
            now,
            &crate::sim::mission::authority::LiveReadyInputProvider { rules },
        );
    }

    /// Phobos `FootExt::AmmoAutoConvertActions` (`Ext/Foot/Body.cpp:888-909`),
    /// called from the `FootClass_AI` tail before the health-band arm: with
    /// `Ammo.AutoConvertType` set and a non-empty band, a Foot whose type has
    /// `Ammo=` above zero and whose instance ammo is inside the band converts.
    /// Both bounds default to -1 (unbounded); a reversed pair is an empty band.
    pub(crate) fn phobos_ammo_auto_convert(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some((target_name, min, max, type_ammo, ammo)) =
            self.substrate.entities.get(id).and_then(|actor| {
                let object = entity_object_type(&self.interner, actor, rules)?;
                let convert = &object.phobos_convert;
                let target = convert.ammo_target.clone()?;
                Some((
                    target,
                    convert.ammo_min,
                    convert.ammo_max,
                    object.ammo,
                    actor.ammo().map_or(0, |ammo| ammo.current()),
                ))
            })
        else {
            return;
        };
        if min < 0 && max < 0 {
            return;
        }
        // `pTypeExt->OwnerObject()->Ammo <= 0`: the TYPE's ammo capacity.
        if type_ammo <= 0 {
            return;
        }
        if !((min < 0 || ammo >= min) && (max < 0 || ammo <= max)) {
            return;
        }
        let Some(target) = rules.object(&target_name) else {
            return;
        };
        let target = DeliveryType {
            category: target.category,
            id: target.id.clone(),
        };
        self.convert_techno_type(id, &target, rules, effects);
    }

    /// Phobos `FootExt::HealthAutoConvertActions` (`Ext/Foot/Body.cpp:909-927`),
    /// called from the `FootClass_AI` tail after the ammo arm: with
    /// `Convert.Health` set and the band enabled, convert when
    /// `IsHealthInThreshold` holds.
    pub(crate) fn phobos_health_auto_convert(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(health) = self.substrate.entities.health(id) else {
            return;
        };
        let Some((target_name, above, below, strength)) =
            self.substrate.entities.get(id).and_then(|actor| {
                let object = entity_object_type(&self.interner, actor, rules)?;
                let settings = &object.phobos_convert;
                if !settings.health_enabled() {
                    return None;
                }
                Some((
                    settings.health.clone()?,
                    settings.above_percent,
                    settings.below_percent,
                    object.strength,
                ))
            })
        else {
            return;
        };
        if !health_in_threshold(health, strength, above, below) {
            return;
        }
        let Some(target) = rules.object(&target_name) else {
            return;
        };
        let target = DeliveryType {
            category: target.category,
            id: target.id.clone(),
        };
        self.convert_techno_type(id, &target, rules, effects);
    }
}

/// `TechnoExt::IsHealthInThreshold` (`Ext/Techno/Body.cpp:752-759`):
/// `(hp > 0 ? hp > min : hp >= min) && hp <= max`, with a zero/zero health
/// always inside. The ratio and its comparisons keep the native masked-x87
/// semantics through [`crate::sim::combat::Health::compare_ratio`].
fn health_in_threshold(
    health: crate::sim::combat::Health,
    strength: i32,
    min: f64,
    max: f64,
) -> bool {
    use crate::util::native_x87::MaskedX87Ordering;
    if health.current() == 0 && strength == 0 {
        return true;
    }
    let above_ok = if health.compare_ratio(strength, 0.0) == MaskedX87Ordering::Greater {
        health.compare_ratio(strength, min) == MaskedX87Ordering::Greater
    } else {
        matches!(
            health.compare_ratio(strength, min),
            MaskedX87Ordering::Greater | MaskedX87Ordering::Equal
        )
    };
    above_ok
        && matches!(
            health.compare_ratio(strength, max),
            MaskedX87Ordering::Less | MaskedX87Ordering::Equal
        )
}

#[cfg(all(test, tests_sim_c_g))]
#[path = "type_conversion_auto_tests.rs"]
mod auto_tests;

#[cfg(all(test, tests_sim_c_g))]
#[path = "type_conversion_owner_tests.rs"]
mod owner_tests;
