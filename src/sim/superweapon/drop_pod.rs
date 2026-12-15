//! Ares 3.0 `Type=DropPod` (`src/Misc/SWTypes/DropPod.cpp`) and the gamemd
//! DropPod locomotor that lands its units.
//!
//! - SW_DropPod::Activate (`0x10070E40`, [`launch`]) draws how many units to
//!   drop and, per try, which type, and lands each through
//!   TechnoExt::CreateWithDroppod (`0x10044030`): [`create_with_drop_pod`],
//!   the pod's two Move_To calls, then [`finish_create_with_drop_pod`].
//! - gamemd's DropPodLocomotionClass has no stock installer (its CLSID's one
//!   installer `0x004DB8A0` has no references), so only this launch reaches
//!   it. Its Move_To (`0x004B6040`, [`Simulation::drop_pod_move_to`]) puts the
//!   Foot in the air; its Process (`0x004B5B70`,
//!   [`Simulation::process_drop_pod_locomotor`]) flies it down and lands it,
//!   with the Ares hooks 0x4B5EB0 (trailer, `1005C8B0`), 0x4B5F9E (report,
//!   `1005C890`) and 0x4B619F (AtmosphereEntry, `1005C870`) installed.
//!
//! The pod piggybacks the Foot's own locomotor (ChangeLocomotorTo's
//! Begin_Piggyback, End_Piggyback when it lands). VERA leaves the Foot's
//! `LocomotorState` alone and keeps the pod as the Foot's [`DropPodFlight`];
//! while it is set, FootClass::AI's Process is the pod's
//! (`world::object_turn`).
//!
//! Ledger: Activate draws Scenario `RandomRanged(min, max)` once, then per
//! try `RandomRanged(0, n - 1)` and, unless the try finished the drop,
//! `RandomRanged(0, 7)`; each CreateObject draws what its constructor draws.
//! Every third frame a flying pod with a `DropPodWeapon=` over a cell whose
//! nearest object is not allied draws one raw Scenario direction
//! (`0x0049F420`) and one Main `Next` (`0x004B5F91`). No timers; the landing
//! Limbo makes its own detach calls.
//!
//! RESIDUALS (all rare or dormant in retail data, which sets no DropPod
//! superweapon):
//! - A negative `DropPod.Minimum`/`.Maximum` count makes native loop about
//!   2^32 tries; VERA makes none.
//! - CreateWithDroppod's SetDestination runs the class setter's prologue
//!   (Unit `0x00741970`, Infantry, Aircraft) before the Foot tail; VERA
//!   publishes NavCom alone (the tail's write) and calls the pod's Move_To
//!   the tail would reach. A `Teleporter=` Unit's setter takes its own arm
//!   natively. Its See(0, 0) repeats the Unlimbo's sight reveal and is not
//!   called again.
//! - While the pod flies, the other ILocomotion answers (Is_Moving, the
//!   layer, Move_To from a mission) are the Foot's own locomotor's in VERA;
//!   natively the pod answers and ignores a later Move_To. A Foot whose
//!   Guard finds a target mid-air can thus keep a Drive destination VERA
//!   would not have. Its draw layer is the presentation's.
//! - A landing that misses `DropPod=` item 0 (or item 1 for an OutOfMap pod)
//!   reads past the list natively; VERA shows no pod.

use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::locomotor_type::{MovementZone, SpeedType};
use crate::rules::object_type::ObjectCategory;
use crate::rules::object_type::ResolvedDropPod;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_type::SuperWeaponType;
use crate::sim::anim_class::EffectAnims;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::cell_kernel::nearest_cell_object;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::find_nearby_cell::{
    NearbyArgs, NearbyFootprint, NearbySearchOptions, PassabilityArgs,
};
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::mission::MissionType;
use crate::sim::movement::foot_mark::foot_mark_put;
use crate::sim::movement::ground_pose::foot_set_location_marked;
use crate::sim::movement::ground_pose::set_object_height;
use crate::sim::movement::infantry_entry::{EntryQueryMode, InfantryEntryArgs};
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileCoord;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::superweapon::lightning_storm::LightningStorm;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::WorldMap;
use crate::sim::world::cell_grid;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::ObjectPlacementScope;
use crate::sim::world::mover_can_enter;
use crate::sim::world::{
    FrameEffects, PlacementEvidence, SimSoundEvent, Simulation, UninitContext,
};
use crate::util::native_x87::{NativeF32Bits, X87Chop53 as X, X87Value};

pub(crate) use vera20k_sim_world::sim::superweapon::DropPodFlight;

/// SW_DropPod::Activate (`0x10070E40`) for `owner`'s `sw` at `cell`.
///
/// The types are `DropPod.Types` unless empty, else `[General]
/// DropPodTypes=`; the counts `DropPod.Minimum`/`.Maximum` unless unset,
/// else `DropPodMinimum=`/`DropPodMaximum=`; the veterancy the lower of
/// `DropPod.Veterancy` and `VeteranCap=`. Without types it refuses. It draws
/// the count, then makes three tries per unit: each draws a type (a
/// BuildingType ends the drop), creates it for the owner, raises its
/// veterancy to the value when lower, takes the nearby Wheel cell of the
/// current cell (`MapClass::Find_Nearby_Passable_Cell @ 0x0056DC20` with
/// Normal, 1x1, no zone, gate or target) and lands it there
/// (CreateWithDroppod: [`create_with_drop_pod`], the pod's two Move_To calls
/// ([`Simulation::drop_pod_move_to`]) and [`finish_create_with_drop_pod`]).
/// Unless that finished the drop, a draw picks the first of the eight
/// neighbours of that cell, walked from it, the object may enter
/// (`IsCellOccupied`, vt+0x1AC, `(-1, -1, NULL, 1)`), which becomes the
/// current cell; an object still in limbo is deleted.
pub(super) fn launch(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    sw: &SuperWeaponType,
    cell: (u16, u16),
    registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> bool {
    let Some(config) = rules
        .super_weapon_metadata(&sw.id)
        .map(|metadata| metadata.launch().drop_pod())
    else {
        return false;
    };
    let globals = rules.ares_drop_pod();
    let types = if config.types.is_empty() {
        &globals.types
    } else {
        &config.types
    };
    let minimum = config.minimum.unwrap_or(globals.minimum);
    let maximum = config.maximum.unwrap_or(globals.maximum);
    // 10070EB8..10070ED4: the Rules cap unless the type's value is not
    // above it.
    let wanted = f64::from_bits(config.veterancy.bits());
    let capped = if wanted <= rules.general.veteran_cap {
        wanted
    } else {
        rules.general.veteran_cap
    };
    let veterancy = capped as f32;
    if types.is_empty() {
        log::warn!(
            "DropPod super weapon \"{}\" could not be launched: no types to drop",
            sw.id
        );
        return false;
    }
    let last = i32::try_from(types.len()).map_or(i32::MAX, |count| count - 1);
    let mut target = (cell.0 as i16, cell.1 as i16);
    let mut count = sim.scenario_rng.next_range_i32_inclusive(minimum, maximum);
    for _ in 0..count.wrapping_mul(3).max(0) {
        let index = sim.scenario_rng.next_range_i32_inclusive(0, last);
        let Some(ty) = usize::try_from(index)
            .ok()
            .and_then(|index| types.get(index))
        else {
            break;
        };
        if ty.category == ObjectCategory::Building {
            log::warn!(
                "DropPod super weapon \"{}\" contains building types; aborting",
                sw.id
            );
            break;
        }
        // CreateObject (TechnoType vt+0x8C) for the owner; the reference is
        // a Find of a type the rules hold.
        let Some(object) = rules.object_in_category(ty.category, &ty.id) else {
            continue;
        };
        let Some(id) = sim
            .construct_resolved_object_limbo_at_height(object, owner, 0, 0, 0, 0, rules, effects)
        else {
            continue;
        };
        // 10070F1C..10070F2E: a float compare and store.
        if let Some(entity) = sim.substrate.entities.get_mut(id)
            && f32::from_bits(entity.veterancy.raw().bits()) < veterancy
        {
            entity
                .veterancy
                .inherit_raw(NativeF32Bits::from_bits(veterancy.to_bits()));
        }
        let found = nearby_passable_cell(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &sim.substrate.occupancy,
            &sim.substrate.raw_cell_occupation,
            &sim.substrate.entities,
            &sim.terrain_objects,
            sim.map.zone_grid.as_ref(),
            sim.map.path_grid.as_deref(),
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            sim.session.binary_frame(),
            (i32::from(target.0), i32::from(target.1)),
            NearbyArgs {
                passability: PassabilityArgs {
                    speed_type: SpeedType::Wheel,
                    required_zone_id: None,
                    movement_zone: MovementZone::Normal,
                    bridge_aware_zone: false,
                },
                footprint: NearbyFootprint::SINGLE,
                allow_bridge_cells: false,
                check_height: false,
                require_burrowable: false,
                check_occupancy: false,
                target_cell: None,
                options: NearbySearchOptions {
                    reject_any_overlay: false,
                },
            },
        )
        // An empty search answers the empty cell (`0x0056E79A`).
        .map_or((0, 0), |(x, y)| (x as i16, y as i16));
        let landing = DriveCoord {
            x: i32::from(found.0) * 256 + 128,
            y: i32::from(found.1) * 256 + 128,
            z: 0,
        };
        let landed = if create_with_drop_pod(
            sim.playfield_bounds(),
            &mut sim.substrate,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.debug_tools,
            &sim.object_placement_scope,
            &sim.fog,
            &sim.house_alliances,
            &mut sim.lifecycle_test_events,
            &*sim.team_script_vm,
            &mut sim.houses,
            &mut sim.map,
            &mut sim.power_states,
            &sim.ares_firestorm,
            &sim.trigger_runtime,
            rules,
            id,
            landing,
            registry,
        ) {
            // SetDestination's Foot tail (`0x004D94B0`) reaches the pod's
            // Move_To.
            sim.drop_pod_move_to(id, landing, rules, registry, effects);
            // Locomotor->Move_To(XYZ) (`0x100440C9`).
            sim.drop_pod_move_to(id, landing, rules, registry, effects);
            finish_create_with_drop_pod(
                &mut sim.substrate,
                &sim.interner,
                &sim.houses,
                &sim.map,
                sim.session.binary_frame(),
                rules,
                id,
            )
        } else {
            false
        };
        if landed {
            count -= 1;
            if count == 0 {
                return true;
            }
        }
        let rnd = sim.scenario_rng.next_range_i32_inclusive(0, 7);
        for step in 0..8 {
            let (dx, dy) = crate::util::direction::DIRECTION_DELTAS[((step + rnd) & 7) as usize];
            let neighbour = (
                found.0.wrapping_add(dx as i16),
                found.1.wrapping_add(dy as i16),
            );
            if can_enter(
                sim.playfield_bounds(),
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.entities,
                &sim.substrate.slave_managers,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.debug_tools,
                &sim.fog,
                &sim.house_alliances,
                &*sim.team_script_vm,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                &sim.ares_firestorm,
                rules,
                id,
                neighbour,
                EntryQueryMode::CheckLocomotor,
            ) {
                target = neighbour;
                break;
            }
        }
        // 10071098: a Foot still in limbo failed to land (UnInit, vt+0xF8).
        if sim.substrate.entities.in_limbo(id) {
            sim.discard_constructed_limbo(id, rules, effects);
        }
    }
    true
}

/// The object's IsCellOccupied (vt+0x1AC) at `cell` with `(-1, -1, NULL)`
/// answers 0 (Move::OK).
fn can_enter(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    fog: &FogState,
    alliances: &HouseAlliances,
    teams: &dyn TeamRoster,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    rules: &RuleSet,
    id: u64,
    cell: (i16, i16),
    mode: EntryQueryMode,
) -> bool {
    mover_can_enter(
        playfield_bounds,
        object_placement_scope_depth,
        occupancy,
        raw_occupation,
        entities,
        slave_managers,
        interner,
        terrain_objects,
        session,
        debug_tools,
        fog,
        alliances,
        teams,
        houses,
        terrain,
        overlays,
        ares_firestorm,
        id,
        cell,
        InfantryEntryArgs::REPAIR,
        mode,
        rules,
    )
    .is_ok_and(|code| code == 0)
}

/// TechnoExt::CreateWithDroppod (`0x10044030`) up to its Move_To calls, for
/// the Foot to land at `coord` from a drop pod. Its cell must be open to it
/// (IsCellOccupied with `(-1, -1, NULL, 0)`): false, and the landing does
/// not count, when it is not. Then the pod piggybacks its locomotor, the
/// Foot moves to the coordinate at Z 0 and takes the cell as its
/// destination, whose Foot tail publishes NavCom.
///
/// True owes the pod's Move_To to `coord` twice
/// ([`Simulation::drop_pod_move_to`]), which [`launch`] makes: the Foot
/// tail's, which puts the Foot in the air, then CreateWithDroppod's own
/// (`0x100440C9`), ignored once the pod has a destination. Then
/// [`finish_create_with_drop_pod`] answers whether the landing counts.
#[must_use = "true owes drop_pod_move_to twice, then finish_create_with_drop_pod"]
pub(crate) fn create_with_drop_pod(
    playfield_bounds: Option<PlayfieldBounds>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    object_placement_scope: &ObjectPlacementScope,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    teams: &dyn TeamRoster,
    houses: &mut Houses,
    map: &mut WorldMap,
    power_states: &mut PowerStates,
    ares_firestorm: &FirestormHouses,
    triggers: &TriggerRuntime,
    rules: &RuleSet,
    id: u64,
    coord: DriveCoord,
    registry: Option<&OverlayTypeRegistry>,
) -> bool {
    // GetCellAt(CoordStruct), toward zero.
    let cell = ((coord.x / 256) as i16, (coord.y / 256) as i16);
    if !can_enter(
        playfield_bounds,
        object_placement_scope.depth(),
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
        map.resolved_terrain.as_ref(),
        map.overlay_grid.as_ref(),
        ares_firestorm,
        rules,
        id,
        cell,
        EntryQueryMode::SkipLocomotor,
    ) {
        return false;
    }
    let Some(entity) = substrate.entities.get_mut(id) else {
        return false;
    };
    let start_frame = session.binary_frame();
    entity.begin_ares_drop_pod(start_frame);
    foot_set_location_marked(
        playfield_bounds,
        object_placement_scope.depth(),
        substrate,
        interner,
        session,
        fog,
        lifecycle_test_events,
        houses,
        &mut map.zone_grid,
        &mut map.path_grid,
        &map.structure_navigation_cells,
        &mut map.resolved_terrain,
        &mut map.overlay_grid,
        power_states,
        triggers,
        id,
        DriveCoord {
            x: coord.x,
            y: coord.y,
            z: 0,
        },
        rules,
        registry,
    );
    // SetDestination(cell, true) (vt+0x480), through the Foot tail
    // (`0x004D94B0`) to the active locomotor's Move_To: the pod's, which the
    // caller makes.
    if let Some(entity) = substrate.entities.get_mut(id) {
        crate::sim::movement::navcom::publish_nav_com(
            entity,
            NavTargetRef::cell(cell.0 as u16, cell.1 as u16),
        );
    }
    true
}

/// The rest of CreateWithDroppod (`0x10044030`) after its two Move_To calls:
/// the Foot faces north and, out of limbo, queues Guard and commences it.
/// Answers whether the landing counts.
fn finish_create_with_drop_pod(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    houses: &Houses,
    map: &WorldMap,
    binary_frame: u32,
    rules: &RuleSet,
    id: u64,
) -> bool {
    // Facing.set(DirStruct()) (`0x100440D9..0x100440F3`).
    let Some((_, mut hot)) = substrate.entities.hot_slot_mut(id) else {
        return false;
    };
    hot.body_facing_mut().snap(0, binary_frame);
    if hot.status().in_limbo() {
        return false;
    }
    crate::sim::world::queue_and_commence(
        substrate,
        interner,
        houses,
        map.resolved_terrain.as_ref(),
        binary_frame,
        id,
        MissionType::Guard,
        rules,
    );
    true
}

/// `DropPodHeight / tan(DropPodAngle)` (`0x004B60CD..0x004B60E4`): FILD,
/// `Math::TanFromTable4096 @ 0x004CAD50`, FDIVR. `None` for an angle the x87
/// cannot load or a zero tangent.
fn entry_run(height: i32, angle: crate::util::native_x87::NativeF64Bits) -> Option<X87Value> {
    let tangent = crate::util::native_trig::native_tan_from_table(X::load_f64(angle).ok()?);
    X::div(X::load_i32(height), tangent).ok()
}

/// `Move_To`'s entry point and OutOfMap flag. Stock gamemd (`0x004B60F8`)
/// tests the entry point after adding `height / tan(angle)`; Phobos' hook
/// (`0x4B607D`) tests the landing coordinate first. `phobos` selects between
/// the two, so stock and Ares keep their native edge behavior.
pub(crate) fn drop_pod_entry(
    destination: DriveCoord,
    height: i32,
    angle: crate::util::native_x87::NativeF64Bits,
    phobos: bool,
    bounds: Option<PlayfieldBounds>,
    terrain: Option<&ResolvedTerrainGrid>,
) -> Option<(DriveCoord, bool)> {
    let run = entry_run(height, angle)?;
    let mut start = DriveCoord {
        x: X::ftol_i32_low_masked(X::add(run, X::load_i32(destination.x))),
        y: destination.y,
        z: destination.z.wrapping_add(height),
    };
    let check = if phobos {
        (destination.x, destination.y, destination.z)
    } else {
        (start.x, start.y, start.z)
    };
    let out_of_map = !crate::sim::cell_rect::cell_is_in_playfield_leptons(check, bounds, terrain);
    if out_of_map {
        start.x = X::ftol_i32_low_masked(X::sub(X::load_i32(destination.x), run));
    }
    Some((start, out_of_map))
}

/// AnimTypeClass::Find's answer for `name` (case-insensitive) is a type.
fn anim_type_exists(rules: &RuleSet, name: &str) -> bool {
    (0..)
        .map_while(|index| rules.anim_type_name_by_index(index))
        .any(|anim| anim.eq_ignore_ascii_case(name))
}

/// This Foot's `DroppodTypeClass` over the Ares/stock globals. A Phobos game
/// reads the per-type values; a stock game uses the globals alone, even when
/// its rules text happens to carry `DropPod.*` keys.
fn resolve_drop_pod<'a>(rules: &'a RuleSet, type_id: &str) -> ResolvedDropPod<'a> {
    let globals = rules.ares_drop_pod();
    if rules.phobos()
        && let Some(object) = rules.object(type_id)
    {
        object.phobos_drop_pod().resolve(globals)
    } else {
        ResolvedDropPod::from_globals(globals)
    }
}

/// Phobos gives every pod anim the Foot's house
/// (`AnimExt::SetAnimOwnerHouseKind`), and `Trailer.Attached=` also binds it
/// to the Foot (`SetOwnerObject`).
fn own_drop_pod_anim(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    pod: u64,
    anim: crate::sim::anim_class::AnimId,
    attached: bool,
    rules: &RuleSet,
) {
    if let Some(house) = substrate.entities.get(pod).map(|entity| entity.owner()) {
        substrate.set_anim_owner_house(anim, house);
    }
    if attached {
        let _ = crate::sim::anim_class::set_anim_owner_object(
            substrate,
            interner,
            terrain_objects,
            resolved_terrain,
            anim,
            Some(pod),
            rules,
        );
    }
}

/// A pod anim at `at`, owned by the pod's house; `attached` also binds it
/// to the Foot (`Trailer.Attached=`). Takes the owners it uses rather than
/// the world, so this stays callable from the object pass.
fn spawn_drop_pod_anim(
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
    waves: &mut WaveStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    pod: u64,
    anim: &str,
    at: [i32; 3],
    attached: bool,
) -> Option<crate::sim::anim_class::AnimId> {
    let spawned = super::spawn_super_anim(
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
        waves,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        anim,
        at,
    )?;
    own_drop_pod_anim(
        substrate,
        interner,
        terrain_objects,
        resolved_terrain.as_ref(),
        pod,
        spawned,
        attached,
        rules,
    );
    Some(spawned)
}

impl Simulation {
    /// DropPodLocomotionClass::Move_To (`0x004B6040`) for the pod carrying
    /// `id`. Only the first call acts: the destination is `to` on its ground
    /// (`0x00578080`), and the Foot enters `DropPodHeight=` above it, run
    /// back along `DropPodAngle=` toward +X, or toward -X with OutOfMap when
    /// that point is outside the playfield (`0x005785F0`; Phobos tests the
    /// landing point instead). The Foot is put there and Unlimbo'd
    /// (vt+0xD8, facing 0x80); a refused Unlimbo is
    /// tried once more and does nothing else. A placed Foot is put there
    /// again, snaps its body to 0x8000 (`0x004C9300`) and shows
    /// `AtmosphereEntry=`, which Ares 1005C870 (hook 0x4B619F) skips when it
    /// is unset.
    pub(crate) fn drop_pod_move_to(
        &mut self,
        id: u64,
        to: DriveCoord,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(pod) = self
            .substrate
            .entities
            .get(id)
            .and_then(|entity| entity.ares_drop_pod())
        else {
            return;
        };
        if pod.destination().is_some() {
            return;
        }
        let Some(type_id) = self
            .substrate
            .entities
            .get(id)
            .map(|entity| self.interner.resolve(entity.type_ref()).to_owned())
        else {
            return;
        };
        let drop_pod = resolve_drop_pod(rules, &type_id);
        let ground = self.map.resolved_terrain.as_ref().map_or(0, |terrain| {
            crate::sim::movement::ground_pose::query_ground_height(
                &NativeCellQuery::canonical(terrain),
                to,
            )
            .unwrap_or(0)
        });
        let destination = DriveCoord { z: ground, ..to };
        let phobos_pod = rules.phobos() && rules.object(&type_id).is_some();
        let Some((start, out_of_map)) = drop_pod_entry(
            destination,
            drop_pod.height,
            drop_pod.angle,
            phobos_pod,
            self.playfield_bounds(),
            self.map.resolved_terrain.as_ref(),
        ) else {
            return;
        };
        if let Some(pod) = self
            .substrate
            .entities
            .get_mut(id)
            .and_then(|entity| entity.ares_drop_pod_mut())
        {
            pod.assign_landing(destination, out_of_map);
        }
        foot_set_location_marked(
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
            start,
            rules,
            registry,
        );
        let placed = self
            .reveal_constructed_object_at_coord_with_overlay_context(
                id,
                start,
                0x80,
                PlacementEvidence::EvaluateMark,
                rules,
                registry,
                effects,
            )
            .is_some();
        if !placed {
            // 0x004B61DE: the second Unlimbo's answer is not read.
            let _ = self.reveal_constructed_object_at_coord_with_overlay_context(
                id,
                start,
                0x80,
                PlacementEvidence::EvaluateMark,
                rules,
                registry,
                effects,
            );
            return;
        }
        foot_set_location_marked(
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
            start,
            rules,
            registry,
        );
        let frame = self.session.binary_frame();
        if let Some(body_facing) = self.substrate.entities.body_facing_mut(id) {
            body_facing.snap(0x8000, frame);
        }
        if let Some(anim) = drop_pod.atmosphere_entry {
            spawn_drop_pod_anim(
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
                id,
                anim,
                [start.x, start.y, start.z],
                false,
            );
        }
    }

    /// DropPodLocomotionClass::Process (`0x004B5B70`) for the pod carrying
    /// `id`, from FootClass::AI.
    ///
    /// In the air (GetHeight, vt+0x1C8, above 0) the Foot moves
    /// `max(height / 10 + 2, DropPodSpeed=)` along `DropPodAngle=`
    /// (`Math::CosFromTable`/`SinFromTable`, ftol): down, and toward -X, or
    /// +X for an OutOfMap pod. Ares 1005C8B0 (hook 0x4B5EB0) then leaves
    /// `[General] DropPodTrailer=` (unset: `SMOKEY`) at the old Location
    /// every sixth frame, with or without a weapon. With a `DropPodWeapon=`,
    /// every third frame, unless the nearest object of the destination's
    /// cell (`0x0047C3D0`) is an ally's (`0x004F9A90`, none is not), it
    /// strafes a random point 0x55 leptons from the destination
    /// ([`drop_pod_strafe`]).
    ///
    /// On the ground it lands (`0x004B5C8D..0x004B5E92`): SetHeight(0),
    /// Limbo, End_Piggyback, Unlimbo at the Location facing 0. A refused
    /// Unlimbo leaves the Foot in limbo and blows 100 `C4Warhead=` there;
    /// otherwise `DropPodPuff=` and `DropPod=` item 0 (item 1 when OutOfMap)
    /// play at the Location, and the Foot runs Mark(DOWN), SetHeight(0),
    /// Enter_Idle_Mode(0, 1), Commence and Scatter(NULL, 0, 0).
    ///
    /// Either arm's blast, the strafe's or the refused landing's
    /// ([`DropPodBlast`]), is the Process's last act, made here.
    pub(crate) fn process_drop_pod_locomotor(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some((entity, status)) = self.substrate.entities.get_with_status(id) else {
            return;
        };
        let Some(pod) = entity.ares_drop_pod() else {
            return;
        };
        let terrain = self.map.resolved_terrain.as_ref();
        let location =
            crate::sim::movement::ground_pose::object_location(entity, status.on_bridge(), terrain);
        let height = crate::sim::movement::air_movement::current_fly_height(
            entity,
            status.on_bridge(),
            terrain,
        );
        let type_id = self.interner.resolve(entity.type_ref()).to_owned();
        let drop_pod = resolve_drop_pod(rules, &type_id);
        let blast = if height <= 0 {
            self.land_drop_pod(id, pod, drop_pod, rules, registry, effects)
        } else {
            fly_drop_pod(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &mut self.substrate,
                &mut self.interner,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &self.object_placement_scope,
                &mut self.scenario_rng,
                &mut self.main_rng,
                &mut self.native_unique_ids,
                &self.fog,
                &self.house_alliances,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.houses,
                &mut self.map,
                &mut self.dirty_cells,
                &mut self.power_states,
                &mut self.alpha_shapes,
                &self.trigger_runtime,
                id,
                pod,
                location,
                height,
                drop_pod,
                rules,
                registry,
            )
        };
        let Some(blast) = blast else {
            return;
        };
        self.apply_drop_pod_blast(id, blast, rules, registry, effects);
    }

    /// `Apply_area_damage(coord, damage, Foot, warhead, 1, NULL)`, then the
    /// warhead's explosion there. Both the flight strafe and the landing
    /// `DropPod.Weapon.HitLandOnly=` blast go through this one path.
    fn apply_drop_pod_blast<'r>(
        &mut self,
        id: u64,
        blast: DropPodBlast<'r>,
        rules: &'r RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        let warhead_ref = self.interner.intern(&blast.warhead.id);
        let receipt = crate::sim::combat::world_receiver::apply_area_damage(
            self,
            rules,
            registry,
            blast.coord,
            blast.damage,
            blast.warhead,
            true,
            (id, None, warhead_ref),
            effects,
        );
        drop_pod_explosion(
            &mut self.substrate,
            &mut self.interner,
            &mut self.terrain_objects,
            &self.ore_growth_config,
            &mut self.ore_growth_state,
            &self.session,
            &self.object_placement_scope,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &mut self.projectiles,
            &mut self.waves,
            &mut self.houses,
            &self.effect_anims,
            &mut self.map,
            &mut self.dirty_cells,
            &self.lightning_storm,
            &mut self.alpha_shapes,
            blast,
            receipt.crit_active,
            rules,
        );
    }
}

/// The flight arm of [`Simulation::process_drop_pod_locomotor`] for the
/// pod carrying `id` at `location`, `height` above the ground: the move,
/// the trailer every sixth frame and, with a `DropPodWeapon=`, the strafe
/// every third. Answers the strafe's blast ([`drop_pod_strafe`]), which
/// that caller makes.
#[must_use = "blast it: apply_area_damage, then drop_pod_explosion"]
fn fly_drop_pod<'r>(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut SimRng,
    main_rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &mut Houses,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    alpha_shapes: &mut AlphaShapes,
    triggers: &TriggerRuntime,
    id: u64,
    pod: DropPodFlight,
    location: DriveCoord,
    height: i32,
    drop_pod: ResolvedDropPod<'r>,
    rules: &'r RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) -> Option<DropPodBlast<'r>> {
    let Ok(angle) = X::load_f64(drop_pod.angle) else {
        return None;
    };
    let speed = X::load_i32((height / 10 + 2).max(drop_pod.speed));
    let trig = crate::util::retail_trig::TrigTable::embedded();
    let run = X::mul(trig.cos_from_table(angle), speed);
    let x = if pod.out_of_map() {
        X::add(run, X::load_i32(location.x))
    } else {
        X::sub(X::load_i32(location.x), run)
    };
    let drop = X::mul(trig.sin_from_table(angle), speed);
    let moved = DriveCoord {
        x: X::ftol_i32_low_masked(x),
        y: location.y,
        z: X::ftol_i32_low_masked(X::sub(X::load_i32(location.z), drop)),
    };
    foot_set_location_marked(
        playfield_bounds,
        object_placement_scope.depth(),
        substrate,
        interner,
        session,
        fog,
        lifecycle_test_events,
        houses,
        &mut map.zone_grid,
        &mut map.path_grid,
        &map.structure_navigation_cells,
        &mut map.resolved_terrain,
        &mut map.overlay_grid,
        power_states,
        triggers,
        id,
        moved,
        rules,
        registry,
    );
    let frame = session.binary_frame();
    let spawn_trailer = if rules.phobos() {
        let delay = drop_pod.trailer_spawn_delay.max(1) as u32;
        delay <= 1 || pod.elapsed(frame) % delay == 1
    } else {
        frame % 6 == 0
    };
    if spawn_trailer {
        // An unset trailer takes AnimTypeClass::Find("SMOKEY"), null
        // when no such type exists.
        let trailer = match drop_pod.trailer {
            Some(trailer) => trailer,
            None => anim_type_exists(rules, "SMOKEY").then_some("SMOKEY"),
        };
        if let Some(trailer) = trailer
            && let Some(spawned) = super::spawn_super_anim(
                object_placement_scope.depth(),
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
                waves,
                &mut map.resolved_terrain,
                &map.shared_cell_dummy,
                &mut map.overlay_grid,
                &mut map.smudge_grid,
                dirty_cells,
                alpha_shapes,
                rules,
                trailer,
                [location.x, location.y, location.z],
            )
        {
            own_drop_pod_anim(
                substrate,
                interner,
                terrain_objects,
                map.resolved_terrain.as_ref(),
                id,
                spawned,
                drop_pod.trailer_attached,
                rules,
            );
        }
    }
    if drop_pod.weapon_hit_land_only {
        return None;
    }
    let (Some(weapon), Some(destination)) = (drop_pod.weapon, pod.destination()) else {
        return None;
    };
    let rof = rules
        .weapon(weapon)
        .map_or(3, |weapon| weapon.rof.max(3))
        .unsigned_abs();
    let strafe = if rules.phobos() {
        pod.elapsed(frame) % rof == 1
    } else {
        frame % 3 == 0
    };
    if !strafe {
        return None;
    }
    drop_pod_strafe(
        playfield_bounds,
        playfield_size_height,
        &substrate.occupancy,
        &substrate.entities,
        interner,
        rng,
        main_rng,
        alliances,
        sounds,
        map,
        id,
        weapon,
        destination,
        moved,
        rules,
    )
}

/// A blast the pod owes: `Apply_area_damage(coord, damage, Foot, warhead,
/// 1, NULL)`, then the warhead's explosion for that damage on Clear at the
/// coordinate ([`drop_pod_explosion`]). The strafe's
/// ([`drop_pod_strafe`]) or a refused landing's, 100 `C4Warhead=`
/// ([`Simulation::land_drop_pod`]); [`Simulation::process_drop_pod_locomotor`]
/// makes both.
#[derive(Clone, Copy)]
struct DropPodBlast<'r> {
    coord: ProjectileCoord,
    damage: i32,
    warhead: &'r crate::rules::warhead_type::WarheadType,
}

/// `0x004B5F29..0x004B602D`: the pod's `DropPodWeapon=` strafe. A
/// nearest object of the destination's ground list that is an ally's
/// spares the frame. Otherwise the hit is `0x0049F420(destination, 0x55,
/// 0)`; a Main `Next` picks `Report=` (Ares 1005C890, hook 0x4B5F9E:
/// none without sounds) played at the pod's new Location;
/// `Apply_area_damage @ 0x00489280` deals twice the weapon's Damage with
/// its Warhead from the Foot, and the Warhead's explosion for that damage
/// on Clear plays there (`0x0048A4F0`, `0x2600`). Answers that blast at
/// the hit ([`DropPodBlast`]), which
/// [`Simulation::process_drop_pod_locomotor`] makes.
#[must_use = "blast it: apply_area_damage, then drop_pod_explosion"]
fn drop_pod_strafe<'r>(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    rng: &mut SimRng,
    main_rng: &mut SimRng,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<SimSoundEvent>,
    map: &WorldMap,
    id: u64,
    weapon_name: &str,
    destination: DriveCoord,
    location: DriveCoord,
    rules: &'r RuleSet,
) -> Option<DropPodBlast<'r>> {
    let owner = entities.get(id).map(|entity| entity.owner())?;
    let nearest_owner =
        Simulation::map_coord_cell(&map.resolved_terrain, destination.x, destination.y)
            .and_then(|cell| {
                nearest_cell_object(
                    occupancy,
                    entities,
                    cell,
                    crate::sim::movement::locomotor::MovementLayer::Ground,
                    None,
                )
            })
            .and_then(|object| entities.get(object))
            .map(|object| object.owner());
    if nearest_owner.is_some_and(|other| {
        crate::sim::combat::combat_weapon::is_ally_by_object(
            Some(alliances),
            interner,
            owner,
            other,
        )
    }) {
        return None;
    }
    let (x, y) = crate::sim::combat::inviso_scatter::random_direction_coord(
        cell_grid(
            playfield_bounds,
            playfield_size_height,
            map.resolved_terrain.as_ref(),
        ),
        rng,
        destination.x,
        destination.y,
        0x55,
        crate::sim::combat::inviso_scatter::RandomDirectionSnap::Preserve,
    );
    let hit = ProjectileCoord::new(x, y, destination.z);
    let weapon = rules.weapon(weapon_name);
    let draw = main_rng.next_u32();
    if let Some(sound) = weapon.and_then(|weapon| {
        let count = weapon.report.len();
        (count != 0).then(|| weapon.report[draw as usize % count].as_str())
    }) {
        sounds.emit(SimSoundEvent::voc_at_world_coord(
            rules.sound_name(sound),
            crate::sim::anim_class::AnimWorldCoord {
                x: location.x,
                y: location.y,
                z: location.z,
            },
        ));
    }
    let damage = weapon.map_or(0, |weapon| weapon.damage) << 1;
    // A weapon without a Warhead leaves Apply_area_damage (`0x004892D7`)
    // and the selection (`0x0048A4FF`) inert.
    let warhead = weapon
        .and_then(|weapon| weapon.warhead.as_deref())
        .and_then(|name| rules.warhead(name))?;
    Some(DropPodBlast {
        coord: hit,
        damage,
        warhead,
    })
}

/// A blast's second half, after its `Apply_area_damage`, whose
/// `crit_active` it reads: the warhead's explosion for the blast's damage
/// on Clear at its coordinate (`0x0048A4F0`, flags `0x2600`, the
/// `0x0048ACE0` Z adjust).
fn drop_pod_explosion(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &mut Houses,
    effect_anims: &EffectAnims,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    lightning_storm: &LightningStorm,
    alpha_shapes: &mut AlphaShapes,
    blast: DropPodBlast<'_>,
    crit_active: bool,
    rules: &RuleSet,
) {
    if let Some(effect) = crate::sim::combat::detonation_anim::explosion_effect(
        interner,
        rng,
        map.resolved_terrain.as_ref(),
        &map.shared_cell_dummy,
        lightning_storm,
        rules,
        blast.warhead,
        blast.damage,
        0,
        blast.coord,
        blast.coord,
        crit_active,
    ) {
        crate::sim::world::damage_consequences::admit_explosion_effect(
            object_placement_scope.depth(),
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
            waves,
            houses,
            effect_anims,
            &mut map.resolved_terrain,
            &map.shared_cell_dummy,
            &mut map.overlay_grid,
            &mut map.smudge_grid,
            dirty_cells,
            alpha_shapes,
            rules,
            effect,
        );
    }
}

impl Simulation {
    /// The landing arm of [`Simulation::process_drop_pod_locomotor`]. A
    /// refused Unlimbo answers its 100 `C4Warhead=` blast at the Location,
    /// which that caller makes.
    #[must_use = "blast it: apply_area_damage, then drop_pod_explosion"]
    fn land_drop_pod<'r>(
        &mut self,
        id: u64,
        pod: DropPodFlight,
        drop_pod: ResolvedDropPod<'r>,
        rules: &'r RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Option<DropPodBlast<'r>> {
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
            0,
            rules,
            effects,
        );
        let Some((entity, status)) = self.substrate.entities.get_with_status(id) else {
            return None;
        };
        let location = crate::sim::movement::ground_pose::object_location(
            entity,
            status.on_bridge(),
            self.map.resolved_terrain.as_ref(),
        );
        let _ = self.techno_limbo_with_context(id, UninitContext::new(rules).with_effects(effects));
        if let Some(entity) = self.substrate.entities.get_mut(id) {
            entity.end_ares_drop_pod();
        }
        let placed = self
            .reveal_constructed_object_at_coord_with_overlay_context(
                id,
                location,
                0,
                PlacementEvidence::EvaluateMark,
                rules,
                registry,
                effects,
            )
            .is_some();
        let at = [location.x, location.y, location.z];
        if !placed {
            return rules
                .warhead(&rules.bridge_warheads.c4_name)
                .map(|c4| DropPodBlast {
                    coord: ProjectileCoord::new(at[0], at[1], at[2]),
                    damage: 100,
                    warhead: c4,
                });
        }
        if let Some(puff) = drop_pod.puff {
            spawn_drop_pod_anim(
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
                id,
                puff,
                at,
                false,
            );
        }
        if let Some(anim) = drop_pod.ground_anim[usize::from(pod.out_of_map())] {
            spawn_drop_pod_anim(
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
                id,
                anim,
                at,
                false,
            );
        }
        // Phobos fires `DropPod.Weapon.HitLandOnly=` here, after Unlimbo and
        // the ground anims but before `Mark(DOWN)` and `Scatter`: the blast
        // may damage the Foot where it landed.
        if drop_pod.weapon_hit_land_only
            && let Some(blast) = drop_pod
                .weapon
                .and_then(|name| rules.weapon(name))
                .and_then(|weapon| {
                    let warhead = weapon
                        .warhead
                        .as_deref()
                        .and_then(|name| rules.warhead(name))?;
                    Some(DropPodBlast {
                        coord: ProjectileCoord::new(at[0], at[1], at[2]),
                        damage: weapon.damage,
                        warhead,
                    })
                })
        {
            self.apply_drop_pod_blast(id, blast, rules, registry, effects);
        }
        // Mark(DOWN) refuses the Foot the Unlimbo marked.
        let _ = foot_mark_put(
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
            rules,
            registry,
        );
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
            0,
            rules,
            effects,
        );
        crate::sim::world::enter_idle_mode(self, id, rules, registry, effects);
        let now = self.session.binary_frame();
        let _ = self.substrate.mission_commence_exact(id, now);
        if let Err(error) = self.scatter(
            id,
            None,
            crate::sim::movement::ScatterFlags::new(false, false),
            rules,
            registry,
            effects,
        ) {
            log::debug!("landed drop pod {id} Scatter failed: {error}");
        }
        None
    }
}
