//! Fly landing4CE840 and changed-layer suffix4CD380..4CD4DE.
//! The surrounding Mark/Display pair belongs to lifecycle::complete_fly_phase.
//! Native executable corpus: tools/spatial_oracle/fly_landing_phase.*.
use super::{Simulation, display_layers::DisplayLayer};
use crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::spawn_anim_at_world;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::cell_kernel::nearest_cell_object;
use crate::sim::cell_rect::cell_passability_map;
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::hunter_seeker::acquire_hunter_seeker_target;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::movement::ground_pose::set_object_height;
use crate::sim::movement::{air_movement, ground_pose, locomotor::MovementLayer};
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::vision::RevealViewers;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::WorldMap;
use crate::sim::world::aircraft_fire_location::fire_location_center;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::object_entry::aircraft_can_enter;
use crate::sim::world::shroud_refresh::refresh_object_sight;
use crate::sim::world::sim_combat_commit::receive_own_health_c4;
use crate::sim::world::sim_map_services::map_size_diamond;
use crate::util::fixed_math::SIM_ZERO;

impl Simulation {
    pub(crate) fn finish_fly_takeoff_entry(
        interner: &mut StringInterner,
        session: &ScenarioSession,
        substrate: &mut ObjectSubstrate,
        sound_events: &mut FrameChannel<SimSoundEvent>,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
        rules: &RuleSet,
    ) {
        Self::aircraft_tracker_add(session, substrate, id);
        let Some((e, mut hot)) = substrate.entities.hot_slot_mut(id) else {
            return;
        };
        e.ensure_fly_secondary_facing(hot.body_facing());
        if air_movement::current_fly_height(e, hot.status().on_bridge(), resolved_terrain.as_ref())
            == 0
        {
            hot.body_facing_mut().snap(
                e.barrel_facing.unwrap().destination(),
                session.binary_frame(),
            );
        }
        let sound = interner
            .object_type(e.type_ref(), rules)
            .and_then(|o| o.aux_sound1.as_deref());
        if let Some(sound) = sound {
            let c = ground_pose::position_world_coord(&e.position);
            let world = crate::sim::anim_class::AnimWorldCoord {
                x: c.x,
                y: c.y,
                z: c.z,
            };
            let sound_id = interner.intern(sound);
            sound_events.emit(super::SimSoundEvent::AircraftPhase { sound_id, world });
        }
    }
}

/// Whether the hunter `id` holds a Target (`+0x2B4`), which its landing
/// and Process block test before and after the search (1004D8A0).
fn hunter_has_target(entities: &EntityStore, id: u64) -> bool {
    entities.attack_target_of(id).is_some()
}

pub(super) fn fly_building_at(
    occupancy: &OccupancyGrid,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    coord: DriveCoord,
) -> Option<u64> {
    let requested = ((coord.x / 256) as i16, (coord.y / 256) as i16);
    // Preserve the shared Dummy stamp made by MapAtCoord before lookup.
    let (x, y) = resolved_terrain.map_or(requested, |terrain| {
        terrain.native_cell_coord(terrain.native_cell_identity(requested))
    });
    occupancy.first_building_on_layer(x as u16, y as u16, MovementLayer::Ground)
}

/// Ares 3.0 FlyLocomotionClass_UpdateLanding 1004D8A0 (hook 0x4CE85A)
/// replaces a `HunterSeeker=` type's landing (to 0x4CE852): it never
/// lands. Without a Target (+0x2B4) it asks Acquire_Hunter_Seeker_Target
/// (Fly vt+0x94, [`crate::sim::hunter_seeker::acquire_hunter_seeker_target`]); when that
/// finds one, the Fly stops landing (+0x51) and takes the type's flight
/// level (vt+0xBC into +0x38), the hunter sends NotifyUnlink to its first
/// contact (vt+0x274(3)), queues Attack (vt+0x1E8(1, 0)) and commences
/// it (vt+0x1EC). Process (1004D7A0, hook 0x4CCB84) runs the same block.
///
/// Answers whether it asked. What the search leaves is left for the
/// caller, which applies it and then calls
/// [`Self::ares_hunter_seeker_resume`] for the rest of the block.
pub(crate) fn ares_hunter_seeker_reacquire(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    rng: &mut crate::sim::rng::SimRng,
    alliances: &HouseAlliances,
    houses: &Houses,
    map: &WorldMap,
    id: u64,
    rules: &RuleSet,
) -> bool {
    if hunter_has_target(entities, id) {
        return false;
    }
    acquire_hunter_seeker_target(
        entities,
        &mut *call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        &mut *rng,
        alliances,
        houses,
        map.resolved_terrain.as_ref(),
        map.overlay_grid.as_ref(),
        id,
        rules,
    );
    true
}

/// The rest of [`Self::ares_hunter_seeker_reacquire`]'s block once what
/// the search left is applied: with a Target now, the Fly stops landing
/// and takes the flight level, the hunter sends NotifyUnlink to its
/// first contact, and queues and commences Attack (1004D8A0).
pub(crate) fn ares_hunter_seeker_resume(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &Houses,
    map: &WorldMap,
    ares_tunnels: &AresTunnels,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) {
    use crate::sim::mission::{MissionId, MissionType};
    if !hunter_has_target(&substrate.entities, id) {
        return;
    }
    let flight_level = substrate.entities.get(id).map_or(0, |entity| {
        air_movement::type_flight_level(entity, Some((rules, interner)))
    });
    if let Some(fly) = substrate
        .entities
        .get_mut(id)
        .and_then(|entity| entity.locomotor.as_mut())
        .and_then(|locomotor| locomotor.fly_runtime_mut())
    {
        fly.resume_hunt(flight_level);
    }
    crate::sim::radio::transmit_object_message_to_contact(
        &mut *substrate,
        interner,
        alliances,
        houses,
        ares_tunnels,
        terrain_objects,
        map.resolved_terrain.as_ref(),
        binary_frame,
        &mut *lifecycle_test_events,
        id,
        crate::sim::radio::RadioMessage::Break,
        rules,
    );
    let frame = binary_frame;
    let _ = mission_queue_exact(
        &substrate.occupancy,
        &mut substrate.entities,
        &mut substrate.miners,
        interner,
        houses,
        map.resolved_terrain.as_ref(),
        binary_frame,
        id,
        MissionId::from_known(MissionType::Attack),
        0,
        frame,
        &crate::sim::mission::authority::LiveReadyInputProvider { rules },
    );
    let _ = substrate.mission_commence_exact(id, frame);
}

impl Simulation {
    /// Fly takeoff (`0x004CE696..0x004CE6DF`) and landing (`0x004CE8AF`)
    /// use height over the structural deck when the aircraft has reached it.
    /// The stock landing branch also subtracts the rise for OnBridge owners.
    /// GetHeight already uses the fixed deck for those owners.
    pub(super) fn fly_bridge_relative_height(
        entity: &crate::sim::game_entity::GameEntity,
        on_bridge: bool,
        terrain: Option<&ResolvedTerrainGrid>,
        landing: bool,
    ) -> i32 {
        let mut height = air_movement::current_fly_height(entity, on_bridge, terrain);
        if on_bridge && !landing {
            return height;
        }
        let Some(terrain) = terrain else {
            return height;
        };
        let coord = ground_pose::position_world_coord(&entity.position);
        let cells = NativeCellQuery::canonical(terrain);
        let cell = cells.lookup_world(coord.x, coord.y);
        if cells.flags(cell) & BRIDGE_FLAG_STRUCTURAL == 0 {
            return height;
        }
        let rise = match ground_pose::corrected_deck_z(terrain, cell) {
            Some(_) if on_bridge => return height,
            Some(deck) => {
                deck.wrapping_sub(ground_pose::query_ground_height(&cells, coord).unwrap_or(0))
            }
            None => crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS,
        };
        if height >= rise {
            height = height.wrapping_sub(rise);
        }
        height
    }

    /// Put a landed Fly on its pad and spawn its landing animation. Phobos
    /// `GetLandingAnim` (`Ext/Techno/Hooks.cpp:2187-2237`, hooks at original
    /// `0x4CEB59`, `0x4CEB7E` and `0x4CEC31`) chooses the name; the retail
    /// callback reaches the same spawn with `DROPLAND`/`CARYLAND`.
    pub(super) fn apply_fly_landing_callback(
        &mut self,
        id: u64,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        if rules.ares()
            && self
                .substrate
                .entities
                .get(id)
                .and_then(|entity| self.interner.object_type(entity.type_ref(), rules))
                .is_some_and(|object| object.hunter_seeker)
        {
            if ares_hunter_seeker_reacquire(
                &self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.substrate.voxel_anims,
                &self.interner,
                &self.terrain_objects,
                &self.session,
                &mut self.scenario_rng,
                &self.house_alliances,
                &self.houses,
                &self.map,
                id,
                rules,
            ) {
                self.apply_call_follow_ups(rules, frame_effects);
                ares_hunter_seeker_resume(
                    &mut self.substrate,
                    &self.interner,
                    &self.terrain_objects,
                    &self.house_alliances,
                    &mut self.lifecycle_test_events,
                    &self.houses,
                    &self.map,
                    &self.ares_tunnels,
                    self.session.binary_frame(),
                    id,
                    rules,
                );
            }
            return;
        }
        let (entity, status) = self
            .substrate
            .entities
            .get_with_status(id)
            .expect("admitted Fly landing");
        let height = Self::fly_bridge_relative_height(
            entity,
            status.on_bridge(),
            self.map.resolved_terrain.as_ref(),
            true,
        );
        let object = self.interner.object_type(entity.type_ref(), rules);
        let dropship = object.is_some_and(|o| o.is_dropship);
        let landing_animation = object
            .and_then(|o| rules.landing_anim_for(o))
            .map(str::to_owned);
        let airport_bound = entity
            .locomotor
            .as_ref()
            .unwrap()
            .fly_runtime()
            .unwrap()
            .airport_bound();
        let sound = object.and_then(|o| o.aux_sound2.clone());
        let entity = self.substrate.entities.get_mut(id).unwrap();
        if dropship
            && height == 0
            && let Some(attitude) = entity.flight_attitude_if_stored_mut()
        {
            attitude.settle();
        }
        entity
            .locomotor
            .as_mut()
            .unwrap()
            .fly_runtime_mut()
            .unwrap()
            .request_stop();
        let entity = self.substrate.entities.get(id).unwrap();
        let base = crate::sim::aircraft::landing_base::landing_base(
            entity,
            &self.substrate.entities,
            Some((rules, &self.interner)),
        );
        let destination = entity
            .locomotor
            .as_ref()
            .unwrap()
            .fly_runtime()
            .unwrap()
            .destination();
        let admitted = if airport_bound {
            fly_building_at(
                &self.substrate.occupancy,
                self.map.resolved_terrain.as_ref(),
                destination,
            )
            .is_some_and(|building| {
                self.substrate
                    .entities
                    .get(id)
                    .unwrap()
                    .seldom
                    .radio_contacts
                    .contains(building)
            })
        } else {
            let cell = ((destination.x / 256) as i16, (destination.y / 256) as i16);
            aircraft_can_enter(
                self.playfield_bounds(),
                &self.substrate.entities,
                &self.session,
                &self.fog,
                &*self.team_script_vm,
                self.map.resolved_terrain.as_ref(),
                id,
                cell,
            ) == 0
        };
        if !admitted {
            match retry_fly_landing(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &mut self.substrate,
                &mut self.interner,
                &self.terrain_objects,
                &self.session,
                &mut self.sound_events,
                self.map.zone_grid.as_ref(),
                self.map.path_grid.as_deref(),
                &self.map.resolved_terrain,
                self.map.overlay_grid.as_ref(),
                id,
                rules,
            ) {
                LandingRetry::Moved => {}
                LandingRetry::NoMap => return,
                LandingRetry::NoCell => {
                    // No cell near: `ReceiveDamage` of its own Health with
                    // `C4Warhead=` (`0x004CEBC7`), then the Fly loses its
                    // destination.
                    receive_own_health_c4(
                        &self.substrate.entities,
                        &mut self.substrate.call_follow_ups,
                        &mut self.interner,
                        id,
                        rules,
                    );
                    self.apply_call_follow_ups(rules, frame_effects);
                    if let Some(state) = self
                        .substrate
                        .entities
                        .get_mut(id)
                        .and_then(|e| e.locomotor.as_mut())
                        .and_then(|l| l.fly_runtime_mut())
                    {
                        state.clear_destination();
                    }
                    return;
                }
            }
        }
        let Some(entity) = self.substrate.entities.get_mut(id) else {
            return;
        };
        let effect = entity
            .locomotor
            .as_mut()
            .unwrap()
            .fly_runtime_mut()
            .unwrap()
            .admit_landing_effect(height);
        if effect {
            let coord = ground_pose::position_world_coord(&entity.position);
            let ground = ground_pose::ground_surface_z_at(
                [coord.x, coord.y],
                false,
                self.map.resolved_terrain.as_ref(),
                None,
            )
            .unwrap_or(0);
            let world = crate::sim::anim_class::AnimWorldCoord {
                x: coord.x,
                y: coord.y,
                z: ground,
            };
            if let Some(animation) = landing_animation.as_deref() {
                let name = self.interner.intern(animation);
                let (rx, ry, sx, sy, z) = world.to_cell_sub_z();
                let descriptor = crate::sim::components::AnimClassSpawnDescriptor {
                    loop_count: 1,
                    draw_flags: 0x600,
                    ..crate::sim::components::AnimClassSpawnDescriptor::new(name, rx, ry, sx, sy, z)
                };
                if let Err(error) = spawn_anim_at_world(
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &mut self.interner,
                    &mut self.terrain_objects,
                    &self.ore_growth_config,
                    &mut self.ore_growth_state,
                    &self.session,
                    &mut self.scenario_rng,
                    &mut self.native_unique_ids,
                    &mut self.lifecycle_test_events,
                    &mut self.sound_events,
                    &mut self.projectiles,
                    &mut self.waves,
                    &mut self.map.resolved_terrain,
                    &self.map.shared_cell_dummy,
                    &mut self.map.overlay_grid,
                    &mut self.map.smudge_grid,
                    &mut self.dirty_cells,
                    &mut self.alpha_shapes,
                    rules,
                    descriptor,
                    world,
                ) {
                    log::debug!("landing animation [{animation}] did not construct: {error}");
                }
            }
            if self.substrate.entities.is_alive(id)
                && let Some(sound) = sound
            {
                let sound_id = self.interner.intern(&sound);
                self.sound_events
                    .emit(super::SimSoundEvent::AircraftPhase { sound_id, world });
            }
        }
        let Some(entity) = self.substrate.entities.get(id) else {
            return;
        };
        if height > base || entity.flight_attitude().blocks_landing() {
            return;
        }
        let coord = ground_pose::position_world_coord(&entity.position);
        //4CECAF queries the CURRENT cell again after refusal/effect callbacks.
        if let Some(terrain) = self.map.resolved_terrain.as_ref() {
            let cells = NativeCellQuery::canonical(terrain);
            let cell = cells.lookup_world(coord.x, coord.y);
            if cells.flags(cell) & BRIDGE_FLAG_STRUCTURAL != 0
                && coord.z
                    >= ground_pose::deck_surface_z(
                        &cells,
                        cell,
                        ground_pose::query_ground_height(&cells, coord).unwrap_or(0),
                    )
            {
                self.substrate
                    .entities
                    .status_mut(id)
                    .unwrap()
                    .on_bridge_mut()
                    .store(true);
            }
        }
        set_object_height(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &self.interner,
            &self.building_upgrade_art_names,
            &self.session,
            &self.fog,
            &mut self.lifecycle_test_events,
            &mut self.houses,
            &mut self.map.zone_grid,
            &mut self.map.path_grid,
            &mut self.map.structure_navigation_cells,
            &mut self.map.resolved_terrain,
            self.map.bridge_state.as_ref(),
            &mut self.map.overlay_grid,
            &mut self.map.smudge_grid,
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            id,
            base,
            rules,
            frame_effects,
        );
        self.substrate.aircraft_tracker_remove(id);
        let entity = self.substrate.entities.get_mut(id).unwrap();
        let fly = entity
            .locomotor
            .as_mut()
            .unwrap()
            .fly_runtime_mut()
            .unwrap();
        fly.finish_landing();
        fly.halt();
        entity.foot_speed.set_speed_fraction(SIM_ZERO);
        Self::foot_neighbors_after_fly_landing(
            &mut self.substrate,
            &self.map.resolved_terrain,
            &mut self.map.overlay_grid,
            id,
        );
        let entity = self.substrate.entities.get(id).unwrap();
        let destination = entity
            .locomotor
            .as_ref()
            .unwrap()
            .fly_runtime()
            .unwrap()
            .destination();
        let current = ground_pose::position_world_coord(&entity.position);
        let same = ((destination.x / 256) as i16, (destination.y / 256) as i16)
            == ((current.x / 256) as i16, (current.y / 256) as i16);
        if same
            || fly_building_at(
                &self.substrate.occupancy,
                self.map.resolved_terrain.as_ref(),
                destination,
            ) == entity.seldom.radio_contacts.slot(0)
        {
            self.substrate
                .entities
                .get_mut(id)
                .unwrap()
                .locomotor
                .as_mut()
                .unwrap()
                .fly_runtime_mut()
                .unwrap()
                .finish_destination();
            clear_landed_fly_destination(
                &mut self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.interner,
                self.map.resolved_terrain.as_ref(),
                id,
                rules,
            );
            self.apply_call_follow_ups(rules, frame_effects);
        }
    }
}

/// Landing4CEF6E -> null MoveTo -> AssignDestination(NULL,1). Both native
/// IsMoving inputs are now zero; Foot's Stop receiver returns immediately.
/// The setter is left for the caller, which makes it when its
/// call returns.
fn clear_landed_fly_destination(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) {
    let (entity, status) = entities.get_with_status(id).unwrap();
    if !air_movement::fly_coordinate_admitted(entity, status) {
        clear_fly_foot_destination(call_follow_ups, id);
        return;
    }
    let current = ground_pose::position_world_coord(&entity.position);
    let height = air_movement::current_fly_height(entity, status.on_bridge(), terrain);
    let base = crate::sim::aircraft::landing_base::landing_base(
        entity,
        &*entities,
        Some((rules, interner)),
    );
    let entity = entities.get_mut(id).unwrap();
    let begin = entity
        .locomotor
        .as_mut()
        .unwrap()
        .fly_runtime_mut()
        .unwrap()
        .null_destination(current, height, base);
    debug_assert!(!begin, "landed null MoveTo cannot request another landing");
    clear_fly_foot_destination(call_follow_ups, id);
}

/// The class setter's `vt+0x480(NULL, 1)` after a landing (`0x004CEF88`)
/// or on reaching the ground layer (`0x004CD2A0`'s layer arm), through
/// [`crate::sim::movement::track_path::assign_null_destination`]: the caller's last act, left
/// for its world caller ([`super::CallFollowUp::NullDestination`]).
fn clear_fly_foot_destination(call_follow_ups: &mut CallFollowUps, id: u64) {
    call_follow_ups.null_destination(id);
}

/// `FootClass::IsLandZoneClear @ 0x004DDC60` (vt+0x550) for `destination`:
/// the cell under its physical center (vt+0x48), then height-aware
/// playfield, nearest ground-list Techno, Track/Normal passability and
/// other live aircraft whose NavCom is `destination` itself (`0x004DDDBF`
/// compares pointers: the same cell, or the same object). Fly's landing
/// callback asks for the cell under the aircraft (`0x004CD3B6`);
/// Find_Attack_Cell for its parameter and each candidate cell.
///
/// `aircraft_claims` is the set of the live aircraft's NavCom
/// reservations a search reads once for all its candidate cells; a
/// caller that asks about one cell only passes `None` and the live
/// objects are read here.
pub(super) fn foot_land_zone_clear(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    zone_grid: Option<&ZoneGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    id: u64,
    destination: NavTargetRef,
    rules: &RuleSet,
    aircraft_claims: Option<&super::aircraft_fire_location::AircraftNavClaims>,
) -> bool {
    use crate::rules::locomotor_type::{MovementZone, SpeedType};
    use crate::sim::cell_rect::{
        CellPassabilityArgs, canonical_cell_ref, cell_is_in_playfield_height_aware,
        check_cell_passability,
    };
    let e = entities.get(id).unwrap();
    let type_object = interner.object_type(e.type_ref(), rules);
    // Phobos `FootClass_IsLandZoneClear_ReplaceHardcode` (hook
    // `0x4DDD66`, `Ext/Aircraft/Hooks.cpp`): an extended-missions aircraft
    // asks with its own SpeedType/MovementZone instead of Track/Normal, so
    // a Winged aircraft may keep a water destination.
    let extended_aircraft = type_object.is_some_and(|object| {
        object.extended_aircraft_missions(rules.general.extended_aircraft_missions)
    });
    let (requested, object) = match destination {
        NavTargetRef::Cell { rx, ry } => ((rx as i16, ry as i16), None),
        NavTargetRef::Object { id: object } => {
            let Some(center) = fire_location_center(
                entities,
                voxel_anims,
                terrain_objects,
                resolved_terrain,
                destination,
            ) else {
                return false;
            };
            (
                ((center.x / 256) as i16, (center.y / 256) as i16),
                Some(object),
            )
        }
    };
    // Foot4DDC84 reads the receiver's coordinates. Fixed512 aliases must
    // use the resolved cell for playfield, occupant and passability queries.
    let identity = resolved_terrain.map(|t| t.native_cell_identity(requested));
    let cell = resolved_terrain.map_or(requested, |t| t.native_cell_coord(identity.unwrap()));
    if !cell_is_in_playfield_height_aware(
        (i32::from(cell.0), i32::from(cell.1)),
        playfield_bounds,
        resolved_terrain,
    ) {
        return false;
    }
    if let Some(other) = nearest_cell_object(
        occupancy,
        entities,
        (cell.0 as u16, cell.1 as u16),
        crate::sim::movement::locomotor::MovementLayer::Ground,
        None,
    ) {
        return other == id
            || e.seldom.radio_contacts.slot(0) == Some(other)
            || interner
                .object_type(e.type_ref(), rules)
                .is_some_and(|o| o.spawned)
                && entities.get(other).is_some_and(|o| {
                    spawn_managers.get(other).is_some()
                        || interner
                            .object_type(o.type_ref(), rules)
                            .is_some_and(|o| o.spawned)
                });
    }
    // 0x004DDD66..0x004DDD85: (Track, 0, 0, -1, Normal, -1, 1) on the
    // Cell its lookup returned.
    let (Some(terrain), Some(retained)) = (resolved_terrain, identity) else {
        return false;
    };
    let (speed_type, movement_zone) = if extended_aircraft {
        type_object.map_or((SpeedType::Track, MovementZone::Normal), |object| {
            (object.speed_type, object.movement_zone)
        })
    } else {
        (SpeedType::Track, MovementZone::Normal)
    };
    if !check_cell_passability(
        &canonical_cell_ref(terrain, retained),
        CellPassabilityArgs {
            speed_type,
            ignore_infantry: false,
            ignore_vehicles: false,
            zone: None,
            movement_zone,
            level: None,
            is_bridge: true,
        },
        &cell_passability_map(raw_occupation, zone_grid, resolved_terrain, overlays),
    )
    .admits()
    {
        return false;
    }
    // 0x004DDDBF..0x004DDDC7: another live aircraft holds the zone when
    // its NavCom names the same cell, or the same object. The search
    // that asks about every candidate cell reads the live aircraft once
    // and answers from the set; a single-cell caller reads them here.
    let held = match aircraft_claims {
        Some(claims) => claims.holds(object, retained),
        None => entities.values_with_status().any(|(other, status)| {
            other.stable_id() != id
                && other.category() == EntityCategory::Aircraft
                && status.is_object_alive()
                && !status.in_limbo()
                && match (object, other.navigation.nav_com()) {
                    (None, Some(NavTargetRef::Cell { rx, ry })) => {
                        resolved_terrain.map_or((rx, ry) == (cell.0 as u16, cell.1 as u16), |t| {
                            use crate::map::cell_index::NativeCellIdentity;
                            //4DDDBF compares retained pointers. Do not
                            // restamp the shared Dummy while comparing.
                            let reserved = t
                                .native_fixed_cell_index(rx as i16, ry as i16)
                                .map_or(NativeCellIdentity::Dummy, NativeCellIdentity::Real);
                            Some(reserved) == identity
                        })
                    }
                    (Some(object), Some(NavTargetRef::Object { id: nav })) => nav == object,
                    _ => false,
                }
        }),
    };
    !held
}

pub(super) fn finish_fly_layer_transition(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    ares_tunnels: &AresTunnels,
    triggers: &TriggerRuntime,
    id: u64,
    layer: Option<DisplayLayer>,
    rules: &RuleSet,
    frame_effects: &mut FrameEffects<'_>,
) {
    if layer == Some(DisplayLayer::GROUND) {
        // Sim-scale deviation (notes wait for the world caller): the null
        // setter (`0x004CD2A0`'s layer arm) applies after the Tether
        // broadcast and the sight refresh below.
        clear_fly_foot_destination(&mut substrate.call_follow_ups, id);
        crate::sim::radio::broadcast_object_message(
            &mut *substrate,
            interner,
            alliances,
            &*houses,
            ares_tunnels,
            terrain_objects,
            terrain,
            session.binary_frame(),
            &mut *lifecycle_test_events,
            id,
            crate::sim::radio::RadioMessage::Tether,
            rules,
        );
        refresh_object_sight(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            &substrate.occupancy,
            &mut substrate.entities,
            &mut substrate.discovery_follow_ups,
            interner,
            session,
            &mut *fog,
            alliances,
            &mut *houses,
            reveal_viewers,
            path_grid_slot,
            terrain,
            &mut *dirty_cells,
            &mut *power_states,
            triggers,
            id,
            rules,
            0,
            frame_effects,
        );
        //567DA0 updates client fog edges/redraw requests. VERA's
        // ShroudBuffer rebuilds from this owner when its generation
        // changes; there is no second simulation fog-edge authority.
    } else {
        crate::sim::radio::broadcast_object_message(
            &mut *substrate,
            interner,
            alliances,
            &*houses,
            ares_tunnels,
            terrain_objects,
            terrain,
            session.binary_frame(),
            &mut *lifecycle_test_events,
            id,
            crate::sim::radio::RadioMessage::Untether,
            rules,
        );
        if substrate.entities.get(id).is_some_and(|e| {
            !e.seldom.radio_contacts.is_empty()
                && e.navigation.nav_com().is_some()
                && match e.navigation.nav_com() {
                    Some(NavTargetRef::Object { id }) => {
                        e.seldom.radio_contacts.slot(0) != Some(id)
                    }
                    Some(NavTargetRef::Cell { .. }) => true,
                    None => false,
                }
        }) {
            crate::sim::radio::broadcast_object_message(
                &mut *substrate,
                interner,
                alliances,
                &*houses,
                ares_tunnels,
                terrain_objects,
                terrain,
                session.binary_frame(),
                &mut *lifecycle_test_events,
                id,
                crate::sim::radio::RadioMessage::Break,
                rules,
            );
        }
    }
}

/// What a refused landing's retry found after its take-off: a nearby
/// passable cell it now flies to, no map to search, or no cell, for which the
/// landing callback that holds the world self-destructs the owner.
enum LandingRetry {
    Moved,
    NoMap,
    NoCell,
}

fn retry_fly_landing(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    sounds: &mut FrameChannel<SimSoundEvent>,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    id: u64,
    rules: &RuleSet,
) -> LandingRetry {
    use crate::rules::locomotor_type::{MovementZone, SpeedType};
    use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint, PassabilityArgs};
    let e = substrate.entities.get(id).unwrap();
    let coord = ground_pose::position_world_coord(&e.position);
    crate::sim::world::Simulation::begin_fly_takeoff(
        &mut *interner,
        session,
        &mut *substrate,
        &mut *sounds,
        resolved_terrain,
        id,
        rules,
    );
    if map_size_diamond(playfield_bounds, playfield_size_height).is_none() {
        return LandingRetry::NoMap;
    }
    let target = nearby_passable_cell(
        playfield_bounds,
        playfield_size_height,
        &substrate.occupancy,
        &substrate.raw_cell_occupation,
        &substrate.entities,
        terrain_objects,
        zone_grid,
        path_grid,
        resolved_terrain.as_ref(),
        overlays,
        session.binary_frame(),
        ((coord.x / 256) as i16 as i32, (coord.y / 256) as i16 as i32),
        NearbyArgs::plain(
            PassabilityArgs {
                speed_type: SpeedType::Track,
                required_zone_id: None,
                movement_zone: MovementZone::Fly,
                bridge_aware_zone: false,
            },
            NearbyFootprint::SINGLE,
        ),
    );
    if let Some(cell) = target {
        //4CEAD9..4CEB35 constructs from the selected CellStruct, then
        // queries world ground before adding the structural bridge rise.
        let mut coord = DriveCoord::cell(cell.0, cell.1, 0);
        coord.z = ground_pose::ground_surface_z_at(
            [coord.x, coord.y],
            false,
            resolved_terrain.as_ref(),
            None,
        )
        .unwrap_or(0);
        if let Some(terrain) = resolved_terrain.as_ref() {
            let identity = terrain.native_cell_identity((cell.0 as i16, cell.1 as i16));
            let cells = NativeCellQuery::canonical(terrain);
            if cells.flags(identity) & BRIDGE_FLAG_STRUCTURAL != 0 {
                coord.z = ground_pose::deck_surface_z(&cells, identity, coord.z);
            }
        }
        crate::sim::world::Simulation::move_air_coordinate(
            &mut *interner,
            session,
            &mut *substrate,
            &mut *sounds,
            resolved_terrain,
            id,
            coord,
            None,
            rules,
        );
        LandingRetry::Moved
    } else {
        LandingRetry::NoCell
    }
}

impl crate::sim::world::ObjectSubstrate {
    /// `FootClass::Limbo` (`0x004DB260`) on its first Limbo removes a tracked
    /// Foot (+0x560 not the empty cell) at `0x004DB37C..0x004DB3AA`, before
    /// `TechnoClass::Limbo`. Mark(REMOVE) itself never touches the tracker.
    pub(super) fn release_foot_air_tracker_before_limbo(&mut self, id: u64) {
        if self
            .entities
            .get_with_status(id)
            .is_some_and(|(entity, status)| {
                entity.category() != EntityCategory::Structure
                    && !status.in_limbo()
                    && entity.air_tracker_cell() != (0, 0)
            })
        {
            self.aircraft_tracker_remove(id);
        }
    }
}

#[cfg(all(test, tests_sim_world_c_o))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::movement::{
        fly_height::{FlightAttitude, FlyRuntime},
        locomotor::LocomotorState,
    };
    use crate::sim::snapshot::GameSnapshot;
    use crate::sim::world::lifecycle_tests::{insert_entity, install_common_raw_terrain};
    use crate::util::fixed_math::SimFixed;

    fn fixture(row: &serde_json::Value) -> (Simulation, RuleSet) {
        fixture_with(row, "")
    }

    fn fixture_with(row: &serde_json::Value, tail: &str) -> (Simulation, RuleSet) {
        let input = &row["input"];
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\nFlightLevel=1500\n[AircraftTypes]\n0=TEST\n[TEST]\nLandable=yes\nStrength=100\nSpeed=10\nFlightLevel={}\nLocomotor={{4A582746-9839-11D1-B709-00A024DDAFD1}}\nIsDropship={}\nAirportBound={}\n{tail}",
            input["flight_level"].as_i64().unwrap_or(-1),
            input["dropship"].as_bool().unwrap_or(false),
            input["airport_bound"].as_bool().unwrap_or(false),
        ))).unwrap();
        let mut rules = rules;
        // Synthesize constructor-only anim configs so a landing anim named by
        // these tests can construct without an ART body.
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(
            &IniFile::from_str("[Animations]\n"),
        ));
        rules.general.blockage_path_delay_ticks = 11;
        let mut sim = Simulation::with_seed(31);
        sim.session.set_map_width_for_test(128);
        sim.session.set_map_height_for_test(128);
        sim.playfield_bounds = Some(
            crate::map::playfield::PlayfieldBounds::from_normalized_local_size(64, 0, 0, 64, 64),
        );
        sim.playfield_size_height = Some(64);
        install_common_raw_terrain(
            &mut sim,
            128,
            128,
            0,
            input["bridge"]
                .as_bool()
                .unwrap_or(false)
                .then_some((64, 64)),
        );
        let cell = sim
            .map
            .resolved_terrain
            .as_mut()
            .unwrap()
            .cell_mut_for_test(64, 64)
            .unwrap();
        cell.level = input["level"].as_u64().unwrap_or(0) as u8;
        cell.slope_type = input["slope"].as_u64().unwrap_or(0) as u8;
        sim.map.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(128, 128));
        sim.map
            .overlay_grid
            .as_mut()
            .unwrap()
            .seed_neighbor_counts_for_tests(input["neighbor_seed"].as_u64().unwrap_or(0) as u8);
        let id = sim.substrate.allocate_stable_id();
        assert_eq!(id, 1);
        insert_entity(&mut sim, id, EntityCategory::Aircraft);
        let before = &row["before"];
        let (e, mut hot) = sim
            .substrate
            .entities
            .hot_slot_mut_for_test(id)
            .unwrap();
        let (status, health) = hot.status_and_health_mut();
        status.lifecycle_mut_for_test().set_object_alive_for_test(true);
        status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
        e.position.set_rx_for_test(64);
        e.position.set_ry_for_test(64);
        e.position.set_sub_x_for_test(SimFixed::from_num(128));
        e.position.set_sub_y_for_test(SimFixed::from_num(128));
        e.position.set_exact_z_leptons_for_test(Some(
            input["registration_z"].as_i64().unwrap_or(900) as i32,
        ));
        health.set_for_test(input["health"].as_i64().unwrap_or(100) as i32);
        status.set_on_bridge_for_test(input["on_bridge"].as_bool().unwrap_or(false));
        e.locomotor = Some(LocomotorState::from_object_type(
            rules.object("TEST").unwrap(),
            0,
        ));
        let l = e.locomotor.as_mut().unwrap();
        *l.fly_runtime_mut().unwrap()=serde_json::from_value::<FlyRuntime>(serde_json::json!({"target_height":0,"taking_off":false,"landing":before["phase"][1]==1,"landing_effect_latched":before["phase"][2]==1,"airport_bound":input["airport_bound"].as_bool().unwrap_or(false),"moving":true,"destination":before["destination"]})).unwrap();
        let fly = l.fly_runtime_mut().unwrap();
        fly.set_target_speed_for_test(SimFixed::lit("0.75"));
        fly.set_current_speed_for_test(SimFixed::lit("0.5"));
        *e.flight_attitude_mut()=serde_json::from_value::<FlightAttitude>(serde_json::json!({"pitch":SimFixed::from_num(input["owner_float_2e8"].as_f64().unwrap_or(0.0))})).unwrap();
        e.navigation.set_neighbor_state_for_test(
            serde_json::from_value(serde_json::json!({"cell": before["neighbor_cell"]})).unwrap(),
        );
        e.navigation
            .path_runtime_mut()
            .set_blocked_timer_for_test(crate::sim::timer::CdTimer::from_raw(0, 0));
        if input["air_registered"].as_bool().unwrap_or(true) {
            Simulation::aircraft_tracker_add(&sim.session, &mut sim.substrate, id);
        }
        sim.add_entity_occupancy(id);
        Simulation::submit_entity_display(
            &sim.interner,
            &mut sim.substrate,
            &sim.map.resolved_terrain,
            id,
            &rules,
            None,
        );
        let e = sim.substrate.entities.get_mut(id).unwrap();
        e.position
            .set_exact_z_leptons_for_test(Some(before["coordinates"][2].as_i64().unwrap() as i32));
        if input["blocking_unit"].as_bool().unwrap_or(false)
            || input["reserved"].as_bool().unwrap_or(false)
        {
            let id = sim.substrate.allocate_stable_id();
            insert_entity(
                &mut sim,
                id,
                if input["reserved"].as_bool().unwrap_or(false) {
                    EntityCategory::Aircraft
                } else {
                    EntityCategory::Unit
                },
            );
            let (e, status) = sim
                .substrate
                .entities
                .get_mut_with_status_for_test(id)
                .unwrap();
            status.lifecycle_mut_for_test().set_object_alive_for_test(true);
            status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
            e.position.set_rx_for_test(64);
            e.position.set_ry_for_test(64);
            e.position.set_sub_x_for_test(SimFixed::from_num(128));
            e.position.set_sub_y_for_test(SimFixed::from_num(128));
            e.position.set_exact_z_leptons_for_test(Some(0));
            if input["reserved"].as_bool().unwrap_or(false) {
                e.navigation
                    .set_nav_com_for_test(Some(NavTargetRef::cell(64, 64)));
            } else {
                sim.add_entity_occupancy(id);
            }
        }
        sim.session.set_binary_frame_for_test(100);
        (sim, rules)
    }

    #[test]
    fn fly_takeoff_entry_matches_original_spatial_and_facing_transaction() {
        use crate::sim::movement::FacingClass;
        let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/fly_takeoff_entry.json",
        ))
        .unwrap();
        assert_eq!(rows.len(), 26);
        for row in rows {
            let input = &row["input"];
            let supplied = serde_json::json!({"input":input, "before":row["before"]["state"]});
            let (mut sim, rules) = fixture(&supplied);
            let e = sim.substrate.entities.get_mut(1).unwrap();
            let loco = e.locomotor.as_mut().unwrap();
            loco.set_powered_for_test(input["powered"].as_bool().unwrap_or(true));
            loco.set_fly_target_height(37);
            loco.fly_runtime_mut().unwrap().finish_destination();
            let facing = |initial, target| {
                let mut facing = FacingClass::new(initial, 5);
                facing.set(target, 90);
                facing
            };
            e.barrel_facing = Some(facing(0x6000, 0x2000));
            *sim.substrate.entities.body_facing_mut_for_test(1).unwrap() = facing(0x4000, 0xC000);
            let rng = sim.scenario_rng.logical_state();
            if input["move"].as_bool().unwrap() {
                Simulation::move_air_coordinate(
                    &mut sim.interner,
                    &sim.session,
                    &mut sim.substrate,
                    &mut sim.sound_events,
                    &sim.map.resolved_terrain,
                    1,
                    DriveCoord {
                        x: 16768,
                        y: 16512,
                        z: 0,
                    },
                    None,
                    &rules,
                );
            } else {
                Simulation::begin_fly_takeoff(
                    &mut sim.interner,
                    &sim.session,
                    &mut sim.substrate,
                    &mut sim.sound_events,
                    &sim.map.resolved_terrain,
                    1,
                    &rules,
                );
            }
            let e = sim.substrate.entities.get(1).unwrap();
            let state = e.locomotor.as_ref().unwrap().fly_runtime().unwrap();
            let expected = &row["after"];
            assert_eq!(
                state.target_height(),
                expected["target_height"].as_i64().unwrap() as i32,
                "{input}"
            );
            assert_eq!(
                state.cruise_mode(),
                expected["mode"].as_bool().unwrap(),
                "{input}"
            );
            assert_eq!(
                serde_json::json!([
                    u8::from(state.taking_off()),
                    u8::from(state.landing()),
                    u8::from(state.landing_effect_latched())
                ]),
                expected["state"]["phase"],
                "{input}"
            );
            assert_eq!(
                e.air_spatial_bucket().is_some(),
                expected["state"]["air_members"] == 1,
                "{input}"
            );
            assert_eq!(
                state.moving(),
                expected["state"]["moving"].as_bool().unwrap(),
                "{input}"
            );
            let destination = state.destination();
            assert_eq!(
                serde_json::json!([destination.x, destination.y, destination.z]),
                expected["state"]["destination"],
                "{input}"
            );
            let body_facing = sim.substrate.entities.body_facing(1).unwrap();
            for (facing, expected) in [body_facing, e.barrel_facing.unwrap()]
                .into_iter()
                .zip(expected["facings"].as_array().unwrap())
            {
                let actual = serde_json::to_value(facing).unwrap();
                for (rust, native) in [
                    ("current", "destination"),
                    ("prev", "previous"),
                    ("start_frame", "start"),
                    ("duration_frames", "duration"),
                    ("rot_per_frame", "rate"),
                ] {
                    // Native stopped timers use -1; Rust owns that as None.
                    let native_value = if native == "start" && expected[native] == u32::MAX {
                        serde_json::Value::Null
                    } else {
                        expected[native].clone()
                    };
                    assert_eq!(actual[rust], native_value, "{input}; {native}");
                }
            }
            assert_eq!(sim.scenario_rng.logical_state(), rng, "{input}");
        }
    }

    #[test]
    #[ignore = "slow; run when changing what it covers"]
    fn fly_can_enter_matches_original_ground_shroud_queries() {
        use crate::sim::vision::OwnerVisibility;
        let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/fly_can_enter.json",
        ))
        .unwrap();
        assert_eq!(rows.len(), 102);
        let base: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/fly_landing_phase.json",
        ))
        .unwrap();
        for row in rows {
            let input = &row["input"];
            let supplied = serde_json::json!({"input":input,"before":base[1]["before"]});
            let (mut sim, _) = fixture(&supplied);
            sim.session.set_game_mode(
                crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(
                    input["game_mode"].as_u64().unwrap_or(0) != 0,
                ),
            );
            let e = sim.substrate.entities.get_mut(1).unwrap();
            e.seldom
                .discovery
                .set_owned_by_current_house_for_test(input["owned"].as_bool().unwrap_or(true));
            if input["mission_only"].as_bool().unwrap_or(false) {
                e.seldom.mission_only.mark();
            }
            let owner = e.owner();
            let visibility = serde_json::to_value(OwnerVisibility::new(128, 128)).unwrap();
            let x = row["exposed"][0].as_u64().unwrap() as usize;
            let y = row["exposed"][1].as_u64().unwrap() as usize;
            sim.fog
                .by_owner_mut_for_test()
                .insert(owner, serde_json::from_value(visibility).unwrap());
            sim.fog.set_ground_bits_for_test(
                owner,
                x as u16,
                y as u16,
                input["bits"].as_u64().unwrap() as u8,
            );
            assert!(!sim.fog.is_cell_visible(owner, x as u16, y as u16));
            let request = DriveCoord {
                x: row["query"][0].as_i64().unwrap() as i32,
                y: row["query"][1].as_i64().unwrap() as i32,
                z: row["query"][2].as_i64().unwrap() as i32,
            };
            let target = crate::sim::movement::target_cell_coord(
                (request.x / 256) as i16 as u16,
                (request.y / 256) as i16 as u16,
                sim.map
                    .resolved_terrain
                    .as_ref()
                    .map(crate::map::resolved_terrain::NativeCellQuery::canonical)
                    .as_ref(),
            );
            assert_eq!(
                serde_json::json!([target.x, target.y, target.z]),
                row["coordinate"],
                "{input}"
            );
            let cell = ((request.x / 256) as i16, (request.y / 256) as i16);
            assert_eq!(
                u64::from(crate::sim::world::object_entry::aircraft_can_enter(
                    sim.playfield_bounds(),
                    &sim.substrate.entities,
                    &sim.session,
                    &sim.fog,
                    &*sim.team_script_vm,
                    sim.map.resolved_terrain.as_ref(),
                    1,
                    cell
                )),
                row["result"].as_u64().unwrap(),
                "{input}"
            );
        }
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn fly_landing_space_matches_original_occupants_and_reservations() {
        let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/fly_landing_space.json",
        ))
        .unwrap();
        assert_eq!(rows.len(), 26);
        let base: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/fly_landing_phase.json",
        ))
        .unwrap();
        for row in rows {
            let input = &row["input"];
            let (mut sim, _) = fixture(&base[1]);
            let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
                "[AircraftTypes]\n0=TEST\n[VehicleTypes]\n0=BLOCKER\n\
                 [TEST]\nSpawned={}\n[BLOCKER]\nSpawned={}\nSpawns=TEST\nSpawnsNumber=1\n\
                 [Clear]\nTrack={}%\n",
                input["spawned"].as_bool().unwrap_or(false),
                input["occupant_spawned"].as_bool().unwrap_or(false),
                if input["land_cost"].as_f64().unwrap_or(1.0) == 0.0 {
                    0
                } else {
                    100
                },
            )))
            .unwrap();
            // The map loaded under these rules: its Clear cells carry their
            // Clear row, which `0x004834A0` reads through `Cell+0xEC`.
            let clear = rules
                .terrain_rules
                .semantics_for_land_type(crate::rules::terrain_rules::LandType::Clear.as_index())
                .expect("[Clear]")
                .speed_costs;
            let terrain = sim.map.resolved_terrain.as_mut().unwrap();
            terrain.set_land_speed_rules_for_test(&rules.terrain_rules);
            for cell in terrain.cells_mut_for_test() {
                cell.speed_costs = clear;
                cell.base_speed_costs = clear;
            }
            let query = input
                .get("query")
                .cloned()
                .unwrap_or(serde_json::json!([64, 64]));
            let e = sim.substrate.entities.get_mut(1).unwrap();
            e.position
                .set_rx_for_test(query[0].as_u64().unwrap() as u16);
            e.position
                .set_ry_for_test(query[1].as_u64().unwrap() as u16);
            let owner = e.owner();
            let occupant = input["occupant"].as_str();
            if occupant == Some("self") {
                sim.remove_entity_occupancy(1);
                sim.add_entity_occupancy(1);
            } else if occupant.is_some() || input.get("reservation").is_some() {
                let type_ref = sim.interner.intern("BLOCKER");
                let (mut other, mut other_hot) =
                    crate::sim::game_entity::GameEntity::new_at_frame_zero_for_test(
                        2,
                        64,
                        64,
                        0,
                        0,
                        owner,
                        crate::sim::combat::Health::new(100),
                        type_ref,
                        if occupant.is_some() {
                            EntityCategory::Unit
                        } else {
                            EntityCategory::Aircraft
                        },
                        0,
                        5,
                        true,
                    );
                other.position.set_sub_x_for_test(SimFixed::from_num(128));
                other.position.set_sub_y_for_test(SimFixed::from_num(128));
                other.position.set_exact_z_leptons_for_test(Some(0));
                if input["spawn_manager"].as_bool().unwrap_or(false) {
                    let manager = crate::sim::spawn_manager::init_spawn_manager(
                        rules.object("BLOCKER").unwrap(),
                        &rules,
                        &mut sim.interner,
                        100,
                    )
                    .expect("BLOCKER spawn manager");
                    sim.substrate
                        .spawn_managers
                        .install(other.stable_id(), *manager);
                }
                {
                    let status = other_hot.status_mut_for_test();
                    status
                        .lifecycle_mut_for_test()
                        .set_object_alive_for_test(input["alive"].as_bool().unwrap_or(true));
                    status
                        .lifecycle_mut_for_test()
                        .set_in_limbo_for_test(input["limbo"].as_bool().unwrap_or(false));
                }
                sim.substrate.entities.insert_pair((other, other_hot));
                if occupant.is_some() {
                    sim.add_entity_occupancy(2);
                }
            }
            if occupant == Some("contact") {
                sim.substrate
                    .entities
                    .get_mut(1)
                    .unwrap()
                    .seldom
                    .radio_contacts
                    .insert(2);
            }
            assert_eq!(
                crate::sim::cell_kernel::nearest_cell_object(
                    &sim.substrate.occupancy,
                    &sim.substrate.entities,
                    (64, 64),
                    crate::sim::movement::locomotor::MovementLayer::Ground,
                    None
                ),
                occupant.map(|kind| if kind == "self" { 1 } else { 2 }),
                "supplied native occupant: {input}",
            );
            if let Some(reserved) = input.get("reservation") {
                let id = if input["reservation_self"].as_bool().unwrap_or(false) {
                    1
                } else {
                    2
                };
                sim.substrate
                    .entities
                    .get_mut(id)
                    .unwrap()
                    .navigation
                    .set_nav_com_for_test(Some(NavTargetRef::cell(
                        reserved[0].as_u64().unwrap() as u16,
                        reserved[1].as_u64().unwrap() as u16,
                    )));
            }
            sim.substrate.raw_cell_occupation.mark_ground(
                64,
                64,
                input["occupation"].as_u64().unwrap_or(0) as u8,
            );
            let rng = sim.scenario_rng.logical_state();
            assert_eq!(
                foot_land_zone_clear(
                    sim.playfield_bounds(),
                    &sim.substrate.occupancy,
                    &sim.substrate.raw_cell_occupation,
                    &sim.substrate.entities,
                    &sim.substrate.spawn_managers,
                    &sim.substrate.voxel_anims,
                    &sim.interner,
                    &sim.terrain_objects,
                    sim.map.zone_grid.as_ref(),
                    sim.map.resolved_terrain.as_ref(),
                    sim.map.overlay_grid.as_ref(),
                    1,
                    NavTargetRef::cell(
                        query[0].as_u64().unwrap() as u16,
                        query[1].as_u64().unwrap() as u16
                    ),
                    &rules,
                    None,
                ),
                row["result"].as_bool().unwrap(),
                "{input}"
            );
            assert_eq!(sim.scenario_rng.logical_state(), rng);
        }
    }

    /// Ares FlyLocomotionClass_UpdateLanding (1004D8A0, hook 0x4CE85A): a
    /// HunterSeeker never lands. With no target to acquire, its landing
    /// callback leaves the Fly landing at its speed; the stock callback of
    /// the same Fly asks a stop.
    #[test]
    fn ares_hunter_seeker_skips_the_landing_callback() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/fly_landing_phase.json",
        ))
        .unwrap();
        let row = rows
            .iter()
            .find(|row| row["before"]["phase"][1] == 1)
            .unwrap();
        let hunter = RuleSet::from_ini(&IniFile::from_str(
            "[AircraftTypes]\n0=TEST\n[TEST]\nHunterSeeker=yes\nLandable=yes\nStrength=100\n\
             Speed=10\nLocomotor={4A582746-9839-11D1-B709-00A024DDAFD1}\n",
        ))
        .unwrap();
        let fly = |sim: &Simulation| {
            sim.substrate
                .entities
                .get(1)
                .unwrap()
                .locomotor
                .as_ref()
                .unwrap()
                .fly_runtime()
                .unwrap()
                .clone()
        };
        let (mut sim, rules) = fixture(row);
        sim.apply_fly_landing_callback(1, &hunter, &mut crate::sim::world::FrameEffects::default());
        assert!(fly(&sim).landing() && !fly(&sim).target_speed_is_zero());
        sim.apply_fly_landing_callback(1, &rules, &mut crate::sim::world::FrameEffects::default());
        assert!(fly(&sim).target_speed_is_zero());
    }

    #[test]
    fn fly_descent_and_landing_use_the_fixed_deck_below_the_legacy_estimate() {
        let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/fly_landing_phase.json",
        ))
        .unwrap();
        let mut row = rows
            .into_iter()
            .find(|row| row["input"]["name"] == "new_bridge_attachment")
            .unwrap();
        let deck_z = 8 * crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS;
        row["input"]["level"] = serde_json::json!(6);
        row["before"]["coordinates"][2] = serde_json::json!(deck_z + 1);
        let (mut sim, rules) = fixture(&row);
        let terrain = sim.map.resolved_terrain.as_mut().unwrap();
        let cell = terrain.native_cell_identity((64, 64));
        terrain.set_authored_high_bridge_deck(cell, 8);

        let (aircraft, mut hot) = sim
            .substrate
            .entities
            .hot_slot_mut_for_test(1)
            .unwrap();
        let health = hot.health();
        air_movement::update_fly_height(
            aircraft,
            hot.status_mut(),
            health,
            Some(terrain),
            Some((&rules, &sim.interner)),
        );
        assert_eq!(aircraft.position.exact_z_leptons(), Some(deck_z));
        assert!(hot.status().on_bridge());

        sim.complete_fly_phase(1, &rules, None, &mut FrameEffects::default());
        let aircraft = sim.substrate.entities.get(1).unwrap();
        let fly = aircraft.locomotor.as_ref().unwrap().fly_runtime().unwrap();
        assert!(!fly.landing());
        assert_eq!(aircraft.position.exact_z_leptons(), Some(deck_z));
    }

    /// Phobos `GetLandingAnim` (`Ext/Techno/Hooks.cpp:2187-2237`) reaches the
    /// landing effect with the type's resolved name; an unknown name would
    /// otherwise suppress the stock fallback.
    #[test]
    fn phobos_landing_animation_reaches_the_landing_effect() {
        let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/fly_landing_phase.json",
        ))
        .unwrap();
        let row = rows
            .iter()
            .find(|row| row["before"]["phase"][1] == 1 && row["before"]["phase"][2] == 0)
            .unwrap();
        let (mut sim, rules) =
            fixture_with(row, "LandingAnim=LAND\n[Animations]\n0=LAND\n[LAND]\n");
        assert!(rules.phobos());
        sim.apply_fly_landing_callback(1, &rules, &mut FrameEffects::default());
        let names: Vec<String> = sim
            .anims()
            .map(|(_, anim)| sim.interner.resolve(anim.type_id()).to_owned())
            .collect();
        assert_eq!(names, ["LAND"]);
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn fly_landing_phase_matches_complete_original_calls() {
        let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/fly_landing_phase.json",
        ))
        .unwrap();
        assert_eq!(rows.len(), 41);
        for row in rows {
            let (mut sim, rules) = fixture(&row);
            let rng = sim.scenario_rng.logical_state();
            sim.complete_fly_phase(
                1,
                &rules,
                None,
                &mut crate::sim::world::FrameEffects::default(),
            );
            let (e, status) = sim.substrate.entities.get_with_status(1).unwrap();
            let l = e.locomotor.as_ref().unwrap();
            let f = l.fly_runtime().unwrap();
            let c = ground_pose::position_world_coord(&e.position);
            let after = &row["after"];
            assert_eq!(
                serde_json::json!([c.x, c.y, c.z]),
                after["coordinates"],
                "{}",
                row["input"]
            );
            assert_eq!(
                serde_json::json!([
                    u8::from(f.taking_off()),
                    u8::from(f.landing()),
                    u8::from(f.landing_effect_latched())
                ]),
                after["phase"],
                "{}",
                row["input"]
            );
            assert_eq!(
                serde_json::json!([
                    f64::from_bits(l.fly_runtime().unwrap().target_speed().bits()),
                    f64::from_bits(l.fly_runtime().unwrap().current_speed().bits())
                ]),
                after["speeds"],
                "{}",
                row["input"]
            );
            let d = f.destination();
            assert_eq!(
                serde_json::json!([d.x, d.y, d.z]),
                after["destination"],
                "{}",
                row["input"]
            );
            assert_eq!(
                f.moving(),
                after["moving"].as_bool().unwrap(),
                "{}",
                row["input"]
            );
            assert_eq!(
                status.on_bridge(),
                after["on_bridge"].as_bool().unwrap(),
                "{}",
                row["input"]
            );
            assert_eq!(
                status.cell_marked(),
                after["marked"].as_bool().unwrap(),
                "{}",
                row["input"]
            );
            assert_eq!(
                u64::from(e.air_spatial_bucket().is_some()),
                after["air_members"].as_u64().unwrap(),
                "{}",
                row["input"]
            );
            let timer = e.navigation.path_runtime().blocked_timer();
            assert_eq!(
                serde_json::json!([timer.start_frame(), timer.duration()]),
                after["path_timer"],
                "{}",
                row["input"]
            );
            for index in 0..5 {
                assert_eq!(
                    sim.substrate
                        .display
                        .members(DisplayLayer::from_index(index).unwrap())
                        .len() as u64,
                    after["layers"][index as usize].as_u64().unwrap(),
                    "{}",
                    row["input"]
                );
            }
            let plane = sim
                .map
                .overlay_grid
                .as_ref()
                .unwrap()
                .retained_neighbor_counts();
            for c in after["neighbors"].as_array().unwrap() {
                assert_eq!(
                    u64::from(
                        plane[c[1].as_u64().unwrap() as usize * 128
                            + c[0].as_u64().unwrap() as usize]
                    ),
                    c[2].as_u64().unwrap(),
                    "{}",
                    row["input"]
                );
            }
            assert_eq!(rng, sim.scenario_rng.logical_state());
        }
    }

    #[test]
    fn fly_landing_production_descent_and_restore_retain_air_until_completion() {
        let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/fly_landing_phase.json",
        ))
        .unwrap();
        let row = rows
            .iter()
            .find(|r| r["input"]["name"] == "height_301")
            .unwrap();
        let (mut sim, rules) = fixture(row);
        sim.tick_air_movement_with_cell_lists_one(
            1,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
        let e = sim.substrate.entities.get(1).unwrap();
        assert!(e.air_spatial_bucket().is_some());
        assert!(
            e.locomotor
                .as_ref()
                .unwrap()
                .fly_runtime()
                .unwrap()
                .landing_effect_latched()
        );
        // Native Scenario Load deliberately reseeds its RNG to0. Normalize
        // both branches at this checkpoint so unrelated load policy is equal.
        sim.scenario_rng = crate::sim::rng::SimRng::new(0);
        let bytes = GameSnapshot::save(&sim, 0, 0, "Fly landing continuation", 0);
        let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
        crate::sim::world::sim_state_access::retain_process_state_for_load(
            &mut restored.substrate.raw_cell_occupation,
            &mut restored.session,
            &mut restored.main_rng,
            &mut restored.mapgen_rng,
            &mut restored.map.resolved_terrain,
            &mut restored.map.shared_cell_dummy,
            crate::sim::world::SnapshotProcessState::Live(&sim),
        );
        restored.map.resolved_terrain = sim.map.resolved_terrain.clone();
        restored.restore_after_snapshot_load().unwrap();
        assert_eq!(sim.state_hash(), restored.state_hash());
        for frame in 101..126 {
            for s in [&mut sim, &mut restored] {
                s.session.set_binary_frame_for_test(frame);
                s.tick_air_movement_with_cell_lists_one(
                    1,
                    &rules,
                    None,
                    &mut crate::sim::world::FrameEffects::default(),
                )
                .unwrap();
            }
            assert_eq!(sim.state_hash(), restored.state_hash(), "frame{frame}");
        }
        let e = sim.substrate.entities.get(1).unwrap();
        assert_eq!(e.position.exact_z_leptons(), Some(0));
        assert_eq!(e.air_spatial_bucket(), None);
        assert!(
            !e.locomotor
                .as_ref()
                .unwrap()
                .fly_runtime()
                .unwrap()
                .has_phase_callback()
        );
        assert_eq!(
            sim.substrate.display.layer_of(1),
            Some(DisplayLayer::GROUND)
        );
    }
}
