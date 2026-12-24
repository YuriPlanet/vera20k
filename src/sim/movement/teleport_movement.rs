//! Teleport (chrono) locomotor — instant relocation with chrono delay.
//!
//! Implements the Teleport state machine for chrono-style movement:
//! Relocate (instant, one frame) → ChronoDelay (global-frame timer) → Idle.
//!
//! Self-teleport relocates the unit in a single frame (Phase 0), then the unit
//! sits at the destination 50% translucent for `chrono_delay` frames until fully
//! materialized.
//!
//! Units with `Locomotor=Teleport` use this. A `Teleporter=` unit (the Chrono
//! Miner, whose primary locomotor is this one) drives instead wherever the
//! Unit setter's Teleporter arm (`0x007423CD`, `movement/track_path.rs`)
//! installs a Drive piggyback: every destination except a cell MOVE_HERE
//! while radio slot 0 is a `DockUnload=` building.
//!
//! No pathfinding — the unit is relocated instantly. The object turn runs the
//! rest of the warp around the relocation in native order (detach sweep,
//! departure WarpOut, parasite eject, Mark(UP), then after it Mark(DOWN),
//! `Per_Cell_Process(2)`, the NULL assign and the arrival WarpOut).
//!
//! ## Dependency rules
//! - Part of sim/ — depends on sim/game_entity, sim/entity_store, sim/locomotor.
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::ruleset::GeneralRules;
use crate::sim::anim_class::spawn_anim_at_world;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::AnimClassSpawnDescriptor;
use crate::sim::components::DriveCoord;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::mission_ready_to_commence;
use crate::sim::movement::foot_coordinate::foot_navigation_coordinate;
use crate::sim::movement::foot_coordinate::foot_should_be_on_bridge;
use crate::sim::movement::infantry_scatter::infantry_destination_inputs_available;
use crate::sim::movement::navcom::navigation_target_coordinate;
use crate::sim::movement::track_path::assign_null_destination;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::WorldMap;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use std::sync::Arc;

const TELEPORT_WARP_DRAW_FLAGS: u32 = 0x600;

/// The warp's two VocClass::PlayAt calls at the owner's Location: ChronoOut
/// (the ordinary warp `0x0071962C`, the Chronosphere's state 2 `0x007198CE`)
/// and ChronoIn (`0x00719710`, state 5 `0x00719A70`).
#[derive(Clone, Copy)]
pub(crate) enum WarpSound {
    Out,
    In,
}

impl crate::sim::world::Simulation {
    /// One warp sound at the owner's current Location: the type's
    /// ChronoOutSound/ChronoInSound (TechnoType+0x578/+0x574), else
    /// `[AudioVisual]` (Rules+0x21C/+0x218), else silence. Out plays at the
    /// departure point (`0x0071960A..0x0071962C`, state 2 `0x007198CE`), In at
    /// the arrival point after SetHeight(0) and Mark(DOWN)
    /// (`0x007196EE..0x00719710`, state 5 `0x00719A70`).
    pub(crate) fn teleport_warp_sound(
        interner: &mut StringInterner,
        substrate: &ObjectSubstrate,
        terrain: Option<&ResolvedTerrainGrid>,
        sound_events: &mut FrameChannel<SimSoundEvent>,
        id: u64,
        sound: WarpSound,
        rules: &crate::rules::ruleset::RuleSet,
    ) {
        let Some((entity, status)) = substrate.entities.get_with_status(id) else {
            return;
        };
        let world = super::ground_pose::object_location(entity, status.on_bridge(), terrain).into();
        let object = interner.object_type(entity.type_ref(), rules);
        let name = match sound {
            WarpSound::Out => object
                .and_then(|object| object.chrono_out_sound.clone())
                .or_else(|| rules.general.chrono_out_sound.clone()),
            WarpSound::In => object
                .and_then(|object| object.chrono_in_sound.clone())
                .or_else(|| rules.general.chrono_in_sound.clone()),
        };
        if let Some(name) = name {
            let sound_id = interner.intern(&name);
            sound_events.emit(crate::sim::world::SimSoundEvent::ChronoTeleport { sound_id, world });
        }
    }
}

/// `AnimClass([General] WarpOut=, Location, 0, 1, 0x600, 0, 0)` at the
/// owner's exact Location (`+0x9C`), constructed inside the mover's own
/// turn: the ordinary warp's departure and arrival (`0x00719442`,
/// `0x00719791`) and the Chronosphere's states 2 and 5 (`0x00719873`,
/// `0x00719B7C`).
///
/// `arrival` selects Phobos' `WarpIn`/`Chronoshift.WarpIn` lists and global
/// `[General] WarpIn=`; departure reads `WarpOut`/`Chronoshift.WarpOut`.
/// `chronoshift` is true only for a Chronosphere superweapon warp.
pub(crate) fn teleport_warp_anim(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    id: u64,
    arrival: bool,
    chronoshift: bool,
    rules: &crate::rules::ruleset::RuleSet,
    houses: Option<&crate::sim::houses::Houses>,
) {
    let Some((entity, status)) = substrate.entities.get_with_status(id) else {
        return;
    };
    let location =
        super::ground_pose::object_location(entity, status.on_bridge(), resolved_terrain.as_ref());
    let world = crate::sim::anim_class::AnimWorldCoord {
        x: location.x,
        y: location.y,
        z: location.z,
    };
    let (rx, ry, sub_x, sub_y, z) = world.to_cell_sub_z();
    // Phobos `AnimExt::CreateRandomAnim`: a nonempty type list is used, and a
    // one-entry list draws no random number because its bounds are equal. An
    // empty or absent list keeps the global animation and draws nothing, as
    // native does.
    let anim_name = interner
        .object_type(entity.type_ref(), rules)
        .and_then(|object| {
            if arrival {
                object.warp_in_anims(rules, chronoshift)
            } else {
                object.warp_out_anims(rules, chronoshift)
            }
        })
        .map(|list| {
            let index = rng.next_range_u32_inclusive(0, list.len() as u32 - 1) as usize;
            list[index].clone()
        })
        .unwrap_or_else(|| {
            if arrival && rules.phobos() {
                rules.general.warp_in.name.clone()
            } else {
                rules.general.warp_out.name.clone()
            }
        });
    let type_id = interner.intern(&anim_name);
    let descriptor = AnimClassSpawnDescriptor {
        delay: 0,
        loop_count: 1,
        draw_flags: TELEPORT_WARP_DRAW_FLAGS,
        z_adjust: 0,
        reverse: false,
        ..AnimClassSpawnDescriptor::new(type_id, rx, ry, sub_x, sub_y, z)
    };
    if let Err(error) = spawn_anim_at_world(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        projectiles,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        descriptor,
        world,
        houses,
    ) {
        // An art type that never bound draws nothing natively either; see
        // `spawn_combat_explosion_anim`.
        log::debug!("teleport warp [{anim_name}] did not construct: {error}");
    }
}

pub use vera20k_sim_world::sim::movement::teleport_state::{
    ChronoWarp, ChronoWarpDelay, TeleportPhase, TeleportRuntime, TeleportState, WarpInExtraDelay,
};

/// The four chrono-delay inputs (`ChronoTrigger`, `ChronoDistanceFactor`,
/// `ChronoMinimumDelay`, `ChronoRangeMinimum`), taken from `[General]` or from
/// a Phobos type override.
#[derive(Clone, Copy, Debug)]
pub struct ChronoDelay {
    trigger: bool,
    distance_factor: i32,
    minimum_delay: i32,
    range_minimum: i32,
}

impl ChronoDelay {
    pub fn general(general: &GeneralRules) -> Self {
        Self {
            trigger: general.chrono_trigger,
            distance_factor: general.chrono_distance_factor,
            minimum_delay: general.chrono_minimum_delay,
            range_minimum: general.chrono_range_minimum,
        }
    }

    pub fn for_object(
        object: &crate::rules::object_type::ObjectType,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> Self {
        Self {
            trigger: object.chrono_trigger(rules),
            distance_factor: object.chrono_distance_factor(rules),
            minimum_delay: object.chrono_minimum_delay(rules),
            range_minimum: object.chrono_range_minimum(rules),
        }
    }

    /// Compute the chrono warp delay in native gameplay frames from distance.
    ///
    /// When `ChronoTrigger=yes`, delay scales linearly with distance in
    /// leptons, divided by `ChronoDistanceFactor` (default 48), clamped to at
    /// least `ChronoMinimumDelay` (default 16). Short distances below
    /// `ChronoRangeMinimum` are forced to the minimum.
    pub fn ticks(self, distance_leptons: i32) -> u32 {
        if !self.trigger {
            return self.minimum_delay.max(0) as u32;
        }
        let mut delay = if self.distance_factor > 0 {
            distance_leptons / self.distance_factor
        } else {
            0
        };
        if delay < self.minimum_delay {
            delay = self.minimum_delay;
        }
        if distance_leptons < self.range_minimum {
            delay = self.minimum_delay;
        }
        delay.max(0) as u32
    }
}

/// `TeleportLocomotionClass::Move_To @ 0x00718100`, reached by the
/// Unit/Infantry Foot tail, with its ResolveDestination (`0x00718B70`). Both
/// arms REMOVE at Marked (`+0x28`, or at the Location without one) first and
/// PUT at the new Marked last, on the canonical raw receiver; Marked survives
/// Stop and is released before the next selection. An Infantry Cell request
/// resolves through 718B70 -> 481180 -> 51BF90, a Unit's through its own
/// Can_Enter_Cell and Find_Nearby_Passable_Cell
/// ([`teleport_unit_marked`]). Original controls live in
/// infantry_scatter_destination --teleport-cell and
/// tools/spatial_oracle/cmin_dock (`assign_destination`).
///
/// Not ported: the null-request arm (`0x00718BF3..0x00718C13`, `0x00719237`).
/// Native makes a request at exactly the null coordinate Marked and refuses
/// it; VERA resolves it like any other. No caller passes it: Cell requests
/// are cell centres and no object stands at the map origin.
///
/// Object placement priority is executed separately against the original
/// transport_rows. EMP/death admission and chrono timing are separate
/// residuals; this entry does not certify them. A warped-out or warping-in
/// owner (vt+0x1D4/+0x1D8, `0x0071812E..0x0071814E`) refuses the request and
/// loses its NavCom (`0x0071820F`).
impl crate::sim::world::Simulation {
    #[cfg(test)]
    pub(crate) fn teleport_move_to(
        &mut self,
        id: u64,
        requested: DriveCoord,
        rules: &crate::rules::ruleset::RuleSet,
        is_harvester: bool,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    ) -> Result<bool, String> {
        teleport_move_to(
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
            &self.ares_tunnels,
            &self.trigger_runtime,
            id,
            requested,
            rules,
            is_harvester,
            registry,
        )
    }
}

pub(crate) fn teleport_move_to(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    teams: &dyn TeamRoster,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    ares_tunnels: &AresTunnels,
    triggers: &TriggerRuntime,
    id: u64,
    requested: DriveCoord,
    rules: &crate::rules::ruleset::RuleSet,
    is_harvester: bool,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) -> Result<bool, String> {
    use crate::map::entities::EntityCategory;
    use crate::map::resolved_terrain::NativeCellQuery;
    use crate::sim::movement::infantry_entry::InfantryEntryArgs;
    use crate::sim::movement::locomotor::MovementLayer;

    let target = ((requested.x / 256) as u16, (requested.y / 256) as u16);
    let (actor, status) = substrate
        .entities
        .get_with_status(id)
        .ok_or("Teleport MoveTo lost owner")?;
    if actor
        .locomotor
        .as_ref()
        .and_then(|l| l.teleport_runtime())
        .is_none()
    {
        return Ok(false);
    }
    // Ares 3.0 TeleportLocomotionClass_ILocomotion_MoveTo_Deactivated
    // (1005D3E0, hook 0x71810D), first: a deactivated owner, or one whose
    // locomotor is powered off, refuses too. Then the owner's vt+0x37C
    // (`0x0071810D`), its vt+0x380 and the warp bytes.
    let ares_refuses = rules.ares_form()
        && (status.is_offline()
            || !actor
                .locomotor
                .as_ref()
                .is_some_and(|locomotor| locomotor.is_powered()));
    if ares_refuses
        || actor.is_under_emp(
            substrate
                .entities
                .unit_death_counter(id)
                .unwrap_or_default(),
        )
        || actor.parasite().is_paralyzed(session.binary_frame())
        || status.is_warped_out()
        || actor.is_warping_in()
    {
        // The refusal's NavCom store (`0x00718213`).
        let entity = substrate.entities.get_mut(id).unwrap();
        let note = entity.note_names();
        entity.navigation.store_nav_com(None, note);
        return Ok(false);
    }
    let infantry = actor.category() == EntityCategory::Infantry;
    let latched = actor.chrono_warp_latch();
    let physical = super::ground_pose::position_world_coord(&actor.position);
    let marked = actor
        .locomotor
        .as_ref()
        .unwrap()
        .teleport_runtime()
        .unwrap()
        .resolved_destination();
    let previous = marked.unwrap_or(physical);
    // 0x00718B9F..0x00718BCF, 0x0071908D..0x007190A3: a latched owner
    // other than Infantry skips the resolution. After the resolver's
    // REMOVE at Marked-or-Location it PUTs at Marked as it stands (the
    // null coordinate's cell (0,0) without one); the tail
    // (0x00719249..0x007192BB) PUTs at Marked and accepts, or PUTs back at
    // Location and refuses, and Move_To takes the class NULL arm
    // (0x007181F9). The Chrono Warp's fresh Teleport has no Marked
    // coordinate, so its Unit drops the destination it was given.
    if latched && !infantry {
        crate::sim::world::Simulation::object_raw_receiver_at(
            &mut *substrate,
            path_grid_slot,
            resolved_terrain,
            id,
            previous,
            false,
            rules.ares_form(),
        );
        crate::sim::world::Simulation::object_raw_receiver_at(
            &mut *substrate,
            path_grid_slot,
            resolved_terrain,
            id,
            marked.unwrap_or(DriveCoord { x: 0, y: 0, z: 0 }),
            true,
            rules.ares_form(),
        );
        if let Some(marked) = marked {
            crate::sim::world::Simulation::object_raw_receiver_at(
                &mut *substrate,
                path_grid_slot,
                resolved_terrain,
                id,
                marked,
                true,
                rules.ares_form(),
            );
            if let Some(runtime) = substrate
                .entities
                .get_mut(id)
                .and_then(|actor| actor.locomotor.as_mut())
                .and_then(|locomotor| locomotor.teleport_runtime_mut())
            {
                runtime.mark_requested();
            }
            return Ok(true);
        }
        crate::sim::world::Simulation::object_raw_receiver_at(
            &mut *substrate,
            path_grid_slot,
            resolved_terrain,
            id,
            physical,
            true,
            rules.ares_form(),
        );
        assign_null_destination(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            interner,
            terrain_objects,
            session,
            debug_tools,
            rng,
            fog,
            alliances,
            lifecycle_test_events,
            sounds,
            teams,
            houses,
            zone_grid,
            path_grid_slot,
            resolved_terrain,
            shared_cell_dummy,
            overlays,
            ares_firestorm,
            ares_tunnels,
            triggers,
            id,
            rules,
        );
        return Ok(false);
    }
    if infantry
        && !infantry_destination_inputs_available(
            &substrate.entities,
            &substrate.voxel_anims,
            &*interner,
            terrain_objects,
            session,
            houses,
            resolved_terrain.as_ref(),
            overlays,
            id,
            actor
                .navigation
                .nav_com()
                .unwrap_or_else(|| crate::sim::components::NavTargetRef::cell(target.0, target.1)),
            rules,
            registry,
        )
    {
        return Err("Teleport Infantry resolution requires available class inputs".into());
    }
    // Dependency availability belongs to the destination transaction.
    // A direct call also refuses missing map inputs before its first write.
    if resolved_terrain.as_ref().is_none() {
        return Err("Teleport resolution requires map cells".into());
    }
    let resolution = (|| -> Result<Option<DriveCoord>, String> {
        crate::sim::world::Simulation::object_raw_receiver_at(
            &mut *substrate,
            path_grid_slot,
            resolved_terrain,
            id,
            previous,
            false,
            rules.ares_form(),
        );
        let terrain = resolved_terrain.as_ref().unwrap();
        let cells = NativeCellQuery::canonical(terrain);
        let cell = cells.lookup_world(requested.x, requested.y);
        // Original718C23: strict signed comparison, independently of
        // OnBridge. The structural gate precedes the ground query.
        // Original717EC0 startup establishes B0EC38=104.
        let deck = cells.flags(cell) & 0x100 != 0
            && physical.z
                > super::ground_pose::query_ground_height(&cells, requested)?
                    .wrapping_add(3 * crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS);
        // 0x00718C7A..0x00718C80: every class but Infantry takes the Unit
        // arm; the latched one returned above.
        if !infantry {
            return teleport_unit_marked(
                playfield_bounds,
                playfield_size_height,
                object_placement_scope_depth,
                &mut *substrate,
                &*interner,
                terrain_objects,
                session,
                debug_tools,
                fog,
                alliances,
                teams,
                houses,
                zone_grid,
                path_grid_slot,
                resolved_terrain,
                overlays,
                ares_firestorm,
                id,
                requested,
                deck,
                marked,
                rules,
            );
        }
        // Original718C90 Ready ->718C9F Commence follows the release and
        // deck lookup, before effective-mission reads/Cell481180. Use the
        // existing Mission authority; a queued Attack can become current
        // here after51AA40's earlier current-mission Stop decision.
        if mission_ready_to_commence(
            &substrate.occupancy,
            &substrate.entities,
            &substrate.miners,
            &*interner,
            houses,
            resolved_terrain.as_ref(),
            session.binary_frame(),
            id,
            rules,
        ) {
            substrate
                .mission_commence_exact(id, session.binary_frame())
                .map_err(|error| format!("Teleport resolver Commence: {error}"))?;
        }
        // 718CA0..718DE3: Enter/Eaten/Capture/Patrol permit preferred
        // placement into their live object target. Pure Cell NavCom
        // has no RTTI receiver and keeps priority0. Original executed
        // object controls: infantry_teleport_destination transport_rows.
        let priority = substrate
            .entities
            .get_with_hot(id)
            .is_some_and(|(actor, hot)| {
                if !matches!(
                    hot.mission().effective().known(),
                    Some(
                        crate::sim::mission::MissionType::Enter
                            | crate::sim::mission::MissionType::Eaten
                            | crate::sim::mission::MissionType::Capture
                            | crate::sim::mission::MissionType::Patrol
                    )
                ) {
                    return false;
                }
                let Some(reference) = actor.navigation.nav_com() else {
                    return false;
                };
                let target_id = match reference {
                    crate::sim::components::NavTargetRef::Object { id } => id,
                    crate::sim::components::NavTargetRef::Cell { .. } => return false,
                };
                let Some(target) = substrate.entities.get(target_id) else {
                    return false;
                };
                let cell = ((requested.x / 256) as u16, (requested.y / 256) as u16);
                match target.category() {
                    EntityCategory::Unit | EntityCategory::Aircraft => {
                        (target.position.rx(), target.position.ry()) == cell
                    }
                    EntityCategory::Structure => {
                        substrate.occupancy.first_building_on_layer(
                            cell.0,
                            cell.1,
                            MovementLayer::Ground,
                        ) == Some(target_id)
                    }
                    EntityCategory::Infantry => false,
                }
            });
        let resolved = teleport_place_infantry(
            &substrate.occupancy,
            &substrate.raw_cell_occupation,
            &substrate.entities,
            &*interner,
            &mut *rng,
            resolved_terrain.as_ref(),
            cell,
            requested,
            priority,
            deck,
            rules,
        )?;
        substrate
            .entities
            .get_mut(id)
            .unwrap()
            .locomotor
            .as_mut()
            .unwrap()
            .teleport_runtime_mut()
            .unwrap()
            .store_resolved_option(resolved);
        let point = resolved.unwrap_or(DriveCoord { x: 0, y: 0, z: 0 });
        let cell = NativeCellQuery::canonical(resolved_terrain.as_ref().unwrap())
            .lookup_world(point.x, point.y);
        let answer = crate::sim::world::entry_reads(
            playfield_bounds,
            object_placement_scope_depth,
            &substrate.occupancy,
            &substrate.raw_cell_occupation,
            &substrate.entities,
            &substrate.slave_managers,
            &*interner,
            terrain_objects,
            session,
            debug_tools,
            fog,
            alliances,
            teams,
            houses,
            resolved_terrain.as_ref(),
            overlays,
            ares_firestorm,
            rules,
        )
        .infantry_can_enter(
            id,
            cell,
            InfantryEntryArgs {
                direction: -1,
                height: -1,
                previous_cell: None,
            },
        )?;
        let resolved = if answer.is_nonzero() { None } else { resolved };
        if resolved.is_some() {
            return Ok(resolved);
        }
        teleport_infantry_object_fallback(
            playfield_bounds,
            playfield_size_height,
            &substrate.occupancy,
            &substrate.raw_cell_occupation,
            &substrate.entities,
            &substrate.voxel_anims,
            &*interner,
            terrain_objects,
            &mut *rng,
            zone_grid,
            path_grid_slot.as_deref(),
            resolved_terrain.as_ref(),
            overlays,
            session.binary_frame(),
            id,
            priority,
            deck,
            rules,
        )
    })();
    let resolved = resolution.unwrap_or_else(|error| {
        // A missing retained input is not a native admission code.
        // It must nevertheless leave the raw receiver consistent
        // and let Foot finish its ordinary refused-request tail.
        log::debug!("Teleport resolution {id} refused: {error}");
        None
    });
    substrate
        .entities
        .get_mut(id)
        .unwrap()
        .locomotor
        .as_mut()
        .unwrap()
        .teleport_runtime_mut()
        .unwrap()
        .store_resolved_option(resolved);
    let Some(resolved) = resolved else {
        // Original719286..7192AE restores the physical raw receiver
        // before returning false;7181F9 then calls the class NULL arm.
        crate::sim::world::Simulation::object_raw_receiver_at(
            &mut *substrate,
            path_grid_slot,
            resolved_terrain,
            id,
            physical,
            true,
            rules.ares_form(),
        );
        assign_null_destination(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            interner,
            terrain_objects,
            session,
            debug_tools,
            rng,
            fog,
            alliances,
            lifecycle_test_events,
            sounds,
            teams,
            houses,
            zone_grid,
            path_grid_slot,
            resolved_terrain,
            shared_cell_dummy,
            overlays,
            ares_firestorm,
            ares_tunnels,
            triggers,
            id,
            rules,
        );
        return Ok(false);
    };
    // 0x00719270..0x00719276: the tail PUTs at Marked; Move_To arms it
    // (0x007181DB).
    crate::sim::world::Simulation::object_raw_receiver_at(
        &mut *substrate,
        path_grid_slot,
        resolved_terrain,
        id,
        resolved,
        true,
        rules.ares_form(),
    );
    // Phobos per-type chrono settings; stock uses `[General]`.
    let chrono = substrate
        .entities
        .get(id)
        .and_then(|entity| interner.object_type(entity.type_ref(), rules))
        .map(|object| ChronoDelay::for_object(object, rules))
        .unwrap_or_else(|| ChronoDelay::general(&rules.general));
    let (entity, status) = substrate.entities.get_mut_with_status(id).unwrap();
    let on_bridge = status.on_bridge();
    Ok(arm_teleport(
        entity,
        on_bridge,
        resolved,
        resolved_terrain.as_ref(),
        chrono,
        is_harvester,
    ))
}

/// `TeleportLocomotionClass::Move_To @ 0x00718100`, reached by the
/// Unit/Infantry Foot tail, with its ResolveDestination (`0x00718B70`). Both
/// arms REMOVE at Marked (`+0x28`, or at the Location without one) first and
/// PUT at the new Marked last, on the canonical raw receiver; Marked survives
/// Stop and is released before the next selection. An Infantry Cell request
/// resolves through 718B70 -> 481180 -> 51BF90, a Unit's through its own
/// Can_Enter_Cell and Find_Nearby_Passable_Cell
/// ([`teleport_unit_marked`]). Original controls live in
/// infantry_scatter_destination --teleport-cell and
/// tools/spatial_oracle/cmin_dock (`assign_destination`).
///
/// Not ported: the null-request arm (`0x00718BF3..0x00718C13`, `0x00719237`).
/// Native makes a request at exactly the null coordinate Marked and refuses
/// it; VERA resolves it like any other. No caller passes it: Cell requests
/// are cell centres and no object stands at the map origin.
///
/// Object placement priority is executed separately against the original
/// transport_rows. EMP/death admission and chrono timing are separate
/// residuals; this entry does not certify them. A warped-out or warping-in
/// owner (vt+0x1D4/+0x1D8, `0x0071812E..0x0071814E`) refuses the request and
/// loses its NavCom (`0x0071820F`).
/// `CellClass::PlaceInfantryInCell @ 0x00481180` as ResolveDestination
/// calls it (`0x00718E25`, `0x00719071`). The floor is sampled at the
/// input after the selection; a failed selection returns NULL without
/// that successful tail. The input's Z is not read.
fn teleport_place_infantry(
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    rng: &mut SimRng,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    cell: crate::map::cell_index::NativeCellIdentity,
    input: DriveCoord,
    priority: bool,
    deck: bool,
    rules: &crate::rules::ruleset::RuleSet,
) -> Result<Option<DriveCoord>, String> {
    use crate::sim::movement::locomotor::MovementLayer;

    let terrain = resolved_terrain.ok_or("Teleport placement requires map cells")?;
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    let Some(slot) = super::bump_crush::place_infantry_in_native_cell(
        raw_occupation,
        crate::sim::occupancy::RawCellKey::from_native(terrain, cell),
        if deck {
            MovementLayer::Bridge
        } else {
            MovementLayer::Ground
        },
        input,
        priority,
        super::bump_crush::GroundGate::Live {
            occupancy,
            entities,
            rules,
            interner,
        },
        &mut *rng,
    ) else {
        return Ok(None);
    };
    let floor = super::ground_pose::query_ground_height(&cells, input)?;
    Ok(Some(super::walk_head::selected_head(
        input, slot, floor, deck,
    )))
}

/// `TeleportLocomotionClass::Move_To @ 0x00718100`, reached by the
/// Unit/Infantry Foot tail, with its ResolveDestination (`0x00718B70`). Both
/// arms REMOVE at Marked (`+0x28`, or at the Location without one) first and
/// PUT at the new Marked last, on the canonical raw receiver; Marked survives
/// Stop and is released before the next selection. An Infantry Cell request
/// resolves through 718B70 -> 481180 -> 51BF90, a Unit's through its own
/// Can_Enter_Cell and Find_Nearby_Passable_Cell
/// ([`teleport_unit_marked`]). Original controls live in
/// infantry_scatter_destination --teleport-cell and
/// tools/spatial_oracle/cmin_dock (`assign_destination`).
///
/// Not ported: the null-request arm (`0x00718BF3..0x00718C13`, `0x00719237`).
/// Native makes a request at exactly the null coordinate Marked and refuses
/// it; VERA resolves it like any other. No caller passes it: Cell requests
/// are cell centres and no object stands at the map origin.
///
/// Object placement priority is executed separately against the original
/// transport_rows. EMP/death admission and chrono timing are separate
/// residuals; this entry does not certify them. A warped-out or warping-in
/// owner (vt+0x1D4/+0x1D8, `0x0071812E..0x0071814E`) refuses the request and
/// loses its NavCom (`0x0071820F`).
/// ResolveDestination's Infantry fallback (`0x00718ECB..0x00719088`), run
/// with Marked null: the placement refused, or Can_Enter_Cell did
/// (`0x00718E95`). A NavCom that is an Object (`+0x14 & 2`) gets
/// Find_Nearby_Passable_Cell (`0x0071900D`) from the cell of its own
/// vt+0x4C, with a null requester; a Cell NavCom, or none, stays refused.
/// The search takes the type's raw SpeedType (`+0x67C`) and MovementZone
/// (`+0x5B4`), the `GetZoneID` of the Foot's own vt+0x4C cell on its
/// ShouldBeOnBridge (`0x00718FE7`), the seed Cell's bridge bit, one cell,
/// the height gate and no preferred cell. A cell other than (0, 0) places
/// the infantry at that Cell's centre (vt+0x48) with the first placement's
/// priority and deck byte (`0x00719071`); no Can_Enter_Cell judges it.
/// Reach: a Chrono Legionnaire following a friendly vehicle past
/// GuardModeStray (Mission_AreaGuard `0x004D6AA0`) or sent to an object
/// by a team script. No RNG draw of its own beyond the placement's.
fn teleport_infantry_object_fallback(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    rng: &mut SimRng,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    id: u64,
    priority: bool,
    deck: bool,
    rules: &crate::rules::ruleset::RuleSet,
) -> Result<Option<DriveCoord>, String> {
    use crate::map::resolved_terrain::NativeCellQuery;
    use crate::sim::components::NavTargetRef;
    use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint, PassabilityArgs};

    let actor = entities
        .get(id)
        .ok_or("Teleport resolution lost its owner")?;
    let Some(target @ NavTargetRef::Object { .. }) = actor.navigation.nav_com() else {
        return Ok(None);
    };
    let object = interner
        .object_type(actor.type_ref(), rules)
        .ok_or("Teleport resolution requires its type")?;
    let (speed_type, movement_zone) = (object.speed_type, object.movement_zone);
    let seed = navigation_target_coordinate(
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        resolved_terrain,
        target,
        None,
        rules,
    )?;
    let seed = ((seed.x / 256) as i16, (seed.y / 256) as i16);
    let source = foot_navigation_coordinate(entities, resolved_terrain, id)?;
    let on_bridge = foot_should_be_on_bridge(entities, resolved_terrain, id)?;
    let terrain = resolved_terrain.ok_or("Teleport resolution requires map cells")?;
    let bridge_aware_zone = {
        let cells = NativeCellQuery::canonical(terrain);
        cells.flags(cells.lookup(seed)) & 0x100 != 0
    };
    let required_zone_id = zone_grid
        .ok_or("Teleport resolution requires zone topology")?
        .get_zone_id_native(
            terrain,
            (((source.x / 256) as u16), ((source.y / 256) as u16)),
            movement_zone,
            on_bridge,
        );
    let Some(found) = nearby_passable_cell(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        raw_occupation,
        entities,
        terrain_objects,
        zone_grid,
        path_grid,
        resolved_terrain,
        overlays,
        binary_frame,
        (i32::from(seed.0), i32::from(seed.1)),
        NearbyArgs {
            check_height: true,
            ..NearbyArgs::plain(
                PassabilityArgs {
                    speed_type,
                    required_zone_id,
                    movement_zone,
                    bridge_aware_zone,
                },
                NearbyFootprint::SINGLE,
            )
        },
    )
    .filter(|cell| *cell != (0, 0)) else {
        return Ok(None);
    };
    let terrain = resolved_terrain.ok_or("Teleport resolution requires map cells")?;
    let cells = NativeCellQuery::canonical(terrain);
    let cell = cells.lookup((found.0 as i16, found.1 as i16));
    let [x, y] = crate::sim::cell_kernel::native_cell_own_xy(cell, &cells);
    teleport_place_infantry(
        occupancy,
        raw_occupation,
        entities,
        interner,
        rng,
        resolved_terrain,
        cell,
        DriveCoord { x, y, z: 0 },
        priority,
        deck,
        rules,
    )
}

/// `TeleportLocomotionClass::Move_To @ 0x00718100`, reached by the
/// Unit/Infantry Foot tail, with its ResolveDestination (`0x00718B70`). Both
/// arms REMOVE at Marked (`+0x28`, or at the Location without one) first and
/// PUT at the new Marked last, on the canonical raw receiver; Marked survives
/// Stop and is released before the next selection. An Infantry Cell request
/// resolves through 718B70 -> 481180 -> 51BF90, a Unit's through its own
/// Can_Enter_Cell and Find_Nearby_Passable_Cell
/// ([`teleport_unit_marked`]). Original controls live in
/// infantry_scatter_destination --teleport-cell and
/// tools/spatial_oracle/cmin_dock (`assign_destination`).
///
/// Not ported: the null-request arm (`0x00718BF3..0x00718C13`, `0x00719237`).
/// Native makes a request at exactly the null coordinate Marked and refuses
/// it; VERA resolves it like any other. No caller passes it: Cell requests
/// are cell centres and no object stands at the map origin.
///
/// Object placement priority is executed separately against the original
/// transport_rows. EMP/death admission and chrono timing are separate
/// residuals; this entry does not certify them. A warped-out or warping-in
/// owner (vt+0x1D4/+0x1D8, `0x0071812E..0x0071814E`) refuses the request and
/// loses its NavCom (`0x0071820F`).
/// ResolveDestination's Unit arm (`0x007190A8..0x00719235`), after the
/// shared REMOVE and deck byte; `marked` is Marked (`+0x28`) as the
/// request found it. Unless the request lies in the null cell (0, 0)
/// (`0x007190B6..0x007190F7`), the Unit's own
/// `Can_Enter_Cell(cell, -1, -1, NULL, 1)` (`0x0071911D`) judges its cell;
/// a nonzero answer searches Find_Nearby_Passable_Cell (`0x00719185`)
/// from it in NearbyLocation's shape, but with the type's raw SpeedType
/// (`+0x67C`), its MovementZone (`+0x5B4`) and the cell's `GetZoneID` on
/// the deck byte (`0x00719137`). A cell other than (0, 0) becomes Marked
/// (`0x007191AF..0x0071922F`): REMOVE at Marked as it stands (the null
/// coordinate's cell without one), Marked = the cell's own centre with Z
/// on its ground (`0x00578080`), PUT. Otherwise Marked keeps what it
/// held, which the tail PUTs and Move_To arms (`0x00719249..0x0071927F`):
/// a mover that has one warps back to it. Without one, Move_To takes the
/// class NULL arm (`0x007181F9`) and the order is dropped; a `Teleporter=`
/// Unit's NULL arm also installs a stopped Drive. Aircraft take this arm
/// too (`0x00718C7D` tests only for Infantry). No RNG draw, timer write
/// or detach.
///
/// Residual: without a Marked, the REMOVE at the null coordinate goes
/// `0x00744210` -> `0x00565730`, which on a retail map, where (0, 0) is
/// not allocated, clears the shared Dummy's occupation bit and sets the
/// Dummy's cell (`0x00ABDC74`) to (0, 0). VERA clears cell (0, 0)'s raw
/// entry and leaves the Dummy's cell as it was. Trigger: a mover's first
/// Teleport Move_To to a cell (each Chrono Miner's first warp, a chrono
/// reinforcement). Neither place holds the bit, so only the Dummy's cell
/// differs, which only the caller of a later off-map lookup could read.
fn teleport_unit_marked(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    fog: &FogState,
    alliances: &HouseAlliances,
    teams: &dyn TeamRoster,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    id: u64,
    requested: DriveCoord,
    deck: bool,
    marked: Option<DriveCoord>,
    rules: &crate::rules::ruleset::RuleSet,
) -> Result<Option<DriveCoord>, String> {
    use crate::map::resolved_terrain::NativeCellQuery;
    use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint, PassabilityArgs};
    use crate::sim::movement::infantry_entry::{EntryQueryMode, InfantryEntryArgs};

    // 0x007190B6..0x007190E1: each axis toward zero, as CellStruct words.
    let mut cell = ((requested.x / 256) as i16, (requested.y / 256) as i16);
    if cell != (0, 0) {
        let code = crate::sim::world::entry_reads(
            playfield_bounds,
            object_placement_scope_depth,
            &substrate.occupancy,
            &substrate.raw_cell_occupation,
            &substrate.entities,
            &substrate.slave_managers,
            interner,
            terrain_objects,
            session,
            debug_tools,
            fog,
            alliances,
            teams,
            houses,
            resolved_terrain.as_ref(),
            overlays,
            ares_firestorm,
            rules,
        )
        .mover_can_enter(
            id,
            cell,
            InfantryEntryArgs {
                direction: -1,
                height: -1,
                previous_cell: None,
            },
            EntryQueryMode::CheckLocomotor,
        )?;
        if code != 0 {
            let object = substrate
                .entities
                .get(id)
                .and_then(|actor| interner.object_type(actor.type_ref(), rules))
                .ok_or("Teleport Unit resolution requires its type")?;
            let (speed_type, movement_zone) = (object.speed_type, object.movement_zone);
            let zone = zone_grid
                .zip(resolved_terrain.as_ref())
                .and_then(|(zones, terrain)| {
                    zones.get_zone_id_native(
                        terrain,
                        (cell.0 as u16, cell.1 as u16),
                        movement_zone,
                        deck,
                    )
                });
            cell = nearby_passable_cell(
                playfield_bounds,
                playfield_size_height,
                &substrate.occupancy,
                &substrate.raw_cell_occupation,
                &substrate.entities,
                terrain_objects,
                zone_grid,
                path_grid_slot.as_deref(),
                resolved_terrain.as_ref(),
                overlays,
                session.binary_frame(),
                (i32::from(cell.0), i32::from(cell.1)),
                NearbyArgs::plain(
                    PassabilityArgs {
                        speed_type,
                        required_zone_id: zone,
                        movement_zone,
                        bridge_aware_zone: deck,
                    },
                    NearbyFootprint::SINGLE,
                ),
            )
            .map_or((0, 0), |(x, y)| (x as i16, y as i16));
        }
    }
    // 0x00719190..0x007191A9
    if cell == (0, 0) {
        return Ok(marked);
    }
    crate::sim::world::Simulation::object_raw_receiver_at(
        &mut *substrate,
        path_grid_slot,
        resolved_terrain,
        id,
        marked.unwrap_or(super::foot_coordinate::NULL_COORD),
        false,
        rules.ares_form(),
    );
    let cells = NativeCellQuery::canonical(
        resolved_terrain
            .as_ref()
            .ok_or("Teleport resolution requires map cells")?,
    );
    // 0x007191BB..0x0071921E: the cell's own coordinate (vt+0x48) back to
    // its cell, toward zero, then that cell's centre.
    let [x, y] = crate::sim::cell_kernel::native_cell_own_xy(cells.lookup(cell), &cells);
    let own_cell = ((x / 256) as i16, (y / 256) as i16);
    let mut resolved = DriveCoord::from(crate::sim::cell_kernel::cell_center(own_cell.into(), 0));
    resolved.z = super::ground_pose::query_ground_height(&cells, resolved)?;
    crate::sim::world::Simulation::object_raw_receiver_at(
        &mut *substrate,
        path_grid_slot,
        resolved_terrain,
        id,
        resolved,
        true,
        rules.ares_form(),
    );
    Ok(Some(resolved))
}

/// `TeleportLocomotionClass::Move_To @ 0x00718100`, reached by the
/// Unit/Infantry Foot tail, with its ResolveDestination (`0x00718B70`). Both
/// arms REMOVE at Marked (`+0x28`, or at the Location without one) first and
/// PUT at the new Marked last, on the canonical raw receiver; Marked survives
/// Stop and is released before the next selection. An Infantry Cell request
/// resolves through 718B70 -> 481180 -> 51BF90, a Unit's through its own
/// Can_Enter_Cell and Find_Nearby_Passable_Cell
/// ([`teleport_unit_marked`]). Original controls live in
/// infantry_scatter_destination --teleport-cell and
/// tools/spatial_oracle/cmin_dock (`assign_destination`).
///
/// Not ported: the null-request arm (`0x00718BF3..0x00718C13`, `0x00719237`).
/// Native makes a request at exactly the null coordinate Marked and refuses
/// it; VERA resolves it like any other. No caller passes it: Cell requests
/// are cell centres and no object stands at the map origin.
///
/// Object placement priority is executed separately against the original
/// transport_rows. EMP/death admission and chrono timing are separate
/// residuals; this entry does not certify them. A warped-out or warping-in
/// owner (vt+0x1D4/+0x1D8, `0x0071812E..0x0071814E`) refuses the request and
/// loses its NavCom (`0x0071820F`).
/// `TeleportLocomotionClass::Stop_Moving @ 0x00718230` on the owner's active
/// Teleport: it nulls the armed destination (+0x18..+0x20) and clears the
/// +0x30/+0x32 request bytes. The post-warp delay is the owner's (+0x271),
/// so a warping-in owner keeps it.
pub(crate) fn teleport_stop_moving(entity: &mut crate::sim::game_entity::GameEntity) {
    if let Some(runtime) = entity
        .locomotor
        .as_mut()
        .and_then(|l| l.teleport_runtime_mut())
    {
        runtime.stop();
    }
}

/// Whether the owner's Teleport Process runs this frame: Teleport is its
/// active locomotor. A Teleport stashed under a Drive piggyback runs nothing,
/// so a warp Teleport the Unit setter's Drive suspended waits for
/// End_Piggyback. The Foot's Locomotor (`+0x674`) is then the
/// `TeleportLocomotionClass` whose Process is `0x007192F0`.
pub(crate) fn teleport_process_active(entity: &crate::sim::game_entity::GameEntity) -> bool {
    entity
        .locomotor
        .as_ref()
        .is_some_and(|locomotor| locomotor.active_kind() == LocomotorKind::Teleport)
}

impl crate::sim::world::Simulation {
    /// Foot Limbo's first Limbo calls ILocomotion `+0x9C(0)` (`0x004DB324`).
    /// Teleport's (`0x0071A090`) calls the owner's vtable `+0xF4` at
    /// Head_To_Coord, which is the owner's Location (`0x0055ACA0`). For an
    /// infantryman that is what clears his sub-cell: Infantry Mark clears none
    /// (`0x0047EAFE`).
    pub(crate) fn release_teleport_occupation_before_foot_limbo(
        substrate: &mut ObjectSubstrate,
        path_grid: &Option<Arc<PathGrid>>,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
        ares: bool,
    ) {
        let Some(coord) = substrate
            .entities
            .get_with_status(id)
            .and_then(|(entity, status)| {
                (!status.in_limbo() && teleport_process_active(entity))
                    .then(|| super::ground_pose::position_world_coord(&entity.position))
            })
        else {
            return;
        };
        Self::object_raw_receiver_at(
            substrate,
            path_grid,
            resolved_terrain,
            id,
            coord,
            false,
            ares,
        );
    }
}

/// Process `0x00719375..0x007193C1`: an owner whose exact coordinate is
/// already the armed destination takes `vt+0x480(NULL, 1)` and Stop_Moving
/// instead of the warp (`0x007197AF`): no animation, sound or PerCell.
pub(crate) fn warp_destination_reached(
    entity: &crate::sim::game_entity::GameEntity,
    _terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> bool {
    entity
        .locomotor
        .as_ref()
        .and_then(|l| l.teleport_runtime())
        .and_then(|runtime| runtime.warp())
        .filter(|state| state.phase() == TeleportPhase::Relocate)
        .and_then(|state| state.destination_coord())
        .is_some_and(|destination| {
            super::ground_pose::position_world_coord(&entity.position) == destination
        })
}

/// Destination-cell bridge fields read during parallel Teleport planning.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TeleportBridgeFields {
    on_bridge: bool,
    cell_level: u8,
    deck: Option<i16>,
}

/// One ordinary Teleport Process frame that a later ordered commit can publish
/// without calling `process_teleport` again.
#[derive(Debug, Clone)]
pub(crate) enum TeleportStepPlan {
    /// `0x007197AF`: already at the destination, so clear request and warp,
    /// then run the NULL destination assign in the wrapper.
    Reached,
    /// `0x0071962D..0x007196B8`: instant relocation to the armed destination.
    Relocate {
        destination: DriveCoord,
        bridge: Option<TeleportBridgeFields>,
        start_frame: i32,
        duration: i32,
    },
    /// Expired ordinary ChronoDelay whose attack target slot is empty: the
    /// ordered commit runs `teleport_timer_check`, which clears the warp and
    /// then runs the passive scan or idle callback.
    ExpireReacquire,
    /// Active Chronosphere warp State 0: enter warp-out and start the
    /// pre-delay timer before entering State 1.
    ChronoStart { pre_delay: i32 },
    /// Active Chronosphere warp State 0 with a pending reinforcement state:
    /// transfer the pending state to the warp.
    ChronoPending { next_state: u8 },
    /// Active Chronosphere warp waiting on a timer that has not expired.
    ChronoWait,
    /// Active Chronosphere warp timer expiry with no empty attack target: clear
    /// WarpingIn and advance to the next state (state 0 stays 0).
    ChronoAdvance { next_state: u8 },
    /// Active Chronosphere warp timer expiry with an empty attack target: the
    /// ordered commit runs `teleport_timer_check`, which clears WarpingIn and
    /// runs the passive scan or idle callback before advancing the state.
    ChronoExpireReacquire,
    /// Active Chronosphere warp State 7 on a Unit whose NULL destination
    /// assignment is a no-op, or stops moving a deployed Unit through
    /// `Set_Destination`'s deployment refusal (`clear_destination`): latch
    /// Phobos' post-warp freeze, drop the archive target and end the warp
    /// runtime.
    ChronoFinish {
        post_delay: i32,
        clear_destination: bool,
    },
}

/// Pure classifier for an active Chronosphere warp's side-effect-free states:
/// State 0's start and pending-state transfer, states 0/1/6 while their
/// timer still runs, and State 7 finishing a Unit whose NULL destination
/// assignment is a no-op (or an Infantry whose NULL destination setter
/// refuses mid-deploy). Heavy warp states keep the serial wrapper.
pub(crate) fn plan_active_chrono_warp_step(
    entry: crate::sim::world::EntryReadContext<'_>,
    id: u64,
) -> Option<TeleportStepPlan> {
    if !entry.entities.is_object_alive(id) {
        return None;
    }
    let entity = entry.entities.get(id)?;
    let warp = entity.active_chrono_warp()?;
    let frame = entry.session.binary_frame() as i32;
    let empty_target = entry
        .entities
        .attack_target(id)
        .is_some_and(|target| target.target().is_none());
    if warp.state() == 0 && warp.warping_in() && warp.pending_state() == 0 {
        if !warp.timer().expired(frame) {
            return Some(TeleportStepPlan::ChronoWait);
        }
        return Some(if empty_target {
            TeleportStepPlan::ChronoExpireReacquire
        } else {
            TeleportStepPlan::ChronoAdvance { next_state: 0 }
        });
    }
    if warp.state() == 0 && warp.pending_state() != 0 {
        return Some(TeleportStepPlan::ChronoPending {
            next_state: warp.pending_state(),
        });
    }
    match warp.state() {
        0 => {
            let object = entry.interner.object_type(entity.type_ref(), entry.rules);
            let pre_delay = super::teleport_chrono::chrono_warp_out_pre_delay(entry.rules, object);
            Some(TeleportStepPlan::ChronoStart { pre_delay })
        }
        1 | 6 => {
            if !warp.timer().expired(frame) {
                return Some(TeleportStepPlan::ChronoWait);
            }
            Some(if empty_target {
                TeleportStepPlan::ChronoExpireReacquire
            } else {
                TeleportStepPlan::ChronoAdvance {
                    next_state: warp.state() + 1,
                }
            })
        }
        7 => {
            let object = entry.interner.object_type(entity.type_ref(), entry.rules);
            let (null_destination_noop, clear_destination) = match entity.category() {
                crate::map::entities::EntityCategory::Unit => {
                    let has_nav = entity.navigation.nav_com().is_some();
                    let force_reassign = entity.seldom.setter_force_reassign.is_raised();
                    if !has_nav && !force_reassign {
                        (true, false)
                    } else if super::track_path::unit_deployment_refuses_destination(entity)
                        && !super::track_path::balloon_hover_keeps_nav_com_at(
                            entry.occupancy,
                            entry.entities,
                            entry.interner,
                            entry.terrain_objects,
                            entry.terrain,
                            entry.session.binary_frame(),
                            id,
                            entry.rules,
                        )
                    {
                        (true, true)
                    } else {
                        (false, false)
                    }
                }
                crate::map::entities::EntityCategory::Infantry => (
                    super::infantry_scatter::infantry_null_destination_is_noop(
                        entry.session,
                        entry.houses,
                        entity,
                    ),
                    false,
                ),
                _ => (false, false),
            };
            if !null_destination_noop
                || !entity
                    .locomotor
                    .as_ref()
                    .is_some_and(|locomotor| locomotor.active_kind() == LocomotorKind::Teleport)
            {
                return None;
            }
            let post_delay = super::teleport_chrono::chrono_sphere_post_delay(
                object,
                entry.rules,
                warp.pending_state() != 0,
            );
            Some(TeleportStepPlan::ChronoFinish {
                post_delay,
                clear_destination,
            })
        }
        _ => None,
    }
}

/// Pure Teleport Process classifier. An ordinary Relocate warp (reached or
/// not) and an expired ChronoDelay with an empty attack target are planned;
/// active Chronosphere warps and a pending destination setter keep their
/// existing wrappers.
pub(crate) fn plan_teleport_step(
    entry: crate::sim::world::EntryReadContext<'_>,
    id: u64,
) -> Option<TeleportStepPlan> {
    if !entry.entities.is_object_alive(id) {
        return None;
    }
    let entity = entry.entities.get(id)?;
    if entity.active_chrono_warp().is_some() || entity.chrono_warp().is_some() {
        return None;
    }
    let warp = entity.locomotor.as_ref()?.teleport_runtime()?.warp()?;
    if warp.phase() == TeleportPhase::ChronoDelay {
        if !warp
            .delay_timer()
            .expired(entry.session.binary_frame() as i32)
        {
            return None;
        }
        if entity.navigation.destination_setter_owed() {
            return None;
        }
        if !entry
            .entities
            .attack_target(id)
            .is_some_and(|tar_com| tar_com.target().is_none())
        {
            return None;
        }
        return Some(TeleportStepPlan::ExpireReacquire);
    }
    if warp.phase() != TeleportPhase::Relocate {
        return None;
    }
    if warp_destination_reached(entity, entry.terrain) {
        return Some(TeleportStepPlan::Reached);
    }
    let destination = warp.destination_coord()?;
    let bridge = entry.terrain.map(|terrain| {
        let cell = terrain
            .native_cell_identity(((destination.x / 256) as i16, (destination.y / 256) as i16));
        TeleportBridgeFields {
            on_bridge: terrain.native_cell_flags(cell) & 0x100 != 0,
            cell_level: terrain.native_cell_ground_fields(cell).0,
            deck: terrain.corrected_high_bridge_deck_at(cell),
        }
    });
    Some(TeleportStepPlan::Relocate {
        destination,
        bridge,
        start_frame: entry.session.binary_frame() as i32,
        duration: warp.delay_timer().duration(),
    })
}

/// Validate a planned Teleport frame against the live ordered state before the
/// wrapper runs its first side effect.
pub(crate) fn teleport_plan_matches(
    entry: crate::sim::world::EntryReadContext<'_>,
    id: u64,
    plan: &TeleportStepPlan,
) -> bool {
    let Some(current) =
        plan_active_chrono_warp_step(entry, id).or_else(|| plan_teleport_step(entry, id))
    else {
        return false;
    };
    match (current, plan) {
        (TeleportStepPlan::Reached, TeleportStepPlan::Reached) => true,
        (TeleportStepPlan::ExpireReacquire, TeleportStepPlan::ExpireReacquire) => true,
        (
            TeleportStepPlan::ChronoStart {
                pre_delay: current_pre_delay,
            },
            TeleportStepPlan::ChronoStart { pre_delay },
        ) => current_pre_delay == *pre_delay,
        (
            TeleportStepPlan::ChronoPending {
                next_state: current_next,
            },
            TeleportStepPlan::ChronoPending { next_state },
        ) => current_next == *next_state,
        (TeleportStepPlan::ChronoWait, TeleportStepPlan::ChronoWait) => true,
        (TeleportStepPlan::ChronoExpireReacquire, TeleportStepPlan::ChronoExpireReacquire) => true,
        (
            TeleportStepPlan::ChronoAdvance {
                next_state: current_next,
            },
            TeleportStepPlan::ChronoAdvance { next_state },
        ) => current_next == *next_state,
        (
            TeleportStepPlan::ChronoFinish {
                post_delay: current_post_delay,
                clear_destination: current_clear_destination,
            },
            TeleportStepPlan::ChronoFinish {
                post_delay,
                clear_destination,
            },
        ) => current_post_delay == *post_delay && current_clear_destination == *clear_destination,
        (
            TeleportStepPlan::Relocate {
                destination: current_destination,
                bridge: current_bridge,
                start_frame: current_frame,
                duration: current_duration,
            },
            TeleportStepPlan::Relocate {
                destination,
                bridge,
                start_frame,
                duration,
            },
        ) => {
            current_destination == *destination
                && current_bridge == *bridge
                && current_frame == *start_frame
                && current_duration == *duration
        }
        _ => false,
    }
}

/// Commit the relocation fields with the same order as `process_teleport`'s
/// `Relocate` arm (0x0071962D..0x007196B8).
pub(crate) fn commit_planned_teleport_relocation(
    entities: &mut EntityStore,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    destination: DriveCoord,
    bridge: Option<TeleportBridgeFields>,
    start_frame: i32,
    duration: i32,
) -> bool {
    let Some((entity, status)) = entities.get_mut_with_status(id) else {
        return false;
    };
    let Some(mut teleport) = entity
        .locomotor
        .as_mut()
        .and_then(|locomotor| locomotor.teleport_runtime_mut())
        .and_then(|runtime| runtime.take_warp())
    else {
        return false;
    };
    teleport.start_delay(start_frame, duration);
    entity.position.put_world_xy([destination.x, destination.y]);
    if let Some(bridge) = bridge {
        status.on_bridge_mut().store(bridge.on_bridge);
        entity
            .position
            .store_cell_level_on_deck(bridge.cell_level, bridge.on_bridge, bridge.deck);
    }
    let on_bridge = status.on_bridge();
    entity.position.set_height(on_bridge, 0, terrain, None);
    if let Some(locomotor) = entity.locomotor.as_mut() {
        locomotor.store_ground_layer(on_bridge);
    }
    let Some(runtime) = entity
        .locomotor
        .as_mut()
        .and_then(|locomotor| locomotor.teleport_runtime_mut())
    else {
        return false;
    };
    if duration == 0 {
        runtime.clear_warp();
    } else {
        teleport.enter_chrono_delay();
        runtime.install_warp(teleport);
    }
    true
}

/// `process_teleport`'s reached arm at `0x007197BD`: retire the request and
/// clear the armed warp before the wrapper's NULL destination assign.
pub(crate) fn clear_planned_teleport_reached(entities: &mut EntityStore, id: u64) {
    if let Some(runtime) = entities
        .get_mut(id)
        .and_then(|entity| entity.locomotor.as_mut())
        .and_then(|locomotor| locomotor.teleport_runtime_mut())
    {
        runtime.clear_requested();
        runtime.clear_warp();
    }
}

/// A ChronoDelay frame whose timer has not run out. The active Teleport
/// wrapper only runs `complete_pending_order`/`apply_call_follow_ups` (both
/// no-ops when nothing is owed), `process_teleport` (a read of the phase) and
/// `teleport_timer_check` (a read of the running timer), so the whole Process
/// leaves every component untouched.
pub(crate) fn teleport_chrono_delay_wait(
    entry: crate::sim::world::EntryReadContext<'_>,
    id: u64,
) -> bool {
    if !entry.entities.is_object_alive(id) {
        return false;
    }
    let Some(entity) = entry.entities.get(id) else {
        return false;
    };
    if entity.active_chrono_warp().is_some() || entity.chrono_warp().is_some() {
        return false;
    }
    let Some(warp) = entity
        .locomotor
        .as_ref()
        .and_then(|locomotor| locomotor.teleport_runtime())
        .and_then(|runtime| runtime.warp())
    else {
        return false;
    };
    warp.phase() == TeleportPhase::ChronoDelay
        && !warp
            .delay_timer()
            .expired(entry.session.binary_frame() as i32)
}

/// An expired ordinary ChronoDelay frame whose Process only clears the
/// Teleport runtime's warp. A pending destination setter stays for the serial
/// wrapper; an empty attack target is planned as
/// [`TeleportStepPlan::ExpireReacquire`].
pub(crate) fn teleport_chrono_delay_expiry_clears_warp_only(
    entry: crate::sim::world::EntryReadContext<'_>,
    id: u64,
) -> bool {
    if !entry.entities.is_object_alive(id) {
        return false;
    }
    let Some(entity) = entry.entities.get(id) else {
        return false;
    };
    if entity.active_chrono_warp().is_some() || entity.chrono_warp().is_some() {
        return false;
    }
    let Some(warp) = entity
        .locomotor
        .as_ref()
        .and_then(|locomotor| locomotor.teleport_runtime())
        .and_then(|runtime| runtime.warp())
    else {
        return false;
    };
    if warp.phase() != TeleportPhase::ChronoDelay
        || !warp
            .delay_timer()
            .expired(entry.session.binary_frame() as i32)
    {
        return false;
    }
    if entity.navigation.destination_setter_owed() {
        return false;
    }
    if entry
        .entities
        .attack_target(id)
        .is_some_and(|tar_com| tar_com.target().is_none())
    {
        return false;
    }
    true
}

/// Arm the warp: the destination request (`0x007181DB`) and its chrono delay
/// (`compute_chrono_delay`). A harvester (the Chrono Miner) takes no delay, so
/// its Relocate finishes in one frame.
///
/// Process measures the delay's distance when the warp starts
/// (`0x00719447..0x007194AC`): the owner's GetCoords less the destination, as
/// `(dx² + dz²) + dy²` through `Sqrt_Approx` and `Math::ftol`. VERA arms it
/// at the request, from the same coordinates while the owner stays put.
fn arm_teleport(
    entity: &mut crate::sim::game_entity::GameEntity,
    on_bridge: bool,
    destination: DriveCoord,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    chrono: ChronoDelay,
    is_harvester: bool,
) -> bool {
    let owner = super::ground_pose::object_get_coords(entity, on_bridge, terrain);
    let distance_leptons = crate::util::native_x87::sqrt_approx_length([
        owner.x.wrapping_sub(destination.x),
        owner.z.wrapping_sub(destination.z),
        owner.y.wrapping_sub(destination.y),
    ]);
    let chrono_ticks = if is_harvester {
        0
    } else {
        chrono.ticks(distance_leptons)
    };

    // Attach the teleport state machine — starts in Relocate (instant).
    let teleport_state = TeleportState::new(
        TeleportPhase::Relocate,
        Some(destination),
        // Duration is prepared here; native Process starts the timer on the
        // actual relocation frame, before reaching its PerCell callback.
        crate::sim::timer::CdTimer::from_raw(
            crate::sim::timer::PAUSED_START_FRAME,
            chrono_ticks as i32,
        ),
    );
    let Some(runtime) = entity
        .locomotor
        .as_mut()
        .and_then(|l| l.teleport_runtime_mut())
    else {
        return false;
    };
    runtime.arm_warp(destination, teleport_state);

    true
}

impl crate::sim::world::Simulation {
    /// The single port of `TeleportLocomotionClass::TimerCheck @ 0x00719BF0`.
    /// Native719C15 clears warp-in before the no-target scan/idle callbacks;
    /// positive Chronosphere state advances only after those callbacks.
    /// Ordinary CLEG epoch/flag controls are in infantry_teleport_destination;
    /// superweapon_oracle's chrono_process controls pin callback order with
    /// their explicitly recorded scan/acquisition/idle seams.
    ///
    pub(crate) fn teleport_timer_check(
        &mut self,
        id: u64,
        rules: &crate::rules::ruleset::RuleSet,
        ctx: &mut crate::sim::world::ObjectAiCtx<'_>,
    ) -> bool {
        let frame = self.session.binary_frame() as i32;
        let Some(entity) = self.substrate.entities.get(id) else {
            return false;
        };
        let (timer, chrono) = if let Some(warp) = entity.chrono_warp() {
            (warp.timer(), true)
        } else {
            let Some(warp) = entity
                .locomotor
                .as_ref()
                .and_then(|locomotor| locomotor.teleport_runtime())
                .and_then(|runtime| runtime.warp())
                .filter(|warp| warp.phase() == TeleportPhase::ChronoDelay)
            else {
                return false;
            };
            (warp.delay_timer(), false)
        };
        if !timer.expired(frame) {
            return false;
        }
        if let Some(entity) = self.substrate.entities.get_mut(id) {
            if chrono {
                if let Some(warp) = entity
                    .locomotor
                    .as_mut()
                    .and_then(|locomotor| locomotor.warp_teleport_mut())
                    .and_then(|runtime| runtime.chrono_mut())
                {
                    warp.set_warping_in(false);
                }
            } else if let Some(runtime) = entity
                .locomotor
                .as_mut()
                .and_then(|locomotor| locomotor.teleport_runtime_mut())
            {
                // The ordinary adapter's lifetime ends when its native
                // warp-in flag clears. Resolved +28/request stay owned.
                runtime.clear_warp();
            }
        }
        if self
            .substrate
            .entities
            .attack_target(id)
            .is_some_and(|tar_com| tar_com.target().is_none())
        {
            self.shorten_passive_scan_timer(id);
            if !crate::sim::world::passive_target_acquire(self, id, rules, ctx) {
                crate::sim::world::enter_idle_mode(
                    self,
                    id,
                    rules,
                    Some(rules.overlay_registry()),
                    &mut ctx.effects,
                );
            }
        }
        if chrono
            && let Some(warp) = self
                .substrate
                .entities
                .get_mut(id)
                .and_then(|entity| entity.locomotor.as_mut())
                .and_then(|locomotor| locomotor.warp_teleport_mut())
                .and_then(|runtime| runtime.chrono_mut())
            && warp.state() > 0
        {
            warp.set_state(warp.state() + 1);
        }
        true
    }
}

/// Teleport Process (`0x007192F0`)'s own state for one owner, which the
/// object turn admits with Teleport as its active locomotor: Relocate moves
/// the owner in one frame (`0x00719631..0x007196B2`); ChronoDelay then checks
/// its global-frame epoch until the teleport completes. Answers true for a
/// ChronoDelay warp, whose check
/// ([`crate::sim::world::Simulation::teleport_timer_check`]) the caller makes
/// next; false after a Relocate step and when the owner has no warp armed or
/// warping in.
#[must_use = "run TimerCheck when true (teleport_timer_check)"]
pub(crate) fn process_teleport(
    entities: &mut EntityStore,
    map: &WorldMap,
    binary_frame: u32,
    id: u64,
) -> bool {
    let Some(phase) = entities
        .get(id)
        .and_then(|entity| entity.locomotor.as_ref())
        .and_then(|locomotor| locomotor.teleport_runtime())
        .and_then(|runtime| runtime.warp())
        .map(|warp| warp.phase())
    else {
        return false;
    };
    if phase == TeleportPhase::ChronoDelay {
        return true;
    }
    let frame = binary_frame as i32;
    let terrain = map.resolved_terrain.as_ref();
    let reached = entities
        .get(id)
        .is_some_and(|entity| warp_destination_reached(entity, terrain));
    let Some((entity, status)) = entities.get_mut_with_status(id) else {
        return false;
    };
    // Temporarily take the same owned warp while committing Object coordinates.
    // The persistent resolver coordinate remains in the complete payload.
    let Some(mut teleport) = entity
        .locomotor
        .as_mut()
        .and_then(|locomotor| locomotor.teleport_runtime_mut())
        .and_then(|runtime| runtime.take_warp())
    else {
        return false;
    };
    let mut finished = false;

    // Track phase before processing to detect transitions.
    let phase_before = teleport.phase();

    match teleport.phase() {
        // 0x007197AF: Stop_Moving only; the caller runs the NULL assign.
        TeleportPhase::Relocate if reached => {
            finished = true;
        }
        TeleportPhase::Relocate => {
            let duration = teleport.delay_timer().duration();
            teleport.start_delay(frame, duration);
            // Instant relocation in one frame.
            let destination = teleport
                .destination_coord()
                .expect("armed Teleport has destination XYZ");
            entity.position.put_world_xy([destination.x, destination.y]);
            // Process719631..7196B2: SetCoords, resolve destination bridge,
            // then Object+1CC/5F5FA0 SetHeight(0). An old split altitude
            // must not reappear in the arrival XYZ.
            // RESIDUAL: native sets the Location through
            // FootClass::SetLocation (vt+0x1B4, 0x00719637 and again at
            // 0x00719684); the retained Process adapter applies SetHeight(0)
            // after its XY write and skips the OpenTopped rider tail. Trigger:
            // an OpenTopped Foot whose active locomotor is a Teleport taking an
            // ordinary Move_To. No retail Teleport type carries passengers. A
            // superweapon warp (0x006CC989..0x006CC999) sets the latch and runs
            // the Chronosphere states, whose SetLocation keeps the rider tail
            // (`teleport_chrono.rs`), so the only window is between that warp's
            // state 7 and its piggyback END, which the Foot AI tail normally
            // takes in the same frame. Effect: the riders stay at the
            // departure point.
            if let Some(terrain) = terrain {
                let cell = terrain.native_cell_identity((
                    (destination.x / 256) as i16,
                    (destination.y / 256) as i16,
                ));
                status
                    .on_bridge_mut()
                    .store(terrain.native_cell_flags(cell) & 0x100 != 0);
                entity.position.store_cell_level_on_deck(
                    terrain.native_cell_ground_fields(cell).0,
                    status.on_bridge(),
                    terrain.corrected_high_bridge_deck_at(cell),
                );
            }
            let on_bridge = status.on_bridge();
            entity.position.set_height(on_bridge, 0, terrain, None);
            // The path layer follows the destination's OnBridge. The cell
            // lists move through the caller's Mark pair around this
            // relocation (`0x007195D4` UP, `0x007196B8` DOWN).
            if let Some(locomotor) = entity.locomotor.as_mut() {
                locomotor.store_ground_layer(on_bridge);
            }
            // Harvester instant-warp: when chrono delay is 0, finish in one
            // frame (cleanup runs at end of this frame) — no post-warp lock.
            if teleport.delay_timer().duration() == 0 {
                finished = true;
            } else {
                teleport.enter_chrono_delay();
            }
        }
        TeleportPhase::ChronoDelay => unreachable!("delay handled by the shared TimerCheck"),
    }

    let Some(runtime) = entity
        .locomotor
        .as_mut()
        .and_then(|locomotor| locomotor.teleport_runtime_mut())
    else {
        return false;
    };
    if phase_before == TeleportPhase::Relocate && reached {
        // 0x007197BD: Stop_Moving retires the request of a warp already on
        // its destination. A relocation's Stop (`0x00719725`) follows the
        // arrival Per_Cell_Process, so the object turn makes it
        // ([`super::locomotor::LocomotorState::teleport_process_stop`]).
        runtime.clear_requested();
    }
    if finished {
        runtime.clear_warp();
    } else {
        runtime.install_warp(teleport);
    }
    false
}

#[cfg(all(test, tests_sim_movement))]
#[path = "teleport_cell_destination_tests.rs"]
mod cell_destination_tests;

#[cfg(all(test, tests_sim_movement))]
mod tests {
    use super::*;
    use crate::sim::game_entity::GameEntityFixtures;

    use crate::rules::locomotor_type::LocomotorKind;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::movement::locomotor::LocomotorState;

    /// An owner whose active locomotor is Teleport.
    fn teleport_owner(id: u64, name: &str, rx: u16, ry: u16) -> GameEntity {
        let mut entity = GameEntity::test_default(id, name, "Americans", rx, ry);
        entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Teleport));
        entity
    }

    fn default_rules() -> GeneralRules {
        GeneralRules::default()
    }

    #[test]
    fn phobos_extra_warp_in_delay_freezes_then_releases() {
        let rules = crate::rules::ruleset::RuleSet::from_ini(
            &crate::rules::ini_parser::IniFile::from_str("[General]\nPhobos=yes\n"),
        )
        .unwrap();
        let mut sim = crate::sim::world::Simulation::new();
        let mut actor = teleport_owner(1, "CLEG", 5, 5);
        actor.seldom.warp_in_extra_delay.keep_until(2);
        sim.substrate.entities.insert(actor);
        let mut ctx = crate::sim::world::ObjectAiCtx::default();
        let mut changed = false;
        // `LastWarpInDelay` freezes the frame whose AI runs before its tail
        // takes the count, so two frames hold and the third resumes.
        assert!(sim.temporal_ai_prologue(1, &rules, &mut ctx, &mut changed));
        assert_eq!(
            sim.substrate
                .entities
                .get(1)
                .unwrap()
                .seldom
                .warp_in_extra_delay
                .get(),
            1
        );
        // A second latch never shortens the delay the first one left running,
        // so three more frames hold before the object resumes.
        sim.substrate
            .entities
            .get_mut(1)
            .unwrap()
            .seldom
            .warp_in_extra_delay
            .keep_until(3);
        assert!(sim.temporal_ai_prologue(1, &rules, &mut ctx, &mut changed));
        assert!(sim.temporal_ai_prologue(1, &rules, &mut ctx, &mut changed));
        assert!(sim.temporal_ai_prologue(1, &rules, &mut ctx, &mut changed));
        assert!(!sim.temporal_ai_prologue(1, &rules, &mut ctx, &mut changed));
        assert_eq!(
            sim.substrate
                .entities
                .get(1)
                .unwrap()
                .seldom
                .warp_in_extra_delay
                .get(),
            0
        );
    }

    #[test]
    fn phobos_type_chrono_keys_override_general() {
        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[General]\n\
                 Phobos=yes\n\
                 ChronoTrigger=yes\n\
                 ChronoDistanceFactor=48\n\
                 ChronoMinimumDelay=16\n\
                 ChronoRangeMinimum=8\n\
                 ChronoSpherePreDelay=25\n\
                 ChronoSphereDelay=7\n\
                 [InfantryTypes]\n0=CLEG\n\
                 [CLEG]\nStrength=100\n\
                 ChronoTrigger=no\n\
                 ChronoDistanceFactor=10\n\
                 ChronoMinimumDelay=4\n\
                 ChronoRangeMinimum=2\n\
                 ChronoSpherePreDelay=12\n\
                 ChronoSphereDelay=3\n",
            ))
            .unwrap();
        assert!(rules.phobos());
        assert_eq!(rules.general.phobos_chrono_sphere_pre_delay, 25);
        assert_eq!(rules.general.phobos_chrono_sphere_delay, 7);
        let object = rules.object("CLEG").expect("CLEG");
        assert_eq!(object.chrono_sphere_pre_delay(&rules), 12);
        assert_eq!(object.chrono_sphere_delay(&rules), 3);
        assert!(!object.chrono_trigger(&rules));
        assert_eq!(object.chrono_distance_factor(&rules), 10);
        assert_eq!(object.chrono_minimum_delay(&rules), 4);
        assert_eq!(object.chrono_range_minimum(&rules), 2);
        // ChronoTrigger=no uses the minimum regardless of distance.
        assert_eq!(ChronoDelay::for_object(object, &rules).ticks(1000), 4);
        // State 7's latch: the type value wins, a reinforcement gets none, and
        // a missing type falls back to the global.
        let post_delay = crate::sim::movement::teleport_chrono::chrono_sphere_post_delay;
        assert_eq!(post_delay(Some(object), &rules, false), 3);
        assert_eq!(post_delay(Some(object), &rules, true), 0);
        assert_eq!(post_delay(None, &rules, false), 7);
    }

    #[test]
    fn phobos_warp_animation_lists_and_chrono_sparkle_positions() {
        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[General]\n\
                 Phobos=yes\n\
                 ChronoSparkleDisplayDelay=0\n\
                 ChronoSparkleBuildingDisplayPositions=building,occupants\n\
                 [VehicleTypes]\n0=HTNK\n\
                 [HTNK]\nStrength=100\n\
                 WarpOut=WOUT1,WOUT2\n\
                 WarpIn=WIN1\n\
                 Chronoshift.WarpOut=COUT\n\
                 Chronoshift.WarpIn=CIN\n\
                 WarpAway=AWAY\n",
            ))
            .unwrap();
        assert_eq!(rules.general.phobos_chrono_sparkle_display_delay, 0);
        assert_eq!(
            rules
                .general
                .phobos_chrono_sparkle_building_display_positions,
            0x3
        );
        let object = rules.object("HTNK").expect("HTNK");
        assert_eq!(
            object.warp_out_anims(&rules, false).expect("WarpOut list"),
            &["WOUT1".to_string(), "WOUT2".to_string()][..]
        );
        assert_eq!(
            object
                .warp_in_anims(&rules, true)
                .expect("Chronoshift.WarpIn"),
            &["CIN".to_string()][..]
        );
        assert_eq!(
            object.warp_away_anims(&rules).expect("WarpAway"),
            &["AWAY".to_string()][..]
        );
    }

    #[test]
    fn nonpositive_chrono_sparkle_delay_is_one_frame() {
        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[General]\nPhobos=yes\nChronoSparkleDisplayDelay=-1\n",
            ))
            .unwrap();
        assert_eq!(rules.general.phobos_chrono_sparkle_display_delay, -1);
        // `sparkle_period` clamps it; -1 and 0 both draw every frame.
        assert_eq!(crate::sim::temporal::sparkle_period_for_test(&rules), 1);
    }

    /// Process as the object turn runs it: a ChronoDelay warp's TimerCheck
    /// follows.
    fn process(sim: &mut crate::sim::world::Simulation, id: u64) {
        if process_teleport(
            &mut sim.substrate.entities,
            &sim.map,
            sim.session.binary_frame(),
            id,
        ) {
            sim.teleport_timer_check(
                id,
                crate::rules::ruleset::RuleSet::empty_for_test(),
                &mut crate::sim::world::ObjectAiCtx::default(),
            );
        }
    }

    #[test]
    fn class_ai_prologue_retires_hidden_teleport_on_the_original_epoch() {
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/infantry_teleport_prologue.json",
        ))
        .unwrap();
        let rows = corpus["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 8);
        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[InfantryTypes]\n0=CLEG\n[CLEG]\nStrength=125\n",
            ))
            .unwrap();
        for row in rows {
            let input = &row["input"];
            let mut sim = crate::sim::world::Simulation::new();
            let mut actor = teleport_owner(1, "CLEG", 5, 5);
            actor.set_category_for_test(crate::map::entities::EntityCategory::Infantry);
            if input["in_open_transport"].as_bool().unwrap() {
                actor.set_passenger_role_for_test(
                    crate::sim::passenger::PassengerRole::inside_for_test(3, true),
                );
            }
            actor.install_teleport_state_for_test(Some(TeleportState::new(
                TeleportPhase::ChronoDelay,
                Some(DriveCoord::cell(5, 5, 0)),
                crate::sim::timer::CdTimer::started(
                    input["timer_start"].as_i64().unwrap() as i32,
                    input["timer_duration"].as_i64().unwrap() as i32,
                ),
            )));
            sim.session
                .set_binary_frame_for_test(input["frame"].as_u64().unwrap() as u32);
            sim.substrate.entities.insert(actor);
            sim.substrate
                .entities
                .status_mut_for_test(1)
                .unwrap()
                .lifecycle_mut_for_test()
                .set_in_limbo_for_test(input["in_limbo"].as_bool().unwrap());
            // Like the native control, a non-null TarCom avoids the separate
            // scan/idle callback path. Production boarding tests cover it.
            sim.substrate
                .entities
                .attack_target_mut_for_test(1)
                .unwrap()
                .set_for_test(Some(crate::sim::combat::TargetKind::Entity(2)));
            let mut bridge_changed = false;
            assert!(!sim.temporal_ai_prologue(
                1,
                &rules,
                &mut crate::sim::world::ObjectAiCtx::default(),
                &mut bridge_changed,
            ));
            let (actor, actor_status) = sim.substrate.entities.get_with_status(1).unwrap();
            assert_eq!(
                actor.is_warping_in(),
                row["output"]["warping_in"].as_bool().unwrap(),
                "{row}"
            );
            assert_eq!(
                sim.substrate.entities.attack_target_of(1).unwrap(),
                crate::sim::combat::TargetKind::Entity(2)
            );
            assert_eq!((actor.position.rx(), actor.position.ry()), (5, 5));
            assert_eq!(
                actor_status.in_limbo(),
                input["in_limbo"].as_bool().unwrap()
            );
            assert!(!bridge_changed);
        }
    }

    #[test]
    fn stop_moving_drops_an_armed_warp_but_not_a_warp_in() {
        let mut sim = crate::sim::world::Simulation::new();
        sim.substrate
            .entities
            .insert(teleport_owner(1, "CLEG", 5, 5));
        let rules = default_rules();
        let (owner, status) = sim
            .substrate
            .entities
            .get_mut_with_status_for_test(1)
            .unwrap();
        assert!(arm_teleport(
            owner,
            status.on_bridge(),
            DriveCoord::cell(20, 20, 0),
            None,
            ChronoDelay::general(&rules),
            false
        ));
        teleport_stop_moving(owner);
        assert!(owner.teleport_state().is_none());

        assert!(arm_teleport(
            owner,
            status.on_bridge(),
            DriveCoord::cell(20, 20, 0),
            None,
            ChronoDelay::general(&rules),
            false
        ));
        process(&mut sim, 1);
        let owner = sim.substrate.entities.get_mut(1).unwrap();
        assert!(owner.is_warping_in());
        teleport_stop_moving(owner);
        assert!(owner.is_warping_in());
    }

    /// Process `0x00719454..0x007194AC` executed on each row's owner GetCoords
    /// and destination (`tools/spatial_oracle/sqrt_approx_distances.py`). A
    /// factor of one with no minimum arms the distance itself as the delay.
    #[test]
    fn chrono_distance_matches_original_rows() {
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/sqrt_approx_distances.json",
        ))
        .unwrap();
        let mut rules = default_rules();
        rules.chrono_trigger = true;
        rules.chrono_distance_factor = 1;
        rules.chrono_minimum_delay = 0;
        rules.chrono_range_minimum = 0;
        let rows = corpus["teleport"].as_array().unwrap();
        for row in rows {
            let [owner, destination] = [&row["owner"], &row["destination"]]
                .map(|v| serde_json::from_value::<[i32; 3]>(v.clone()).unwrap());
            let mut entity = teleport_owner(1, "CLEG", 0, 0);
            entity.position.put_world_xy([owner[0], owner[1]]);
            entity.position.set_exact_z_leptons_for_test(Some(owner[2]));
            let [x, y, z] = destination;
            assert!(arm_teleport(
                &mut entity,
                false,
                DriveCoord { x, y, z },
                None,
                ChronoDelay::general(&rules),
                false
            ));
            assert_eq!(
                i64::from(entity.teleport_state().unwrap().chrono_delay_ticks()),
                row["expected"].as_i64().unwrap(),
                "{}",
                row["name"]
            );
        }
        assert_eq!(rows.len(), 4);
    }

    /// With is_harvester=true, the Relocate phase finishes the teleport in a single
    /// tick (skipping ChronoDelay).
    #[test]
    fn test_harvester_relocate_cleans_up_in_one_tick() {
        let mut sim = crate::sim::world::Simulation::new();
        sim.substrate
            .entities
            .insert(teleport_owner(1, "CMIN", 5, 5));
        let rules = default_rules();

        let (entity, status) = sim
            .substrate
            .entities
            .get_mut_with_status_for_test(1)
            .unwrap();
        assert!(arm_teleport(
            entity,
            status.on_bridge(),
            DriveCoord::cell(20, 20, 0),
            None,
            ChronoDelay::general(&rules),
            true
        ));

        // Single frame: position snaps, then cleanup runs because the configured delay is zero.
        process(&mut sim, 1);

        let entity = sim.substrate.entities.get(1).expect("should exist");
        assert_eq!(entity.position.rx(), 20);
        assert_eq!(entity.position.ry(), 20);
        assert!(
            entity.teleport_state().is_none(),
            "harvester teleport should clean up in one frame"
        );
    }

    /// Process (`0x00719631..0x007196B2`) resolves the destination's bridge
    /// before SetHeight(0): an arrival on a fixed high-bridge deck over a dip
    /// stores that deck as its level, not the dip's ground plus four.
    #[test]
    fn an_arrival_over_a_dip_stores_the_decks_level() {
        use crate::map::bridge_facts::{BridgeFlagStamp, BridgeStampFamily};
        use crate::map::resolved_terrain::{test_flat_cell, test_grid};

        let mut sim = crate::sim::world::Simulation::new();
        // The anchor at level 5 puts the deck at 9; its lane (10, 9) is a dip.
        let mut terrain = test_grid(32, 32, |x, y| {
            let mut cell = test_flat_cell(x, y);
            cell.level = if (x, y) == (10, 9) { 0 } else { 5 };
            cell
        });
        terrain.apply_runtime_bridge_mark_stamp(
            BridgeFlagStamp::new((10, 8), 0, true),
            BridgeStampFamily::Nesw,
        );
        sim.install_resolved_terrain_for_new_map(terrain);
        sim.substrate
            .entities
            .insert(teleport_owner(1, "CMIN", 20, 20));
        let (entity, status) = sim
            .substrate
            .entities
            .get_mut_with_status_for_test(1)
            .unwrap();
        assert!(arm_teleport(
            entity,
            status.on_bridge(),
            DriveCoord::cell(10, 9, 0),
            None,
            ChronoDelay::general(&default_rules()),
            true
        ));

        process(&mut sim, 1);

        let (entity, status) = sim.substrate.entities.get_with_status(1).unwrap();
        assert_eq!((entity.position.rx(), entity.position.ry()), (10, 9));
        assert!(status.on_bridge());
        assert_eq!(entity.position.z(), 9);
    }

    /// Regression: non-harvester (Chrono Legionnaire path) still goes through the
    /// full Relocate → ChronoDelay countdown.
    #[test]
    fn test_non_harvester_uses_full_chrono_delay() {
        let mut sim = crate::sim::world::Simulation::new();
        let e = teleport_owner(1, "CLEG", 5, 5);
        sim.substrate.entities.insert(e);
        let rules = default_rules();

        let (entity, status) = sim
            .substrate
            .entities
            .get_mut_with_status_for_test(1)
            .unwrap();
        assert!(arm_teleport(
            entity,
            status.on_bridge(),
            DriveCoord::cell(20, 20, 0),
            None,
            ChronoDelay::general(&rules),
            false
        ));
        let initial_ticks = sim
            .substrate
            .entities
            .get(1)
            .and_then(|e| e.teleport_state())
            .map(|t| t.chrono_delay_ticks())
            .expect("teleport_state");
        assert!(
            initial_ticks > 0,
            "non-harvester must keep the distance-based chrono lock"
        );

        // Frame 1: Relocate snaps position and transitions to ChronoDelay (NOT cleanup).
        process(&mut sim, 1);
        let ts = sim
            .substrate
            .entities
            .get(1)
            .and_then(|e| e.teleport_state())
            .expect("still warping after Relocate");
        assert_eq!(ts.phase(), TeleportPhase::ChronoDelay);
        assert_eq!(ts.chrono_delay_ticks(), initial_ticks);
    }
}
