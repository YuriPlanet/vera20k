//! Unlimbo / Reveal: the placement transaction that puts a limbo object on
//! the map, its coordinate and barrel elevation, and the building spotlight,
//! AI-repair and owner-discovery work done at Unlimbo.

use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::house_tracking::HouseTracking;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::world::{ObjectSubstrate, Simulation};
use crate::util::lepton::{BRIDGE_DECK_HEIGHT_LEPTONS, LEPTONS_PER_LEVEL};

#[cfg(any(test, feature = "test-support"))]
use super::LifecycleOutput;
#[cfg(any(test, feature = "test-support"))]
use super::LifecycleTestEvent;
use super::{
    PlacementEvidence, RevealFailure, RevealOutcome, RevealPosition, RevealRequest, UninitContext,
};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::cell_neighbors::foot_neighbors_after_unlimbo;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_threat::spatial_threat_after_unlimbo;
use crate::sim::house_tracking::phobos_tracking_before_unlimbo;
use crate::sim::light_sources::LightingSources;
use crate::sim::light_sources::light_building;
use crate::sim::particles::spawn::construct_natural_particle_system;
use crate::sim::power_system::PowerStates;
use crate::sim::sensor_lifecycle::add_unit_sensors_at_current;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::world::CallFollowUps;
use crate::sim::world::WorldMap;
use crate::sim::world::alpha_shape::unlimbo_alpha_shape;
use crate::sim::world::fog_objects::freeze_building_in_fog;
use crate::sim::world::house_base::recalculate_house_base_geometry;
use crate::sim::world::lifecycle::ObjectPlacementScope;
use crate::sim::world::lifecycle::discovery::discover_building_owner_after_unlimbo;
use crate::sim::world::lifecycle::discovery::discover_by_player;
use crate::sim::world::lifecycle::discovery::discover_techno;
use crate::sim::world::lifecycle::logic_objects::register_logic_object;
use crate::sim::world::lifecycle::placement::begin_mark_entity_put;
use crate::sim::world::lifecycle::placement::fill_base_plan_from_successful_building_unlimbo;
use crate::sim::world::lifecycle::placement::mark_building_base_reservation_with_arg;
use crate::sim::world::lifecycle::placement::mark_building_cell_put;
use crate::sim::world::lifecycle::placement::reveal_position_is_in_playfield;
use crate::sim::world::playfield_membership::entity_playfield_membership_mode_one;
use crate::sim::world::playfield_membership::establish_entity_playfield_membership_on_unlimbo;
use crate::sim::world::shroud_refresh::fog_viewers;
use crate::sim::world::shroud_refresh::reveal_object_sight_on_unlimbo;
use crate::sim::world::sim_house_ownership::append_live_build_const;
use crate::sim::world::sim_house_ownership::house_added_to_game;
use crate::sim::world::spotlight::construct_spotlight;
use crate::sim::world::world_spawn::entity_object_type;

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn trace_lifecycle_for_test(&mut self, event: LifecycleTestEvent) {
        trace_lifecycle_for_test(&mut self.lifecycle_test_events, event)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn trace_lifecycle_for_test(
    lifecycle_test_events: &mut crate::sim::world::gated::LifecycleTestEvents,
    event: LifecycleTestEvent,
) {
    lifecycle_test_events.push(event);
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn lifecycle_test_events_for_test(&self) -> &[LifecycleTestEvent] {
        &self.lifecycle_test_events
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn clear_lifecycle_test_events_for_test(&mut self) {
        clear_lifecycle_test_events_for_test(&mut self.lifecycle_test_events)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn clear_lifecycle_test_events_for_test(
    lifecycle_test_events: &mut crate::sim::world::gated::LifecycleTestEvents,
) {
    lifecycle_test_events.clear();
}

impl Simulation {
    /// Let client fixtures consume actual Begin/Abandon facts without running
    /// unrelated Logic. The ordinary frame collects this same channel.
    #[cfg(any(test, feature = "test-support"))]
    pub fn take_lifecycle_outputs_for_test(&mut self) -> Vec<LifecycleOutput> {
        self.lifecycle_outputs.take_for_test()
    }
}

/// The Location Z Object Unlimbo 0x5F4EC0 commits (SetLocation at
/// `0x005F4FA8`), adapted from the level-based placement API. It passes its
/// input coordinate through the type's virtual +0x6C (`0x005F4F88`):
/// - BuildingType 0x464A70 keeps the XY and takes the floor there
///   (`0x578080`) as the Z, with no deck, whatever the input Z.
/// - UnitType 0x747EB0 / InfantryType 0x5247D0 clamp that input to the
///   exact ground surface, whatever the locomotor, and add no bridge
///   offset. Authored bridge placement supplies its deck coordinate before
///   that clamp; translate our coarse deck request here. This coarse API
///   cannot recover all raw authored inputs (notably Unit input zero on
///   negative terrain); the report records that caller residual. See
///   docs/research/RAMP_UNIT_HEIGHT_GHIDRA_REPORT.md.
/// - AircraftType keeps the coordinate (`0x0041CF80`), whose Z
///   AircraftClass::Unlimbo 0x414310 set first: a `MissileSpawn=` type
///   keeps its input (`0x00414338`), with no floor read; one without
///   Techno+3D4 (`0x00414342`) inside the playfield (`0x005785F0`) takes
///   the floor (`0x00414361`); any other the floor plus its FlightLevel
///   (type virtual +0xBC, `0x00414383`). Native comparison:
///   tools/spatial_oracle/aircraft_unlimbo_height.json. With Ares
///   (`AircraftClass_Put_SpawnHigh`, hook `0x414338`) an aircraft of a spawn
///   manager keeps its input too, the height of its launcher's muzzle.
///
/// A falling paradrop keeps its drop's Z, and a `MissileSpawn=` aircraft
/// the Z its caller staged on its limbo Location (the spawn launch's
/// coordinate, `spawn_manager::launch_coordinate`). Exact-coordinate input
/// is retained independently of the legacy coarse level. `None` keeps no exact Z, for:
/// - a tube owner, whose own state carries the height;
/// - a `MissileSpawn=` aircraft whose caller staged no exact Z (no
///   production caller does);
/// - an Aircraft whose type the rules lack (fixtures);
/// - an object revealed without terrain (headless fixtures), except a
///   `MissileSpawn=` aircraft, whose Z reads no floor.
fn unlimbo_z(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    stable_id: u64,
    position: RevealPosition,
    context: UninitContext<'_>,
) -> Option<i32> {
    use crate::sim::movement::ground_pose::ground_surface_z_at;

    let xy = crate::sim::movement::ground_pose::position_world_xy(&position);
    let in_tube = entities.active_tube(stable_id).is_some();
    let (entity, status) = entities.get_with_status(stable_id)?;
    if entity.is_falling_down() {
        // Paradrop's Unlimbo coordinate is the drop coordinate, which
        // SetLocation then commits whole (`0x005F5A50`): the falling
        // object keeps the Z its drop gave it.
        return position
            .exact_z_leptons()
            .or(entity.position.exact_z_leptons());
    }
    if in_tube {
        return None;
    }
    let aircraft_type = (entity.category().is_aircraft())
        .then(|| {
            interner.object_type_in_category(
                entity.type_ref(),
                entity.category().into(),
                context.rules(),
            )
        })
        .flatten();
    let spawned_with_ares =
        context.rules().ares() && entity.seldom.spawn_owner_id.owner().is_some();
    if aircraft_type.is_some_and(|object| object.missile_spawn || spawned_with_ares) {
        return position
            .exact_z_leptons()
            .or(entity.position.exact_z_leptons());
    }
    let terrain = resolved_terrain?;
    let ground_z = ground_surface_z_at(xy, false, Some(terrain), None)?;
    match entity.category() {
        EntityCategory::Structure => return Some(ground_z),
        EntityCategory::Aircraft => {
            let object = aircraft_type?;
            return Some(
                if !entity.is_mission_only()
                    && reveal_position_is_in_playfield(playfield_bounds, resolved_terrain, position)
                {
                    ground_z
                } else {
                    ground_z.wrapping_add(object.flight_level(context.rules().general.flight_level))
                },
            );
        }
        EntityCategory::Unit | EntityCategory::Infantry => {}
    }
    let level = terrain
        .native_fixed_cell_index((xy[0] / 256) as i16, (xy[1] / 256) as i16)
        .map_or_else(
            || terrain.shared_cell_dummy().snapshot().level,
            |index| terrain.hot_cell(index).level as i8,
        );
    let input_z = if let Some(input_z) = position.exact_z_leptons() {
        input_z
    } else if status.on_bridge()
        && let Some(deck) =
            terrain.corrected_high_bridge_deck_level(((xy[0] / 256) as u16, (xy[1] / 256) as u16))
    {
        i32::from(deck).wrapping_mul(LEPTONS_PER_LEVEL as i32)
    } else if status.on_bridge() && i32::from(position.z() as i8) == i32::from(level) + 4 {
        // VERA input adapter: retain the ramp remainder that the existing
        // coarse bridge-level API cannot carry. Native clamp remains max.
        ground_z.wrapping_add(BRIDGE_DECK_HEIGHT_LEPTONS)
    } else {
        i32::from(position.z() as i8).wrapping_mul(LEPTONS_PER_LEVEL as i32)
    };
    Some(input_z.max(ground_z))
}

/// The request for a Reveal at the object's own Location (`Object+0x9C`),
/// the coordinate a Reveal at the current position passes on, with its
/// placement admitted (`MarkSucceeded`) and logic entry allowed; `None` for a
/// missing object. The caller makes that Reveal
/// ([`Simulation::try_reveal_entity_with_context`]): in production,
/// `board_passenger`'s recovery of a passenger its carrier refused.
#[must_use = "try_reveal_entity_with_context the object with it"]
pub(crate) fn current_reveal_request(
    entities: &EntityStore,
    stable_id: u64,
) -> Option<RevealRequest> {
    entities.get(stable_id).map(|entity| RevealRequest {
        position: entity.position,
        placement: PlacementEvidence::MarkSucceeded,
        logic_eligible: true,
    })
}

impl Simulation {
    /// Compatibility convenience for already-admitted current-position callers.
    /// It still executes the complete result-bearing Reveal transaction.
    #[cfg(any(test, feature = "test-support"))]
    pub fn reveal(&mut self, stable_id: u64) -> RevealOutcome {
        if self.substrate.anims.contains_key(stable_id) {
            let registered = crate::sim::world::lifecycle::logic_objects::reveal_anim(
                &mut self.substrate,
                &self.interner,
                &self.terrain_objects,
                &mut self.lifecycle_test_events,
                &self.projectiles,
                self.map.resolved_terrain.as_ref(),
                &mut self.alpha_shapes,
                stable_id,
                crate::rules::ruleset::RuleSet::empty_for_test(),
                true,
            );
            return RevealOutcome::Revealed {
                logic_registered: registered,
            };
        }
        if self.substrate.particle_systems.contains_key(stable_id) {
            let registered = crate::sim::world::lifecycle::logic_objects::reveal_particle_system(
                &mut self.substrate,
                &mut self.lifecycle_test_events,
                stable_id,
            );
            return RevealOutcome::Revealed {
                logic_registered: registered,
            };
        }
        let Some(request) = current_reveal_request(&self.substrate.entities, stable_id) else {
            return RevealOutcome::Failed(RevealFailure::MissingObject);
        };
        let outcome = self.try_reveal_entity(stable_id, request);
        // What its sight left for the world lands with it: callers reveal
        // between frames.
        if crate::sim::world::follow_ups::has_world_follow_ups(
            &self.substrate.anims,
            &self.substrate.discovery_follow_ups,
        ) {
            self.apply_world_follow_ups(
                crate::rules::ruleset::RuleSet::empty_for_test(),
                &mut crate::sim::world::FrameEffects::default(),
            );
        }
        outcome
    }

    /// [`Self::reveal`] for an entity, with the rules context the type-reading
    /// Unlimbo writers need (Aircraft Techno+3D4 retention).
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn reveal_entity_with_rules(
        &mut self,
        stable_id: u64,
        rules: &RuleSet,
    ) -> RevealOutcome {
        let outcome = self.reveal_entity_with_context(stable_id, UninitContext::new(rules));
        if crate::sim::world::follow_ups::has_world_follow_ups(
            &self.substrate.anims,
            &self.substrate.discovery_follow_ups,
        ) {
            self.apply_world_follow_ups(rules, &mut crate::sim::world::FrameEffects::default());
        }
        outcome
    }

    /// For tests: a Reveal at the object's current Location
    /// ([`current_reveal_request`]) that retains the enclosing frame and
    /// receiver authorities, as `board_passenger`'s recovery makes it in
    /// production.
    #[cfg(any(test, feature = "test-support"))]
    pub fn reveal_entity_with_context(
        &mut self,
        stable_id: u64,
        context: UninitContext<'_>,
    ) -> RevealOutcome {
        let Some(request) = current_reveal_request(&self.substrate.entities, stable_id) else {
            return RevealOutcome::Failed(RevealFailure::MissingObject);
        };
        self.try_reveal_entity_with_context(stable_id, request, context)
    }

    /// `TechnoClass::Unlimbo`'s barrel elevation writes (`+0x370`,
    /// `0x006F6DC3`, `0x006F6DF5`), aimed by the object's `FireAngle=`, behind
    /// the alive gate that also guards its Added_To_Game (`0x006F6D04`).
    /// The parent retains that one pre-callback admission through its suffix;
    /// this writer only checks that the admitted object still exists.
    pub(crate) fn unlimbo_barrel_elevation(
        interner: &StringInterner,
        session: &ScenarioSession,
        substrate: &mut ObjectSubstrate,
        stable_id: u64,
        rules: &RuleSet,
    ) {
        let Some(fire_angle) = substrate
            .entities
            .get(stable_id)
            .and_then(|entity| {
                interner.object_type_in_category(entity.type_ref(), entity.category().into(), rules)
            })
            .map(|object| object.fire_angle)
        else {
            return;
        };
        let frame = session.binary_frame();
        if let Some(entity) = substrate.entities.get_mut(stable_id) {
            entity.unlimbo_barrel_elevation(fire_angle, frame);
        }
    }

    /// ObjectClass::Reveal: clear limbo for the attempt, commit coordinates,
    /// Mark(PUT), expose display, then append eligible LogicClass membership.
    #[cfg(any(test, feature = "test-support"))]
    pub fn try_reveal_entity(&mut self, stable_id: u64, request: RevealRequest) -> RevealOutcome {
        self.try_reveal_entity_with_context(stable_id, request, UninitContext::default())
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn try_reveal_entity_with_context_for_test(
        &mut self,
        stable_id: u64,
        request: RevealRequest,
        context: UninitContext<'_>,
    ) -> RevealOutcome {
        self.try_reveal_entity_with_context(stable_id, request, context)
    }

    /// A nested receiver Reveal uses the same map authority as its enclosing
    /// destruction transaction. SellBuilding @ 0x00458060 still reaches the
    /// global MapClass membership writer in Techno Unlimbo @ 0x006F6CC0..6CFE.
    /// Source: active gamemd.exe call and instruction bodies.
    pub(crate) fn try_reveal_entity_with_context(
        &mut self,
        stable_id: u64,
        request: RevealRequest,
        mut context: UninitContext<'_>,
    ) -> RevealOutcome {
        // The reveal body reads and writes this one object repeatedly; keep
        // its slot focused so each lookup skips the id index.
        self.substrate.entities.focus(stable_id);
        let Some(status) = self.substrate.entities.status(stable_id) else {
            return RevealOutcome::Failed(RevealFailure::MissingObject);
        };
        if !status.in_limbo() {
            return RevealOutcome::AlreadyRevealed;
        }
        if status.cell_marked() || request.placement == PlacementEvidence::RejectedEarly {
            return RevealOutcome::Failed(RevealFailure::RejectedEarly);
        }

        if let Some(status) = self.substrate.entities.status_mut(stable_id) {
            status.lifecycle_mut().leave_limbo();
        }
        #[cfg(any(test, feature = "test-support"))]
        trace_lifecycle_for_test(
            &mut self.lifecycle_test_events,
            LifecycleTestEvent::RevealLimboCleared,
        );

        // Foot4D9C60 adjusts query-local height/list pointers. OnBridge and
        // the caller's requested XYZ remain independent through Unlimbo.
        let position = request.position;
        let exact_z = unlimbo_z(
            self.playfield_bounds(),
            &self.substrate.entities,
            &self.interner,
            self.map.resolved_terrain.as_ref(),
            stable_id,
            position,
            context.reborrow(),
        );
        let is_foot = if let Some(entity) = self.substrate.entities.get_mut(stable_id) {
            entity
                .position
                .copy_from(crate::sim::components::Position::new(
                    position.rx(),
                    position.ry(),
                    position.z(),
                    exact_z,
                    position.sub_x(),
                    position.sub_y(),
                ));
            matches!(
                entity.category(),
                EntityCategory::Infantry | EntityCategory::Unit | EntityCategory::Aircraft
            )
        } else {
            false
        };
        if is_foot {
            crate::sim::passenger::open_topped_riders_follow(
                &mut self.substrate.entities,
                stable_id,
                context.rules(),
                &self.interner,
            );
        }
        #[cfg(any(test, feature = "test-support"))]
        trace_lifecycle_for_test(
            &mut self.lifecycle_test_events,
            LifecycleTestEvent::RevealCoordinatesCommitted,
        );

        #[cfg(any(test, feature = "test-support"))]
        trace_lifecycle_for_test(&mut self.lifecycle_test_events, LifecycleTestEvent::MarkPut);
        if request.placement == PlacementEvidence::MarkFailed {
            if let Some(status) = self.substrate.entities.status_mut(stable_id) {
                status.lifecycle_mut().enter_limbo();
            }
            return RevealOutcome::Failed(RevealFailure::MarkFailed);
        }

        // Test composite: `Simulation::mark_entity_put`.
        let marked = match begin_mark_entity_put(
            self.playfield_bounds(),
            &mut self.substrate,
            &self.interner,
            &self.session,
            &self.object_placement_scope,
            &self.fog,
            &mut self.lifecycle_test_events,
            &mut self.houses,
            &mut self.map,
            &mut self.power_states,
            &self.trigger_runtime,
            stable_id,
            context.reborrow(),
        ) {
            super::MarkPut::Done(ok) => ok,
            super::MarkPut::Building(put) => {
                for index in 0..put.linked_cell_count() {
                    mark_building_cell_put(
                        &mut self.substrate.occupancy,
                        &mut self.substrate.entities,
                        &mut self.substrate.call_follow_ups,
                        &self.interner,
                        &self.session,
                        &self.object_placement_scope,
                        &self.fog,
                        &mut self.houses,
                        &self.map,
                        &mut self.power_states,
                        &self.trigger_runtime,
                        stable_id,
                        &put,
                        index,
                        context.reborrow(),
                    );
                    self.apply_call_follow_ups(context.rules(), context.effects());
                }
                self.finish_building_put(stable_id, put, context.reborrow())
            }
        };
        if !marked {
            if let Some(status) = self.substrate.entities.status_mut(stable_id) {
                status.lifecycle_mut().enter_limbo();
            }
            return RevealOutcome::Failed(RevealFailure::MarkFailed);
        }
        // A building that a trigger destroys during its Mark never gets here
        // (`0x005F4FCA` asks for that): its Limbo unmarks it, so the Mark
        // above has failed.
        let entered_before_tail = self
            .substrate
            .entities
            .get(stable_id)
            .is_some_and(|entity| {
                if entity.category().is_structure() {
                    context
                        .rules()
                        .buildings_take_turns_before_their_first_anims()
                } else {
                    context.rules().units_take_turns_before_what_they_add()
                }
            });
        if entered_before_tail {
            Self::submit_entity_display(
                &self.interner,
                &mut self.substrate,
                &self.map.resolved_terrain,
                stable_id,
                context.rules,
            );
            if request.logic_eligible {
                register_logic_object(
                    &mut self.substrate,
                    &mut self.lifecycle_test_events,
                    stable_id,
                    crate::sim::world::ObjectKind::Entity,
                );
            }
        }
        // Techno6F6CB1 calls Object Unlimbo, and its failed return6F6CB8
        // precedes the +3D5 establishment at6F6CFE. Failed Mark retains the
        // prior byte. Headless fixtures have no MapClass authority and retain
        // the constructor default through this existing writer.
        establish_entity_playfield_membership_on_unlimbo(
            self.playfield_bounds(),
            &mut self.substrate.entities,
            self.map.resolved_terrain.as_ref(),
            stable_id,
        );
        // `ObjectClass::Unlimbo` walks the techno's occupy list after Mark
        // and layer/Logic submission, then calls `CellClass::Trigger_Veins`
        // for each cell. This is the placement path that covers production,
        // transport unload and paradrop; movement arrival is handled
        // separately by `Per_Cell`.
        let trigger_cells = self
            .substrate
            .entities
            .get(stable_id)
            .filter(|entity| {
                matches!(
                    entity.category(),
                    crate::map::entities::EntityCategory::Unit
                        | crate::map::entities::EntityCategory::Infantry
                        | crate::map::entities::EntityCategory::Aircraft
                        | crate::map::entities::EntityCategory::Structure
                )
            })
            .map(crate::sim::occupancy::entity_occupancy_cells)
            .unwrap_or_default();
        if !trigger_cells.is_empty() {
            let mut vein_world = crate::sim::veinhole::VeinWorld {
                placement_scope_depth: self.object_placement_scope.depth(),
                substrate: &mut self.substrate,
                interner: &mut self.interner,
                terrain_objects: &mut self.terrain_objects,
                ore_growth_config: &self.ore_growth_config,
                ore_growth_state: &mut self.ore_growth_state,
                session: &self.session,
                scenario_rng: &mut self.scenario_rng,
                native_unique_ids: &mut self.native_unique_ids,
                lifecycle_test_events: &mut self.lifecycle_test_events,
                sound_events: &mut self.sound_events,
                projectiles: &mut self.projectiles,
                map: &mut self.map,
                dirty_cells: &mut self.dirty_cells,
                alpha_shapes: &mut self.alpha_shapes,
            };
            for cell in trigger_cells {
                crate::sim::veinhole::trigger_veins_at(&mut vein_world, context.rules(), cell);
            }
        }
        // Techno6F6D04/D0C tests +90 once before the synchronous sight
        // receiver. Original6F6D27..6EDE does not recheck it after callbacks;
        // carry this admission while each owner retains object-existence safety.
        let techno_alive_on_entry = self.substrate.entities.is_object_alive(stable_id);
        //6F6D27/6F6D61: source sight and Cell ground-frame border run
        //synchronously before Added_To_Game and the ordinary discovery tail.
        if techno_alive_on_entry {
            reveal_object_sight_on_unlimbo(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &self.substrate.occupancy,
                &mut self.substrate.entities,
                &mut self.substrate.discovery_follow_ups,
                &self.interner,
                &self.session,
                &mut self.fog,
                &self.house_alliances,
                &mut self.houses,
                &self.reveal_viewers,
                &self.map.path_grid,
                &self.map.resolved_terrain,
                &mut self.dirty_cells,
                &mut self.power_states,
                &self.trigger_runtime,
                stable_id,
                context.reborrow(),
            );
        }
        // `TechnoClass::Unlimbo` calls Added_To_Game once placement succeeded
        // (`0x006F6D8F`), behind its alive gate (`0x006F6D04`: a dead Techno
        // returns success before it).
        if techno_alive_on_entry {
            let auto_death = self
                .substrate
                .entities
                .get(stable_id)
                .and_then(|entity| {
                    self.interner
                        .object_type(entity.type_ref(), context.rules())
                })
                .is_some_and(|object| object.phobos_auto_death().behavior.is_some());
            phobos_tracking_before_unlimbo(
                &mut self.substrate.entities,
                &self.substrate.phobos_limbo_control,
                &mut self.houses,
                auto_death,
                &mut self.auto_death_objects,
                stable_id,
            );
            house_added_to_game(
                &mut self.substrate.entities,
                &self.interner,
                &mut self.houses,
                &mut self.power_states,
                stable_id,
                context.rules(),
            );
        }
        // Techno6F6DAA: the admitted successful Techno snaps
        // the body to this call's direction, before barrel elevation and idle.
        // Its original6F6CA0 body is retained in the shared Unlimbo evidence.
        if techno_alive_on_entry
            && let Some(facing) = context.requested_facing
            && let Some(body_facing) = self.substrate.entities.body_facing_mut(stable_id)
        {
            body_facing.snap(u16::from(facing) << 8, self.session.binary_frame());
            #[cfg(any(test, feature = "test-support"))]
            trace_lifecycle_for_test(
                &mut self.lifecycle_test_events,
                LifecycleTestEvent::UnlimboBodyFacingSnapped,
            );
        }
        // Phobos `JumpjetLocomotionClass_Unlimbo`: Foot::Unlimbo calls the
        // locomotor's Unlimbo (`0x004D71A9`) once Techno's has succeeded.
        // Natively that slot is empty and the locomotor keeps its link-time
        // east. Nothing between the body snap and that call turns the body.
        if context.rules().phobos()
            && let Some(body) = self.substrate.entities.body_facing(stable_id)
            && let Some(jumpjet) = self
                .substrate
                .entities
                .get_mut(stable_id)
                .and_then(|entity| entity.locomotor.as_mut())
                .and_then(|locomotor| locomotor.jumpjet_runtime_mut())
        {
            jumpjet.take_body_facing(body, self.session.binary_frame());
        }
        // The barrel elevation writes follow the body snap (`0x006F6DC3`).
        if techno_alive_on_entry {
            Self::unlimbo_barrel_elevation(
                &self.interner,
                &self.session,
                &mut self.substrate,
                stable_id,
                context.rules(),
            );
        }
        // TechnoClass::Unlimbo 0x006F6E2A..0x006F6E4F: Enter_Idle_Mode(1, 1),
        // Ready_To_Commence and Commence, ahead of its second mode-one query
        // and of the owner discovery below (Foot 0x004D722F, Building
        // 0x00440E5C), which observes the mission it left: a Foot's committed
        // idle mission, or a placed building's queued Construction. An
        // upgrade's Unlimbo attaches its type to the host and returns
        // (0x00440A1C..0x00440A2F) before TechnoClass::Unlimbo.
        if techno_alive_on_entry {
            #[cfg(any(test, feature = "test-support"))]
            if context.requested_facing.is_some() {
                trace_lifecycle_for_test(
                    &mut self.lifecycle_test_events,
                    LifecycleTestEvent::UnlimboIdleMode,
                );
            }
            super::techno_unlimbo_idle_mode(
                self,
                stable_id,
                context.rules(),
                context.registry(),
                context.effects(),
            );
        }
        // TechnoUnlimbo6F6E65..AD runs this second mode-one query only
        // after successful Object Mark and the +90 alive gate. A failed Mark
        // must retain history. This precedes Foot4D722F's owner observation.
        // The dead Techno arm still returns success to Foot4D7184, so only
        // this writer is gated: ForceSlope, owner discovery and Sight follow.
        if techno_alive_on_entry
            && entity_playfield_membership_mode_one(
                self.playfield_bounds(),
                &self.substrate.entities,
                stable_id,
                self.map.resolved_terrain.as_ref(),
            ) == Some(false)
            && let Some(entity) = self.substrate.entities.get_mut(stable_id)
        {
            entity.seldom.discovery.clear_current_discovery();
        }
        // Techno6F6ED2/6F6EDE publishes its current threat before the Foot
        // tail. Failed Mark and the dead successful Reveal arm publish none.
        if techno_alive_on_entry {
            spatial_threat_after_unlimbo(
                &mut self.substrate.entities,
                &self.interner,
                &self.house_alliances,
                &mut self.houses,
                self.map.resolved_terrain.as_ref(),
                stable_id,
                context.rules(),
            );
        }
        // Ares 3.0 TechnoClass_Put_1/_2 (1004EDE0, hooks 0x6F6D0E and
        // 0x6F6F20): every successful TechnoClass::Unlimbo, the dead arm
        // included, gives a `HasSpotlight=` Techno its BuildingLight here;
        // BuildingClass_Put_DontSpawnSpotlight (1004EA10, hook 0x441163)
        // skips the building's own construction below.
        if context.rules.ares() {
            construct_spotlight(
                &mut self.substrate,
                &self.interner,
                self.object_placement_scope.depth(),
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                self.map.resolved_terrain.as_ref(),
                &self.map.shared_cell_dummy,
                self.session.binary_frame(),
                stable_id,
                context.rules(),
            );
        }
        // Ares 3.0 FootClass_Put_InitialPayload (100491B0, hook 0x4D718C):
        // FootClass::Unlimbo, once TechnoClass::Unlimbo has answered true
        // (the dead arm too), makes a Unit's or Aircraft's InitialPayload.
        if context.rules.ares()
            && self
                .substrate
                .entities
                .get(stable_id)
                .is_some_and(|entity| {
                    matches!(
                        entity.category(),
                        EntityCategory::Unit | EntityCategory::Aircraft
                    )
                })
        {
            self.create_ares_initial_payload(stable_id, context.rules(), context.effects());
        }
        // FootClass::Unlimbo @ 0x004D7170 dispatches active Drive/Ship
        // Force_Slope at 0x004D71A9 only after TechnoClass placement succeeds.
        // This precedes display/Logic exposure and must not run on either
        // failed placement path above.
        let reveal_slope = self.substrate.entities.get(stable_id).and_then(|entity| {
            self.map
                .resolved_terrain
                .as_ref()?
                .cell(entity.position.rx(), entity.position.ry())
                .map(|cell| cell.slope_type)
        });
        if let Some(sampled_slope) = reveal_slope
            && let Some((entity, status)) = self.substrate.entities.get_mut_with_status(stable_id)
        {
            crate::sim::movement::slope_transition::snap_after_successful_unlimbo(
                entity,
                status.on_bridge(),
                sampled_slope,
                self.session.binary_frame(),
            );
        }
        // Entering the map restores locomotor power and clears any stale cached
        // movement path on foot objects.
        if let Some(entity) = self.substrate.entities.get_mut(stable_id)
            && matches!(
                entity.category(),
                EntityCategory::Infantry | EntityCategory::Unit | EntityCategory::Aircraft
            )
        {
            if let Some(locomotor) = entity.locomotor.as_mut() {
                locomotor.power_on();
            }
            entity.clear_live_path_head();
        }
        // Ares3.0 FootPut hook4D7221 ->1004E780 follows successful
        // locomotor Put and precedes owner discovery4D722F. Declaration
        // membership alone requests the owner's existing House+1FC pass.
        let rules = context.rules();
        if context.rules.ares()
            && let Some(owner) = self.substrate.entities.get(stable_id).and_then(|entity| {
                (!entity.category().is_structure()
                    && rules.is_ares_prerequisite_alternate(
                        entity.category().into(),
                        self.interner.resolve(entity.type_ref()),
                    ))
                .then_some(entity.owner())
            })
        {
            self.houses.request_house_tech_tree_recheck(owner);
        }
        // ObjectUnlimbo5F4FB4 Mark/CellPUT has already run. Foot4D722F calls
        // +198(owner) next; only afterward Infantry51E0EF clears +41B for
        // exactly Sight=0. Never move these producers before the Mark call.
        if let Some(owner) = self
            .substrate
            .entities
            .get(stable_id)
            .filter(|entity| !entity.category().is_structure())
            .map(|entity| entity.owner())
        {
            discover_techno(
                &mut self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.interner,
                &self.session,
                &self.object_placement_scope,
                &mut self.houses,
                &mut self.power_states,
                &self.trigger_runtime,
                stable_id,
                owner,
                context.reborrow(),
            );
            self.apply_call_follow_ups(context.rules(), context.effects());
        }
        let high_flight = foot_neighbors_after_unlimbo(
            &mut self.substrate,
            &self.interner,
            &self.map.resolved_terrain,
            &mut self.map.overlay_grid,
            stable_id,
            context.rules,
        );
        // Foot4D72B2/+54 requires high flight, then Type ConsideredAircraft
        // (+D96) admits AirTrackerAdd4D72DB, whatever the locomotor. Mark
        // itself never adds anything. A type the rules lack (fixtures) reads
        // +D96 as its default, Aircraft only.
        if high_flight
            && self.substrate.entities.get(stable_id).is_some_and(|e| {
                self.interner
                    .object_type_in_category(e.type_ref(), e.category().into(), context.rules())
                    .map_or(e.category().is_aircraft(), |o| {
                        o.considered_aircraft
                    })
            })
        {
            Self::aircraft_tracker_add(&self.session, &mut self.substrate, stable_id);
        }
        // FootUnlimbo4D72EA..4D72F4 copies Type+2F0 into Foot+530 after
        // neighbors and optional AirTracker, including the dead-Techno success
        // arm. Both early and Mark refusals above must retain the prior value.
        if let Some(entity) = self.substrate.entities.get_mut(stable_id)
            && matches!(
                entity.category(),
                EntityCategory::Infantry | EntityCategory::Unit | EntityCategory::Aircraft
            )
            && let Some(object) = self.interner.object_type_in_category(
                entity.type_ref(),
                entity.category().into(),
                context.rules(),
            )
        {
            entity
                .navigation
                .retain_threat_avoidance_after_unlimbo(object.threat_avoidance_coefficient);
        }
        // FootUnlimbo4D72FA..4D7318 ends on the sensor circle: a type with
        // a sensor radius (Type+5F0, the one gate) dispatches vt+0x4E8
        // AddSensorsAt4DE7B0 with the null cell, so the circle centres on
        // current GetCoords. Every successful Foot Unlimbo reaches it, the
        // dead-Techno arm included; no caller adds it again.
        // RESIDUAL: a first Unlimbo runs this before its caller installs the
        // cloak runtime, so the unit's own vt+0x420 callback cannot start a
        // cloak here as native's can. Trigger: a new Cloakable sensor unit
        // put inside its house's CloakGenerator field (no stock building has
        // one). Effect: it cloaks on its first cloak tick instead.
        // RESIDUAL (pre-existing in every AddSensorsAt caller): its building
        // arm (`0x004DE8DE..0x004DE909`), which sets byte +0x80 on a
        // building not owned by the local player in each stamped cell, has
        // no port; the field is not identified.
        add_unit_sensors_at_current(
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.interner,
            &self.session,
            &mut self.fog,
            &mut self.lifecycle_outputs,
            &self.houses,
            stable_id,
            context.rules(),
            context.registry(),
        );
        self.apply_call_follow_ups(context.rules(), context.effects());
        // Unit737BBE..737BD2 / Aircraft414403..414417 snap Secondary after
        // Foot success, including dead-Techno success. The Techno body snap
        // above has its own alive gate and precedes idle. Diagnostic callers
        // without a direction retain the existing facing seam.
        if let Some(facing) = context.requested_facing
            && let Some(entity) = self.substrate.entities.get_mut(stable_id)
            && matches!(
                entity.category(),
                EntityCategory::Unit | EntityCategory::Aircraft
            )
        {
            let (facing, frame) = (u16::from(facing) << 8, self.session.binary_frame());
            if let Some(barrel) = entity.barrel_facing.as_mut() {
                barrel.snap(facing, frame);
            } else if entity.category() == EntityCategory::Unit
                && context.rules().folds_original_checksum()
            {
                let order = self.substrate.original_order.get_or_insert_default();
                order.place_unit(stable_id, facing, frame);
            }
        }
        // Establish cloak state on every successful reveal, including immediate
        // cloaking for cloakable vehicles revealed outside the playfield.
        Self::initialize_cloak_after_unlimbo(
            &self.interner,
            &self.session,
            &mut self.substrate,
            stable_id,
            context.rules(),
        );
        // Unit737BF5..737C75 resets the SAME +F8 StageClass after Foot
        // success. E18/E19 are Unit-section booleans, not General references.
        // The existing owner preserves FC/110; +104 is native stack padding.
        // Original execution/RNG: anytown_damage/unit_unlimbo stage controls.
        if self
            .substrate
            .entities
            .get(stable_id)
            .is_some_and(|entity| entity.category().is_unit())
        {
            let object = self.substrate.entities.get(stable_id).and_then(|entity| {
                self.interner.object_type_in_category(
                    entity.type_ref(),
                    entity.category().into(),
                    context.rules(),
                )
            });
            let visceroid =
                object.is_some_and(|object| object.small_visceroid || object.large_visceroid);
            // Firestorm 2.0 `UnitClass::Unlimbo @ 0x0064F790` also starts a
            // Tiberian Sun Limpet Drone's Stage at 0, rate 1, after the same
            // visceroid test (`0x0064F808`, `0x0064F83D..0x0064F85E`); its
            // body draws that Stage (`sim::limpet::wrap_drone_stage`).
            let drone = object.is_some_and(|object| object.is_limpet_drone);
            let value = if visceroid {
                self.scenario_rng.next_range_i32_inclusive(0, 29)
            } else {
                0
            };
            self.substrate.entities.restart_native_stage(
                stable_id,
                value,
                self.session.binary_frame() as i32,
                i32::from(visceroid || drone),
            );
        }
        // Aircraft4143A8 follows successful Foot Unlimbo, including the dead
        // Techno success arm. Failed placement above must not promote +3D4.
        // RESIDUAL: the class Unlimbo tails also write what VERA does not
        // write here.
        // - Concrete coordinate/height Unlimbo supplies a direction to this
        //   shared lifecycle owner. Low-level diagnostic Reveal has no
        //   direction argument and retains the existing facing seam.
        // - The Aircraft +0x6C9 latch (`0x004143F2..0x004143FC`), set when a
        //   first passenger rides at Unlimbo. Dormant: carriers take their
        //   passengers after Unlimbo, and `superweapon::paradrop` records why
        //   VERA keeps no latch for the paradrop's own writes (`0x0065E7B8`,
        //   `0x0065DCE9`).
        if let Some((entity, mut hot)) = self.substrate.entities.hot_slot_mut(stable_id) {
            let type_id = self.interner.resolve(entity.type_ref());
            crate::sim::game_entity::retain_aircraft_unlimbo_control(
                entity,
                context.rules(),
                type_id,
            );
            if entity.category().is_aircraft()
                && let Some(object) = context.rules().object_in_category(
                    crate::rules::object_type::ObjectCategory::Aircraft,
                    type_id,
                )
            {
                let height = crate::sim::movement::air_movement::current_fly_height(
                    entity,
                    hot.status().on_bridge(),
                    self.map.resolved_terrain.as_ref(),
                );
                entity.finish_aircraft_unlimbo(
                    hot.stage_mut(),
                    height,
                    object.flight_level(context.rules().general.flight_level),
                    self.session.binary_frame() as i32,
                );
            }
        }
        if let Some(entity) = self.substrate.entities.get_mut(stable_id)
            && entity.category().is_infantry()
            && entity.seldom.sight.is_zero()
        {
            entity.seldom.discovery.clear_current_discovery();
        }
        // Then `InfantryClass::Unlimbo` marks the man's sub-cell through his
        // vt+0xF0 (`0x005217C0`) unless he was placed more than a deck above
        // the ground (`0x0051E0F6..0x0051E10E`). His Mark never writes it.
        if let Some((owner, coord)) = self
            .substrate
            .entities
            .get(stable_id)
            .filter(|entity| entity.category().is_infantry())
            .map(|entity| {
                (
                    entity.owner(),
                    crate::sim::movement::ground_pose::position_world_coord(&entity.position),
                )
            })
        {
            let terrain = self.map.resolved_terrain.as_ref();
            let deck = crate::sim::movement::ground_pose::ground_surface_z_at(
                [coord.x, coord.y],
                true,
                terrain,
                None,
            )
            .unwrap_or_else(|| coord.z.wrapping_add(BRIDGE_DECK_HEIGHT_LEPTONS));
            if coord.z <= deck {
                crate::sim::movement::walk_head::raw_at(
                    &mut self.substrate.raw_cell_occupation,
                    owner,
                    coord,
                    true,
                    terrain,
                    self.map.path_grid.as_deref(),
                );
                #[cfg(any(test, feature = "test-support"))]
                trace_lifecycle_for_test(
                    &mut self.lifecycle_test_events,
                    LifecycleTestEvent::RawOccupationMarked,
                );
            }
        }
        if !self.substrate.entities.is_object_alive(stable_id) {
            return RevealOutcome::Revealed {
                logic_registered: false,
            };
        }
        Self::mark_ai_repairable_at_unlimbo(
            &self.session,
            &mut self.substrate,
            &self.houses,
            stable_id,
        );
        // Everything through `refresh_building_walls` / `construct_spotlight`
        // belongs to the BuildingClass Unlimbo tail; non-buildings only fail
        // its category filters, so gate the tail once before those probes.
        if self
            .substrate
            .entities
            .get(stable_id)
            .is_some_and(|entity| entity.category().is_structure())
        {
            // BuildingClass::Unlimbo440B81..440C03 freezes an already-fogged
            // foundation before exposing the new building. Its false visibility
            // argument prevents newly constructed enemy art leaking into memory.
            if self.session.game_options().fog_of_war
                && self
                    .substrate
                    .entities
                    .get(stable_id)
                    .is_some_and(|entity| entity.category().is_structure())
            {
                for &viewer in fog_viewers(&self.session, &self.houses, &self.reveal_viewers).iter()
                {
                    let _seat = crate::sim::world::seat_map_walk(
                        &self.session,
                        &self.houses,
                        self.map.resolved_terrain.as_ref(),
                        viewer,
                    );
                    freeze_building_in_fog(
                        &mut self.substrate.entities,
                        &self.substrate.anims,
                        &self.interner,
                        &self.type_tech_levels,
                        &self.session,
                        &mut self.fog,
                        &mut self.lifecycle_outputs,
                        self.map.resolved_terrain.as_ref(),
                        viewer,
                        stable_id,
                        false,
                        context.reborrow(),
                    );
                }
            }
            // Ares 3.0 BuildingClass_Put_FirestormWall (10014A70, hook
            // 0x440D01) connects a placed firestorm wall section to its
            // neighbours (`UpdateFirewallLinks`).
            if context.rules.ares()
                && self
                    .substrate
                    .entities
                    .get(stable_id)
                    .is_some_and(|entity| entity.category().is_structure())
            {
                self.ares_update_firewall_links(
                    stable_id,
                    context.rules(),
                    context.registry(),
                    context.effects(),
                );
            }
            // Building440D07: recompute from the PRE-append House+68. Failed
            // Mark and the earlier dead arms never reach it.
            if let Some(owner) = self
                .substrate
                .entities
                .get(stable_id)
                .filter(|entity| entity.category().is_structure())
                .map(|entity| entity.owner())
            {
                recalculate_house_base_geometry(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate.occupancy,
                    &self.substrate.raw_cell_occupation,
                    &self.substrate.entities,
                    &self.interner,
                    &self.terrain_objects,
                    &mut self.houses,
                    self.map.zone_grid.as_ref(),
                    self.map.path_grid.as_deref(),
                    self.map.resolved_terrain.as_ref(),
                    self.map.overlay_grid.as_ref(),
                    self.session.binary_frame(),
                    owner,
                    context.rules(),
                );
            }
            // Building440D13: IncrementFactoryCount right after it.
            HouseTracking::register_factory(&mut self.substrate, &mut self.houses, stable_id);
            // Building440D1E, after IncrementFactoryCount and before +544.
            if let Some(owner) = self
                .substrate
                .entities
                .get(stable_id)
                .filter(|entity| entity.category().is_structure())
                .map(|entity| entity.owner())
            {
                self.houses.request_house_tech_tree_recheck(owner);
            }
            append_live_build_const(
                &self.substrate.entities,
                &mut self.lifecycle_test_events,
                &mut self.houses,
                stable_id,
            );
            Self::append_house_base_building(&self.substrate, &mut self.houses, stable_id);
            if let Some(entity) = self.substrate.entities.get_mut(stable_id) {
                // Building440D2D, after native House building registration.
                entity.reset_building_health_sample_at_unlimbo();
            }
            // Residual (invisible): native marks at 0x00440C34, before
            // 0x00440D07..0x00440D2D above; only House AI reads the marks.
            mark_building_base_reservation_with_arg(
                &mut self.substrate,
                &mut self.lifecycle_test_events,
                &mut self.houses,
                &self.map.resolved_terrain,
                stable_id,
                false,
            );
            light_building_at_unlimbo(
                &mut self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.interner,
                &self.session,
                &self.object_placement_scope,
                &self.fog,
                &mut self.lighting_sources,
                &mut self.houses,
                &self.map,
                &mut self.power_states,
                &self.trigger_runtime,
                stable_id,
                context.reborrow(),
            );
            self.apply_call_follow_ups(context.rules(), context.effects());
            // Residual: 0x00440E02..0x00440E57. A LaserFencePost= building, in
            // the world and not in limbo outside the placement scope
            // (0x00A8E7AC), extends fence sections toward the posts in its four
            // directions (0x00452DC0 with 0, 2, 4, 6) and reconnects
            // (0x004533A0(1)). VERA has no fence sections: a mod's posts stand
            // without a fence between them. No retail type is LaserFencePost=.
            discover_building_owner_after_unlimbo(
                &mut self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.interner,
                &self.session,
                &self.object_placement_scope,
                &mut self.houses,
                &mut self.power_states,
                &self.trigger_runtime,
                stable_id,
                context.reborrow(),
            );
            self.apply_call_follow_ups(context.rules(), context.effects());
            // 0x00440E99..0x00440EB5: a type with NaturalParticleSystem=
            // (Type+0x764) and no system yet (+0x30C) builds one. No retail
            // BuildingType sets the key.
            if self
                .substrate
                .entities
                .get(stable_id)
                .is_some_and(|entity| {
                    entity.category().is_structure()
                        && entity.building.natural_particle_system.system().is_none()
                })
            {
                construct_natural_particle_system(
                    &mut self.substrate,
                    &self.interner,
                    &mut self.terrain_objects,
                    &mut self.native_unique_ids,
                    &mut self.lifecycle_test_events,
                    &mut self.projectiles,
                    &self.map.resolved_terrain,
                    &mut self.alpha_shapes,
                    stable_id,
                    context.rules(),
                );
            }
            self.refresh_building_walls(stable_id, context.rules(), false, context.effects());
            // While Ares plays, BuildingClass_Put_DontSpawnSpotlight (1004EA10,
            // hook 0x441163) skips this: TechnoClass's Put hook built the light.
            if !context.rules.ares() {
                construct_spotlight(
                    &mut self.substrate,
                    &self.interner,
                    self.object_placement_scope.depth(),
                    &mut self.native_unique_ids,
                    &mut self.lifecycle_test_events,
                    self.map.resolved_terrain.as_ref(),
                    &self.map.shared_cell_dummy,
                    self.session.binary_frame(),
                    stable_id,
                    context.rules(),
                );
            }
        }
        // Unlimbo44119C clears this object's retained primary before
        //448070 asks the owning house for another live primary.
        self.production.clear_primary_factory(stable_id);
        crate::sim::production::initialize_factory_primary(
            self.playfield_bounds(),
            &self.substrate.entities,
            &self.interner,
            &mut self.production,
            &mut self.houses,
            context.rules(),
            stable_id,
        );
        //440E76's virtual discovery precedes the successful BasePlan
        // tail at44159D..4415B3, including a reached first opening.
        fill_base_plan_from_successful_building_unlimbo(
            &self.substrate.entities,
            &self.session,
            &mut self.lifecycle_test_events,
            &mut self.houses,
            stable_id,
        );
        // `ObjectClass::Unlimbo @ 0x005F4EC0` enters Display (`0x005F4FE2`),
        // Logic (`0x005F5040`) and its AlphaShape (`0x005F5045..0x005F5100`)
        // before the Building tail above, whose discovery calls
        // (`0x00440D61`, `0x00440E76`) can raise Tag event 4. A building an
        // action destroys there leaves all three through its own Limbo, so
        // entering them here would put a dead object back. Native rereads
        // alive `+0x90` and limbo `+0x81` only at `0x00440E1B..0x00440E2D`,
        // for the wall links; the rest of the tail, 4415D8 below included,
        // runs and Unlimbo returns 1 (`0x004415E0`). No Foot callback runs
        // between the alive gate above and this point.
        // Residual (invisible): the dead object's disabled AlphaShape, drawn
        // until the next purge, is not constructed.
        let still_placed = self
            .substrate
            .entities
            .status(stable_id)
            .is_some_and(|status| status.is_object_alive() && !status.in_limbo());
        let mut logic_registered = false;
        if still_placed {
            // A second submission would give it a new place in its layer.
            if !entered_before_tail {
                Self::submit_entity_display(
                    &self.interner,
                    &mut self.substrate,
                    &self.map.resolved_terrain,
                    stable_id,
                    context.rules,
                );
            }
            #[cfg(any(test, feature = "test-support"))]
            trace_lifecycle_for_test(
                &mut self.lifecycle_test_events,
                LifecycleTestEvent::RevealDisplayBoundary,
            );

            if request.logic_eligible {
                logic_registered = register_logic_object(
                    &mut self.substrate,
                    &mut self.lifecycle_test_events,
                    stable_id,
                    crate::sim::world::ObjectKind::Entity,
                );
            }
            // Unlimbo's AlphaShapeClass block follows the Logic registration.
            unlimbo_alpha_shape(
                &self.substrate.entities,
                &self.substrate.anims,
                &self.substrate.voxel_anims,
                &self.substrate.particle_systems,
                &self.interner,
                &self.terrain_objects,
                &self.projectiles,
                self.map.resolved_terrain.as_ref(),
                &mut self.alpha_shapes,
                stable_id,
                crate::sim::world::substrate::ObjectKind::Entity,
                context.rules(),
            );
        }
        // Building4415D8: successful normal Unlimbo after opening/base-plan.
        // The early dead/failed paths do not reach this call.
        let rules = context.rules();
        if let Some((owner, category)) = self
            .substrate
            .entities
            .get(stable_id)
            .filter(|entity| entity.category().is_structure())
            .and_then(|entity| {
                let object = entity_object_type(&self.interner, entity, rules)?;
                Some((
                    entity.owner(),
                    crate::sim::production::factory_category_for_building(object)?,
                ))
            })
        {
            crate::sim::production::queue_factory_update(
                &self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.interner,
                &self.type_tech_levels,
                &mut self.production,
                &self.session,
                &self.debug_tools,
                &mut self.houses,
                &self.power_states,
                &self.trigger_runtime,
                &self.ext_modules,
                rules,
                owner,
                category,
            );
            self.apply_call_follow_ups(rules, context.effects());
        }
        RevealOutcome::Revealed { logic_registered }
    }

    /// `BuildingClass::Unlimbo 0x00440B4F..0x00440B7A`, after the Techno
    /// Unlimbo and its alive gate: outside a campaign, a building of a house
    /// no human controls whose house type is not `MultiplayPassive=` becomes
    /// AI-repairable (`+0x6CB`), whatever its map line said.
    fn mark_ai_repairable_at_unlimbo(
        session: &ScenarioSession,
        substrate: &mut ObjectSubstrate,
        houses: &Houses,
        stable_id: u64,
    ) {
        let Some(entity) = substrate.entities.get(stable_id) else {
            return;
        };
        let policy = session.rule_policy();
        if entity.category().is_structure()
            && policy.uses_managed_ai_base()
            && houses.get(&entity.owner()).is_some_and(|house| {
                !house.is_controlled_by_human(policy) && !house.multiplay_passive()
            })
            && let Some(entity) = substrate.entities.get_mut(stable_id)
        {
            entity.seldom.ai_sell_repair.make_repairable();
        }
    }
}

/// `BuildingClass::Unlimbo 0x00440D25..0x00440D6C`: only a campaign
/// building the player has discovered (`+0x41B`), or whose Unlimbo cell's
/// ground is not open to the player (`Cell+0x12C & 0x10`), is lit here
/// ([`light_building`]). Any other takes DiscoveredBy(PlayerPtr)
/// (`0x00440D61`, [`super::discovery::discover_by_player`]) and is lit
/// when it opens. That call mostly repeats CellPUT's, which tests the
/// height-projected cell's mapped bit instead; where CellPUT missed the
/// building, a human-owned one opens and lights here.
fn light_building_at_unlimbo(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    fog: &FogState,
    lighting_sources: &mut LightingSources,
    houses: &mut Houses,
    map: &WorldMap,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    context: UninitContext<'_>,
) {
    let Some(entity) = entities
        .get(id)
        .filter(|entity| entity.category().is_structure())
    else {
        return;
    };
    let (rx, ry) = (entity.position.rx(), entity.position.ry());
    let lit = session.uses_local_player_shroud()
        && (entity.seldom.discovery.discovered_by_current_house()
            || !session
                .current_house()
                .is_some_and(|player| fog.is_ground_open(player, rx, ry)));
    if lit {
        light_building(
            &*entities,
            interner,
            &mut *lighting_sources,
            id,
            context.rules(),
        );
    } else {
        discover_by_player(
            entities,
            call_follow_ups,
            interner,
            session,
            object_placement_scope,
            fog,
            houses,
            map,
            power_states,
            triggers,
            id,
            None,
            context,
        );
    }
}

#[cfg(all(test, tests_sim_world_c_o))]
#[path = "building_reveal_order_tests.rs"]
mod building_reveal_order_tests;
