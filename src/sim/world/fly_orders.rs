//! Fly MoveTo4CCC80 and BeginTakeoff4CF950 share the world-owned spatial and
//! sound transaction. Foot destination timing is an optional enclosing caller;
//! locomotor retries must not reset those timers. Stop_Moving4CCFD0 re-targets
//! a moving aircraft through its own class setter.
use crate::sim::world::FrameEffects;
use std::ops::ControlFlow;

use super::Simulation;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::ruleset::RuleSet;
use crate::sim::aircraft::aircraft_find_docking_bay;
use crate::sim::aircraft::aircraft_may_leave_map;
use crate::sim::aircraft::aircraft_nearest_friendly_airfield_cell;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::TargetKind;
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::mission_ready_to_commence;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::jumpjet_movement::jumpjet_move_to;
use crate::sim::movement::navcom::begin_foot_destination;
use crate::sim::movement::navcom::foot_null_destination;
use crate::sim::movement::{DestinationTiming, air_movement, ground_pose};
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone::ZoneGrid;
use crate::sim::radio::{self, RadioMessage, RadioPayload, RadioResponse};
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::WorldMap;
use crate::sim::world::aircraft_move::aircraft_find_attack_cell;
use crate::sim::world::fly_landing::fly_building_at;
use crate::sim::world::gated::LifecycleTestEvents;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::lifecycle::trace_lifecycle_for_test;
use crate::sim::world::planning::PlanningState;
use crate::sim::world::planning::planning_start_actor;

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn assign_aircraft_destination_for_test(
        &mut self,
        id: u64,
        requested: Option<NavTargetRef>,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        self.assign_aircraft_destination(id, requested, rules, frame_effects)
    }

    /// `AircraftClass::Assign_Destination @ 0x0041AA80` (vt+0x480), the
    /// class setter every aircraft destination goes through, ending in the
    /// Foot setter (`0x004D94B0`):
    /// - NULL goes straight to the Foot setter, and a target high in the air
    ///   (vt+0x54) hands it NULL instead (`0x0041AA8B..0x0041AAAE`).
    /// - A Building, while Enter is the aircraft's mission (vt+0x184) or
    ///   queued (`+0xB4`), first runs the dock handshake
    ///   ([`Self::aircraft_enter_destination`]), which can change the
    ///   destination or end the call.
    /// - Then, off a bridge, a `UnitRepair=` or `UnitReload=` Building in the
    ///   aircraft's own cell (`0x0041ACC0..0x0041ADA6`) powers its locomotor
    ///   on (`0x0053A130` is the native false stub) and, when it is contact 0
    ///   and not the destination, gets OVER_OUT (vt+0x274).
    ///
    /// Both Foot branches use the shared lifted-owner gates and linked-lift
    /// detach owners. The non-null branch calls the installed locomotor's
    /// Move_To (`0x004D965D`), including Jumpjet during Magnetron Imbue
    /// (`0x00710326`, before the lifted latch is set at `0x00710352`).
    /// RESIDUAL: the retained fire particle +304 and Unit-produced +6AC
    /// latch are not represented for aircraft destinations.
    pub(crate) fn assign_aircraft_destination(
        &mut self,
        id: u64,
        requested: Option<NavTargetRef>,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let Some(requested) = requested else {
            foot_null_destination(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &self.terrain_objects,
                &self.session,
                &self.debug_tools,
                &mut self.scenario_rng,
                &self.fog,
                &self.house_alliances,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &*self.team_script_vm,
                &self.houses,
                self.map.zone_grid.as_ref(),
                &self.map.path_grid,
                &self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                self.map.overlay_grid.as_ref(),
                &self.ares_firestorm,
                &self.trigger_runtime,
                id,
                rules,
            );
            self.apply_call_follow_ups(rules, frame_effects);
            return;
        };
        // Nothing is left to steer once an aircraft's deferred delete has run,
        // and the pad departure and Foot setter below read the entity.
        if !self.substrate.entities.contains(id) {
            return;
        }
        let high = requested.object_id().is_some_and(|target| {
            self.substrate
                .entities
                .get_with_status(target)
                .is_some_and(|(e, status)| {
                    air_movement::is_high_flying(
                        e,
                        status,
                        self.map.resolved_terrain.as_ref(),
                        Some((rules, &self.interner)),
                    )
                })
        });
        if high {
            // Phobos `Spawner.RecycleCoord` keeps a returning spawn's
            // SpawnOwner object destination through this high-flying
            // rejection so the recycle FLH offset below is applied.
            let high_recycle_spawn_owner = rules.phobos()
                && requested.object_id().is_some_and(|target| {
                    self.substrate
                        .entities
                        .get(id)
                        .and_then(|child| child.seldom.spawn_owner_id.owner())
                        == Some(target)
                        && self
                            .substrate
                            .entities
                            .get(target)
                            .and_then(|carrier| {
                                self.interner.object_type(carrier.type_ref(), rules)
                            })
                            .is_some_and(|kind| kind.phobos_spawner.has_recycle_coord())
                });
            if high_recycle_spawn_owner {
                // Continue below with the SpawnOwner object destination.
            } else {
                foot_null_destination(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &mut self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.debug_tools,
                    &mut self.scenario_rng,
                    &self.fog,
                    &self.house_alliances,
                    &mut self.lifecycle_test_events,
                    &mut self.sound_events,
                    &*self.team_script_vm,
                    &self.houses,
                    self.map.zone_grid.as_ref(),
                    &self.map.path_grid,
                    &self.map.resolved_terrain,
                    &self.map.shared_cell_dummy,
                    self.map.overlay_grid.as_ref(),
                    &self.ares_firestorm,
                    &self.trigger_runtime,
                    id,
                    rules,
                );
                self.apply_call_follow_ups(rules, frame_effects);
                return;
            }
        }
        let entering = self.substrate.entities.mission(id).is_some_and(|mission| {
            let enter = MissionId::from_known(MissionType::Enter);
            mission.effective() == enter || mission.queued() == enter
        });
        let building = requested.object_id().filter(|&target| {
            self.substrate
                .entities
                .get(target)
                .is_some_and(|e| e.category().is_structure())
        });
        let destination = match building.filter(|_| entering) {
            Some(building) => {
                match self.aircraft_enter_destination(id, building, rules, frame_effects) {
                    ControlFlow::Break(()) => return,
                    ControlFlow::Continue(destination) => destination,
                }
            }
            None => Some(requested),
        };
        aircraft_pad_departure(
            &mut self.substrate,
            &self.interner,
            &self.terrain_objects,
            &self.house_alliances,
            &mut self.lifecycle_test_events,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            &self.ares_tunnels,
            self.session.binary_frame(),
            id,
            destination,
            rules,
        );
        let Some(destination) = destination else {
            foot_null_destination(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &self.terrain_objects,
                &self.session,
                &self.debug_tools,
                &mut self.scenario_rng,
                &self.fog,
                &self.house_alliances,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &*self.team_script_vm,
                &self.houses,
                self.map.zone_grid.as_ref(),
                &self.map.path_grid,
                &self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                self.map.overlay_grid.as_ref(),
                &self.ares_firestorm,
                &self.trigger_runtime,
                id,
                rules,
            );
            self.apply_call_follow_ups(rules, frame_effects);
            return;
        };
        let admitted = begin_foot_destination(
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            id,
            true,
        );
        self.apply_call_follow_ups(rules, frame_effects);
        if !admitted {
            return;
        }
        let entity = self.substrate.entities.get_mut(id).unwrap();
        crate::sim::mission::concrete_effects::represented_assign_destination(
            entity,
            Some(destination),
        );
        let mut coord = crate::sim::movement::nav_target_coordinate(
            destination,
            Some(id),
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.terrain_objects,
            self.map.resolved_terrain.as_ref(),
            Some((rules, &self.interner)),
        )
        .expect("live aircraft NavCom coordinate");
        // Phobos `FootClass_SetDestination_RecycleFLH` (`0x4D962B`): a child
        // returning to its `SpawnOwner` gets the carrier's recycle FLH offset
        // added to the destination coordinate. The building QueryCanEnter
        // branch below is the hook's `else if`: it never runs for a returning
        // spawn, even when the carrier sets no RecycleCoord.
        let spawn_owner_destination = destination.object_id().filter(|&carrier_id| {
            rules.phobos()
                && self
                    .substrate
                    .entities
                    .get(id)
                    .and_then(|child| child.seldom.spawn_owner_id.owner())
                    == Some(carrier_id)
        });
        if let Some(carrier_id) = spawn_owner_destination {
            if let Some((carrier, carrier_type)) = self.substrate.entities.get(carrier_id).zip(
                self.substrate
                    .entities
                    .get(carrier_id)
                    .and_then(|carrier| self.interner.object_type(carrier.type_ref(), rules)),
            ) && carrier_type.phobos_spawner.has_recycle_coord()
            {
                let spawner = &carrier_type.phobos_spawner;
                let on_turret = spawner.recycle_on_turret(&rules.phobos_globals);
                let body_facing = self
                    .substrate
                    .entities
                    .body_facing(carrier_id)
                    .unwrap_or_default();
                let fire = crate::sim::combat::fire_coord::FireSource::of_entity(
                    carrier,
                    body_facing,
                    self.substrate.entities.attack_target_of(carrier_id),
                );
                let recycle = crate::sim::combat::fire_coord::laser_trail_coordinate(
                    &self.substrate.entities,
                    &self.interner,
                    &self.terrain_objects,
                    self.map.resolved_terrain.as_ref(),
                    self.session.binary_frame(),
                    rules,
                    &fire,
                    carrier_type,
                    spawner.recycle_coord,
                    on_turret,
                );
                let carrier_coord =
                    crate::sim::movement::ground_pose::position_world_coord(&carrier.position);
                coord.x = coord
                    .x
                    .wrapping_add(recycle.x.wrapping_sub(carrier_coord.x));
                coord.y = coord
                    .y
                    .wrapping_add(recycle.y.wrapping_sub(carrier_coord.y));
                coord.z = coord
                    .z
                    .wrapping_add(recycle.z.wrapping_sub(carrier_coord.z));
            }
        } else {
            // Same Phobos hook (`0x4D962B`) else-if: a non-missile child ordered
            // onto a Building that refuses QueryCanEnter is sent to the building's
            // cell centre instead of the raw building coordinate.
            let is_spawn_missile = self
                .substrate
                .entities
                .get(id)
                .and_then(|entity| self.interner.object_type(entity.type_ref(), rules))
                .is_some_and(|ty| ty.missile_spawn);
            if rules.phobos()
                && !is_spawn_missile
                && let Some(building_id) = destination.object_id()
                && self
                    .substrate
                    .entities
                    .get(building_id)
                    .is_some_and(|entity| entity.category().is_structure())
                && crate::sim::radio::transmit_object_message(
                    &mut self.substrate,
                    &self.interner,
                    &self.house_alliances,
                    &self.houses,
                    &self.ares_tunnels,
                    &self.terrain_objects,
                    self.map.resolved_terrain.as_ref(),
                    self.session.binary_frame(),
                    &mut self.lifecycle_test_events,
                    id,
                    building_id,
                    crate::sim::radio::RadioMessage::CanEnter,
                    crate::sim::radio::RadioPayload::default(),
                    rules,
                ) != crate::sim::radio::RadioResponse::Roger
                && let Some(building_coord) =
                    self.substrate.entities.get(building_id).map(|entity| {
                        crate::sim::movement::ground_pose::position_world_coord(&entity.position)
                    })
            {
                coord.x = ((building_coord.x >> 8) << 8) + 128;
                coord.y = ((building_coord.y >> 8) << 8) + 128;
                coord.z = building_coord.z;
            }
        }
        aircraft_locomotor_move_to(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &mut self.substrate,
            &mut self.interner,
            &self.terrain_objects,
            &self.session,
            &mut self.scenario_rng,
            &mut self.sound_events,
            &self.houses,
            self.map.zone_grid.as_ref(),
            &self.map.path_grid,
            &self.map.resolved_terrain,
            self.map.overlay_grid.as_ref(),
            id,
            coord,
            rules,
        );
        // Accepted Foot setter resets both timers even when Fly MoveTo refuses
        // (e.g. powered off). Retry count is preserved.
        crate::sim::movement::movement_commands::accept_destination_timing(
            DestinationTiming::from_rules(self.session.binary_frame(), rules),
            self.substrate.entities.get_mut(id).unwrap(),
        );
    }

    /// `0x0041AAE0..0x0041ACBE`: the class setter's dock handshake for
    /// `building` while the aircraft is entering. `Break` ends the setter
    /// before the Foot setter; `Continue` carries the destination it takes.
    /// Archiving is `TechnoClass::Set_ArchiveTarget @ 0x0070C610`.
    ///
    /// - In radio contact (`0x0065AE30`): a building with no slot free or
    ///   its own (`0x0065ADF0`) is archived; one already holding the
    ///   aircraft (`0x0065AD50`) is left alone; otherwise DOCKING to contact
    ///   0 (vt+0x274) answered ROGER ends the call, and any other answer
    ///   sends OVER_OUT to contact 0 and, at a `UnitRepair=`/`UnitReload=`
    ///   building, archives it and drops the destination.
    /// - Out of contact at a building with a slot: DOCKING to it (vt+0x278),
    ///   which HELLOs the aircraft back. Unanswered, OVER_OUT to contact 0
    ///   and, at a repair or reload building, archive it and drop the
    ///   destination. Then a repair or reload building archives the NavCom
    ///   when there is one, any other the building.
    /// - Out of contact at a full building: archive it. A `Helipad=` asks for
    ///   the dock (vt+0x528), drops the destination (vt+0x480 with NULL) and
    ///   queues Enter on that dock after its CAN_LOAD ROGER and a HELLO, or
    ///   Move on the nearest friendly airfield otherwise, commencing when
    ///   ready. A `UnitRepair=` building becomes the pending entry
    ///   (`+0x500`) and the destination drops.
    fn aircraft_enter_destination(
        &mut self,
        id: u64,
        building: u64,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> ControlFlow<(), Option<NavTargetRef>> {
        let dock = NavTargetRef::object(building);
        let Some(object) = self
            .substrate
            .entities
            .get(building)
            .and_then(|entity| self.interner.object_type(entity.type_ref(), rules))
        else {
            return ControlFlow::Continue(Some(dock));
        };
        let (repair, services, helipad) = (
            object.unit_repair,
            object.unit_repair || object.unit_reload,
            object.helipad,
        );
        let (Some((aircraft, aircraft_core)), Some(target)) = (
            self.substrate.entities.get_with_core(id),
            self.substrate.entities.get(building),
        ) else {
            return ControlFlow::Continue(Some(dock));
        };
        let archive = |sim: &mut Self, target: Option<NavTargetRef>| {
            if let Some(entity) = sim.substrate.entities.get_mut(id) {
                entity.set_archive_target(target.map(TargetKind::from));
            }
        };
        // VERA defers ordinary death cleanup. A zero-health aircraft refuses
        // HELLO (RadioClass::Receive_Message, 0x0065A8B2), so MOVE_HERE would
        // re-enter this setter (FootClass, 0x004D91E1) without forming a link.
        // Keep the dock destination for the Foot setter and skip the handshake.
        if !aircraft_core.is_alive() {
            archive(self, Some(dock));
            return ControlFlow::Continue(Some(dock));
        }
        let in_contact = !aircraft.seldom.radio_contacts.is_empty();
        let has_slot = target.seldom.radio_contacts.has_free_or(id);
        let holds_aircraft = target.seldom.radio_contacts.contains(id);
        if in_contact {
            if !has_slot {
                archive(self, Some(dock));
                return ControlFlow::Continue(Some(dock));
            }
            if holds_aircraft {
                return ControlFlow::Continue(Some(dock));
            }
            if radio::transmit_to_contact(self, id, RadioMessage::CanDock, rules, frame_effects)
                == RadioResponse::Roger
            {
                return ControlFlow::Break(());
            }
            self.transmit_object_message_to_contact(
                id,
                crate::sim::radio::RadioMessage::Break,
                rules,
            );
            if services {
                archive(self, Some(dock));
                return ControlFlow::Continue(None);
            }
            return ControlFlow::Continue(Some(dock));
        }
        if has_slot {
            let mut destination = Some(dock);
            let answer = radio::transmit(
                self,
                id,
                building,
                RadioMessage::CanDock,
                RadioPayload::default(),
                rules,
                frame_effects,
            );
            if answer != RadioResponse::Roger {
                self.transmit_object_message_to_contact(
                    id,
                    crate::sim::radio::RadioMessage::Break,
                    rules,
                );
                if services {
                    archive(self, Some(dock));
                    destination = None;
                }
            }
            // `0x0041AC38` reads the NavCom after DOCKING, whose MOVE_HERE
            // may have set it.
            let nav_com = self
                .substrate
                .entities
                .get(id)
                .and_then(|aircraft| aircraft.navigation.nav_com());
            if !services {
                archive(self, Some(dock));
            } else if nav_com.is_some() {
                archive(self, nav_com);
            }
            return ControlFlow::Continue(destination);
        }
        archive(self, Some(dock));
        let mut destination = Some(dock);
        if helipad {
            let pad = aircraft_find_docking_bay(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &mut self.substrate,
                &self.interner,
                &self.production,
                &self.terrain_objects,
                &self.session,
                &self.house_alliances,
                &mut self.lifecycle_test_events,
                &self.houses,
                self.map.zone_grid.as_ref(),
                self.map.resolved_terrain.as_ref(),
                &self.ares_tunnels,
                id,
                rules,
            );
            self.assign_aircraft_destination(id, None, rules, frame_effects);
            let accepted = pad.filter(|&pad| {
                radio::transmit(
                    self,
                    id,
                    pad,
                    RadioMessage::CanEnter,
                    RadioPayload::default(),
                    rules,
                    frame_effects,
                ) == RadioResponse::Roger
            });
            let mission = match accepted {
                Some(pad) => {
                    radio::transmit(
                        self,
                        id,
                        pad,
                        RadioMessage::Hello,
                        RadioPayload::default(),
                        rules,
                        frame_effects,
                    );
                    destination = Some(NavTargetRef::object(pad));
                    MissionType::Enter
                }
                None => {
                    destination = Some(self.aircraft_nearest_friendly_airfield_cell(id, rules));
                    MissionType::Move
                }
            };
            if let Some((entity, mission_com)) = self.substrate.entities.get_mut_with_mission(id) {
                crate::sim::mission::authority::queue_entity_mission_deferred(
                    entity,
                    mission_com,
                    MissionId::from_known(mission),
                );
            }
            if mission_ready_to_commence(
                &self.substrate.occupancy,
                &self.substrate.entities,
                &self.substrate.miners,
                &self.interner,
                &self.houses,
                self.map.resolved_terrain.as_ref(),
                self.session.binary_frame(),
                id,
                rules,
            ) {
                let now = self.session.binary_frame();
                let _ = self.substrate.mission_commence_exact(id, now);
            }
        }
        if repair {
            // `0x0041ABC4`.
            if let Some(entity) = self.substrate.entities.get_mut(id) {
                let note = entity.note_names();
                entity.install_pending_entry(building, note);
            }
            destination = None;
        }
        ControlFlow::Continue(destination)
    }
}

/// `0x0041ACC0..0x0041ADA6`: the class setter's tail for an aircraft on
/// a `UnitRepair=` or `UnitReload=` Building's cell, off a bridge
/// (cell flag `0x100`): its locomotor powers on, and the building, when
/// it is contact 0 and not `destination`, gets OVER_OUT (vt+0x274).
fn aircraft_pad_departure(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    ares_tunnels: &AresTunnels,
    binary_frame: u32,
    id: u64,
    destination: Option<NavTargetRef>,
    rules: &RuleSet,
) {
    let Some(entity) = substrate.entities.get(id) else {
        return;
    };
    let coord = ground_pose::position_world_coord(&entity.position);
    let bridge = resolved_terrain.is_some_and(|terrain| {
        let cell = terrain.native_cell_identity(((coord.x / 256) as i16, (coord.y / 256) as i16));
        terrain.native_cell_flags(cell) & 0x100 != 0
    });
    let pad = (!bridge)
        .then(|| fly_building_at(&substrate.occupancy, resolved_terrain, coord))
        .flatten()
        .filter(|&building| {
            substrate
                .entities
                .get(building)
                .and_then(|e| interner.object_type(e.type_ref(), rules))
                .is_some_and(|o| o.unit_repair || o.unit_reload)
        });
    let Some(pad) = pad else {
        return;
    };
    let entity = substrate.entities.get_mut(id).unwrap();
    let locomotor = entity
        .locomotor
        .as_mut()
        .expect("aircraft destination owner has a locomotor");
    if !locomotor.is_powered() {
        locomotor.power_on();
    }
    if entity.seldom.radio_contacts.slot(0) == Some(pad)
        && destination != Some(NavTargetRef::object(pad))
    {
        crate::sim::radio::transmit_object_message_to_contact(
            &mut *substrate,
            interner,
            alliances,
            houses,
            ares_tunnels,
            terrain_objects,
            resolved_terrain,
            binary_frame,
            &mut *lifecycle_test_events,
            id,
            crate::sim::radio::RadioMessage::Break,
            rules,
        );
    }
}

/// An aircraft's `ILocomotion::Move_To` (`+0x44`), as Foot4D94B0 and
/// Mission_Move state 1 call it: the installed Jumpjet (`0x0054B1C0`)
/// during a lift, a spawned missile's Rocket (`0x006632E0`), or the
/// aircraft's Fly (`0x004CCC80`). Imbue calls this before +6AD is set,
/// so the active locomotor, not the lifted latch, selects the owner.
pub(crate) fn aircraft_locomotor_move_to(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    rng: &mut SimRng,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    coord: DriveCoord,
    rules: &RuleSet,
) {
    let kind = substrate
        .entities
        .get(id)
        .unwrap()
        .locomotor
        .as_ref()
        .map(|locomotor| locomotor.active_kind());
    match kind {
        Some(LocomotorKind::Jumpjet) => {
            jumpjet_move_to(
                playfield_bounds,
                playfield_size_height,
                substrate,
                &*interner,
                terrain_objects,
                rng,
                houses,
                zone_grid,
                path_grid_slot,
                resolved_terrain,
                overlays,
                session.binary_frame(),
                id,
                coord,
                rules,
            );
        }
        Some(LocomotorKind::Rocket) => crate::sim::world::Simulation::rocket_move_to(
            &*interner,
            session,
            &mut *substrate,
            id,
            coord,
            rules,
        ),
        _ => {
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
        }
    }
}

/// `MapClass::PickCellOnEdge @ 0x004AA440` as the aircraft missions call
/// it, with the empty cell `0x00889E68` as both references and criterion
/// 4 ([`edge_cell::find_paradrop_edge_cell`](super::edge_cell::find_paradrop_edge_cell)):
/// Mission_Attack's state 10, Mission_Retreat and the Spy Plane missions.
/// `None` with no playfield (headless fixtures), where there is no edge
/// to pick and no draw.
pub(crate) fn aircraft_edge_cell(
    playfield_bounds: Option<PlayfieldBounds>,
    rng: &mut SimRng,
    terrain: Option<&ResolvedTerrainGrid>,
    edge: super::edge_cell::Edge,
) -> Option<(u16, u16)> {
    super::edge_cell::find_paradrop_edge_cell(playfield_bounds, terrain, edge, &mut *rng)
}

/// The waypoint edge (`HouseClass+0x577C`) of aircraft `id`'s house.
pub(crate) fn aircraft_house_waypoint_edge(entities: &EntityStore, houses: &Houses, id: u64) -> u8 {
    entities
        .get(id)
        .and_then(|entity| houses.get(&entity.owner()))
        .map_or(0, |house| house.waypoint_edge())
}

impl Simulation {
    /// Fly `Move_To @ 0x004CCC80` with a non-null coordinate. Answers whether
    /// it took the destination (native MoveTo is void): its refusals are a
    /// landing toward the same cell, the empty coordinate and an unpowered or
    /// warping owner. `timing` is an enclosing Foot setter's tail, run on
    /// acceptance.
    pub(crate) fn move_air_coordinate(
        interner: &mut StringInterner,
        session: &ScenarioSession,
        substrate: &mut ObjectSubstrate,
        sound_events: &mut FrameChannel<SimSoundEvent>,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
        request: DriveCoord,
        timing: Option<DestinationTiming>,
        rules: &RuleSet,
    ) -> bool {
        let Some((entity, status)) = substrate.entities.get_with_status(id) else {
            return false;
        };
        if entity
            .locomotor
            .as_ref()
            .and_then(|l| l.fly_runtime())
            .is_some_and(|state| state.ignores_destination(request))
            || request == (DriveCoord { x: 0, y: 0, z: 0 })
            || !air_movement::fly_coordinate_admitted(entity, status)
        {
            return false;
        }
        let flight_level = air_movement::type_flight_level(entity, Some((rules, &*interner)));
        let armed_flight_level = (substrate.entities.attack_target_of(id).is_some()
            && entity.ammo().is_some_and(|a| a.current() != 0))
        .then_some(flight_level);
        //4CCE1C..4CCE6E stores destination before landing-base/height reads.
        if let Some(state) = substrate
            .entities
            .get_mut(id)
            .and_then(|e| e.locomotor.as_mut())
            .and_then(|l| l.fly_runtime_mut())
        {
            state.retain_destination(request, armed_flight_level, || {
                ground_pose::ground_surface_z_at(
                    [request.x, request.y],
                    false,
                    resolved_terrain.as_ref(),
                    None,
                )
                .unwrap_or(0)
            });
        }
        let (entity, core) = substrate.entities.get_with_core(id).unwrap();
        let status = core.status();
        let begin_takeoff = entity
            .locomotor
            .as_ref()
            .and_then(|l| l.fly_runtime())
            .is_some_and(|state| {
                let base = crate::sim::aircraft::landing_base::landing_base(
                    entity,
                    &substrate.entities,
                    Some((rules, &*interner)),
                );
                state.should_begin_takeoff(
                    core.health().current(),
                    || {
                        air_movement::current_fly_height(
                            entity,
                            status.on_bridge(),
                            resolved_terrain.as_ref(),
                        )
                    },
                    base,
                )
            });
        if begin_takeoff {
            Self::begin_fly_takeoff(
                interner,
                session,
                substrate,
                sound_events,
                resolved_terrain,
                id,
                rules,
            );
        }
        //4CCED9 follows ALL BeginTakeoff effects. Its stored-destination ground
        // query must be last, including when both lookups stamp the Cell Dummy.
        let entity = substrate.entities.get_mut(id).unwrap();
        let aircraft = entity.category().is_aircraft();
        let ready = aircraft
            && entity
                .mission_leaf
                .as_aircraft()
                .is_some_and(|l| l.action_latch() != 0);
        let non_landable = aircraft
            && interner
                .object_type(entity.type_ref(), rules)
                .is_some_and(|o| !o.landable);
        if let Some(state) = entity.locomotor.as_mut().and_then(|l| l.fly_runtime_mut()) {
            let destination = state.destination();
            let ground = ground_pose::ground_surface_z_at(
                [destination.x, destination.y],
                false,
                resolved_terrain.as_ref(),
                None,
            )
            .unwrap_or(0);
            state.select_destination_mode(
                ground,
                armed_flight_level.is_some(),
                ready,
                non_landable,
            );
        }
        if let Some(timing) = timing {
            crate::sim::movement::movement_commands::accept_destination_timing(timing, entity);
        }
        true
    }

    ///4CF950: owner refusal gates precede flags, AirTracker admission, live type
    /// FlightLevel, ground-facing snap and AuxSound1. Power is a MoveTo gate,
    /// not a second BeginTakeoff gate.
    pub(crate) fn begin_fly_takeoff(
        interner: &mut StringInterner,
        session: &ScenarioSession,
        substrate: &mut ObjectSubstrate,
        sound_events: &mut FrameChannel<SimSoundEvent>,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
        rules: &RuleSet,
    ) -> bool {
        let Some((entity, status)) = substrate.entities.get_with_status(id) else {
            return false;
        };
        if crate::sim::movement::locomotor_owner::owner_is_warping(entity, status)
            || entity
                .locomotor
                .as_ref()
                .and_then(|l| l.fly_runtime())
                .is_none()
        {
            return false;
        }
        let level = air_movement::type_flight_level(entity, Some((rules, &*interner)));
        substrate
            .entities
            .get_mut(id)
            .unwrap()
            .locomotor
            .as_mut()
            .unwrap()
            .begin_fly_takeoff(level);
        Self::finish_fly_takeoff_entry(
            interner,
            session,
            substrate,
            sound_events,
            resolved_terrain,
            id,
            rules,
        );
        true
    }
}

/// `FlyLocomotionClass::Begin_Landing @ 0x004CFA70`. Its first gate
/// (Mission != Enter and705D60 ->6385C0) consumes the next committed
/// planning order and skips landing when an event was generated.
/// A live-type AirportBound Aircraft must be in radio contact with the
/// building in its current cell (`+0x1BC`); otherwise native calls
/// Enter_Idle_Mode(0, 1) (vt+0x484, `0x004176F0`) and does not land:
/// its last act, which waits for the caller ([`CallFollowUp::Idle`]).
/// Answers whether it left that idle entry.
/// Callers: Horizontal_Step's arrival (`0x004CF520`), Process's landing
/// trigger (`0x004CE43C`), null MoveTo (`0x004CCDDB`).
///
/// [`CallFollowUp::Idle`]: super::CallFollowUp::Idle
pub(crate) fn begin_fly_landing(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    miners: &crate::sim::miner::MinerStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    map: &WorldMap,
    planning: &mut PlanningState,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(entity) = entities.get(id) else {
        return false;
    };
    if entity
        .locomotor
        .as_ref()
        .and_then(|l| l.fly_runtime())
        .is_none()
    {
        return false;
    }
    //4CFA79..4CFA8E: Get_Mission excludes Enter(7), then a successful
    //planning dispatch returns before any Fly landing flags are changed.
    let entering = entities
        .mission(id)
        .is_some_and(|mission| mission.effective().known() == Some(MissionType::Enter));
    if !entering
        && planning_start_actor(
            occupancy,
            &mut *entities,
            miners,
            interner,
            session,
            houses,
            map.resolved_terrain.as_ref(),
            &mut *planning,
            id,
            rules,
        )
    {
        return false;
    }
    let entity = entities.get(id).unwrap();
    let airport_bound = entity.category().is_aircraft()
        && interner
            .object_type(entity.type_ref(), rules)
            .is_some_and(|o| o.airport_bound);
    if airport_bound {
        let cell = ground_pose::position_world_coord(&entity.position);
        let contact = fly_building_at(occupancy, map.resolved_terrain.as_ref(), cell)
            .is_some_and(|building| entity.seldom.radio_contacts.contains(building));
        if !contact {
            call_follow_ups.idle(id);
            return true;
        }
    }
    entities
        .get_mut(id)
        .unwrap()
        .locomotor
        .as_mut()
        .unwrap()
        .begin_fly_landing();
    false
}

/// `FlyLocomotionClass::Power_Off @ 0x004CFD20` (ILocomotion `+0x5C`)
/// up to the base flag write, [`crate::sim::movement::locomotion::power::locomotor_power_off`]'s Fly arm:
/// a moving Fly (Is_Moving, `0x004CCA90`) spins at a SpinRate of
/// Scenario `RandomRanged(20, 30)`, negated when a second
/// `RandomRanged(0, 99)` is below 50, then stops
/// ([`fly_stop_moving`]) and clears its fall counter. Process's
/// spin step turns it ([`Self::fly_spin_step`]). Nothing while it is
/// still, or for another locomotor. Answers whether its stop left the
/// world a follow-up: the fall counter and the base flag write then
/// follow it ([`CallFollowUp::PowerOffTail`](super::CallFollowUp::PowerOffTail)).
pub(crate) fn fly_power_off(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &mut EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    rng: &mut SimRng,
    lifecycle_test_events: &mut LifecycleTestEvents,
    teams: &dyn TeamRoster,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let moving = entities
        .get(id)
        .filter(|entity| {
            entity
                .locomotor
                .as_ref()
                .is_some_and(|locomotor| locomotor.active_kind() == LocomotorKind::Fly)
        })
        .and_then(crate::sim::movement::motion_query::is_moving)
        .unwrap_or(false);
    if !moving {
        return false;
    }
    let rate = rng.next_range_i32_inclusive(20, 30);
    let negate = rng.next_range_i32_inclusive(0, 99) < 50;
    fly_state_mut(&mut *entities, id)
        .expect("moving Fly")
        .start_spin(if negate { rate.wrapping_neg() } else { rate });
    let left = call_follow_ups.len();
    fly_stop_moving(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        occupancy,
        raw_occupation,
        &*entities,
        &*spawn_managers,
        call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        rng,
        lifecycle_test_events,
        teams,
        houses,
        zone_grid,
        path_grid,
        terrain,
        overlays,
        id,
        rules,
    );
    if call_follow_ups.len() > left {
        call_follow_ups.push(super::CallFollowUp::PowerOffTail { id });
        return true;
    }
    if let Some(state) = fly_state_mut(&mut *entities, id) {
        state.clear_fall();
    }
    false
}

fn fly_state_mut(
    entities: &mut EntityStore,
    id: u64,
) -> Option<&mut crate::sim::movement::fly_height::FlyRuntime> {
    entities.get_mut(id)?.locomotor.as_mut()?.fly_runtime_mut()
}

/// `FlyLocomotionClass::Stop_Moving @ 0x004CCFD0` (ILocomotion `+0x48`),
/// [`crate::sim::movement::navcom::locomotor_stop_moving`]'s Fly arm: [`Self::fly_stop_order`],
/// then its effect, which it leaves for the world
/// ([`CallFollowUp`](super::CallFollowUp)): a self-destruct is
/// `ReceiveDamage` of the owner's own Health with `C4Warhead=`, after
/// which the Fly loses its destination (`0x004CD273`); a destination goes
/// through the owner's class setter (vt+0x480,
/// [`Self::assign_aircraft_destination`]). It always answers true.
pub(crate) fn fly_stop_moving(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    rng: &mut SimRng,
    lifecycle_test_events: &mut LifecycleTestEvents,
    teams: &dyn TeamRoster,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    rules: &RuleSet,
) -> bool {
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = lifecycle_test_events;
    let order = fly_stop_order(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        raw_occupation,
        entities,
        spawn_managers,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        object_placement_scope_depth,
        &mut *rng,
        teams,
        houses,
        zone_grid,
        path_grid,
        terrain,
        overlays,
        id,
        rules,
    );
    #[cfg(any(test, feature = "test-support"))]
    if let Some(order) = order {
        trace_lifecycle_for_test(
            &mut *lifecycle_test_events,
            super::LifecycleTestEvent::FlyStopOrdered { id, order },
        );
    }
    match order {
        None => {}
        Some(FlyStopOrder::SelfDestruct) => {
            call_follow_ups.push(super::CallFollowUp::SelfDestruct {
                id,
                then: super::SelfDestructTail::FlyDestination,
            });
        }
        Some(FlyStopOrder::Destination(target)) => {
            call_follow_ups.push(super::CallFollowUp::AircraftDestination { id, target });
        }
    }
    true
}

/// What Fly's `Stop_Moving` (`0x004CCFD0`) does to Aircraft `id`. Nothing
/// while the Fly is not moving (Is_Moving, `0x004CCA90`). Otherwise it
/// takes the cell of the owner's Location (over 256 toward zero); an owner
/// that is no loaner (`+0x3D4`), lies outside the playfield
/// (`MapClass::IsCellInPlayfield @ 0x00578460`, mode 1) and may not leave
/// the map (vt+0x4DC, [`Self::aircraft_may_leave_map`]) takes the LocalSize
/// edge cell instead
/// ([`playfield_edge_cell`](crate::map::playfield::playfield_edge_cell),
/// inset 1). Then:
/// - cell (0, 0) is a self-destruct;
/// - with Attack its current mission (vt+0x184), the destination is the
///   cell [`Self::aircraft_find_nearest_friendly_airfield`] answers;
/// - otherwise it is the cell Find_Attack_Cell picks from that cell
///   ([`Self::aircraft_find_attack_cell`]), which draws on the Scenario
///   RNG when the cell will not do.
///
/// Both cells come through `MapClass::GetCellAt`. Native execution:
/// `tools/spatial_oracle/fly_stop`, replayed in
/// `fly_process_tests::fly_stop_matches_native_rows`.
///
/// RESIDUAL: a cell beyond the MapClass cell array is the shared dummy
/// cell, which every later miss restamps. Native's Find_Attack_Cell then
/// centres its rings on the dummy's latest coordinate and answers the
/// dummy itself, read again by the setter; VERA holds the cell it asked
/// for (`aircraft::leave_map`'s RESIDUAL). Trigger: Stop on an aircraft
/// whose cell, or edge cell, lies beyond the array; only an aircraft the
/// map edge lets past the Size diamond (vt+0x4DC false, or FlyBy) gets
/// there. Effect: another destination and Scenario draw count.
///
/// RESIDUAL: the arm for an owner that is not an Aircraft
/// (`0x004CD132..0x004CD28F`): a 1x1 Track/Fly passable cell, given as its
/// ground coordinate through the owner's vt+0x480 twice unless the first
/// makes it land, else the C4 self-destruct of a live owner. No retail
/// Unit or Infantry type has the Fly locomotor
/// (`fly_process_tests::retail_fly_owners_are_aircraft`); VERA leaves such
/// an owner flying as it was.
pub(crate) fn fly_stop_order(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    object_placement_scope_depth: u32,
    rng: &mut SimRng,
    teams: &dyn TeamRoster,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    rules: &RuleSet,
) -> Option<FlyStopOrder> {
    use crate::sim::mission::{MissionId, MissionType};
    let entity = entities.get(id)?;
    if !entity.category().is_aircraft()
        || !crate::sim::movement::motion_query::is_moving(entity).unwrap_or(false)
    {
        return None;
    }
    let location = ground_pose::position_world_coord(&entity.position);
    let mut cell = ((location.x / 256) as i16, (location.y / 256) as i16);
    if let Some(bounds) = playfield_bounds
        && !entity.is_mission_only()
        && !crate::sim::cell_rect::cell_is_in_playfield_height_aware(
            (i32::from(cell.0), i32::from(cell.1)),
            Some(bounds),
            terrain,
        )
        && !aircraft_may_leave_map(
            playfield_bounds,
            entities,
            terrain_objects,
            session,
            teams,
            terrain,
            id,
        )
    {
        cell = crate::map::playfield::playfield_edge_cell(bounds, cell, true);
    }
    if cell == (0, 0) {
        return Some(FlyStopOrder::SelfDestruct);
    }
    // Get_Mission (vt+0x184, `0x004CD0DD`).
    let mission = entities.mission(id)?;
    let attacking = mission.effective() == MissionId::from_known(MissionType::Attack);
    Some(FlyStopOrder::Destination(if attacking {
        Some(aircraft_nearest_friendly_airfield_cell(
            playfield_bounds,
            playfield_size_height,
            occupancy,
            raw_occupation,
            entities,
            interner,
            terrain_objects,
            houses,
            zone_grid,
            path_grid,
            terrain,
            overlays,
            session.binary_frame(),
            id,
            rules,
        ))
    } else {
        let (x, y) = terrain.map_or(cell, |t| t.native_cell_coord(t.native_cell_identity(cell)));
        let under = NavTargetRef::cell(x as u16, y as u16);
        aircraft_find_attack_cell(
            playfield_bounds,
            occupancy,
            raw_occupation,
            entities,
            spawn_managers,
            voxel_anims,
            interner,
            terrain_objects,
            session,
            object_placement_scope_depth,
            rng,
            teams,
            zone_grid,
            terrain,
            overlays,
            id,
            Some(under),
            rules,
        )
    }))
}

/// What Fly's `Stop_Moving` does to a moving Aircraft
/// ([`Simulation::fly_stop_order`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlyStopOrder {
    /// `ReceiveDamage` with `C4Warhead=` (`0x004CD0CD`).
    SelfDestruct,
    /// The owner's class setter (vt+0x480) with this target (`0x004CD0F7`,
    /// `0x004CD124`).
    Destination(Option<NavTargetRef>),
}

#[cfg(all(test, tests_sim_world_c_o))]
mod tests {
    use crate::rules::{
        ini_parser::IniFile,
        object_type::{ObjectCategory, ObjectType},
    };
    use crate::sim::movement::locomotor::LocomotorState;

    /// A destination for an aircraft whose deferred delete already ran used
    /// to panic in the pad-departure step ("aircraft destination owner").
    /// The setter now leaves the missing aircraft alone.
    #[test]
    fn a_removed_aircraft_ignores_a_new_destination() {
        use crate::rules::ruleset::RuleSet;
        use crate::sim::components::NavTargetRef;
        use crate::sim::world::FrameEffects;
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[AircraftTypes]\n0=ORCA\n\
             [ORCA]\nStrength=100\nSpeed=12\n\
             Locomotor={4A582746-9839-11D1-B709-00A024DDAFD1}\n",
        ))
        .unwrap();
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
        let plane = sim
            .spawn_object("ORCA", "Americans", 10, 10, 0, &rules)
            .unwrap();
        let other = sim
            .spawn_object("ORCA", "Russians", 20, 20, 0, &rules)
            .unwrap();
        sim.uninit(plane);
        sim.process_pending_delete();
        assert!(!sim.substrate.entities.contains(plane));
        for requested in [
            NavTargetRef::Cell { rx: 15, ry: 10 },
            NavTargetRef::object(other),
        ] {
            sim.assign_aircraft_destination(
                plane,
                Some(requested),
                &rules,
                &mut FrameEffects::default(),
            );
        }
        assert!(!sim.substrate.entities.contains(plane));
    }

    #[test]
    fn fly_link_retains_native_aircraft_only_airport_binding() {
        let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/fly_instance_link.json",
        ))
        .unwrap();
        assert_eq!(rows.len(), 4);
        for row in rows {
            let ini = IniFile::from_str(&format!(
                "[TEST]\nAirportBound={}\nLocomotor={{4A582746-9839-11D1-B709-00A024DDAFD1}}\n",
                row["type_airport_bound"].as_bool().unwrap()
            ));
            let category = if row["aircraft"].as_bool().unwrap() {
                ObjectCategory::Aircraft
            } else {
                ObjectCategory::Vehicle
            };
            let mut object =
                ObjectType::from_ini_section("TEST", ini.section("TEST").unwrap(), category);
            let loco = LocomotorState::from_object_type(&object, 0);
            assert_eq!(
                loco.fly_runtime().unwrap().airport_bound(),
                row["linked"].as_bool().unwrap(),
                "{row}"
            );
            object.airport_bound = !object.airport_bound;
            assert_eq!(
                loco.fly_runtime().unwrap().airport_bound(),
                row["after_type_change"].as_bool().unwrap(),
                "{row}"
            );
        }
    }
}
