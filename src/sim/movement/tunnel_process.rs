//! `TunnelLocomotionClass` methods that move the Foot: Process
//! (`0x00728E30`) with its state helpers ProcessPreDigIn (`0x007291F0`),
//! ProcessDigging (`0x00729580`) and ProcessPreDigOut (`0x007298F0`), and
//! the Move_To (`0x00728AF0`) and Stop_Moving (`0x00728C00`) the Foot setter
//! and the class itself reach. The state they write is
//! [`TunnelRuntime`](super::tunnel_movement::TunnelRuntime)'s.
//!
//! `world::object_turn` calls [`Simulation::process_tunnel_locomotor`] as
//! the Foot's one Process. Each owner call runs where native makes it; the
//! runtime is read again after any call that can reach the class (the
//! arrival's PerCellProcess and the class's own Move_To and Stop_Moving).
//!
//! ProcessDiggingIn (`0x00729370`) has no caller: Process repeats its body
//! inline for State 2 (`0x00728E90`), so the Ares hook in it (`0x007293DA`)
//! never runs.
//!
//! Residuals:
//! - Move_To's type adjustment is UnitType's (`0x00747EB0`, the Z raised to
//!   the ground). The Foot setter reaches this Move_To only for a Unit; an
//!   Infantry Tunnel owner (InfantryType `0x005247D0`) has no represented
//!   setter arm.
//!
//! ## Dependency rules
//! - Part of sim/ — sim/ NEVER depends on render/, ui/, audio/, net/.

use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::components::{AnimClassSpawnDescriptor, DriveCoord};
use crate::sim::find_nearby_cell::{
    NearbyArgs, NearbyFootprint, NearbySearchOptions, PassabilityArgs,
};
use crate::sim::world::{FrameEffects, Simulation, UninitContext};
use crate::util::fixed_math::SimFixed;

use super::ground_pose::{ground_surface_z_at, object_location};
use super::tunnel_movement::{
    self, DigEffects, NULL_COORD, TUNNEL_DEPTH_Z, TUNNEL_MOVEMENT_SPEED,
    TUNNEL_SURFACE_EFFECT_HEIGHT, TunnelRuntime, TunnelState,
};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::anim_class::spawn_anim_at_world;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::{EntitySlot, EntityStore};
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::burrowing::live_cell_allows_burrowing;
use crate::sim::movement::foot_coordinate::foot_should_be_on_bridge;
use crate::sim::movement::foot_mark::foot_mark_remove;
use crate::sim::movement::foot_path::estimate_zone_cost_in_query;
use crate::sim::movement::ground_pose::foot_set_location_marked;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::power_system::PowerStates;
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
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::StructureNavigationCells;
use crate::sim::world::deselect_over_player_shroud;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::map_size_diamond;

use crate::sim::world::receive_own_health_c4;
use crate::sim::world::reveal_uncached_object_sight;
use crate::sim::world::world_orders::house_is_human_player;

/// The AnimClass constructor's draw flags the dig anim passes (`0x600`).
const DIG_ANIM_DRAW_FLAGS: u32 = 0x600;

/// What one Tunnel Process did, for the Foot's AI.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct TunnelProcessOutcome {
    /// DiggingOut's arrival ran `PerCellProcess(2)` (`0x00729086`).
    pub(crate) per_cell_ran: bool,
    pub(crate) bridge_state_changed: bool,
}

fn tunnel_runtime(entities: &EntityStore, id: u64) -> Option<&TunnelRuntime> {
    entities.get(id)?.locomotor.as_ref()?.tunnel_runtime()
}

fn tunnel_runtime_mut(entities: &mut EntityStore, id: u64) -> Option<&mut TunnelRuntime> {
    entities
        .get_mut(id)?
        .locomotor
        .as_mut()?
        .tunnel_runtime_mut()
}

fn tunnel_set_state(entities: &mut EntityStore, id: u64, state: TunnelState) {
    if let Some(runtime) = tunnel_runtime_mut(entities, id) {
        runtime.set_state(state);
    }
}

/// The owner's Location (`+0x9C`).
fn tunnel_location(
    entities: &EntityStore,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
) -> Option<DriveCoord> {
    let (entity, status) = entities.get_with_status(id)?;
    Some(object_location(entity, status.on_bridge(), terrain))
}

/// `ObjectClass::GetHeight` (vt+0x1C8).
fn tunnel_height(entities: &EntityStore, terrain: Option<&ResolvedTerrainGrid>, id: u64) -> i32 {
    entities.get_with_status(id).map_or(0, |(entity, status)| {
        super::air_movement::current_fly_height(entity, status.on_bridge(), terrain)
    })
}

/// `Map__GetGroundHeightAtCoord @ 0x00578080`.
fn tunnel_ground_z(terrain: Option<&ResolvedTerrainGrid>, at: DriveCoord) -> i32 {
    ground_surface_z_at([at.x, at.y], false, terrain, None).unwrap_or(0)
}

/// `FootClass::SetLocation` (vt+0x1B4, `0x004DB810`): a marked owner
/// leaves and rejoins its cell around the write.
fn tunnel_set_location(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &mut Houses,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<OverlayGrid>,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    coord: DriveCoord,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) {
    foot_set_location_marked(
        playfield_bounds,
        object_placement_scope_depth,
        substrate,
        interner,
        session,
        fog,
        lifecycle_test_events,
        houses,
        zone_grid_slot,
        path_grid_slot,
        structure_navigation_cells,
        resolved_terrain,
        overlay_grid,
        power_states,
        triggers,
        id,
        coord,
        rules,
        registry,
    );
}

/// The owner's type ROT (TechnoType `+0x71C`).
fn tunnel_rot(entities: &EntityStore, interner: &StringInterner, id: u64, rules: &RuleSet) -> i32 {
    entities
        .get(id)
        .and_then(|entity| interner.object_type(entity.type_ref(), rules))
        .map_or(0, |object| object.turret_rot)
}

/// `FootClass::GetCurrentSpeed` (vt+0x538, `0x004DB1A0`).
fn tunnel_current_speed(
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    id: u64,
    rules: &RuleSet,
) -> i32 {
    entities.get(id).map_or(0, |entity| {
        super::foot_speed::owner_current_speed(
            entity,
            interner.object_type(entity.type_ref(), rules),
            rules.general.veteran_speed,
            houses,
        )
    })
}

/// Phobos `TunnelLocomotionClass_Process_SubterraneanHeight*` hooks
/// (`0x728F89`, `0x728FC6`, `0x728FF2`, `0x7295E2`): the owner's
/// `TechnoTypeExt::SubterraneanHeight`, falling back to
/// `[General] SubterraneanHeight`. The native constructor default stays -256.
fn tunnel_configured_height(
    entities: &EntityStore,
    interner: &StringInterner,
    id: u64,
    rules: &RuleSet,
) -> i32 {
    if !rules.phobos() {
        return TUNNEL_DEPTH_Z;
    }
    entities
        .get(id)
        .and_then(|entity| interner.object_type(entity.type_ref(), rules))
        .and_then(|object| object.subterranean_height)
        .unwrap_or(rules.general.subterranean_height)
}

/// Phobos `TunnelLocomotionClass_ProcessDigging_SlowdownDistance @ 0x72958E`:
/// the hook writes the type's `SubterraneanSpeed` (whole leptons/frame) into
/// Type+678, sets `SpeedPercentage=1.0`, calls `GetCurrentSpeed` and restores
/// the original type speed. A negative per-type value falls back to
/// `[General] SubterraneanSpeed`.
fn tunnel_travel_speed(
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    id: u64,
    rules: &RuleSet,
) -> i32 {
    if !rules.phobos() {
        return TUNNEL_MOVEMENT_SPEED;
    }
    let Some(entity) = entities.get(id) else {
        return 0;
    };
    let object = interner.object_type(entity.type_ref(), rules);
    let type_speed = object
        .and_then(|object| object.subterranean_speed)
        .unwrap_or(rules.general.subterranean_speed);
    super::foot_speed::owner_current_speed_from_type_leptons(
        entity,
        object,
        type_speed,
        rules.general.veteran_speed,
        houses,
    )
}

/// `FootClass::SetSpeedFraction` (vt+0x544, `0x004D3710`) with 1.0 or 0.0.
fn tunnel_set_speed_fraction(entities: &mut EntityStore, id: u64, full: bool) {
    if let Some(entity) = entities.get_mut(id) {
        entity
            .foot_speed
            .set_speed_fraction(if full { SimFixed::ONE } else { SimFixed::ZERO });
    }
}

/// The dig sound and, with `effects.anim`, the dig anim at the owner's
/// Location: stock `VocClass::PlayAt([AudioVisual] DigSound=)` and
/// `AnimClass([AudioVisual] Dig=, Location, 0, 1, 0x600, 0, 0)`.
pub(crate) fn tunnel_dig_effects(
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
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    id: u64,
    effects: DigEffects,
    rules: &RuleSet,
    houses: Option<&crate::sim::houses::Houses>,
) {
    let Some((entity, status)) = substrate.entities.get_with_status(id) else {
        return;
    };
    let (sound, anim) = tunnel_dig_effect_types(&*interner, entity, effects, rules);
    if let Some(sound) = sound {
        sounds.emit(crate::sim::world::SimSoundEvent::voc_at_location(
            rules.sound_name(sound),
            entity,
            status.on_bridge(),
            resolved_terrain.as_ref(),
        ));
    }
    if !effects.anim {
        return;
    }
    let Some(anim) = anim else {
        return;
    };
    let Some(location) = tunnel_location(&substrate.entities, resolved_terrain.as_ref(), id) else {
        return;
    };
    let world = crate::sim::anim_class::AnimWorldCoord {
        x: location.x,
        y: location.y,
        z: location.z,
    };
    let (rx, ry, sub_x, sub_y, z) = world.to_cell_sub_z();
    let type_id = interner.intern(anim);
    let descriptor = AnimClassSpawnDescriptor {
        delay: 0,
        loop_count: 1,
        draw_flags: DIG_ANIM_DRAW_FLAGS,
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
        log::debug!("Tunnel dig anim [{anim}] did not construct: {error}");
    }
}

/// The sound and anim a dig effect names: `[AudioVisual] DigSound=` and
/// `Dig=`. Ares 3.0 replaces the four stock call sites with
/// `PlayDigEffects` (Ares.dll `0x100443E0`; hooks `0x728EF0`, `0x7292CF`,
/// `0x7297C4`, `0x7299A9`), which asks the type's `DigInSound`/`DigIn`
/// or `DigOutSound`/`DigOut` first.
pub(super) fn tunnel_dig_effect_types<'r>(
    interner: &StringInterner,
    entity: &crate::sim::game_entity::GameEntity,
    effects: DigEffects,
    rules: &'r RuleSet,
) -> (Option<&'r str>, Option<&'r str>) {
    let stock = (
        rules.general.dig_sound.as_deref(),
        rules.general.dig_anim.as_deref(),
    );
    if rules.ares_form()
        && let Some(object) = interner.object_type(entity.type_ref(), rules)
    {
        let [sound, anim] = object.techno_combat().dig_effects(effects.dig_in);
        return (sound.unwrap_or(stock.0), anim.unwrap_or(stock.1));
    }
    stock
}

/// `ILocomotion::Move_To` (`0x00728AF0`). A refusing owner keeps the
/// object as it was: EMP or the death-frame counter (vt+0x37C), a
/// parasite's paralysis (vt+0x380), warping out (vt+0x1D4) or in
/// (vt+0x1D8). Otherwise Destination takes `to` with its Z raised to the
/// ground (UnitType `0x00747EB0`); an owner below the ground that is
/// Idle, Digging or DugOut leaves its cell (Mark(UP)) and travels on
/// (State 4); an Idle object starts PreDigIn.
pub(crate) fn tunnel_move_to(
    playfield_bounds: Option<PlayfieldBounds>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    lifecycle_test_events: &mut LifecycleTestEvents,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<OverlayGrid>,
    binary_frame: u32,
    id: u64,
    to: DriveCoord,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) {
    let frame = binary_frame;
    let Some((actor, status)) = substrate.entities.get_with_status(id) else {
        return;
    };
    if tunnel_runtime(&substrate.entities, id).is_none()
        || actor.is_under_emp(
            substrate
                .entities
                .unit_death_counter(id)
                .unwrap_or_default(),
        )
        || actor.parasite().is_paralyzed(frame)
        || status.is_warped_out()
        || actor.is_warping_in()
    {
        return;
    }
    let ground = tunnel_ground_z(resolved_terrain.as_ref(), to);
    let stored = DriveCoord {
        z: to.z.max(ground),
        ..to
    };
    let height = tunnel_height(&substrate.entities, resolved_terrain.as_ref(), id);
    let runtime = tunnel_runtime_mut(&mut substrate.entities, id).expect("checked Tunnel");
    runtime.set_destination(stored);
    if to != NULL_COORD
        && height < 0
        && matches!(
            runtime.state(),
            TunnelState::Idle | TunnelState::Digging | TunnelState::DugOut
        )
    {
        foot_mark_remove(
            playfield_bounds,
            substrate,
            interner,
            lifecycle_test_events,
            zone_grid_slot,
            path_grid_slot,
            structure_navigation_cells,
            resolved_terrain,
            overlay_grid,
            id,
            rules,
            registry,
        );
        tunnel_set_state(&mut substrate.entities, id, TunnelState::Digging);
    }
    let runtime = tunnel_runtime_mut(&mut substrate.entities, id).expect("checked Tunnel");
    if runtime.state() == TunnelState::Idle {
        runtime.set_state(TunnelState::PreDigIn);
    }
}

/// `ILocomotion::Stop_Moving` (`0x00728C00`): [`tunnel_stop_retarget`],
/// and with no cell the owner takes its own Health as C4Warhead damage
/// and Destination is nulled, which it leaves for the world
/// ([`CallFollowUp::SelfDestruct`](crate::sim::world::CallFollowUp::SelfDestruct)).
pub(crate) fn tunnel_stop_moving(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    terrain_objects: &TerrainObjectStore,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    id: u64,
) {
    if tunnel_stop_retarget(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        raw_occupation,
        &mut *entities,
        terrain_objects,
        zone_grid,
        path_grid,
        terrain,
        overlays,
        binary_frame,
        id,
    ) {
        call_follow_ups.push(crate::sim::world::CallFollowUp::SelfDestruct {
            id,
            then: crate::sim::world::SelfDestructTail::TunnelDestination,
        });
    }
}

/// [`tunnel_stop_moving`]'s State table
/// ([`TunnelRuntime::stop_moving`]), and for an owner travelling below the
/// cells farther than a cell diagonal from Destination, a new Destination at
/// the centre of a passable cell near it, at Z 0. Answers true when there is
/// no such cell.
fn tunnel_stop_retarget(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &mut EntityStore,
    terrain_objects: &TerrainObjectStore,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    id: u64,
) -> bool {
    let Some(runtime) = tunnel_runtime_mut(&mut *entities, id) else {
        return false;
    };
    if !runtime.stop_moving() {
        return false;
    }
    let destination = runtime.raw_destination();
    let Some(location) = tunnel_location(&*entities, terrain, id) else {
        return false;
    };
    if !tunnel_movement::beyond_cell_diagonal(location, destination) {
        return false;
    }
    // 0x00728C94..0x00728D5A: Track, MovementZone Normal, then any zone.
    let cell = tunnel_owner_cell(&*entities, terrain, id);
    let found = tunnel_nearby_cell(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        raw_occupation,
        &*entities,
        terrain_objects,
        zone_grid,
        path_grid,
        terrain,
        overlays,
        binary_frame,
        cell,
        crate::rules::locomotor_type::MovementZone::Normal,
        true,
    )
    .or_else(|| {
        tunnel_nearby_cell(
            playfield_bounds,
            playfield_size_height,
            occupancy,
            raw_occupation,
            &*entities,
            terrain_objects,
            zone_grid,
            path_grid,
            terrain,
            overlays,
            binary_frame,
            cell,
            crate::rules::locomotor_type::MovementZone::Normal,
            false,
        )
    });
    let Some((x, y)) = found else {
        return true;
    };
    if let Some(runtime) = tunnel_runtime_mut(&mut *entities, id) {
        runtime.set_destination(DriveCoord {
            x: i32::from(x) * 256 + 128,
            y: i32::from(y) * 256 + 128,
            z: 0,
        });
    }
    false
}

/// `ObjectClass::Get_Cell_Packed` (vt+0x1B8): the Location's cell.
fn tunnel_owner_cell(
    entities: &EntityStore,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
) -> (i32, i32) {
    tunnel_location(entities, terrain, id)
        .map_or((0, 0), |location| (location.x / 256, location.y / 256))
}

/// Find_Nearby_Passable_Cell as Stop_Moving and ProcessDigging push it:
/// Track; the zone `GetZoneID(seed, Normal, no bridge)` gives, or any
/// zone; `movement_zone`; not bridge-aware; 1x1; no overlay or height
/// gate; the burrow test; bridge cells allowed; no target cell; no
/// occupancy check.
fn tunnel_nearby_cell(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    seed: (i32, i32),
    movement_zone: crate::rules::locomotor_type::MovementZone,
    seed_zone: bool,
) -> Option<(u16, u16)> {
    let required_zone_id = if seed_zone {
        zone_grid
            .zip(resolved_terrain)
            .and_then(|(zones, terrain)| {
                zones.get_zone_id_native(
                    terrain,
                    (seed.0 as u16, seed.1 as u16),
                    crate::rules::locomotor_type::MovementZone::Normal,
                    false,
                )
            })
    } else {
        None
    };
    nearby_passable_cell(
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
        seed,
        NearbyArgs {
            passability: PassabilityArgs {
                speed_type: crate::rules::locomotor_type::SpeedType::Track,
                required_zone_id,
                movement_zone,
                bridge_aware_zone: false,
            },
            footprint: NearbyFootprint::SINGLE,
            allow_bridge_cells: true,
            check_height: false,
            check_occupancy: false,
            target_cell: None,
            require_burrowable: true,
            options: NearbySearchOptions::default(),
        },
    )
}

impl Simulation {
    /// `ILocomotion::Process` (`0x00728E30`) of an active Tunnel: nothing
    /// while Idle; otherwise its State's step, then the shroud deselect
    /// (`0x007290F6..0x00729189`) and the damage-smoke test (`0x00729192`).
    pub(crate) fn process_tunnel_locomotor(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> TunnelProcessOutcome {
        let mut outcome = TunnelProcessOutcome::default();
        let Some(state) = tunnel_runtime(&self.substrate.entities, id)
            .filter(|runtime| runtime.is_moving())
            .map(TunnelRuntime::state)
        else {
            return outcome;
        };
        let frame = self.session.binary_frame();
        let height = tunnel_height(
            &self.substrate.entities,
            self.map.resolved_terrain.as_ref(),
            id,
        );
        let coord_z = tunnel_location(
            &self.substrate.entities,
            self.map.resolved_terrain.as_ref(),
            id,
        )
        .map_or(0, |location| location.z);
        match state {
            TunnelState::Idle => {}
            TunnelState::PreDigIn => {
                if height < 0 {
                    tunnel_set_state(&mut self.substrate.entities, id, TunnelState::DugIn);
                } else {
                    tunnel_pre_dig_in(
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
                        &mut self.map.resolved_terrain,
                        &self.map.shared_cell_dummy,
                        &mut self.map.overlay_grid,
                        &mut self.map.smudge_grid,
                        &mut self.dirty_cells,
                        &mut self.alpha_shapes,
                        id,
                        rules,
                    );
                }
            }
            TunnelState::DiggingIn => {
                if height < 0 {
                    tunnel_set_state(&mut self.substrate.entities, id, TunnelState::DugIn);
                } else if tunnel_runtime(&self.substrate.entities, id)
                    .is_some_and(|runtime| runtime.dig_timer_done(frame))
                {
                    // 0x00728ECC..0x00728F80.
                    tunnel_set_speed_fraction(&mut self.substrate.entities, id, true);
                    tunnel_set_state(&mut self.substrate.entities, id, TunnelState::DugIn);
                    tunnel_dig_effects(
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
                        &mut self.map.resolved_terrain,
                        &self.map.shared_cell_dummy,
                        &mut self.map.overlay_grid,
                        &mut self.map.smudge_grid,
                        &mut self.dirty_cells,
                        &mut self.alpha_shapes,
                        id,
                        DigEffects::DIG_IN,
                        rules,
                        Some(&self.houses),
                    );
                    let context = UninitContext::new(rules).with_effects(effects);
                    self.detach_all(id, false, context);
                }
            }
            TunnelState::DugIn => self.tunnel_dug_in(id, coord_z, rules, registry),
            TunnelState::Digging => self.tunnel_digging(id, rules, registry, effects),
            TunnelState::PreDigOut => self.tunnel_pre_dig_out(id, rules, registry, effects),
            TunnelState::DiggingOut => {
                if tunnel_runtime(&self.substrate.entities, id)
                    .is_some_and(|runtime| runtime.dig_timer_done(frame))
                {
                    outcome.bridge_state_changed |=
                        self.tunnel_digging_out_arrival(id, rules, registry, effects);
                    outcome.per_cell_ran = true;
                }
            }
            TunnelState::DugOut => {
                if tunnel_runtime(&self.substrate.entities, id)
                    .is_some_and(|runtime| runtime.dig_timer_done(frame))
                {
                    tunnel_end_move(&mut self.substrate.entities, id);
                }
            }
        }
        // 0x007290F6..0x0072918F, the owner test `0x0050B6F0`.
        self.tunnel_process_tail(id, rules);
        outcome
    }

    /// Spawn the `[AudioVisual] DigSound=`/`Dig=` (or Ares per-type) effects
    /// for one Tunnel dig step, for both the serial and ordered commit paths.
    pub(crate) fn tunnel_emit_dig_effects(
        &mut self,
        id: u64,
        effects: DigEffects,
        rules: &RuleSet,
    ) {
        self.tunnel_emit_dig_effects_with_houses(id, effects, rules, true);
    }

    fn tunnel_emit_dig_effects_with_houses(
        &mut self,
        id: u64,
        effects: DigEffects,
        rules: &RuleSet,
        include_houses: bool,
    ) {
        let houses = include_houses.then_some(&self.houses);
        tunnel_dig_effects(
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
            &mut self.map.resolved_terrain,
            &self.map.shared_cell_dummy,
            &mut self.map.overlay_grid,
            &mut self.map.smudge_grid,
            &mut self.dirty_cells,
            &mut self.alpha_shapes,
            id,
            effects,
            rules,
            houses,
        );
    }

    /// Process tail shared by the serial path and ordered Tunnel commits:
    /// shroud deselect, then attached damage-smoke retirement.
    pub(crate) fn tunnel_process_tail(&mut self, id: u64, rules: &RuleSet) {
        let houses = &self.houses;
        deselect_over_player_shroud(
            &mut self.substrate.entities,
            &self.session,
            &self.fog,
            &mut self.lifecycle_outputs,
            self.map.resolved_terrain.as_ref(),
            id,
            |_, session, _, _, _, owner| house_is_human_player(session, houses, owner),
        );
        tunnel_damage_smoke(
            &mut self.substrate,
            &self.interner,
            self.map.resolved_terrain.as_ref(),
            id,
            rules,
        );
    }
}

/// `0x007290E7..0x007290F1`: Idle, and the Foot's own Stop
/// (`FootClass::Stop @ 0x004DF0D0`).
fn tunnel_end_move(entities: &mut EntityStore, id: u64) {
    tunnel_set_state(entities, id, TunnelState::Idle);
    if let Some(entity) = entities.get_mut(id) {
        entity.navigation.stop_moving();
    }
}

/// `0x0070D7A0`, Process's last call: unless the owner is at or below
/// `ConditionYellow` and no deeper than 10 leptons below the ground, its
/// damage smoke (Techno `+0x310`) stops spawning (vt+0xF8).
fn tunnel_damage_smoke(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) {
    let Some((entity, core)) = substrate.entities.get_with_core(id) else {
        return;
    };
    let strength = interner
        .object_type(entity.type_ref(), rules)
        .map_or(0, |object| object.strength);
    let healthy = core
        .health()
        .compare_ratio(strength, rules.general.condition_yellow)
        == crate::util::native_x87::MaskedX87Ordering::Greater;
    if healthy || tunnel_height(&substrate.entities, terrain, id) < -10 {
        substrate.retire_attached_damage_smoke(id);
    }
}

/// A moving Tunnel frame's planned state, position, facing, timer and ordered
/// effects. The shroud deselect and damage-smoke retirement tail, surface
/// effects, timer completions and the Digging arrival branch are recorded and
/// committed in the deferred loop instead of running while planning. A location
/// step records its marked-location tail when the owner is marked or has
/// followers and replays `foot_set_location_marked` when deferred.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TunnelStepPlan {
    pub(crate) state: Option<TunnelState>,
    pub(crate) location: Option<DriveCoord>,
    pub(crate) body_facing: Option<u16>,
    pub(crate) stop_navigation: bool,
    pub(crate) speed_fraction_full: bool,
    pub(crate) dig_timer_frames: Option<i32>,
    pub(crate) start_digging_in: bool,
    pub(crate) digging_arrival: bool,
    pub(crate) digging_out_arrival: bool,
    pub(crate) run_tail: bool,
    pub(crate) surface_dig_out: bool,
    pub(crate) finish_digging_in: bool,
    pub(crate) dug_in_at_depth: bool,
    pub(crate) pre_dig_out_ground: bool,
    pub(crate) follows_tail: bool,
    /// A marked owner's location write leaves and rejoins the cell lists.
    pub(crate) marked_location: bool,
}

impl TunnelStepPlan {
    const fn none() -> Self {
        Self {
            state: None,
            location: None,
            body_facing: None,
            stop_navigation: false,
            speed_fraction_full: false,
            dig_timer_frames: None,
            start_digging_in: false,
            digging_arrival: false,
            digging_out_arrival: false,
            run_tail: false,
            surface_dig_out: false,
            finish_digging_in: false,
            dug_in_at_depth: false,
            pre_dig_out_ground: false,
            follows_tail: false,
            marked_location: false,
        }
    }

    const fn state(state: TunnelState) -> Self {
        Self {
            state: Some(state),
            ..Self::none()
        }
    }

    const fn location(location: DriveCoord) -> Self {
        Self {
            location: Some(location),
            ..Self::none()
        }
    }

    const fn with_tail(mut self, run_tail: bool) -> Self {
        self.run_tail = run_tail;
        self
    }

    const fn with_surface_dig_out(mut self, surface_dig_out: bool) -> Self {
        self.surface_dig_out = surface_dig_out;
        self
    }

    /// The step has work the parallel planner only records: a Process
    /// tail, DIG_OUT surface effects, the PreDigIn start DIG_IN effect, the
    /// DiggingIn completion effects/detach, the Digging arrival branch, the
    /// DugIn depth transition, the PreDigOut ground transition, a marked or
    /// follower-carrying location step, or the DiggingOut timer-end arrival,
    /// committed in the deferred loop.
    pub(crate) const fn has_ordered_effects(&self) -> bool {
        self.run_tail
            || self.surface_dig_out
            || self.start_digging_in
            || self.digging_arrival
            || self.digging_out_arrival
            || self.finish_digging_in
            || self.dug_in_at_depth
            || self.pre_dig_out_ground
            || self.follows_tail
            || self.marked_location
    }
}

/// Plan a moving `process_tunnel_locomotor` frame. The Process tail's shroud
/// deselect and damage-smoke retirement, surface effects, timer completion
/// effects/detach, the Digging arrival branch and the DiggingOut timer-end
/// arrival are recorded on the plan and run in the deferred ordered commit.
/// Marked location steps and follower tails replay the shared marked-location
/// tail.
pub(crate) fn plan_tunnel_step(
    entry: crate::sim::world::EntryReadContext<'_>,
    id: u64,
    runtime: &TunnelRuntime,
    presented_damage_smoke: bool,
) -> Option<TunnelStepPlan> {
    let rules = entry.rules;
    let frame = entry.session.binary_frame();
    if !runtime.is_moving() || !entry.entities.is_object_alive(id) {
        return None;
    }
    let (entity, status) = entry.entities.get_with_status(id)?;
    let run_tail = entry.entities.is_selected(id)
        || entity.seldom.damage_smoke_system_id.system().is_some()
        || presented_damage_smoke;
    let follows = tunnel_follows_parts(entity);
    let marked = status.cell_marked();
    let finish = |mut step: TunnelStepPlan| {
        if step.location.is_some() {
            if follows {
                step.follows_tail = true;
            }
            if marked {
                step.marked_location = true;
            }
        }
        step.with_tail(run_tail)
    };
    let location = tunnel_location(&entry.entities, entry.terrain, id)?;
    let height = tunnel_height(&entry.entities, entry.terrain, id);
    match runtime.state() {
        TunnelState::Idle => None,
        TunnelState::PreDigIn => {
            if height < 0 {
                return Some(finish(TunnelStepPlan::state(TunnelState::DugIn)));
            }
            let Some(body_facing) = entry.entities.body_facing(id) else {
                return Some(finish(TunnelStepPlan::none()));
            };
            if body_facing.is_rotating(frame) {
                return Some(finish(TunnelStepPlan::none()));
            }
            let destination = runtime.raw_destination();
            if rules.ares_form() && destination == NULL_COORD {
                return Some(finish(TunnelStepPlan::state(TunnelState::DugOut)));
            }
            let facing = tunnel_movement::facing_toward(location, destination);
            let current = entry.entities.body_facing_current(id, frame)?;
            if facing != current {
                Some(finish(TunnelStepPlan {
                    body_facing: Some(facing),
                    ..TunnelStepPlan::none()
                }))
            } else {
                let frames = tunnel_movement::dig_in_frames(
                    tunnel_rot(&entry.entities, entry.interner, id, rules),
                    rules.general.tunnel_speed,
                );
                Some(finish(TunnelStepPlan {
                    state: Some(TunnelState::DiggingIn),
                    dig_timer_frames: Some(frames),
                    start_digging_in: true,
                    ..TunnelStepPlan::none()
                }))
            }
        }
        TunnelState::DiggingIn => {
            if height < 0 {
                Some(finish(TunnelStepPlan::state(TunnelState::DugIn)))
            } else if runtime.dig_timer_done(frame) {
                Some(finish(TunnelStepPlan {
                    state: Some(TunnelState::DugIn),
                    speed_fraction_full: true,
                    finish_digging_in: true,
                    ..TunnelStepPlan::none()
                }))
            } else {
                Some(finish(TunnelStepPlan::none()))
            }
        }
        TunnelState::DugIn => {
            let depth = tunnel_configured_height(&entry.entities, entry.interner, id, rules);
            if location.z <= depth {
                return Some(finish(TunnelStepPlan {
                    dug_in_at_depth: true,
                    ..TunnelStepPlan::none()
                }));
            }
            let step = tunnel_movement::vertical_step(
                tunnel_current_speed(&entry.entities, entry.interner, entry.houses, id, rules),
                rules.general.tunnel_speed,
            );
            let z = location.z.wrapping_sub(step).max(depth);
            if z != location.z {
                Some(finish(TunnelStepPlan::location(DriveCoord {
                    z,
                    ..location
                })))
            } else {
                Some(finish(TunnelStepPlan::none()))
            }
        }
        TunnelState::Digging => {
            let destination = runtime.raw_destination();
            let speed =
                tunnel_travel_speed(&entry.entities, entry.interner, entry.houses, id, rules);
            if !tunnel_movement::beyond_travel_step(location, destination, speed) {
                return Some(finish(TunnelStepPlan {
                    digging_arrival: true,
                    ..TunnelStepPlan::none()
                }));
            }
            let next = tunnel_movement::underground_step(location, destination, speed);
            Some(finish(TunnelStepPlan::location(next)))
        }
        TunnelState::PreDigOut => {
            let ground = tunnel_ground_z(entry.terrain, location);
            if location.z >= ground {
                return Some(finish(TunnelStepPlan {
                    pre_dig_out_ground: true,
                    ..TunnelStepPlan::none()
                }));
            }
            let step = tunnel_movement::vertical_step(
                tunnel_current_speed(&entry.entities, entry.interner, entry.houses, id, rules),
                rules.general.tunnel_speed,
            );
            let z = location.z.wrapping_add(step).min(ground);
            let delta = z - location.z;
            let after_height = height + delta;
            // Crossing the surface-effect height spawns the DIG_OUT effects.
            let surface_dig_out = height < TUNNEL_SURFACE_EFFECT_HEIGHT + 1
                && after_height > TUNNEL_SURFACE_EFFECT_HEIGHT;
            if delta != 0 {
                Some(finish(
                    TunnelStepPlan::location(DriveCoord { z, ..location })
                        .with_surface_dig_out(surface_dig_out),
                ))
            } else {
                Some(finish(TunnelStepPlan::none()))
            }
        }
        TunnelState::DiggingOut => {
            if runtime.dig_timer_done(frame) {
                Some(finish(TunnelStepPlan {
                    digging_out_arrival: true,
                    ..TunnelStepPlan::none()
                }))
            } else {
                Some(finish(TunnelStepPlan::none()))
            }
        }
        TunnelState::DugOut => {
            if runtime.dig_timer_done(frame) {
                Some(finish(TunnelStepPlan {
                    state: Some(TunnelState::Idle),
                    stop_navigation: true,
                    ..TunnelStepPlan::none()
                }))
            } else {
                Some(finish(TunnelStepPlan::none()))
            }
        }
    }
}

/// Publish a planned Tunnel frame's state and pose fields.
pub(crate) fn commit_tunnel_step_fields(
    entities: &mut EntityStore,
    slot: EntitySlot,
    id: u64,
    step: &TunnelStepPlan,
    binary_frame: u32,
) -> bool {
    let writes = step.state.is_some()
        || (step.location.is_some() && !step.follows_tail && !step.marked_location)
        || step.body_facing.is_some()
        || step.stop_navigation
        || step.speed_fraction_full
        || step.dig_timer_frames.is_some();
    if !writes {
        return true;
    }
    let mut applied = false;
    let Some(()) = entities.edit_movement(slot, id, true, |entity, mut hot| {
        if step.speed_fraction_full {
            entity.foot_speed.set_speed_fraction(SimFixed::ONE);
        }
        if let Some(state) = step.state {
            let Some(runtime) = entity
                .locomotor
                .as_mut()
                .and_then(|locomotor| locomotor.tunnel_runtime_mut())
            else {
                return;
            };
            runtime.set_state(state);
        }
        if let Some(frames) = step.dig_timer_frames {
            let Some(runtime) = entity
                .locomotor
                .as_mut()
                .and_then(|locomotor| locomotor.tunnel_runtime_mut())
            else {
                return;
            };
            runtime.start_dig_timer(binary_frame, frames);
        }
        if let Some(location) = step.location
            && !step.follows_tail
            && !step.marked_location
        {
            entity.position.put_location(location);
        }
        if let Some(facing) = step.body_facing {
            hot.body_facing_mut().set(facing, binary_frame);
        }
        if step.stop_navigation {
            entity.navigation.stop_moving();
        }
        applied = true;
    }) else {
        return false;
    };
    applied
}

/// Publish a planned Tunnel frame and its recorded effects and Process tail
/// in slot order.
pub(crate) fn apply_planned_tunnel_step(
    sim: &mut Simulation,
    id: u64,
    slot: EntitySlot,
    step: &TunnelStepPlan,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    bridge_state_changed: &mut bool,
    effects: &mut FrameEffects<'_>,
) -> bool {
    if step.dug_in_at_depth {
        sim.tunnel_dug_in_at_depth(id, rules, registry);
    }
    if !commit_tunnel_step_fields(
        &mut sim.substrate.entities,
        slot,
        id,
        step,
        sim.session.binary_frame(),
    ) {
        return false;
    }
    if (step.follows_tail || step.marked_location)
        && let Some(location) = step.location
    {
        sim.foot_set_location_marked(id, location, rules, registry);
    }
    if step.pre_dig_out_ground {
        sim.tunnel_pre_dig_out_ground(id, rules, effects);
    }
    if step.surface_dig_out {
        sim.tunnel_emit_dig_effects(id, DigEffects::DIG_OUT, rules);
    }
    if step.start_digging_in {
        sim.tunnel_emit_dig_effects_with_houses(id, DigEffects::DIG_IN, rules, false);
    }
    if step.finish_digging_in {
        sim.tunnel_emit_dig_effects(id, DigEffects::DIG_IN, rules);
        let context = UninitContext::new(rules).with_effects(effects);
        sim.detach_all(id, false, context);
    }
    if step.digging_arrival {
        sim.tunnel_digging_arrival(id, rules, registry, effects);
    }
    if step.digging_out_arrival {
        *bridge_state_changed |= sim.tunnel_digging_out_arrival(id, rules, registry, effects);
    }
    if step.run_tail {
        sim.tunnel_process_tail(id, rules);
    }
    true
}

/// The `foot_set_location` side effects beyond the position write: a parasite
/// or OpenTopped cargo follows the owner.
fn tunnel_follows_parts(entity: &crate::sim::game_entity::GameEntity) -> bool {
    entity.parasite().eater().is_some()
        || entity
            .passenger_role()
            .cargo()
            .is_some_and(|cargo| !cargo.passengers().is_empty())
}

/// ProcessPreDigIn (`0x007291F0`): while the owner's body is not
/// turning, face Destination (Do_Turn, `0x0072A0E0`), then start the
/// dig-in timer of `64 / ROT / TunnelSpeed` frames, enter DiggingIn and
/// play the dig-in effects.
fn tunnel_pre_dig_in(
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
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    id: u64,
    rules: &RuleSet,
) {
    let frame = session.binary_frame();
    let Some(body_facing) = substrate.entities.body_facing(id) else {
        return;
    };
    if body_facing.is_rotating(frame) {
        return;
    }
    let destination =
        tunnel_runtime(&substrate.entities, id).map_or(NULL_COORD, TunnelRuntime::raw_destination);
    // Ares 3.0 TunnelLocomotionClass_Turning (Ares.dll 1005D500, hook
    // 0x0072920C): a null Destination ends the dig (State 7) instead of
    // turning toward the map origin.
    if rules.ares_form() && destination == NULL_COORD {
        tunnel_set_state(&mut substrate.entities, id, TunnelState::DugOut);
        return;
    }
    let Some(location) = tunnel_location(&substrate.entities, resolved_terrain.as_ref(), id) else {
        return;
    };
    let facing = tunnel_movement::facing_toward(location, destination);
    let current_facing = substrate
        .entities
        .body_facing_current(id, frame)
        .expect("same owner");
    if facing != current_facing {
        let body_facing = substrate.entities.body_facing_mut(id).expect("same owner");
        super::drive_do_turn(body_facing, facing, frame);
        return;
    }
    let frames = tunnel_movement::dig_in_frames(
        tunnel_rot(&substrate.entities, &*interner, id, rules),
        rules.general.tunnel_speed,
    );
    if let Some(runtime) = tunnel_runtime_mut(&mut substrate.entities, id) {
        runtime.set_state(TunnelState::DiggingIn);
        runtime.start_dig_timer(frame, frames);
    }
    tunnel_dig_effects(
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
        id,
        DigEffects::DIG_IN,
        rules,
        None,
    );
}

impl Simulation {
    /// DugIn (`0x00728F86..0x00729030`): at Z -256 or below, Mark(UP) and
    /// Digging; otherwise sink by the vertical step, at most to -256.
    fn tunnel_dug_in(
        &mut self,
        id: u64,
        coord_z: i32,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
    ) {
        let Some(location) = tunnel_location(
            &self.substrate.entities,
            self.map.resolved_terrain.as_ref(),
            id,
        ) else {
            return;
        };
        let depth = tunnel_configured_height(&self.substrate.entities, &self.interner, id, rules);
        if coord_z == depth || location.z <= depth {
            self.tunnel_dug_in_at_depth(id, rules, registry);
            return;
        }
        let step = tunnel_movement::vertical_step(
            tunnel_current_speed(
                &self.substrate.entities,
                &self.interner,
                &self.houses,
                id,
                rules,
            ),
            rules.general.tunnel_speed,
        );
        let z = location.z.wrapping_sub(step).max(depth);
        tunnel_set_location(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &self.interner,
            &self.session,
            &self.fog,
            &mut self.lifecycle_test_events,
            &mut self.houses,
            &mut self.map.zone_grid,
            &mut self.map.path_grid,
            &self.map.structure_navigation_cells,
            &mut self.map.resolved_terrain,
            &mut self.map.overlay_grid,
            &mut self.power_states,
            &self.trigger_runtime,
            id,
            DriveCoord { z, ..location },
            rules,
            registry,
        );
    }

    /// The DugIn depth-reaching transition shared by serial Process and the
    /// deferred ordered commit: leave the foot mark, then enter Digging.
    pub(crate) fn tunnel_dug_in_at_depth(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
    ) {
        self.foot_mark_remove(id, rules, registry);
        tunnel_set_state(&mut self.substrate.entities, id, TunnelState::Digging);
    }

    /// ProcessDigging (`0x00729580`): travel toward Destination; within
    /// 0x14 leptons of it, either re-target a nearby passable cell when the
    /// owner may not enter its own cell (class Can_Enter_Cell, vt+0x1AC, with
    /// the locomotor test) inside the playfield, or surface: the dig-out
    /// sound when the height is above -50, PreDigOut, Mark(DOWN). Either way
    /// the owner then stands on Destination at Z -256.
    fn tunnel_digging(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(location) = tunnel_location(
            &self.substrate.entities,
            self.map.resolved_terrain.as_ref(),
            id,
        ) else {
            return;
        };
        let destination = tunnel_runtime(&self.substrate.entities, id)
            .map_or(NULL_COORD, TunnelRuntime::raw_destination);
        let speed = tunnel_travel_speed(
            &self.substrate.entities,
            &self.interner,
            &self.houses,
            id,
            rules,
        );
        if tunnel_movement::beyond_travel_step(location, destination, speed) {
            let next = tunnel_movement::underground_step(location, destination, speed);
            tunnel_set_location(
                self.playfield_bounds(),
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &self.interner,
                &self.session,
                &self.fog,
                &mut self.lifecycle_test_events,
                &mut self.houses,
                &mut self.map.zone_grid,
                &mut self.map.path_grid,
                &self.map.structure_navigation_cells,
                &mut self.map.resolved_terrain,
                &mut self.map.overlay_grid,
                &mut self.power_states,
                &self.trigger_runtime,
                id,
                next,
                rules,
                registry,
            );
            return;
        }
        self.tunnel_digging_arrival(id, rules, registry, effects);
    }

    /// ProcessDiggingOut's timer-end arrival: `PerCellProcess(2)`, then a live
    /// owner on the map stops itself (`tunnel_stop_moving`), applies call
    /// follow-ups and ends the move. Returns whether PerCell changed bridge state.
    fn tunnel_digging_out_arrival(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        // 0x0072907F..0x007290B5: PerCellProcess(2), then a live
        // owner on the map stops itself and ends the move.
        let mut bridge_state_changed = false;
        match self.per_cell_process(id, super::PerCellReason::Arrival, rules, registry, effects) {
            Ok(changed) => bridge_state_changed |= changed,
            Err(error) => log::debug!("Tunnel {id} arrival PerCellProcess: {error}"),
        }
        let on_map = self
            .substrate
            .entities
            .get_with_status(id)
            .is_some_and(|(entity, status)| {
                status.is_object_alive() && !status.in_limbo() && !entity.is_falling_down()
            });
        if on_map {
            tunnel_stop_moving(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &self.substrate.occupancy,
                &self.substrate.raw_cell_occupation,
                &mut self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.terrain_objects,
                self.map.zone_grid.as_ref(),
                self.map.path_grid.as_deref(),
                self.map.resolved_terrain.as_ref(),
                self.map.overlay_grid.as_ref(),
                self.session.binary_frame(),
                id,
            );
            self.apply_call_follow_ups(rules, effects);
            tunnel_end_move(&mut self.substrate.entities, id);
        }
        bridge_state_changed
    }

    /// ProcessDigging's arrival branch: re-target a nearby passable cell when
    /// the destination cell is blocked inside the playfield (or take C4 damage
    /// when none exists); otherwise play the surfacing effect when above -50,
    /// enter PreDigOut, put the mark and snap to the destination at depth Z.
    fn tunnel_digging_arrival(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(location) = tunnel_location(
            &self.substrate.entities,
            self.map.resolved_terrain.as_ref(),
            id,
        ) else {
            return;
        };
        let destination = tunnel_runtime(&self.substrate.entities, id)
            .map_or(NULL_COORD, TunnelRuntime::raw_destination);
        let depth = tunnel_configured_height(&self.substrate.entities, &self.interner, id, rules);
        let arrival = DriveCoord {
            x: destination.x,
            y: destination.y,
            z: depth,
        };
        let cell = (location.x / 256, location.y / 256);
        let blocked = self
            .entry_reads(rules)
            .mover_can_enter(
                id,
                (cell.0 as i16, cell.1 as i16),
                crate::sim::movement::infantry_entry::InfantryEntryArgs {
                    direction: -1,
                    height: -1,
                    previous_cell: None,
                },
                crate::sim::movement::infantry_entry::EntryQueryMode::CheckLocomotor,
            )
            .is_ok_and(|code| code != 0);
        let in_playfield = crate::sim::cell_rect::cell_is_in_playfield_leptons(
            (location.x, location.y, location.z),
            self.playfield_bounds(),
            self.map.resolved_terrain.as_ref(),
        );
        if blocked && in_playfield {
            // 0x0072966F..0x007297AC: Normal over the seed's zone, then
            // Subterannean over any zone.
            let seed = tunnel_owner_cell(
                &self.substrate.entities,
                self.map.resolved_terrain.as_ref(),
                id,
            );
            let found = tunnel_nearby_cell(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &self.substrate.occupancy,
                &self.substrate.raw_cell_occupation,
                &self.substrate.entities,
                &self.terrain_objects,
                self.map.zone_grid.as_ref(),
                self.map.path_grid.as_deref(),
                self.map.resolved_terrain.as_ref(),
                self.map.overlay_grid.as_ref(),
                self.session.binary_frame(),
                seed,
                crate::rules::locomotor_type::MovementZone::Normal,
                true,
            )
            .or_else(|| {
                tunnel_nearby_cell(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate.occupancy,
                    &self.substrate.raw_cell_occupation,
                    &self.substrate.entities,
                    &self.terrain_objects,
                    self.map.zone_grid.as_ref(),
                    self.map.path_grid.as_deref(),
                    self.map.resolved_terrain.as_ref(),
                    self.map.overlay_grid.as_ref(),
                    self.session.binary_frame(),
                    seed,
                    crate::rules::locomotor_type::MovementZone::Subterranean,
                    false,
                )
            });
            let Some((x, y)) = found else {
                receive_own_health_c4(
                    &self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &mut self.interner,
                    id,
                    rules,
                );
                self.apply_call_follow_ups(rules, effects);
                return;
            };
            tunnel_move_to(
                self.playfield_bounds(),
                &mut self.substrate,
                &self.interner,
                &mut self.lifecycle_test_events,
                &mut self.map.zone_grid,
                &mut self.map.path_grid,
                &self.map.structure_navigation_cells,
                &mut self.map.resolved_terrain,
                &mut self.map.overlay_grid,
                self.session.binary_frame(),
                id,
                DriveCoord {
                    x: i32::from(x) * 256 + 128,
                    y: i32::from(y) * 256 + 128,
                    z: 0,
                },
                rules,
                registry,
            );
        } else {
            if tunnel_height(
                &self.substrate.entities,
                self.map.resolved_terrain.as_ref(),
                id,
            ) > TUNNEL_SURFACE_EFFECT_HEIGHT
            {
                self.tunnel_emit_dig_effects(id, DigEffects::SURFACING, rules);
            }
            tunnel_set_state(&mut self.substrate.entities, id, TunnelState::PreDigOut);
            self.foot_mark_put(id, rules, registry);
        }
        tunnel_set_location(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &self.interner,
            &self.session,
            &self.fog,
            &mut self.lifecycle_test_events,
            &mut self.houses,
            &mut self.map.zone_grid,
            &mut self.map.path_grid,
            &self.map.structure_navigation_cells,
            &mut self.map.resolved_terrain,
            &mut self.map.overlay_grid,
            &mut self.power_states,
            &self.trigger_runtime,
            id,
            arrival,
            rules,
            registry,
        );
    }
}

impl Simulation {
    /// ProcessPreDigOut (`0x007298F0`): below the ground, rise by the
    /// vertical step, at most to it, with the dig-out effects as the height
    /// passes -50; at the ground, See, start the dig-out timer of `64 / ROT`
    /// frames, stop (SetSpeedFraction 0.0) and enter DiggingOut.
    fn tunnel_pre_dig_out(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(location) = tunnel_location(
            &self.substrate.entities,
            self.map.resolved_terrain.as_ref(),
            id,
        ) else {
            return;
        };
        let ground = tunnel_ground_z(self.map.resolved_terrain.as_ref(), location);
        if location.z < ground {
            let before = tunnel_height(
                &self.substrate.entities,
                self.map.resolved_terrain.as_ref(),
                id,
            );
            let step = tunnel_movement::vertical_step(
                tunnel_current_speed(
                    &self.substrate.entities,
                    &self.interner,
                    &self.houses,
                    id,
                    rules,
                ),
                rules.general.tunnel_speed,
            );
            let z = location.z.wrapping_add(step).min(ground);
            tunnel_set_location(
                self.playfield_bounds(),
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &self.interner,
                &self.session,
                &self.fog,
                &mut self.lifecycle_test_events,
                &mut self.houses,
                &mut self.map.zone_grid,
                &mut self.map.path_grid,
                &self.map.structure_navigation_cells,
                &mut self.map.resolved_terrain,
                &mut self.map.overlay_grid,
                &mut self.power_states,
                &self.trigger_runtime,
                id,
                DriveCoord { z, ..location },
                rules,
                registry,
            );
            if before < TUNNEL_SURFACE_EFFECT_HEIGHT + 1
                && tunnel_height(
                    &self.substrate.entities,
                    self.map.resolved_terrain.as_ref(),
                    id,
                ) > TUNNEL_SURFACE_EFFECT_HEIGHT
            {
                self.tunnel_emit_dig_effects(id, DigEffects::DIG_OUT, rules);
            }
            return;
        }
        self.tunnel_pre_dig_out_ground(id, rules, effects);
    }

    /// The PreDigOut ground transition shared by serial Process and the
    /// deferred ordered commit: reveal sight, start the dig-out timer, stop
    /// and enter DiggingOut.
    pub(crate) fn tunnel_pre_dig_out_ground(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        // 0x00729A3D..0x00729A8F.
        let context = UninitContext::new(rules).with_effects(effects);
        reveal_uncached_object_sight(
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
            &mut self.reveal_viewers,
            &self.map.path_grid,
            &self.map.resolved_terrain,
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            id,
            false,
            false,
            None,
            context,
        );
        let frame = self.session.binary_frame();
        let frames = tunnel_movement::dig_out_frames(tunnel_rot(
            &self.substrate.entities,
            &self.interner,
            id,
            rules,
        ));
        if let Some(runtime) = tunnel_runtime_mut(&mut self.substrate.entities, id) {
            runtime.start_dig_timer(frame, frames);
        }
        tunnel_set_speed_fraction(&mut self.substrate.entities, id, false);
        tunnel_set_state(&mut self.substrate.entities, id, TunnelState::DiggingOut);
    }
}

/// The burrow test at the Cell `cell` names, on the map's canonical cells.
pub(crate) fn tunnel_cell_allows_burrowing(
    playfield_bounds: Option<PlayfieldBounds>,
    occupancy: &OccupancyGrid,
    terrain_objects: &TerrainObjectStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    cell: (i16, i16),
) -> bool {
    resolved_terrain.is_none_or(|terrain| {
        let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
        live_cell_allows_burrowing(
            playfield_bounds,
            occupancy,
            terrain_objects,
            &cells,
            cells.lookup(cell),
        )
    })
}

/// `UnitClass::AStarAttempt @ 0x00746000`, whether a Tunnel Unit digs to
/// `to` rather than driving there: an owner below the ground, a cell its
/// zone does not reach (`MapClass::Can_Reach_Zone @ 0x0056D100`,
/// MovementZone Normal, no bridges), a trip of 12 or more cells
/// (Chebyshev), an end outside the playfield, or a route the zone
/// estimate (`0x0042D170`) prices above 15 digs; the same cell and a
/// neighbour drive.
fn tunnel_should_dig(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    entities: &EntityStore,
    interner: &StringInterner,
    teams: &dyn TeamRoster,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    from: (i16, i16),
    to: (i16, i16),
    rules: &RuleSet,
) -> bool {
    if tunnel_height(entities, resolved_terrain, id) < 0 {
        return true;
    }
    let (Some(terrain), Some(zones), Some(bounds), Some(size)) = (
        resolved_terrain,
        zone_grid,
        playfield_bounds,
        map_size_diamond(playfield_bounds, playfield_size_height),
    ) else {
        return true;
    };
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    let reachable = zones.can_reach_native(
        &cells,
        crate::sim::pathfinding::zone_map::ZoneQueryCell::Copied(from),
        crate::sim::pathfinding::zone_map::ZoneQueryCell::Copied(to),
        crate::rules::locomotor_type::MovementZone::Normal,
        false,
        false,
        false,
        bounds,
        size,
    );
    if reachable != Some(true) {
        return true;
    }
    if from == to {
        return false;
    }
    let distance = (i32::from(to.0) - i32::from(from.0))
        .abs()
        .max((i32::from(to.1) - i32::from(from.1)).abs());
    if distance == 1 {
        return false;
    }
    if distance >= 12 {
        return true;
    }
    let in_playfield = |cell: (i16, i16)| {
        crate::sim::cell_rect::cell_is_in_playfield_height_aware(
            (i32::from(cell.0), i32::from(cell.1)),
            Some(bounds),
            Some(terrain),
        )
    };
    if !in_playfield(from) || !in_playfield(to) {
        return true;
    }
    let to_bridge = terrain.native_cell_flags(terrain.native_cell_identity(to)) & 0x100 != 0;
    estimate_zone_cost_in_query(
        playfield_bounds,
        entities,
        interner,
        teams,
        houses,
        zone_grid,
        resolved_terrain,
        id,
        crate::sim::pathfinding::zone_map::ZoneQueryCell::Copied(from),
        crate::sim::pathfinding::zone_map::ZoneQueryCell::Copied(to),
        false,
        to_bridge,
        rules,
        Some(crate::rules::locomotor_type::MovementZone::Normal),
    )
    .map_or(true, |cost| cost > 15)
}

/// The Unit setter's Tunnel arm (`0x007427C0..0x00742C14`), after its
/// Teleporter arm: a Unit whose active locomotor is an idle Tunnel at
/// height 0 keeps it when the trip is one to dig ([`Self::tunnel_should_dig`])
/// between two cells that allow burrowing ([`Self::live_cell_allows_burrowing`],
/// CellClass `0x00486FF0`)
/// to a destination off any bridge. Otherwise a fresh Drive suspends the
/// Tunnel (`0x00742833..0x00742BE3`) and drives the trip; the FootClass::AI
/// tail ends that Drive once it may end. Tunnel has no IPiggyback, so the
/// arm's END of an active piggyback never applies.
///
/// RESIDUAL: the new Drive's Force_New_Slope with the owner Cell's slope
/// (ILocomotion +0x7C, `0x00742BE3`) is not ported; the Drive keeps its
/// constructor's slope state. Effect: a Tunnel Unit that starts a drive
/// on a slope draws flat until its next slope change. Mod-only.
pub(crate) fn unit_tunnel_arm(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    teams: &dyn TeamRoster,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    requested: crate::sim::components::NavTargetRef,
    rules: &RuleSet,
) {
    let Some(actor) = entities.get(id) else {
        return;
    };
    if actor.category() != crate::map::entities::EntityCategory::Unit
        || !tunnel_runtime(&*entities, id).is_some_and(|runtime| !runtime.is_moving())
        || tunnel_height(&*entities, resolved_terrain, id) != 0
    {
        return;
    }
    // The destination's own coordinate (vt+0x48, `0x007428B0`).
    let cells = resolved_terrain.map(crate::map::resolved_terrain::NativeCellQuery::canonical);
    let Some(destination) = super::ground_pose::target_get_coords(
        requested.into(),
        &*entities,
        voxel_anims,
        terrain_objects,
        cells.as_ref(),
    ) else {
        return;
    };
    let Some(location) = tunnel_location(&*entities, resolved_terrain, id) else {
        return;
    };
    let from = ((location.x / 256) as i16, (location.y / 256) as i16);
    let to = ((destination.x / 256) as i16, (destination.y / 256) as i16);
    // vt+0xBC, ShouldBeOnBridge(false) (`0x004DDC40`).
    let on_bridge = foot_should_be_on_bridge(&*entities, resolved_terrain, id).unwrap_or(false);
    let to_bridge = resolved_terrain.is_some_and(|terrain| {
        terrain.native_cell_flags(terrain.native_cell_identity(to)) & 0x100 != 0
    });
    let digs = !on_bridge
        && !to_bridge
        && tunnel_cell_allows_burrowing(
            playfield_bounds,
            occupancy,
            terrain_objects,
            resolved_terrain,
            from,
        )
        && tunnel_cell_allows_burrowing(
            playfield_bounds,
            occupancy,
            terrain_objects,
            resolved_terrain,
            to,
        )
        && tunnel_should_dig(
            playfield_bounds,
            playfield_size_height,
            &*entities,
            interner,
            teams,
            houses,
            zone_grid,
            resolved_terrain,
            id,
            from,
            to,
            rules,
        );
    if digs {
        return;
    }
    let frame = binary_frame;
    if let Some(locomotor) = entities
        .get_mut(id)
        .and_then(|actor| actor.locomotor.as_mut())
    {
        locomotor.begin_piggyback(crate::rules::locomotor_type::LocomotorKind::Drive, frame);
    }
}
