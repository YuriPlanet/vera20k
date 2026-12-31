//! Optional Ares vehicle capture. Cargo, mind control, ownership and deferred
//! destruction keep their existing state owners.

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::{ares_driver::OperatorRequirement, ruleset::RuleSet};
use crate::sim::capture_manager::clear_permanent_control_and_ring;
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::ModuleEvent;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::entity_object_type;
use crate::sim::{mission::MissionType, world::Simulation};
pub(crate) use driver_kill::AftermathTail;
pub(crate) use driver_kill::ares_can_kill_driver;
pub(crate) use driver_kill::ares_driver_kill_aftermath;
pub(crate) use driver_kill::update_ares_driver_killed_mission;

mod driver_kill;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VehicleCaptureMode {
    Hijack,
    Drive,
}

/// Stock infantry vehicle-theft cursor/click result for a `VehicleThief=yes`
/// actor over a vehicle-like target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StockVehicleThiefAction {
    /// Capture the non-own target vehicle.
    Capture,
    /// Select-only refusal for trains or truce-protected harvesters.
    Select,
}

impl Simulation {
    /// Stock `VehicleThief=yes` cursor/click check for a player-controlled
    /// infantryman over a vehicle-like object. Trains and harvesters protected
    /// by harvester truce answer `Select`; other non-own vehicles answer
    /// `Capture`; own non-train vehicles fall through as `None`.
    pub fn stock_vehicle_thief_action(
        &self,
        control: &crate::sim::world::ControlProjection<'_>,
        actor_id: u64,
        target_id: u64,
        rules: &RuleSet,
    ) -> Option<StockVehicleThiefAction> {
        stock_vehicle_thief_action(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            self.map.resolved_terrain.as_ref(),
            control,
            actor_id,
            target_id,
            rules,
        )
    }

    /// Infantry WhatAction51E7A6's human-house prefix, then the installed
    /// Ares hook10049690: successful admission returns Capture9 at51E84B.
    /// Command producers and cursor feedback share this read-only action.
    pub fn ares_vehicle_capture_action(
        &self,
        control: &crate::sim::world::ControlProjection<'_>,
        actor_id: u64,
        target_id: u64,
        rules: &RuleSet,
    ) -> bool {
        ares_vehicle_capture_action(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.house_alliances,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            control,
            actor_id,
            target_id,
            rules,
        )
    }
}

/// Stock `VehicleThief=yes` cursor/click check for a player-controlled
/// infantryman over a vehicle-like object.
#[allow(clippy::too_many_arguments)]
pub fn stock_vehicle_thief_action(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    terrain: Option<&ResolvedTerrainGrid>,
    control: &crate::sim::world::ControlProjection<'_>,
    actor_id: u64,
    target_id: u64,
    rules: &RuleSet,
) -> Option<StockVehicleThiefAction> {
    let actor = entities.get(actor_id)?;
    if !actor.category().is_infantry() || !control.can_order(actor.owner()) {
        return None;
    }
    let actor_type = entity_object_type(interner, actor, rules)?;
    if !actor_type.vehicle_thief {
        return None;
    }
    let (target, target_status) = entities.get_with_status(target_id)?;
    let target_type = entity_object_type(interner, target, rules)?;
    let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::isolated);
    let low_flying = || match cells.as_ref() {
        Some(cells) => crate::sim::movement::air_movement::is_low_flying_in_query(
            target,
            target_status,
            cells,
            Some((rules, interner)),
        ),
        None => crate::sim::movement::air_movement::is_low_flying(
            target,
            target_status,
            None,
            Some((rules, interner)),
        ),
    };
    if !crate::sim::combat::vehicle_like(
        target.category(),
        target_type.non_vehicle,
        target_type.is_1x1_with_undeploy(),
        low_flying,
    ) {
        return None;
    }
    if target_type.is_train {
        return Some(StockVehicleThiefAction::Select);
    }
    if target.owner() == actor.owner() {
        return None;
    }
    if target.category().is_unit()
        && session
            .truce_harvester_types(rules, interner)
            .contains(&target.type_ref())
    {
        return Some(StockVehicleThiefAction::Select);
    }
    Some(StockVehicleThiefAction::Capture)
}

/// Infantry WhatAction51E7A6's human-house prefix, then the installed
/// Ares hook10049690: successful admission returns Capture9 at51E84B.
/// Command producers and cursor feedback share this read-only action.
pub fn ares_vehicle_capture_action(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    control: &crate::sim::world::ControlProjection<'_>,
    actor_id: u64,
    target_id: u64,
    rules: &RuleSet,
) -> bool {
    entities.get(actor_id).is_some_and(|actor| {
        control.can_order(actor.owner())
            && ares_vehicle_capture_mode(
                entities, interner, session, alliances, houses, terrain, actor_id, target_id, rules,
            )
            .is_some()
    })
}

/// Installed Ares TechnoExt::FindHijackTarget10046950..10046AE0,
/// reached by Foot4DFE00's hook10049130 and Script67's dispatcher. A
/// found vehicle becomes the destination and Capture is queued to
/// commence now, both left for the world caller in that order.
pub(crate) fn ares_enter_nearest_vehicle(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    actor_id: u64,
    rules: &RuleSet,
) -> bool {
    use crate::sim::components::NavTargetRef;
    use crate::sim::movement::ground_pose::position_world_coord;
    let Some(actor) = entities.get(actor_id) else {
        return false;
    };
    if !actor.category().is_infantry()
        || !entity_object_type(interner, actor, rules)
            .is_some_and(|ty| ty.vehicle_thief || ty.driver_rules().can_drive())
    {
        return false;
    }
    //100469DC..10046A1E reads Object+9C/A0/A4, not GetCoords.
    // Map-sized integer squares are exact in the native double domain;
    // keep the comparison integral and deterministic across platforms.
    let from = position_world_coord(&actor.position);
    let mut best: Option<(u128, i32, u64)> = None;
    for index in 0..entities.foot_registry_len() {
        let Some(id) = entities.foot_registry_at(index) else {
            continue;
        };
        let Some(candidate) = entities.get(id) else {
            continue;
        };
        // VERA: No Harvester Auto-Attack keeps this automatic search off
        // its harvesters (`docs/en/no-harvester-auto-attack.md`); a player's
        // own capture order still takes one.
        if entity_object_type(interner, candidate, rules)
            .is_some_and(|ty| session.no_harvester_auto_attack_spares(candidate.category(), ty))
        {
            continue;
        }
        let to = position_world_coord(&candidate.position);
        let distance = [(from.x, to.x), (from.y, to.y), (from.z, to.z)]
            .into_iter()
            .map(|(from, to)| {
                let delta = i128::from(from.wrapping_sub(to));
                (delta * delta) as u128
            })
            .sum::<u128>();
        let identity = candidate.native_unique_id();
        if best.is_some_and(|(old_distance, old_identity, _)| {
            distance > old_distance || distance == old_distance && identity >= old_identity
        }) || ares_vehicle_capture_mode(
            &*entities, interner, session, alliances, houses, terrain, actor_id, id, rules,
        )
        .is_none()
        {
            continue;
        }
        best = Some((distance, identity, id));
    }
    let Some((actor, actor_mission)) = entities.get_mut_with_mission(actor_id) else {
        return false;
    };
    actor
        .seldom
        .building_entry
        .set_nearest_occupiable_seek(best.is_some());
    actor
        .seldom
        .ares
        .vehicle_driver
        .set_vehicle_seek(best.is_some());
    let Some((_, _, target)) = best else {
        return false;
    };
    if actor.navigation.nav_com() == Some(NavTargetRef::object(target))
        && actor_mission.current().known() == Some(MissionType::Capture)
    {
        return true;
    }
    let _ = crate::sim::mission::authority::leave_destination_represented(
        &*entities,
        &mut *call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        terrain,
        overlays,
        actor_id,
        Some(NavTargetRef::object(target)),
        rules,
        false,
    );
    call_follow_ups.push(crate::sim::world::CallFollowUp::QueueMission {
        id: actor_id,
        mission: MissionType::Capture,
        commence: true,
    });
    true
}

impl Simulation {
    /// Installed Ares TechnoExt capture10045B60..10045E2B. AI hook
    /// 5203F7->100499A0 and PerCell hook519675->10049820 share this owner;
    /// their callers perform UnInit only when the returned flag says so.
    pub(crate) fn ares_capture_vehicle(
        &mut self,
        actor_id: u64,
        target_id: u64,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut crate::sim::world::FrameEffects<'_>,
    ) -> Result<crate::sim::world::VehicleCaptureOutcome, String> {
        use crate::sim::world::{UninitContext, VehicleCaptureOutcome};
        let Some(actor) = self
            .substrate
            .entities
            .get(actor_id)
            .filter(|actor| actor.category().is_infantry())
        else {
            return Ok(VehicleCaptureOutcome::default());
        };
        //10045B8A retains the entry type through every later callback.
        let actor_type = entity_object_type(&self.interner, actor, rules)
            .ok_or("capture actor has no InfantryType")?;
        let captor_index = rules
            .type_array_index(
                crate::rules::object_type::ObjectCategory::Infantry,
                &actor_type.id,
            )
            .ok_or("capture actor has no InfantryType array index")?;
        let enter_sound = actor_type
            .vehicle_thief_sound(false)
            .map(|sound| rules.sound_name(sound));
        let mut context = UninitContext::new(rules).with_effects(effects);
        let Some(mode) = ares_vehicle_capture_mode(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.house_alliances,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            actor_id,
            target_id,
            rules,
        ) else {
            self.assign_destination_represented(actor_id, None, rules, effects)
                .map_err(|e| format!("refused vehicle capture destination: {e}"))?;
            let from = self
                .substrate
                .entities
                .get_with_status(target_id)
                .map(|(target, target_status)| {
                    crate::sim::movement::ground_pose::object_get_coords(
                        target,
                        target_status.on_bridge(),
                        self.map.resolved_terrain.as_ref(),
                    )
                });
            let changed = self.scatter(
                actor_id,
                from,
                crate::sim::movement::ScatterFlags::new(true, false),
                rules,
                registry,
                effects,
            )?;
            return Ok(VehicleCaptureOutcome {
                bridge_state_changed: changed,
                ..Default::default()
            });
        };
        if let Some(controller) = self
            .substrate
            .entities
            .get(target_id)
            .and_then(|target| target.seldom.mind_control.controller())
        {
            self.free_unit(controller, target_id, rules, registry, context.effects());
        }
        clear_permanent_control_and_ring(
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
            target_id,
            rules,
        );
        let board_driver = mode == VehicleCaptureMode::Drive
            && self
                .substrate
                .entities
                .get(target_id)
                .and_then(|target| entity_object_type(&self.interner, target, rules))
                .is_some_and(|ty| {
                    !matches!(ty.driver_rules().operator(), OperatorRequirement::None)
                });
        self.dispatch_object_tag_event(
            target_id,
            if board_driver { 1 } else { 48 },
            Some(actor_id),
            None,
            context.reborrow(),
        );
        if !board_driver {
            if let Some(owner) = self
                .substrate
                .entities
                .get(target_id)
                .map(|target| target.owner())
                && let Some(house) = self.houses.get_mut(&owner)
            {
                house.notify_building_capture();
            }
            self.trigger_runtime
                .transfer_object_tag(actor_id, target_id);
        }
        let controller = self
            .substrate
            .entities
            .get(actor_id)
            .and_then(|actor| actor.seldom.mind_control.controller());
        if let Some(controller) = controller {
            let placement_bracket = self.object_placement_scope.open();
            {
                self.free_unit(controller, actor_id, rules, registry, context.effects());
            }
            self.object_placement_scope.close(placement_bracket);
        }
        let owner = self
            .substrate
            .entities
            .get(actor_id)
            .map(|actor| actor.owner())
            .ok_or("vehicle captor retired during capture callbacks")?;
        self.change_owner_with_rules(target_id, owner, rules, registry, context.effects());
        // Unit/Aircraft+2E0=70D980 is a no-op; Building+2E0=4576F0
        // scatters infantry synchronously through its existing owner.
        let changed = if self
            .substrate
            .entities
            .get(target_id)
            .is_some_and(|target| target.category().is_structure())
        {
            self.scatter_building_infantry(target_id, rules, registry, context.effects())
                .map_err(|e| format!("captured building evacuation: {e}"))?
        } else {
            false
        };
        if let Some(sound_id) = enter_sound
            && let Some(target) = self.substrate.entities.get(target_id)
        {
            let coordinate =
                crate::sim::movement::ground_pose::position_world_coord(&target.position);
            self.sound_events
                .emit(crate::sim::world::SimSoundEvent::VocAtCoord {
                    sound_id,
                    coordinate,
                    flags: 0,
                });
            context.effects().flush_sound(|| self.client_world(), rules);
        }
        let captor = self
            .substrate
            .entities
            .get_with_core(actor_id)
            .map(|(actor, core)| (actor.owner(), core.health().current(), actor.veterancy.raw()))
            .ok_or("vehicle captor retired before metadata commit")?;
        if let Some(target) = self.substrate.entities.get_mut(target_id) {
            target.seldom.ares.vehicle_driver.restore_driver();
            if mode == VehicleCaptureMode::Hijack {
                target
                    .seldom
                    .capture_infantry_type_index
                    .record(captor_index);
                target
                    .seldom
                    .ares
                    .vehicle_driver
                    .record_captor(captor.0, captor.1, captor.2);
            }
        }
        if let Some(controller) = controller {
            let bracket = self.object_placement_scope.open();
            {
                self.capture_unit(controller, target_id, rules, registry, context.effects());
            }
            self.object_placement_scope.close(bracket);
        }
        let frame = self.session.binary_frame();
        self.substrate.update_spawn_manager(target_id, |manager| {
            manager.resume_update_timer(frame as i32)
        });
        if board_driver {
            let size = self
                .substrate
                .entities
                .get(actor_id)
                .and_then(|actor| entity_object_type(&self.interner, actor, rules))
                .map_or(1.0, |ty| ty.size);
            if !self.add_passenger_with_context(target_id, &[(actor_id, size)], context.reborrow())
            {
                return Err("captured vehicle retired during driver boarding".into());
            }
            if let Some(actor) = self.substrate.entities.get_mut(actor_id) {
                actor.navigation.stop_moving();
            }
        }
        let owner = self
            .substrate
            .entities
            .get(actor_id)
            .map(|actor| actor.owner())
            .ok_or("vehicle captor retired before mission publication")?;
        // A house whose `Forces` a Wasm module claims (RFC 0001 6i) places
        // its units by order: its taken vehicle guards as a player's does
        // instead of being sent hunting.
        let guards = self
            .houses
            .get(&owner)
            .is_some_and(|house| house.is_controlled_by_human(self.session.rule_policy()))
            || crate::sim::ext_modules::module_claims(
                &self.houses,
                &self.ext_modules,
                owner,
                vera20k_wasm_ext_abi::DOMAIN_FORCES,
            );
        mission_queue_exact(
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &mut self.substrate.miners,
            &self.interner,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            target_id,
            crate::sim::mission::MissionId::from_known(if guards {
                MissionType::Guard
            } else {
                MissionType::Hunt
            }),
            1,
            frame,
            &crate::sim::mission::authority::LiveReadyInputProvider { rules },
        )
        .map_err(|e| format!("captured vehicle mission: {e}"))?;
        // Tag6E53A0 arguments: affected vehicle, then distinct live source.
        self.dispatch_object_tag_event(
            target_id,
            70,
            Some(target_id),
            Some(actor_id),
            context.reborrow(),
        );
        if self.substrate.entities.is_object_alive(target_id) {
            self.dispatch_object_tag_event(
                target_id,
                69,
                Some(target_id),
                None,
                context.reborrow(),
            );
        }
        // Wasm module `ThievedBy` (stock 3) on the taken vehicle, the captor
        // as `other`, before the caller consumes the captor.
        if self.substrate.entities.is_object_alive(target_id)
            && let Some(event) = ModuleEvent::infiltration(3, target_id, actor_id)
        {
            self.raise_module_event(rules, context.effects(), event);
        }
        Ok(VehicleCaptureOutcome {
            consumed: !board_driver,
            bridge_state_changed: changed,
        })
    }

    /// IsOperated10045440, inlined in admission10045097 (installed Ares).
    /// Ext+9D caches only the unrestricted case. Recompute this derived query
    /// from the authoritative type and Cargo instead of adding another latch.
    pub fn ares_is_operated(&self, id: u64, rules: &RuleSet) -> bool {
        ares_is_operated(&self.substrate.entities, &self.interner, id, rules)
    }
}

/// IsOperated10045440, inlined in admission10045097 (installed Ares).
/// Ext+9D caches only the unrestricted case. Recompute this derived query
/// from the authoritative type and Cargo instead of adding another latch.
pub fn ares_is_operated(
    entities: &EntityStore,
    interner: &StringInterner,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(actor) = entities.get(id) else {
        return false;
    };
    let Some(ty) = entity_object_type(interner, actor, rules) else {
        return false;
    };
    let cargo = entities.passenger_role(id).cargo();
    match ty.driver_rules().operator() {
        OperatorRequirement::None => true,
        OperatorRequirement::Any => cargo.is_some_and(|cargo| !cargo.passengers().is_empty()),
        OperatorRequirement::Types(types) => cargo.is_some_and(|cargo| {
            cargo.passengers().iter().any(|&id| {
                entities
                    .get(id)
                    .and_then(|passenger| entity_object_type(interner, passenger, rules))
                    .is_some_and(|passenger| {
                        types.iter().any(|required| {
                            required.category == passenger.category
                                && required.id.eq_ignore_ascii_case(&passenger.id)
                        })
                    })
            })
        }),
    }
}

/// Admission10044FF0..10045311 (installed Ares), shared by the cursor,
/// per-cell capture and Script67 search. ObjectAlive is not Health;
/// the captor's directional alliance relation decides hostility.
pub(crate) fn ares_vehicle_capture_mode(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    actor_id: u64,
    target_id: u64,
    rules: &RuleSet,
) -> Option<VehicleCaptureMode> {
    let (actor, actor_status) = entities.get_with_status(actor_id)?;
    let (target, target_hot) = entities.get_with_hot(target_id)?;
    let target_status = target_hot.status();
    if !actor.category().is_infantry()
        || !actor_status.is_object_alive()
        || !target_status.is_object_alive()
    {
        return None;
    }
    let actor_type = entity_object_type(interner, actor, rules)?;
    let target_type = entity_object_type(interner, target, rules)?;
    let driver = actor_type.driver_rules();
    if (!actor_type.vehicle_thief && !driver.can_drive())
        // Infantry5228D0 also requires the type's Deployer byte.
        || actor_type.deployer && actor.infantry_deploy_doing()
        || !ares_is_operated(entities, interner, actor_id, rules)
    {
        return None;
    }
    match target.category() {
        EntityCategory::Unit | EntityCategory::Aircraft => {}
        EntityCategory::Structure if actor_type.vehicle_thief => {}
        EntityCategory::Infantry | EntityCategory::Structure => return None,
    }
    if target_hot.mission().current().known() == Some(MissionType::Selling)
        || target.parasite().eater().is_some()
        || target_status.is_warped_out()
        || target_type.is_train
        || target_type.balloon_hover
    {
        return None;
    }
    // Isolated lookups keep cursor queries from changing the simulation's
    // shared Dummy cell. This admission consumes no map pointer identity.
    let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::isolated);
    let low_flying = || match cells.as_ref() {
        Some(cells) => crate::sim::movement::air_movement::is_low_flying_in_query(
            target,
            target_status,
            cells,
            Some((rules, interner)),
        ),
        None => crate::sim::movement::air_movement::is_low_flying(
            target,
            target_status,
            None,
            Some((rules, interner)),
        ),
    };
    //100451A8 skips vt+80 for a Unit, including a NonVehicle Unit.
    if !target.category().is_unit()
        && !crate::sim::combat::vehicle_like(
            target.category(),
            target_type.non_vehicle,
            target_type.is_1x1_with_undeploy(),
            low_flying,
        )
        || !low_flying()
        || crate::sim::superweapon::invulnerability::is_invulnerable(
            target.invulnerability(),
            session.binary_frame(),
        )
        || actor_type.vehicle_thief
            && target.seldom.mind_control.is_mind_controlled()
            && !driver.break_mind_control()
    {
        return None;
    }
    if target.category().is_unit()
        && session
            .truce_harvester_types(rules, interner)
            .contains(&target.type_ref())
    {
        return None;
    }
    let country = houses.get(&target.owner())?.house_type_id();
    let can_drive_country = rules.country_can_be_driven(interner.resolve(country));
    if can_drive_country && driver.can_drive() && target_type.driver_rules().can_be_driven() {
        return Some(VehicleCaptureMode::Drive);
    }
    if !actor_type.vehicle_thief
        || can_drive_country
        || crate::sim::combat::combat_weapon::is_ally_by_object(
            Some(alliances),
            interner,
            actor.owner(),
            target.owner(),
        )
        || !target_type.driver_rules().theft_allowed()
    {
        return None;
    }
    Some(VehicleCaptureMode::Hijack)
}

#[cfg(all(test, tests_sim_t_z))]
mod tests {
    use super::*;
    use crate::sim::{house_state::HouseState, world::FrameEffects};

    /// The Ares vehicle seek as its callers run it: the seek, then the notes
    /// it left.
    fn vehicle_seek(sim: &mut Simulation, rules: &RuleSet, driver: u64) -> bool {
        let found = ares_enter_nearest_vehicle(
            &mut sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.house_alliances,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            driver,
            rules,
        );
        sim.apply_call_follow_ups_for_test(rules);
        found
    }

    #[test]
    fn ares_drive_adds_the_operator_to_cargo_without_transport_boarding() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let (mut sim, rules, overlays) = crate::sim::world::entry_test_fixture::fixture_with_rules(
            "[Countries]\n0=Americans\n1=Neutral\n\
             [Neutral]\nMultiplayPassive=yes\nCanBeDriven=yes\n\
             [InfantryTypes]\n2=DRIVER\n[VehicleTypes]\n0=HOST\n\
             [DRIVER]\nCanDrive=yes\nStrength=75\nSpeed=4\nSpeedType=Foot\n\
             Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
             [HOST]\nStrength=300\nSpeed=6\nOperator=DRIVER\nPassengers=0\nOpenTopped=yes\n\
             Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
        );
        for country in ["Americans", "Neutral"] {
            let owner = sim.interner.intern(country);
            sim.houses
                .register(HouseState::new(owner, 0, None, false, 0, 10));
        }
        let driver = sim
            .spawn_object_at_height("DRIVER", "Americans", 15, 15, 0, 0, &rules)
            .unwrap();
        let host = sim
            .spawn_object_at_height("HOST", "Neutral", 16, 15, 0, 0, &rules)
            .unwrap();
        assert!(!sim.ares_is_operated(host, &rules));
        let capture = sim
            .ares_capture_vehicle(
                driver,
                host,
                &rules,
                Some(&overlays),
                &mut FrameEffects::default(),
            )
            .unwrap();
        assert!(!capture.consumed);
        assert!(sim.ares_is_operated(host, &rules));
        let vehicle = sim.substrate.entities.get(host).unwrap();
        assert_eq!(
            sim.substrate
                .entities
                .passenger_role(host)
                .cargo()
                .unwrap()
                .passengers(),
            &[driver]
        );
        let operator = sim.substrate.entities.get(driver).unwrap();
        assert_eq!(operator.owner(), vehicle.owner());
        assert!(sim.substrate.entities.in_limbo(driver));
        assert_eq!(
            sim.substrate
                .entities
                .passenger_role(driver)
                .inside_transport(),
            Some((host, false))
        );
        assert_eq!(
            sim.substrate.entities.passenger_role(driver).transporter(),
            None
        );
    }

    /// A computer house whose `Forces` a Wasm module claims (RFC 0001 6i), as
    /// a bot seat's are, places its units by order: the vehicle its driver
    /// takes guards, as a player's does, instead of the computer's Hunt
    /// (Ares capture `10045B60..10045E2B`). The native AI's house, and one
    /// whose module claims only the other domains, still send it hunting.
    #[test]
    fn a_module_driven_house_s_taken_vehicle_guards() {
        use crate::sim::mission::MissionId;
        use vera20k_wasm_ext_abi::{DOMAIN_ALL, DOMAIN_FORCES, Status};

        let _ares = crate::rules::ares_switch::read_ares_way(true);
        for (claim, mission) in [
            (0, MissionType::Hunt),
            (DOMAIN_ALL & !DOMAIN_FORCES, MissionType::Hunt),
            (DOMAIN_FORCES, MissionType::Guard),
            (DOMAIN_ALL, MissionType::Guard),
        ] {
            let (mut sim, rules, overlays) =
                crate::sim::world::entry_test_fixture::fixture_with_rules(
                    "[Countries]\n0=Americans\n1=Neutral\n\
                     [Neutral]\nMultiplayPassive=yes\nCanBeDriven=yes\n\
                     [InfantryTypes]\n2=DRIVER\n[VehicleTypes]\n0=HOST\n\
                     [DRIVER]\nCanDrive=yes\nStrength=75\nSpeed=4\nSpeedType=Foot\n\
                     Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
                     [HOST]\nStrength=300\nSpeed=6\nOperator=DRIVER\nPassengers=0\nOpenTopped=yes\n\
                     Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
                );
            for country in ["Americans", "Neutral"] {
                let owner = sim.interner.intern(country);
                sim.houses
                    .register(HouseState::new(owner, 0, None, false, 0, 10));
            }
            if claim != 0 {
                assert_eq!(
                    sim.claim_for_test("Americans", claim as u8, &rules),
                    Status::Ok
                );
            }
            let driver = sim
                .spawn_object_at_height("DRIVER", "Americans", 15, 15, 0, 0, &rules)
                .unwrap();
            let host = sim
                .spawn_object_at_height("HOST", "Neutral", 16, 15, 0, 0, &rules)
                .unwrap();
            sim.ares_capture_vehicle(
                driver,
                host,
                &rules,
                Some(&overlays),
                &mut FrameEffects::default(),
            )
            .unwrap();
            let owner = sim.interner.get("Americans").unwrap();
            assert_eq!(sim.substrate.entities.get(host).unwrap().owner(), owner);
            let given = sim.substrate.entities.mission(host).unwrap();
            let given = [given.current(), given.queued()];
            assert!(
                given.contains(&MissionId::from_known(mission))
                    && (mission == MissionType::Hunt
                        || !given.contains(&MissionId::from_known(MissionType::Hunt))),
                "claim {claim:#b}: {given:?}"
            );
        }
    }

    #[test]
    fn ares_vehicle_capture_admission_distinguishes_theft_and_civilian_driving() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let (mut sim, rules, _) = crate::sim::world::entry_test_fixture::fixture_with_rules(
            "[Countries]\n0=Americans\n1=Russians\n2=Neutral\n3=NoDrive\n\
             [Neutral]\nMultiplayPassive=yes\n[NoDrive]\nMultiplayPassive=yes\nCanBeDriven=no\n\
             [InfantryTypes]\n2=HIJACK\n3=DRIVER\n\
             [VehicleTypes]\n0=HOST\n1=LOCKED\n\
             [HIJACK]\nVehicleThief=yes\nCanDrive=yes\nStrength=75\nSpeed=4\nSpeedType=Foot\n\
             Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
             [DRIVER]\nCanDrive=yes\nStrength=75\nSpeed=4\nSpeedType=Foot\n\
             Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
             [HOST]\nStrength=300\nSpeed=6\nNonVehicle=yes\n\
             Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
             [LOCKED]\nStrength=300\nSpeed=6\nCanBeDriven=no\n\
             Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
        );
        let owner = sim.interner.intern("Americans");
        let other = sim.interner.intern("Russians");
        let neutral = sim.interner.intern("Neutral");
        let no_drive = sim.interner.intern("NoDrive");
        sim.houses
            .register(HouseState::new(owner, 0, None, true, 0, 10));
        sim.houses
            .register(HouseState::new(other, 1, None, false, 0, 10));
        sim.houses
            .register(HouseState::new(neutral, 0, None, false, 0, 10));
        sim.houses
            .register(HouseState::new(no_drive, 0, None, false, 0, 10));
        let hijacker = sim
            .spawn_object_at_height("HIJACK", "Americans", 15, 15, 0, 0, &rules)
            .unwrap();
        let driver = sim
            .spawn_object_at_height("DRIVER", "Americans", 17, 15, 0, 0, &rules)
            .unwrap();
        let host = sim
            .spawn_object_at_height("HOST", "Russians", 16, 15, 0, 0, &rules)
            .unwrap();
        let locked = sim
            .spawn_object_at_height("LOCKED", "Russians", 17, 16, 0, 0, &rules)
            .unwrap();
        let rng = sim.scenario_rng.state();
        assert_eq!(
            ares_vehicle_capture_mode(
                &sim.substrate.entities,
                &sim.interner,
                &sim.session,
                &sim.house_alliances,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                hijacker,
                host,
                &rules
            ),
            Some(VehicleCaptureMode::Hijack)
        );
        assert_eq!(
            ares_vehicle_capture_mode(
                &sim.substrate.entities,
                &sim.interner,
                &sim.session,
                &sim.house_alliances,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                driver,
                host,
                &rules
            ),
            None
        );
        assert_eq!(sim.scenario_rng.state(), rng);
        sim.change_owner_with_rules(host, owner, &rules, None, &mut FrameEffects::default());
        assert_eq!(
            ares_vehicle_capture_mode(
                &sim.substrate.entities,
                &sim.interner,
                &sim.session,
                &sim.house_alliances,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                hijacker,
                host,
                &rules
            ),
            None
        );
        sim.change_owner_with_rules(host, neutral, &rules, None, &mut FrameEffects::default());
        sim.change_owner_with_rules(locked, neutral, &rules, None, &mut FrameEffects::default());
        assert_eq!(
            ares_vehicle_capture_mode(
                &sim.substrate.entities,
                &sim.interner,
                &sim.session,
                &sim.house_alliances,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                hijacker,
                host,
                &rules
            ),
            Some(VehicleCaptureMode::Drive)
        );
        assert_eq!(
            ares_vehicle_capture_mode(
                &sim.substrate.entities,
                &sim.interner,
                &sim.session,
                &sim.house_alliances,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                driver,
                host,
                &rules
            ),
            Some(VehicleCaptureMode::Drive)
        );
        assert_eq!(
            ares_vehicle_capture_mode(
                &sim.substrate.entities,
                &sim.interner,
                &sim.session,
                &sim.house_alliances,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                driver,
                locked,
                &rules
            ),
            None
        );
        assert!(vehicle_seek(&mut sim, &rules, driver));
        let seeking = sim.substrate.entities.get(driver).unwrap();
        assert_eq!(
            seeking.navigation.nav_com(),
            Some(crate::sim::components::NavTargetRef::object(host))
        );
        assert!(
            seeking
                .seldom
                .building_entry
                .should_enter_nearest_occupiable()
        );
        assert!(seeking.seldom.ares.vehicle_driver.vehicle_seek());
        sim.change_owner_with_rules(host, no_drive, &rules, None, &mut FrameEffects::default());
        assert_eq!(
            ares_vehicle_capture_mode(
                &sim.substrate.entities,
                &sim.interner,
                &sim.session,
                &sim.house_alliances,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                driver,
                host,
                &rules
            ),
            None
        );
        assert_eq!(
            ares_vehicle_capture_mode(
                &sim.substrate.entities,
                &sim.interner,
                &sim.session,
                &sim.house_alliances,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                hijacker,
                host,
                &rules
            ),
            Some(VehicleCaptureMode::Hijack)
        );
        sim.substrate
            .entities
            .status_mut_for_test(host)
            .unwrap()
            .lifecycle_mut_for_test()
            .set_object_alive_for_test(false);
        assert_eq!(
            ares_vehicle_capture_mode(
                &sim.substrate.entities,
                &sim.interner,
                &sim.session,
                &sim.house_alliances,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                driver,
                host,
                &rules
            ),
            None
        );
        assert!(!vehicle_seek(&mut sim, &rules, driver));
        let stopped = sim.substrate.entities.get(driver).unwrap();
        assert!(
            !stopped
                .seldom
                .building_entry
                .should_enter_nearest_occupiable()
        );
        assert!(!stopped.seldom.ares.vehicle_driver.vehicle_seek());
    }
}
