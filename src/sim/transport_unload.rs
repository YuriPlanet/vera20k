//! Transport passenger unload — the Unload mission handlers for vehicle and
//! aircraft transports (`Passengers > 0`).
//!
//! Vehicle: the `Type+0x5E0 > 0` branch of `UnitClass::Mission_Unload @
//! 0x0073D630` (vtable `+0x23C` at `0x007F5EAC`), states on `unit+0xBC`
//! through the jump table at `0x0073E5C0`, body `0x0073D70E`..`0x0073DCCE`.
//! Aircraft: `AircraftClass::Mission_Unload @ 0x004151E0` (vtable `+0x23C`
//! at `0x007E24E0`).
//!
//! Every dispatch that does not `return 10` / `return 1` early exits through
//! the common epilogue `ftol([Unload] Rate × 900) + RandomRanged(0, 2)`
//! (`0x0073E289`..`0x0073E2B5`; aircraft tail at the end of `0x004151E0`), so
//! one passenger leaves per 14..16 frames on stock `[Unload] Rate=.016`.
//!
//! Depends on `sim/`, `rules/`, `map/` only — never render/ui/audio/net.

use crate::map::entities::EntityCategory;
use crate::rules::locomotor_type::{LocomotorKind, MovementZone, SpeedType};
use crate::rules::ruleset::RuleSet;
use crate::sim::aircraft::carryall::is_carryall;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::ares_tunnel::ares_tunnel_type;
use crate::sim::cell_kernel::nearest_cell_object;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::DriveCoord;
use crate::sim::entity_store::EntityStore;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint, PassabilityArgs};
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::retask::queue_order_mission;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::bump_crush;
use crate::sim::movement::foot_mark::foot_pick_up;
use crate::sim::movement::foot_mark::foot_place_down;
use crate::sim::movement::infantry_entry::InfantryEntryArgs;
use crate::sim::movement::locomotion::power::locomotor_power_off;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::passenger::{
    DepartureFailure, DepartureRoute, depart_cargo_head, exit_cell_position,
    release_unloading_passenger,
};
use crate::sim::pathfinding::LandType;
use crate::sim::pathfinding::PathGrid;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::terrain_cell_level;
use crate::sim::world::unlimbo_class_entry;
use crate::sim::world::{
    FrameChannel, FrameEffects, PlacementEvidence, SimSoundEvent, Simulation, UninitContext,
    WorldMap,
};
use crate::util::direction::DIRECTION_DELTAS;
use crate::util::direction_tables::{dir_from_facing16, round_facing16_to_8};

/// `DAT_008458D0`: `[4, 5, 6, 7, 0, 1, 2, 3]` — the octant the transport
/// turns to so that its REAR faces the chosen exit cell.
const fn opposite_octant(octant: usize) -> usize {
    (octant + 4) & 7
}

/// Handler states on `unit+0xBC` (`MissionCom::handler_state`).
const STATE_PICK_EXIT: u32 = 0;
const STATE_TURNING: u32 = 1;
const STATE_EJECT: u32 = 3;
const STATE_DONE: u32 = 4;

/// Aircraft handler states on `aircraft+0xBC`. Native state 1 (written only
/// at `0x0041541F`, inside the NavCom arm) is not ported with the rest of
/// that arm (the NavCom residual on [`mission_unload`]).
const AIR_STATE_CHECK_LANDED: u32 = 0;
const AIR_STATE_WAIT_STOP: u32 = 2;
const AIR_STATE_EJECT: u32 = 3;
const AIR_STATE_RESET: u32 = 4;

/// Early return `0xA` — "still moving / driving to land, ask again in 10".
const WAIT_MOVING_FRAMES: i32 = 10;

/// `ftol([Unload] Rate × 900) + RandomRanged(0, 2)` on the Scenario stream
/// (`Random__RandomRanged` at `0x0073E2B0` on `*(0x00A8B230)+0x218`). The
/// base is computed FIRST and consumes no RNG; the draw follows.
pub(crate) fn unload_epilogue(
    scenario_rng: &mut SimRng,
    substrate: &ObjectSubstrate,
    rules: &RuleSet,
    id: u64,
) -> i32 {
    Simulation::mission_rate_epilogue_for(scenario_rng, substrate, rules, id, MissionType::Unload)
}

/// Whether this entity's type takes the transport branch of the Unit Unload
/// handler (`Type+0x5E0 Passengers > 0`, gate at `0x0073D6EC`).
pub(crate) fn is_vehicle_transport_type(
    interner: &StringInterner,
    entity: &GameEntity,
    rules: &RuleSet,
) -> bool {
    interner
        .object_type(entity.type_ref(), rules)
        .is_some_and(|obj| obj.passengers > 0)
}

fn cell_from(base: (u16, u16), delta: (i32, i32)) -> Option<(u16, u16)> {
    let x = i32::from(base.0) + delta.0;
    let y = i32::from(base.1) + delta.1;
    (x >= 0 && y >= 0 && x <= i32::from(u16::MAX) && y <= i32::from(u16::MAX))
        .then_some((x as u16, y as u16))
}

/// Object `0x005F5F00` for `object`: its current cell's signed level, plus
/// four on a bridge. Without map cells, 0.
fn object_cell_height(
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    object: &GameEntity,
    status: crate::sim::entity_store::HotStatus,
) -> i32 {
    resolved_terrain.map_or(0, |terrain| {
        let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
        crate::sim::movement::ground_pose::query_object_cell_height(
            &cells,
            crate::sim::movement::ground_pose::position_world_coord(&object.position),
            status.on_bridge(),
        )
    })
}

/// Terrain level of a cell for the reveal Z, or the transport's own Z.
fn cell_level_or(
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    cell: (u16, u16),
    fallback: u8,
) -> u8 {
    terrain_cell_level(terrain, cell.0, cell.1).unwrap_or(fallback)
}

/// The scans' skip of an accepted exit cell (Mission_Unload `0x0073D9EB`,
/// `CellClass+0x140 & 0x100`, the structural bridge flag). VERA also asks
/// the PathGrid, whose flag adds decks without that bit
/// (`project_terrain_path_cell`).
fn cell_has_structural_bridge(
    path_grid: Option<&PathGrid>,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    cell: (u16, u16),
) -> bool {
    path_grid
        .and_then(|grid| grid.cell(cell.0, cell.1))
        .is_some_and(|c| c.has_structural_bridge())
        || resolved_terrain
            .and_then(|terrain| terrain.cell(cell.0, cell.1))
            .is_some_and(|c| c.bridge_facts.has_structural_bridge())
}

/// One octant candidate of the exit-cell scorer `FUN_00740B60` (UnitClass
/// vtable `+0x304`, called with a NULL passenger at `0x0073D7F4`), at the
/// canonical Cell (`0x00740C7E..0x00740D04`). The cell is open when:
/// - its land row gives Foot speed (`+0xEC` into `0x0089EA40`, `FCOMP 0.0`);
/// - its raw ground occupation (`+0x124`) has no vehicle or building bit
///   (`& 0xE0`) and not all five infantry bits (`& 0x1F == 0x1F`);
/// - the nearest object of its ground list (`CellClass::Find_Nearest_Object
///   @ 0x0047C3D0` from (0, 0)), when there is one, belongs to an ally of the
///   transport's House (`HouseClass::Is_Ally` by object, `0x004F9A90`).
///
/// Without map cells no cell is open.
fn octant_cell_open(
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    cell: (u16, u16),
    transport_owner: crate::sim::intern::InternedId,
    speed_type: SpeedType,
) -> bool {
    let Some(terrain) = resolved_terrain else {
        return false;
    };
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    let native = cells.lookup((cell.0 as i16, cell.1 as i16));
    if terrain
        .land_speed_costs(cells.land_type(native))
        .cost_for_speed_type(speed_type)
        .is_some_and(|cost| cost.is_zero())
    {
        return false;
    }
    let raw = raw_occupation.bits_at(
        crate::sim::occupancy::RawCellKey::from_native(terrain, native),
        MovementLayer::Ground,
    );
    if raw & 0xE0 != 0 || raw & 0x1F == 0x1F {
        return false;
    }
    nearest_cell_object(occupancy, entities, cell, MovementLayer::Ground, None)
        .and_then(|id| entities.get(id))
        .is_none_or(|object| alliances.is_allied(interner, transport_owner, object.owner()))
}

/// `FUN_00740B60` with a NULL passenger: score the eight neighbour cells and
/// return `(exit cell, octant the transport must FACE)`.
///
/// Per octant (`0x00740BB0`..`0x00740D5B`): `0x80` when the cell is open,
/// `-0x80` otherwise; minus the absolute difference between the octant's
/// 8-bit facing (`(char)(octant << 5)`) and the 8-bit facing of the
/// transport's REAR (`(char)(((facing16 + 0x7FFF) >> 7 + 1) >> 1)`), both
/// taken as SIGNED bytes before the subtraction (so the south octant reads
/// `-128`, not `128`); octant 4 (S) is penalised by a further `-100`
/// (`0x00740D3B`). The first strictly-greatest score wins (`local_38 < score`,
/// initial `-1`). Only a positive best writes a cell (`0x00740D7E`); the
/// returned octant is `DAT_008458D0[best]` = the opposite octant, so the
/// transport ends up with its back to the exit.
///
/// The `UnitType+0xC94` (`IsTrain=`) override that returns the current facing
/// octant instead (`0x00740DC5`) is not represented: no stock YR unit sets
/// the key and it is not parsed.
pub(crate) fn pick_exit_octant(
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    binary_frame: u32,
    entity: &GameEntity,
) -> Option<((u16, u16), usize)> {
    pick_exit_octant_for_speed(
        occupancy,
        raw_occupation,
        entities,
        interner,
        alliances,
        terrain,
        binary_frame,
        entity,
        SpeedType::Foot,
    )
}

fn pick_exit_octant_for_speed(
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    binary_frame: u32,
    entity: &GameEntity,
    speed_type: SpeedType,
) -> Option<((u16, u16), usize)> {
    let owner = entity.owner();
    let base = (entity.position.rx(), entity.position.ry());
    // `0x00740B9F..BAD`: the body's `Current()` (`+0x388`), full 16 bits.
    let facing16 = entities
        .body_facing_current(entity.stable_id(), binary_frame)
        .unwrap_or(0);
    let rear16 = facing16.wrapping_add(0x7FFF);
    let rear8 = i32::from(round_facing16_to_8(rear16) as i8);

    let mut best_score: i32 = -1;
    let mut best_octant: usize = 0;
    for (octant, &delta) in DIRECTION_DELTAS.iter().enumerate() {
        let open = cell_from(base, delta).is_some_and(|cell| {
            octant_cell_open(
                occupancy,
                raw_occupation,
                entities,
                interner,
                alliances,
                terrain,
                cell,
                owner,
                speed_type,
            )
        });
        let mut score: i32 = if open { 0x80 } else { -0x80 };
        let dir8 = i32::from(((octant as u32) << 5) as u8 as i8);
        score -= (dir8 - rear8).abs();
        if octant == 4 {
            score -= 100;
        }
        if best_score == -1 || best_score < score {
            best_score = score;
            best_octant = octant;
        }
    }
    if best_score <= 0 {
        return None;
    }
    let cell = cell_from(base, DIRECTION_DELTAS[best_octant])?;
    Some((cell, opposite_octant(best_octant)))
}

/// The passenger's own `Can_Enter_Cell` (vtable `+0x1AC`,
/// [`EntryReadContext::foot_can_enter`]) at one exit-scan cell, called with no
/// previous cell and mode 1; zero is "may enter". Mode 1 changes no answer
/// ([`EntryQueryMode`](crate::sim::movement::infantry_entry::EntryQueryMode)).
/// The scans pass:
/// - vehicle Mission_Unload (`0x0073D994` two cells out, then `0x0073D9C2`
///   the exit cell): the octant and the transport's Object `0x005F5F00`
///   height;
/// - the Bio Reactor's `Mission_Unload @ 0x0044D880` (`0x0044D988`): the
///   octant and the building's height;
/// - the landed aircraft (`0x00415B8F`): direction and height -1.
///
/// Without map cells no cell is open.
fn passenger_can_enter(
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
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    rules: &RuleSet,
    passenger_id: u64,
    cell: (u16, u16),
    args: InfantryEntryArgs,
) -> bool {
    let Some(terrain) = resolved_terrain else {
        return false;
    };
    let cell = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain)
        .lookup((cell.0 as i16, cell.1 as i16));
    crate::sim::world::entry_reads(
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
        resolved_terrain,
        overlays,
        ares_firestorm,
        rules,
    )
    .foot_can_enter(passenger_id, cell, args)
    .is_ok_and(|code| code == 0)
}

fn queue_guard(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    miners: &crate::sim::miner::MinerStore,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) {
    let now = binary_frame;
    let _ = mission_queue_exact(
        occupancy,
        entities,
        miners,
        interner,
        houses,
        terrain,
        binary_frame,
        id,
        MissionId::from_known(MissionType::Guard),
        0,
        now,
        &LiveReadyInputProvider { rules },
    );
}

/// Outcome of one state-3 ejection attempt.
enum EjectOutcome {
    /// Placed at the exit cell; the passenger was given `dest`.
    Placed,
    /// No octant accepted the passenger; it was put back at the cargo head.
    Failed,
}

/// State 3 (`0x0073D8B7`..`0x0073DCA6`): pop the head passenger, scan the
/// eight octants for an exit cell and place it.
///
/// Scan start `((facing16 + 0x7FFF) >> 12 + 1) >> 1 & 7` (`0x0073D8F4`..
/// `0x0073D922`) — the octant BEHIND the transport, which state 0 turned to
/// face away from the exit cell. Two passes: with the retry byte set
/// (`[ESP+0x12] = 1`, `0x0073D8EF`) a candidate needs BOTH the adjacent cell
/// and the cell beyond it enterable; the first time the scan hits `i == 7`
/// still rejecting, the byte clears and the scan restarts at `i = 1`
/// (`0x0073DA15`..`0x0073DA27`), accepting an adjacent cell alone. A
/// candidate carrying the structural bridge flag is skipped without the
/// wrap (`0x0073D9EB`..`0x0073DA02`). The placement coordinate is the exit
/// cell's centre; infantry route through `PlaceInfantryInCell`
/// (`0x0073DA7C`), vehicles through `Find_Nearby_Passable_Cell` seeded at the
/// exit cell (`0x0073DADD`), whose result overwrites the exit-cell slot
/// `[ESP+0x14]` (`0x0073DAE8`). `Unlimbo(coord, octant * 32)` follows
/// (`0x0073DB6A`); on success the passenger's Transporter `+0x11C` is
/// cleared (`0x0073DBD1`), `Queue_Mission(Move)` (`0x0073DBDB`) and `Set_Destination` to the
/// cell BEYOND (`[ESP+0x30]`) on the strict pass or to `[ESP+0x14]` on the
/// relaxed pass (`0x0073DBE1`..`0x0073DC06`) — the exit cell for infantry,
/// the FNPC placement cell for a vehicle passenger — and `LeaveTransportSound`
/// plays at the transport (`0x0073DC28`..`0x0073DC67`). Any failure
/// re-inserts the passenger with `AddPassenger` (`0x0073DC78`) and re-applies
/// the gunner weapon (`0x0073DC96`). A transport in a team adds the passenger
/// to it after `Set_Destination` (`0x0073DC0C..0x0073DC19`).
///
/// Infantry `Unlimbo` (`InfantryClass::Unlimbo @ 0x0051DFF0`) runs
/// `PlaceInfantryInCell` a second time from the already-adjusted sub-cell
/// coordinate, but draws no RNG there: the handler increments
/// `g_MapEditorMode` (`0x00A8E7AC`) at `0x0073DA48` before the `+0xD8`
/// `Unlimbo` call (`0x0073DB6A`) and decrements it at `0x0073DB79` after,
/// so `InfantryClass::Unlimbo` passes `priority = 1` and
/// `CellClass::PlaceInfantryInCell @ 0x00481180` takes the no-occupancy-test
/// branch (`LAB_00481437`: offset-table lookup, no `RandomRanged(0, 3)`).
/// The single draw here is therefore the whole native budget. The infantry
/// placement writes only the coordinate (`0x0073DA83`), leaving the exit
/// cell in `[ESP+0x14]` for the relaxed-pass destination.
fn eject_head_passenger(
    sim: &mut Simulation,
    rules: &RuleSet,
    transport_id: u64,
    effects: &mut FrameEffects<'_>,
    emit_leave_sound: bool,
) -> EjectOutcome {
    match depart_cargo_head(
        sim,
        rules,
        transport_id,
        DepartureRoute::Vehicle,
        |sim, pax_id, effects| {
            let now = sim.session.binary_frame();
            let (base, facing16, transport_z, height, leave_sound, amphibious_unload) = {
                let (transport, transport_status) = sim
                    .substrate
                    .entities
                    .get_with_status(transport_id)
                    .expect("transport resolved before the head pop");
                let obj = sim.object_type(transport.type_ref(), rules);
                // The scan's `+0x1AC` height: the transport's Object
                // `0x005F5F00` (`0x0073D97B`, `0x0073D9A9`).
                let height = object_cell_height(
                    sim.map.resolved_terrain.as_ref(),
                    transport,
                    transport_status,
                );
                (
                    (transport.position.rx(), transport.position.ry()),
                    // `0x0073D8E0..D8F4`: the hull's `Current()`, full 16 bits.
                    sim.substrate
                        .entities
                        .body_facing_current(transport_id, now)
                        .expect("transport resolved before the head pop"),
                    transport.position.z(),
                    height,
                    obj.and_then(|o| o.leave_transport_sound.as_deref())
                        .map(|sound| rules.sound_name(sound)),
                    obj.is_some_and(|o| rules.amphibious_unload_for(o)),
                )
            };
            let Some(passenger_snapshot) = sim.substrate.entities.get(pax_id) else {
                // A cargo id that no longer resolves cannot be placed; keep the
                // native failure shape (re-insert) so the count stays coherent.
                return Err(DepartureFailure::MissingPassenger);
            };
            let passenger_is_infantry = passenger_snapshot.category().is_infantry();

            let start = usize::from(dir_from_facing16(facing16.wrapping_add(0x7FFF)));
            let mut strict_pass = true;
            let mut i: usize = 0;
            // `(exit cell, beyond cell on the strict pass, octant)`.
            type Placement = ((u16, u16), Option<(u16, u16)>, usize);
            let mut placement: Option<Placement> = None;
            while i < 8 {
                let octant = (start + i) & 7;
                let exit_cell = cell_from(base, DIRECTION_DELTAS[octant]);
                let beyond_cell =
                    exit_cell.and_then(|cell| cell_from(cell, DIRECTION_DELTAS[octant]));
                // Both passes ask the cell two steps out first, then the exit
                // cell (`0x0073D994`, `0x0073D9C2`).
                let args = InfantryEntryArgs {
                    direction: octant as i32,
                    height,
                    previous_cell: None,
                };
                let beyond_ok = beyond_cell.is_some_and(|cell| {
                    passenger_can_enter(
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
                        pax_id,
                        cell,
                        args,
                    )
                });
                let adjacent_ok = exit_cell.is_some_and(|cell| {
                    passenger_can_enter(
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
                        pax_id,
                        cell,
                        args,
                    )
                });
                let accept = adjacent_ok && (beyond_ok || !strict_pass);
                if !accept {
                    if strict_pass && i == 7 {
                        strict_pass = false;
                        i = 1;
                    } else {
                        i += 1;
                    }
                    continue;
                }
                // The relaxed pass takes the exit on its own answer
                // (`0x0073D9CC..0x0073D9DC`); only the strict pass needs the
                // far cell.
                let exit = exit_cell.expect("an accepted exit exists");
                if cell_has_structural_bridge(
                    sim.map.path_grid.as_deref(),
                    sim.map.resolved_terrain.as_ref(),
                    exit,
                ) {
                    i += 1;
                    continue;
                }
                placement = Some((exit, beyond_cell.filter(|_| strict_pass), octant));
                break;
            }

            let Some((exit, strict_beyond, octant)) = placement else {
                return Err(DepartureFailure::Placement);
            };

            // Placement coordinate: the exit cell centre (`x * 256 + 0x80`).
            let (place_cell, sub_cell) = if passenger_is_infantry {
                // `0x0073DA6B..0x0073DA7C`: 0x004ACA10 at the centre with Z 0,
                // which never stands on a deck: quadrant 0, so the centre-row
                // `RandomRanged(0, 3)` draw is made on the Scenario stream.
                let spot = bump_crush::pick_infantry_sublocation(
                    sim.map.resolved_terrain.as_ref(),
                    &sim.substrate.raw_cell_occupation,
                    &sim.substrate.occupancy,
                    &sim.substrate.entities,
                    rules,
                    &sim.interner,
                    &mut sim.scenario_rng,
                    DriveCoord::cell(exit.0, exit.1, 0),
                )
                .map(|(spot, _)| spot);
                (exit, spot)
            } else {
                let passenger = sim
                    .substrate
                    .entities
                    .get(pax_id)
                    .expect("passenger resolved above");
                let passenger_object = sim.object_type(passenger.type_ref(), rules);
                // Phobos 0x73DAD8: AmphibiousUnload replaces the hard-coded
                // Normal movement zone with the passenger type's own.
                let movement_zone = if amphibious_unload {
                    passenger_object.map_or(MovementZone::Normal, |object| object.movement_zone)
                } else {
                    MovementZone::Normal
                };
                // `0x0073DA96..0x0073DADD`: the passenger type's SpeedType
                // (`+0x67C`), zone -1, MovementZone Normal, seeded at the exit.
                // Residual: native Unlimbos at the null cell's coordinate when
                // nothing passes; VERA keeps the exit cell. That needs an exit
                // outside the playfield, which the scan admits only for a
                // passenger with `+0x3D5` clear or one Foot `+0x320` lets out
                // (`foot_allows_outside_playfield`), and no admitted cell
                // within 32 rings.
                let cell = passenger_object
                    .and_then(|object| {
                        nearby_passable_cell(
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
                            (i32::from(exit.0), i32::from(exit.1)),
                            NearbyArgs::plain(
                                PassabilityArgs {
                                    speed_type: object.speed_type,
                                    required_zone_id: None,
                                    movement_zone,
                                    bridge_aware_zone: false,
                                },
                                NearbyFootprint::SINGLE,
                            ),
                        )
                    })
                    .unwrap_or(exit);
                (cell, None)
            };
            if passenger_is_infantry && sub_cell.is_none() {
                return Err(DepartureFailure::Placement);
            }
            // Relaxed pass: `[ESP+0x14]` — the exit cell for infantry, the FNPC
            // placement cell for a vehicle (`0x0073DAE8` overwrote the slot).
            let dest = strict_beyond.unwrap_or(place_cell);

            if let Some(passenger) = sim.substrate.entities.get_mut(pax_id) {
                match sub_cell {
                    Some(spot) => passenger.seldom.sub_cell.hold(spot),
                    None => passenger.seldom.sub_cell.release(),
                }
                if let Some(loco) = passenger.locomotor.as_mut() {
                    loco.store_ground_layer(false);
                }
            }
            let z = cell_level_or(sim.map.resolved_terrain.as_ref(), place_cell, transport_z);
            // Mission_Unload raises A8E7AC around this Unlimbo
            // (`0x0073DA48..0x0073DB79`), so it runs no class +1AC query. It
            // passes the exit direction (`0x0073DB45..0x0073DB5B`), which a
            // successful Unlimbo gives the body (`0x006F6DAA`) and a Unit's
            // turret (`0x00737BBE..0x00737BD2`).
            let position = exit_cell_position(
                &sim.substrate.entities,
                pax_id,
                place_cell.0,
                place_cell.1,
                z,
            );
            // Tests make this release and Reveal through `reveal_unloaded_passenger`.
            let request = release_unloading_passenger(
                &mut sim.substrate.entities,
                transport_id,
                pax_id,
                position,
                PlacementEvidence::MarkSucceeded,
            );
            let outcome = sim.try_reveal_entity_with_context(
                pax_id,
                request,
                UninitContext::new(rules)
                    .with_effects(effects)
                    .with_unlimbo_facing(Some((octant as u8) << 5)),
            );
            DepartureFailure::from_ground_reveal(outcome)?;

            // OpenTopped: `TechnoClass::ClearInOpenTransport` (`0x007104A0`) drops the
            // passenger's in-transport firing membership; VERA's open-topped registry
            // is the logic-object registration the Reveal above re-establishes.
            // Leaving an OpenTopped transport of another house takes the class
            // NULL target setter (`0x0073DB9D..0x0073DBC3`); every other exit keeps
            // the passenger's target.
            let leaves_other_houses_open_transport = {
                let transport = sim
                    .substrate
                    .entities
                    .get(transport_id)
                    .expect("transport resolved before the head pop");
                sim.object_type(transport.type_ref(), rules)
                    .is_some_and(|object| object.open_topped)
                    && sim
                        .substrate
                        .entities
                        .get(pax_id)
                        .is_some_and(|passenger| passenger.owner() != transport.owner())
            };
            if leaves_other_houses_open_transport
                && let Err(cause) = sim.assign_target_represented(pax_id, None, rules, effects)
            {
                log::warn!("Unload target {pax_id}: {cause}");
            }
            // `0x0073DBD1`: Transporter (`+0x11C`) = NULL. Unit73DBDB then
            // queues the passenger's Move directly, before class
            // destination73DC06; it does not execute a player event.
            if let Some(passenger) = sim.substrate.entities.get_mut(pax_id) {
                passenger.passenger_role_mut().clear_transporter();
            }
            queue_order_mission(
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &sim.substrate.miners,
                &sim.interner,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                pax_id,
                MissionType::Move,
                rules,
            );
            // Ares UnitClass_Mi_Unload_Decactivated1004CF80 (hook73DBF9): a
            // Deactivated passenger's locomotor is powered off, and an
            // unpowered one only reaches its placement cell.
            let dest = if rules.ares_form() {
                if sim.substrate.entities.is_offline(pax_id) {
                    locomotor_power_off(
                        sim.playfield_bounds(),
                        sim.playfield_size_height(),
                        sim.object_placement_scope_depth(),
                        &mut sim.substrate,
                        &sim.interner,
                        &sim.terrain_objects,
                        &sim.session,
                        &mut sim.scenario_rng,
                        &mut sim.lifecycle_test_events,
                        &*sim.team_script_vm,
                        &sim.houses,
                        sim.map.zone_grid.as_ref(),
                        sim.map.path_grid.as_deref(),
                        &sim.map.resolved_terrain,
                        sim.map.overlay_grid.as_ref(),
                        pax_id,
                        rules,
                    );
                    sim.apply_call_follow_ups(rules, effects);
                }
                let powered = sim.substrate.entities.get_with_status(pax_id).and_then(
                    |(passenger, status)| {
                        let cells = sim
                            .map
                            .resolved_terrain
                            .as_ref()
                            .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
                        crate::sim::movement::motion_query::is_powered(
                            passenger,
                            status.on_bridge(),
                            cells.as_ref(),
                        )
                    },
                );
                if powered == Some(false) {
                    place_cell
                } else {
                    dest
                }
            } else {
                dest
            };
            if let Err(cause) = sim.assign_destination_represented(
                pax_id,
                Some(crate::sim::components::NavTargetRef::cell(dest.0, dest.1)),
                rules,
                effects,
            ) {
                log::warn!("Unload destination {pax_id}: {cause}");
            }
            // `0x0073DC0C..0x0073DC19`: a transport in a team takes the
            // passenger into it (`Add_Member(passenger, 0)`); boarding's
            // Conceal had removed it from its own.
            if let Some(team) = sim.team_script_vm.team_of(transport_id) {
                let playfield_bounds = sim.playfield_bounds();
                sim.team_script_vm.team_add_member(
                    playfield_bounds,
                    &sim.substrate.occupancy,
                    &sim.substrate.raw_cell_occupation,
                    &mut sim.substrate.entities,
                    &mut sim.substrate.slave_managers,
                    &mut sim.substrate.call_follow_ups,
                    &sim.substrate.voxel_anims,
                    &sim.interner,
                    &sim.type_tech_levels,
                    &sim.terrain_objects,
                    &sim.session,
                    &sim.debug_tools,
                    &sim.object_placement_scope,
                    &sim.fog,
                    &sim.house_alliances,
                    &sim.houses,
                    &sim.map,
                    &sim.ares_firestorm,
                    &mut sim.trigger_runtime,
                    team,
                    pax_id,
                    false,
                    rules,
                );
                sim.apply_call_follow_ups(rules, effects);
            }

            // `0x0073DC35..0x0073DC67` (PlayAtCoord `0x00750E20`, flags 0):
            // a retained request at the transport's Location, after the
            // passenger's Unlimbo, once per placed passenger.
            if emit_leave_sound && let Some(sound_id) = leave_sound {
                let (transport, transport_status) = sim
                    .substrate
                    .entities
                    .get_with_status(transport_id)
                    .expect("transport resolved before the head pop");
                let coordinate = crate::sim::movement::ground_pose::object_location(
                    transport,
                    transport_status.on_bridge(),
                    sim.map.resolved_terrain.as_ref(),
                );
                sim.sound_events.emit(SimSoundEvent::VocAtCoord {
                    sound_id,
                    coordinate,
                    flags: 0,
                });
            }
            Ok(())
        },
        effects,
    ) {
        Ok(()) => EjectOutcome::Placed,
        Err(_) => EjectOutcome::Failed,
    }
}

/// One `BuildingClass::Mission_Unload @ 0x0044D880` absorber attempt. Native
/// removes the cargo head before scanning, restores that same head on any
/// failed search/Unlimbo, then takes the shared Unload rate epilogue. The
/// source is the supported Steam `gamemd.exe` body `0x0044D880..0x0044DC84`.
/// An infantry passenger (`WhatAmI` 0xf) is placed through
/// `MapClass::PickInfantrySublocation @ 0x004ACA10` and the existing
/// `CellClass::PlaceInfantryInCell @ 0x00481180` owner. Any other Foot (a
/// Unit) asks `MapClass::Find_Nearby_Passable_Cell @ 0x0056DC20` from the
/// accepted adjacent cell for its SpeedType, MovementZone Normal and the
/// plain argument shape, then Unlimbos there facing the scan octant. Both
/// paths queue Move, set the strict pass's beyond cell (or the chosen cell
/// on the relaxed pass) as destination, and invalidate house power when the
/// building's `ExtraPower=` is positive.
pub(crate) fn building_mission_unload_absorber(
    sim: &mut Simulation,
    rules: &RuleSet,
    id: u64,
    effects: &mut FrameEffects<'_>,
) -> i32 {
    let now = sim.session.binary_frame();
    let Some((base, facing16, building_owner, extra_power, infantry_absorb, height)) = sim
        .substrate
        .entities
        .get_with_status(id)
        .and_then(|(building, status)| {
            let object = sim.object_type(building.type_ref(), rules)?;
            // Native 0x44D92D calls Building+0x1B8 (GetMapCoords) and scans
            // outward from its Location cell. The sound tail separately uses
            // +0x48 GetCoords (the foundation center).
            let base = (building.position.rx(), building.position.ry());
            let height = object_cell_height(sim.map.resolved_terrain.as_ref(), building, status);
            Some((
                base,
                sim.substrate.entities.body_facing_current(id, now)?,
                building.owner(),
                // Native Type+0xEE8 is `ExtraPower`: BuildingType::ReadINI
                // passes the raw `ExtraPower` string at 0x81A7B0 to the
                // integer reader at 0x5276D0 and stores it at +0xEE8
                // (0x004610B3..0x004610C7). The unload tail tests this field
                // `> 0` before dirtying House+0x5778 (0x0044DC55..0x0044DC75).
                object.extra_power.output() > 0,
                object.infantry_absorb,
                height,
            ))
        })
    else {
        return unload_epilogue(&mut sim.scenario_rng, &sim.substrate, rules, id);
    };

    let _ = depart_cargo_head(
        sim,
        rules,
        id,
        DepartureRoute::Absorber,
        |sim, passenger_id, effects| {
            let Some((passenger_category, passenger_speed_type)) = sim
                .substrate
                .entities
                .get(passenger_id)
                .and_then(|passenger| {
                    Some((
                        passenger.category(),
                        sim.object_type(passenger.type_ref(), rules)?.speed_type,
                    ))
                })
            else {
                return Err(DepartureFailure::MissingPassenger);
            };
            if !matches!(
                passenger_category,
                EntityCategory::Infantry | EntityCategory::Unit
            ) {
                return Err(DepartureFailure::Placement);
            }
            let start = usize::from(dir_from_facing16(facing16.wrapping_add(0x7FFF)));
            let mut strict_pass = true;
            let mut index = 0usize;
            let mut placement = None;
            while index < 8 {
                let octant = (start + index) & 7;
                let adjacent = cell_from(base, DIRECTION_DELTAS[octant]);
                let beyond = adjacent.and_then(|cell| cell_from(cell, DIRECTION_DELTAS[octant]));
                let args = InfantryEntryArgs {
                    direction: octant as i32,
                    height,
                    previous_cell: None,
                };
                let accepts = if strict_pass {
                    // Native tests the cell two steps away before the adjacent
                    // cell. The relaxed pass calls only the adjacent cell.
                    let beyond_open = beyond.is_some_and(|cell| {
                        passenger_can_enter(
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
                            passenger_id,
                            cell,
                            args,
                        )
                    });
                    beyond_open
                        && adjacent.is_some_and(|cell| {
                            passenger_can_enter(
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
                                passenger_id,
                                cell,
                                args,
                            )
                        })
                } else {
                    adjacent.is_some_and(|cell| {
                        passenger_can_enter(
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
                            passenger_id,
                            cell,
                            args,
                        )
                    })
                };
                if !accepts {
                    if strict_pass && index == 7 {
                        strict_pass = false;
                        index = 1;
                    } else {
                        index += 1;
                    }
                    continue;
                }
                let adjacent = adjacent.expect("accepted adjacent cell exists");
                // The native structural bridge skip advances the octant; it
                // does not trigger the relaxed-pass transition at index 7.
                if cell_has_structural_bridge(
                    sim.map.path_grid.as_deref(),
                    sim.map.resolved_terrain.as_ref(),
                    adjacent,
                ) {
                    index += 1;
                    continue;
                }
                let strict_beyond = if strict_pass { beyond } else { None };
                placement = Some((adjacent, strict_beyond, octant));
                break;
            }
            let Some((adjacent, strict_beyond, octant)) = placement else {
                return Err(DepartureFailure::Placement);
            };

            let (cell, destination) = if passenger_category.is_infantry() {
                // `0x0044DA78..0x0044DA89`: 0x004ACA10 at the cell centre with
                // Z 0, which never stands on a deck, consuming the shared
                // centre-row Scenario draw in 481180.
                let Some((sub_cell, _)) = bump_crush::pick_infantry_sublocation(
                    sim.map.resolved_terrain.as_ref(),
                    &sim.substrate.raw_cell_occupation,
                    &sim.substrate.occupancy,
                    &sim.substrate.entities,
                    rules,
                    &sim.interner,
                    &mut sim.scenario_rng,
                    DriveCoord::cell(adjacent.0, adjacent.1, 0),
                ) else {
                    return Err(DepartureFailure::Placement);
                };
                if let Some(passenger) = sim.substrate.entities.get_mut(passenger_id) {
                    passenger.seldom.sub_cell.hold(sub_cell);
                    if let Some(locomotor) = passenger.locomotor.as_mut() {
                        locomotor.store_ground_layer(false);
                    }
                }
                (adjacent, strict_beyond.unwrap_or(adjacent))
            } else {
                // `0x0044DAA3..0x0044DAF0`: any other Foot asks
                // MapClass::Find_Nearby_Passable_Cell @ 0x0056DC20 from the
                // accepted adjacent cell with the passenger's own SpeedType,
                // MovementZone Normal and no specific target cell. Native
                // writes zero (0, 0) into the result cell on failure.
                let passability = PassabilityArgs {
                    speed_type: passenger_speed_type,
                    required_zone_id: None,
                    movement_zone: MovementZone::Normal,
                    bridge_aware_zone: false,
                };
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
                    (i32::from(adjacent.0), i32::from(adjacent.1)),
                    NearbyArgs::plain(passability, NearbyFootprint::SINGLE),
                )
                .unwrap_or((0, 0));
                (found, strict_beyond.unwrap_or(found))
            };
            let fallback_z = sim
                .substrate
                .entities
                .get(id)
                .map_or(0, |building| building.position.z());
            let z = cell_level_or(sim.map.resolved_terrain.as_ref(), cell, fallback_z);
            // The absorber raises A8E7AC around this Unlimbo
            // (`0x0044DA40..0x0044DB9D`), so it runs no class +1AC query.
            let position =
                exit_cell_position(&sim.substrate.entities, passenger_id, cell.0, cell.1, z);
            // Tests make this release and Reveal through `reveal_unloaded_passenger`.
            let request = release_unloading_passenger(
                &mut sim.substrate.entities,
                id,
                passenger_id,
                position,
                PlacementEvidence::MarkSucceeded,
            );
            let outcome = sim.try_reveal_entity_with_context(
                passenger_id,
                request,
                UninitContext::new(rules)
                    .with_effects(effects)
                    .with_unlimbo_facing(Some((octant as u8) << 5)),
            );
            DepartureFailure::from_ground_reveal(outcome)?;

            // `0x0044DBA9..0x0044DC16` runs the absorbed-infantry sound and
            // house tracking only when the building has InfantryAbsorb=.
            if infantry_absorb {
                if let Some(sound) = rules.general.leave_bio_reactor_sound.as_ref() {
                    let coordinate =
                        sim.substrate
                            .entities
                            .get_with_status(id)
                            .map(|(building, status)| {
                                crate::sim::movement::ground_pose::object_get_coords(
                                    building,
                                    status.on_bridge(),
                                    sim.map.resolved_terrain.as_ref(),
                                )
                            });
                    if let Some(coordinate) = coordinate {
                        sim.sound_events.emit(SimSoundEvent::voc_at_world_coord(
                            rules.sound_name(sound),
                            crate::sim::anim_class::AnimWorldCoord {
                                x: coordinate.x,
                                y: coordinate.y,
                                z: coordinate.z,
                            },
                        ));
                    }
                }
                Simulation::clear_human_absorber_seek_on_unload(
                    &mut sim.substrate,
                    &sim.houses,
                    passenger_id,
                );
                Simulation::restore_absorbed_infantry_tracking(
                    &mut sim.substrate,
                    &mut sim.houses,
                    passenger_id,
                );
            }

            queue_order_mission(
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &sim.substrate.miners,
                &sim.interner,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                passenger_id,
                MissionType::Move,
                rules,
            );
            if let Err(cause) = sim.assign_destination_represented(
                passenger_id,
                Some(crate::sim::components::NavTargetRef::cell(
                    destination.0,
                    destination.1,
                )),
                rules,
                effects,
            ) {
                log::warn!("Building Unload destination {passenger_id}: {cause}");
            }
            if extra_power {
                Simulation::invalidate_house_power(
                    &sim.houses,
                    &mut sim.power_states,
                    building_owner,
                    false,
                );
            }
            Ok(())
        },
        effects,
    );
    unload_epilogue(&mut sim.scenario_rng, &sim.substrate, rules, id)
}

/// Ares 3.0 `BuildingClass_Mi_Unload_Tunnel` (`100174A0`, hook
/// `0x0044D8A7`, ahead of the absorber scan): a `Tunnel=` building whose
/// owner's network of its type holds a Foot unloads one, which the caller
/// does ([`ares_tunnel_unload_one`]), and returns the Unload epilogue
/// (`0x0044DC84`, [`unload_epilogue`]), whatever the unload did. Answers the
/// owner, the network and its last member; `None` takes the stock arms.
#[must_use = "unload the member and return the Unload epilogue"]
pub(crate) fn ares_tunnel_unload_member(
    entities: &EntityStore,
    interner: &StringInterner,
    ares_tunnels: &AresTunnels,
    rules: &RuleSet,
    id: u64,
) -> Option<(crate::sim::intern::InternedId, usize, u64)> {
    let tunnel = ares_tunnel_type(entities, interner, id, rules)?;
    let owner = entities.get(id)?.owner();
    let member = *ares_tunnels.members(owner, tunnel).last()?;
    Some((owner, tunnel, member))
}

/// `TunnelData::UnloadOne @ 100098A0` for the network's last `member`:
/// sixteen steps over the eight cells around the building's Location
/// (GetMapCoords), starting at the one opposite its facing
/// (`(((facing + 0x8000) >> 12) + 1) >> 1`) and turning clockwise; the
/// first eight also need the next cell outward open, which becomes the
/// destination. A step takes a cell the member's Can_Enter_Cell admits
/// (at the building's cell level) that holds no structural bridge. Under
/// the IKnowWhatImDoing latch the member is put there facing `dir << 5`:
/// infantry on a free sub location of the cell centre at Z 0
/// (`PickInfantrySublocation`), anything else on the nearest cell for its
/// SpeedType from that cell (`Pathfinding_Find`, the plain argument set of
/// the Unload water search). The building type's `LeaveTransportSound=`
/// plays at its coordinates, the member queues Move to the destination and
/// leaves the network. Answers whether it left.
///
/// RESIDUAL: native puts a vehicle on cell (0, 0) when the nearest-cell
/// search fails, and drops a member whose Put fails; VERA keeps that
/// member in the network. Trigger: no free cell for its SpeedType, or a
/// refused Unlimbo. Frequency: rare.
pub(crate) fn ares_tunnel_unload_one(
    sim: &mut Simulation,
    rules: &RuleSet,
    id: u64,
    owner: crate::sim::intern::InternedId,
    tunnel: usize,
    member: u64,
    effects: &mut FrameEffects<'_>,
) -> bool {
    let now = sim.session.binary_frame();
    let Some((base, facing16, height, fallback_z, sound, coords)) = sim
        .substrate
        .entities
        .get_with_status(id)
        .and_then(|(building, status)| {
            let object = sim.object_type(building.type_ref(), rules)?;
            Some((
                (building.position.rx(), building.position.ry()),
                sim.substrate.entities.body_facing_current(id, now)?,
                object_cell_height(sim.map.resolved_terrain.as_ref(), building, status),
                building.position.z(),
                object
                    .leave_transport_sound
                    .as_deref()
                    .map(|sound| rules.sound_name(sound)),
                crate::sim::movement::ground_pose::object_get_coords(
                    building,
                    status.on_bridge(),
                    sim.map.resolved_terrain.as_ref(),
                ),
            ))
        })
    else {
        return false;
    };
    let Some((category, speed_type)) = sim.substrate.entities.get(member).and_then(|foot| {
        Some((
            foot.category(),
            sim.object_type(foot.type_ref(), rules)?.speed_type,
        ))
    }) else {
        return false;
    };
    let start = usize::from(dir_from_facing16(facing16.wrapping_add(0x8000)));
    let mut need_far = true;
    for step in 0..16 {
        let dir = (start + step) & 7;
        let near = cell_from(base, DIRECTION_DELTAS[dir]);
        let far = near.and_then(|cell| cell_from(cell, DIRECTION_DELTAS[dir]));
        let args = InfantryEntryArgs {
            direction: dir as i32,
            height,
            previous_cell: None,
        };
        let near_open = near.is_some_and(|cell| {
            passenger_can_enter(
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
                member,
                cell,
                args,
            )
        });
        let far_open = far.is_some_and(|cell| {
            passenger_can_enter(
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
                member,
                cell,
                args,
            )
        });
        if let Some(near) = near
            && near_open
            && (!need_far || far_open)
            && !cell_has_structural_bridge(
                sim.map.path_grid.as_deref(),
                sim.map.resolved_terrain.as_ref(),
                near,
            )
        {
            let cell = if category.is_infantry() {
                let Some((sub_cell, _)) = bump_crush::pick_infantry_sublocation(
                    sim.map.resolved_terrain.as_ref(),
                    &sim.substrate.raw_cell_occupation,
                    &sim.substrate.occupancy,
                    &sim.substrate.entities,
                    rules,
                    &sim.interner,
                    &mut sim.scenario_rng,
                    DriveCoord::cell(near.0, near.1, 0),
                ) else {
                    return false;
                };
                if let Some(foot) = sim.substrate.entities.get_mut(member) {
                    foot.seldom.sub_cell.hold(sub_cell);
                    if let Some(locomotor) = foot.locomotor.as_mut() {
                        locomotor.store_ground_layer(false);
                    }
                }
                near
            } else {
                let passability = PassabilityArgs {
                    speed_type,
                    required_zone_id: None,
                    movement_zone: MovementZone::Normal,
                    bridge_aware_zone: false,
                };
                let Some(found) = nearby_passable_cell(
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
                    (i32::from(near.0), i32::from(near.1)),
                    NearbyArgs::plain(passability, NearbyFootprint::SINGLE),
                ) else {
                    return false;
                };
                found
            };
            let z = cell_level_or(sim.map.resolved_terrain.as_ref(), cell, fallback_z);
            let position = exit_cell_position(&sim.substrate.entities, member, cell.0, cell.1, z);
            let outcome = sim.try_reveal_entity_with_context(
                member,
                crate::sim::world::RevealRequest {
                    position,
                    placement: PlacementEvidence::MarkSucceeded,
                    logic_eligible: true,
                },
                crate::sim::world::UninitContext::new(rules)
                    .with_effects(effects)
                    .with_unlimbo_facing(Some((dir as u8) << 5)),
            );
            if !matches!(outcome, crate::sim::world::RevealOutcome::Revealed { .. }) {
                return false;
            }
            sim.ares_tunnels.pop(owner, tunnel);
            if let Some(sound) = sound {
                sim.sound_events.emit(SimSoundEvent::voc_at_world_coord(
                    sound,
                    crate::sim::anim_class::AnimWorldCoord {
                        x: coords.x,
                        y: coords.y,
                        z: coords.z,
                    },
                ));
            }
            let destination = if need_far { far.unwrap_or(near) } else { near };
            queue_order_mission(
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &sim.substrate.miners,
                &sim.interner,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                member,
                MissionType::Move,
                rules,
            );
            if let Err(cause) = sim.assign_destination_represented(
                member,
                Some(crate::sim::components::NavTargetRef::cell(
                    destination.0,
                    destination.1,
                )),
                rules,
                effects,
            ) {
                log::warn!("Tunnel unload destination {member}: {cause}");
            }
            return true;
        }
        need_far = step != 7 && need_far;
    }
    false
}

/// Plays `LeaveTransportSound` once at the transport's Location. Used by both
/// Phobos `NoQueueUpToUnload` and the ordinary unload sound hook (`0x73DC1E`).
fn play_leave_transport_sound(
    entities: &EntityStore,
    interner: &StringInterner,
    map: &WorldMap,
    sound_events: &mut FrameChannel<SimSoundEvent>,
    rules: &RuleSet,
    id: u64,
) {
    let event = entities.get_with_status(id).and_then(|(entity, status)| {
        let sound = interner
            .object_type(entity.type_ref(), rules)?
            .leave_transport_sound
            .as_deref()?;
        Some(SimSoundEvent::VocAtCoord {
            sound_id: rules.sound_name(sound),
            coordinate: crate::sim::movement::ground_pose::object_location(
                entity,
                status.on_bridge(),
                map.resolved_terrain.as_ref(),
            ),
            flags: 0,
        })
    });
    if let Some(event) = event {
        sound_events.emit(event);
    }
}

/// Phobos `UnitClass_Mi_Unload` break hook `0x73DC9C`: on a failed ejection,
/// scatter allied objects on the eight neighbouring cells of the transport's
/// current cell away from the cell centre, on the transport's layer. Phobos
/// runs this on the failure path whether or not the transport enables
/// `NoQueueUpToUnload`.
fn scatter_unload_neighbors(
    sim: &mut Simulation,
    rules: &RuleSet,
    id: u64,
    effects: &mut FrameEffects<'_>,
) {
    let Some((base, on_bridge, owner)) =
        sim.substrate
            .entities
            .get_with_status(id)
            .map(|(entity, status)| {
                (
                    (entity.position.rx(), entity.position.ry()),
                    status.on_bridge(),
                    entity.owner(),
                )
            })
    else {
        return;
    };
    let layer = if on_bridge {
        MovementLayer::Bridge
    } else {
        MovementLayer::Ground
    };
    let source = DriveCoord::cell(
        base.0,
        base.1,
        i32::from(cell_level_or(sim.map.resolved_terrain.as_ref(), base, 0)),
    );
    for &delta in DIRECTION_DELTAS.iter() {
        let Some(adjacent) = cell_from(base, delta) else {
            continue;
        };
        let Some(neighbor) = nearest_cell_object(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            adjacent,
            layer,
            Some(id),
        ) else {
            continue;
        };
        let Some(neighbor_owner) = sim
            .substrate
            .entities
            .get(neighbor)
            .map(|entity| entity.owner())
        else {
            continue;
        };
        if !crate::sim::combat::combat_weapon::is_ally_by_object(
            Some(&sim.house_alliances),
            &sim.interner,
            owner,
            neighbor_owner,
        ) {
            continue;
        }
        crate::sim::movement::scatter_cell_objects(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.interner,
            &sim.houses,
            adjacent,
            layer,
            Some(source),
            crate::sim::movement::CellScatter::Insist,
            rules,
        );
    }
    sim.apply_call_follow_ups(rules, effects);
}

/// Native `ObjectClass::Undiscover` (vt+0x11C, `0x006F4A40`) on the passenger
/// a failed ejection re-inserted at the cargo head. Phobos `0x73DC9C` runs it
/// whether or not the transport enables `NoQueueUpToUnload`.
fn clear_failed_eject_discovery(
    session: &ScenarioSession,
    substrate: &mut ObjectSubstrate,
    houses: &Houses,
    transport_id: u64,
) {
    let Some(failed) = substrate
        .entities
        .get(transport_id)
        .and_then(|entity| entity.passenger_role().cargo())
        .and_then(|cargo| cargo.passengers().first().copied())
    else {
        return;
    };
    Simulation::techno_clear_discovery_on_conceal(session, substrate, houses, failed);
}

fn first_passenger_id(entities: &EntityStore, transport_id: u64) -> Option<u64> {
    entities
        .get(transport_id)?
        .passenger_role()
        .cargo()?
        .passengers()
        .first()
        .copied()
}

fn transport_amphibious_unload(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    id: u64,
) -> bool {
    entities
        .get(id)
        .and_then(|entity| interner.object_type(entity.type_ref(), rules))
        .is_some_and(|object| rules.amphibious_unload_for(object))
}

/// Phobos `CanUnloadNow` (`src/Ext/Techno/Hooks.Transport.cpp:392-398`):
/// the transport's current cell must be passable for the passenger's own
/// SpeedType when `AmphibiousUnload` is on, otherwise only non-Water cells
/// admit an unload.
fn transport_can_unload_now(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    map: &WorldMap,
    transport_id: u64,
    passenger_id: Option<u64>,
) -> bool {
    let Some(transport) = entities.get(transport_id) else {
        return false;
    };
    // Phobos `0x73D769` tests `!pPassenger || CanUnloadNow(...)`; an empty
    // transport skips the MoveToLand branch even on water.
    if rules.phobos() && passenger_id.is_none() {
        return true;
    }
    let Some(terrain) = map.resolved_terrain.as_ref() else {
        return true;
    };
    let Some(cell) = terrain.cell(transport.position.rx(), transport.position.ry()) else {
        return true;
    };
    if transport_amphibious_unload(entities, interner, rules, transport_id) {
        let Some(passenger) = passenger_id
            .and_then(|id| entities.get(id))
            .and_then(|entity| interner.object_type(entity.type_ref(), rules))
        else {
            return passenger_id.is_none();
        };
        terrain
            .land_speed_costs(i32::from(cell.land_type))
            .cost_for_speed_type(passenger.speed_type)
            .is_some_and(|cost| !cost.is_zero())
    } else {
        cell.land_type != LandType::Water.as_index()
    }
}

/// Run the common `0x73DC9C` failure tail: `Undiscover` the restored
/// passenger, scatter neighbouring allies, then play `LeaveTransportSound` when
/// the hook's sound latch is set.
fn failed_eject_aftercare(
    sim: &mut Simulation,
    rules: &RuleSet,
    id: u64,
    effects: &mut FrameEffects<'_>,
    should_play_sound: bool,
) {
    clear_failed_eject_discovery(&sim.session, &mut sim.substrate, &sim.houses, id);
    scatter_unload_neighbors(sim, rules, id, effects);
    if should_play_sound {
        play_leave_transport_sound(
            &sim.substrate.entities,
            &sim.interner,
            &sim.map,
            &mut sim.sound_events,
            rules,
            id,
        );
    }
}

/// The ordinary (non-`NoQueueUpToUnload`) Phobos `0x73DC1E` sound tail: the
/// ejection plays `LeaveTransportSound` itself, then an on-water transport
/// with passengers left returns to `STATE_PICK_EXIT` with dispatch delay 1.
fn unit_phobos_unload(
    sim: &mut Simulation,
    rules: &RuleSet,
    id: u64,
    effects: &mut FrameEffects<'_>,
) -> i32 {
    match eject_head_passenger(sim, rules, id, effects, false) {
        EjectOutcome::Placed => {
            play_leave_transport_sound(
                &sim.substrate.entities,
                &sim.interner,
                &sim.map,
                &mut sim.sound_events,
                rules,
                id,
            );
            let next_passenger = first_passenger_id(&sim.substrate.entities, id);
            if next_passenger.is_some()
                && !transport_can_unload_now(
                    &sim.substrate.entities,
                    &sim.interner,
                    rules,
                    &sim.map,
                    id,
                    next_passenger,
                )
            {
                if let Some(mission) = sim.substrate.entities.mission_mut(id) {
                    mission.set_handler_state(STATE_PICK_EXIT);
                }
                return 1;
            }
            unload_epilogue(&mut sim.scenario_rng, &sim.substrate, rules, id)
        }
        EjectOutcome::Failed => {
            failed_eject_aftercare(sim, rules, id, effects, false);
            unload_epilogue(&mut sim.scenario_rng, &sim.substrate, rules, id)
        }
    }
}

/// Phobos `UnitClass_Mi_Unload` `NoQueue` loop (`0x73DC1E` hook). The first
/// passenger is ejected by the stock state-3 pop before the hook runs; after
/// that, every successful hook pass loops back to the pop and ejects the next
/// passenger in the same dispatch. A remaining passenger on water returns the
/// native `NoUnloadReturn` (`0x73D8AA`), and a failed ejection takes the
/// `0x73DC9C` scatter path. `LeaveTransportSound` plays once instead of per
/// passenger.
fn unit_no_queue_unload(
    sim: &mut Simulation,
    rules: &RuleSet,
    id: u64,
    effects: &mut FrameEffects<'_>,
) -> i32 {
    // Phobos `TransportUnloadTemp::ShouldPlaySound`: set after a successful
    // hook pass; a break on the very first failed ejection stays silent.
    let mut should_play_sound = false;
    loop {
        match eject_head_passenger(sim, rules, id, effects, false) {
            EjectOutcome::Placed => {}
            EjectOutcome::Failed => {
                failed_eject_aftercare(sim, rules, id, effects, should_play_sound);
                return unload_epilogue(&mut sim.scenario_rng, &sim.substrate, rules, id);
            }
        }
        let Some((count, keep)) = sim.substrate.entities.get(id).map(|entity| {
            (
                entity.passenger_role().passenger_count(),
                entity.seldom.transport_unload_keep_count.count(),
            )
        }) else {
            return unload_epilogue(&mut sim.scenario_rng, &sim.substrate, rules, id);
        };
        let Some(next_passenger) = first_passenger_id(&sim.substrate.entities, id) else {
            play_leave_transport_sound(
                &sim.substrate.entities,
                &sim.interner,
                &sim.map,
                &mut sim.sound_events,
                rules,
                id,
            );
            return unload_epilogue(&mut sim.scenario_rng, &sim.substrate, rules, id);
        };
        if count <= keep {
            play_leave_transport_sound(
                &sim.substrate.entities,
                &sim.interner,
                &sim.map,
                &mut sim.sound_events,
                rules,
                id,
            );
            return unload_epilogue(&mut sim.scenario_rng, &sim.substrate, rules, id);
        }
        if !transport_can_unload_now(
            &sim.substrate.entities,
            &sim.interner,
            rules,
            &sim.map,
            id,
            Some(next_passenger),
        ) {
            play_leave_transport_sound(
                &sim.substrate.entities,
                &sim.interner,
                &sim.map,
                &mut sim.sound_events,
                rules,
                id,
            );
            if let Some(mission) = sim.substrate.entities.mission_mut(id) {
                mission.set_handler_state(STATE_PICK_EXIT);
            }
            // Native `NoUnloadReturn` (`0x73D8AA`) is `mov eax, 1; ret`.
            return 1;
        }
        should_play_sound = true;
    }
}

/// The `Passengers > 0` branch of `UnitClass::Mission_Unload @ 0x0073D630`.
///
/// Returns the handler's dispatch delay; the caller writes the epilogue.
pub(crate) fn unit_mission_unload(
    sim: &mut Simulation,
    rules: &RuleSet,
    id: u64,
    effects: &mut FrameEffects<'_>,
) -> i32 {
    let now = sim.session.binary_frame();
    let Some((entity, hot)) = sim.substrate.entities.get_with_hot(id) else {
        return unload_epilogue(&mut sim.scenario_rng, &sim.substrate, rules, id);
    };
    match hot.mission().handler_state() {
        STATE_PICK_EXIT => {
            // `ILocomotion::Is_Moving` (`0x0073D729`) → `return 10`. Neither
            // an order nor Is_Moving_Now is that query.
            if crate::sim::movement::motion_query::is_moving(entity) == Some(true) {
                return WAIT_MOVING_FRAMES;
            }
            // No NavCom: Phobos 0x73D769 asks CanUnloadNow for the first
            // passenger instead of testing only the transport's own water
            // cell. A rejection drives to the nearest passable cell first
            // and returns 10 — a hover transport unloads on land.
            let first_passenger = first_passenger_id(&sim.substrate.entities, id);
            let can_unload_now = transport_can_unload_now(
                &sim.substrate.entities,
                &sim.interner,
                rules,
                &sim.map,
                id,
                first_passenger,
            );
            if entity.navigation.nav_com().is_none() && !can_unload_now {
                // Phobos 0x73D7AB: with AmphibiousUnload the search uses the
                // first passenger's SpeedType and MovementZone instead of the
                // hard-coded Wheel / Normal pair. Stock runs for speed-type
                // index 2 — Wheel in the native SpeedType order (Foot 0,
                // Track 1, Wheel 2, Hover 3, ...), a land-only type — which
                // makes a hover transport leave the water before it unloads.
                // Zone -1 seeded at the transport's own cell
                // (`0x0073D772..0x0073D7B0`). A failed search still returns
                // packed CellStruct::Empty (0,0) for stock; Phobos 0x73D7B7
                // jumps to the CannotUnload tail instead.
                let (mut search_speed_type, mut search_movement_zone) =
                    (SpeedType::Wheel, MovementZone::Normal);
                if transport_amphibious_unload(&sim.substrate.entities, &sim.interner, rules, id)
                    && let Some(passenger_type) = first_passenger
                        .and_then(|passenger| sim.substrate.entities.get(passenger))
                        .and_then(|passenger| sim.object_type(passenger.type_ref(), rules))
                {
                    search_speed_type = passenger_type.speed_type;
                    search_movement_zone = passenger_type.movement_zone;
                }
                let seed = (
                    i32::from(entity.position.rx()),
                    i32::from(entity.position.ry()),
                );
                let search_args = PassabilityArgs {
                    speed_type: search_speed_type,
                    required_zone_id: None,
                    movement_zone: search_movement_zone,
                    bridge_aware_zone: false,
                };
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
                    seed,
                    NearbyArgs::plain(search_args, NearbyFootprint::SINGLE),
                );
                let cell = match found {
                    Some(cell) => cell,
                    None if rules.phobos() => {
                        queue_guard(
                            &sim.substrate.occupancy,
                            &mut sim.substrate.entities,
                            &sim.substrate.miners,
                            &sim.interner,
                            &sim.houses,
                            sim.map.resolved_terrain.as_ref(),
                            sim.session.binary_frame(),
                            id,
                            rules,
                        );
                        return unload_epilogue(&mut sim.scenario_rng, &sim.substrate, rules, id);
                    }
                    None => (0, 0),
                };
                if let Some(terrain) = sim.map.resolved_terrain.as_ref() {
                    // This fresh lookup precedes the Unit setter. Retain its
                    // identity even if a later setter lookup restamps Dummy.
                    terrain.native_cell_identity((cell.0 as i16, cell.1 as i16));
                }
                // Set_Destination only: keep Unload and state 0 while moving.
                if let Err(cause) = sim.assign_destination_represented(
                    id,
                    Some(crate::sim::components::NavTargetRef::cell(cell.0, cell.1)),
                    rules,
                    effects,
                ) {
                    log::warn!("Unload destination {id}: {cause}");
                }
                return WAIT_MOVING_FRAMES;
            }
            let cargo = entity.passenger_role().passenger_count();
            let pick_speed = if rules.phobos()
                && transport_amphibious_unload(&sim.substrate.entities, &sim.interner, rules, id)
            {
                first_passenger
                    .and_then(|passenger| sim.substrate.entities.get(passenger))
                    .and_then(|passenger| sim.object_type(passenger.type_ref(), rules))
                    .map_or(SpeedType::Foot, |object| object.speed_type)
            } else {
                SpeedType::Foot
            };
            let pick = pick_exit_octant_for_speed(
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.entities,
                &sim.interner,
                &sim.house_alliances,
                sim.map.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                entity,
                pick_speed,
            );
            if let (true, Some((_exit_cell, face_octant))) = (cargo != 0, pick) {
                // `FUN_0070DC60` → `Type+0x808 TurretCount > 0` (`0x00717880`):
                // a turreted transport (the IFV) keeps its last passenger —
                // `+0x6E4 = (cargo == 1 ? 0 : 1)` (`0x0073D82C`..`0x0073D83C`).
                // Ares 3.0 UnitClass_Mi_Unload_LastPassenger (1005D5B0, hook
                // 0x73D81E) reads the type's `Gunner=` instead.
                let turreted = sim
                    .object_type(entity.type_ref(), rules)
                    .is_some_and(|obj| {
                        if rules.ares() {
                            obj.gunner
                        } else {
                            obj.turret_count > 0
                        }
                    });
                let smooth_jumpjet_turn = rules.general.jumpjet_smooth_facing
                    && entity.locomotor.as_ref().is_some_and(|locomotor| {
                        locomotor.active_kind()
                            == crate::rules::locomotor_type::LocomotorKind::Jumpjet
                    });
                if let Some((entity, mut hot)) = sim.substrate.entities.hot_slot_mut(id) {
                    if turreted {
                        entity
                            .seldom
                            .transport_unload_keep_count
                            .keep(if cargo == 1 { 0 } else { 1 });
                    }
                    //73D86C dispatches the active ILocomotion+4C owner.
                    // Jumpjet's (`0x0054B6E0`) snaps the body. VERA
                    // `[JumpjetControls] SmoothFacing=` (off by default)
                    // turns it at its ROT instead. So does Phobos
                    // `JumpjetLocomotionClass_DoTurn` (vtable slot
                    // `0x7ECDB4`), with the locomotor's own heading beside it.
                    let desired = (face_octant as u16) << 13;
                    if smooth_jumpjet_turn {
                        hot.body_facing_mut().set(desired, now);
                    } else if rules.phobos()
                        && entity
                            .locomotor
                            .as_mut()
                            .is_some_and(|locomotor| locomotor.aim_jumpjet_facing(desired, now))
                    {
                        hot.body_facing_mut().set(desired, now);
                    } else {
                        crate::sim::movement::locomotor_do_turn(
                            entity,
                            hot.body_facing_mut(),
                            desired,
                            now,
                        );
                    }
                    hot.mission_mut().set_handler_state(STATE_TURNING);
                }
                return 1;
            }
            // Nothing to unload or nowhere to unload: `Queue_Mission(Guard)`
            // (`0x0073D887`) and the epilogue.
            queue_guard(
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &sim.substrate.miners,
                &sim.interner,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                id,
                rules,
            );
            unload_epilogue(&mut sim.scenario_rng, &sim.substrate, rules, id)
        }
        STATE_TURNING => {
            // Unit Mission_Unload73D892 reads Unit+6AF, produced by
            // Facing_Update736990. A turretless carrier advances while its
            // hull still turns; state 3 uses that current hull heading.
            // The clear-latch return precedes the epilogue RNG draw.
            // Executed controls: tools/spatial_oracle/transport_unload.py.
            if !sim
                .substrate
                .entities
                .turret_rotation_latch(id)
                .is_some_and(|latch| latch.is_set())
            {
                if let Some(mission) = sim.substrate.entities.mission_mut(id) {
                    mission.set_handler_state(STATE_EJECT);
                }
                return 1;
            }
            unload_epilogue(&mut sim.scenario_rng, &sim.substrate, rules, id)
        }
        STATE_EJECT => {
            let count = entity.passenger_role().passenger_count();
            let keep = entity.seldom.transport_unload_keep_count.count();
            if count > keep {
                if rules.phobos() {
                    let no_queue = sim
                        .object_type(entity.type_ref(), rules)
                        .is_some_and(|object| object.phobos_no_queue_up_to_unload(rules));
                    if no_queue {
                        return unit_no_queue_unload(sim, rules, id, effects);
                    }
                    return unit_phobos_unload(sim, rules, id, effects);
                }
                let _ = eject_head_passenger(sim, rules, id, effects, true);
            } else if let Some(mission) = sim.substrate.entities.mission_mut(id) {
                mission.set_handler_state(STATE_DONE);
            }
            unload_epilogue(&mut sim.scenario_rng, &sim.substrate, rules, id)
        }
        STATE_DONE => {
            // `Queue_Mission(Guard)` then `+0xB8 = 1` (`0x0073DCC1`..`0x0073DCC7`).
            queue_guard(
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &sim.substrate.miners,
                &sim.interner,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                id,
                rules,
            );
            if let Some(mission) = sim.substrate.entities.mission_mut(id) {
                mission.set_movement_bypass_latch();
            }
            unload_epilogue(&mut sim.scenario_rng, &sim.substrate, rules, id)
        }
        _ => unload_epilogue(&mut sim.scenario_rng, &sim.substrate, rules, id),
    }
}

/// Whether the aircraft is on the ground: `GetHeight() == 0` (vtable `+0x1C8`
/// at `0x004151FF`) and the Fly approach pitch `+0x2E8 == 0.0` (`fld` at
/// `0x0041520D`, compared through `0x0041521E`).
fn aircraft_landed(
    entity: &GameEntity,
    on_bridge: bool,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> bool {
    crate::sim::movement::air_movement::current_fly_height(entity, on_bridge, terrain) == 0
        && entity.flight_attitude().is_level()
}

/// The Aircraft Unload slot `0x004151E0`, for a `Passengers > 0` aircraft;
/// returns its frames ([`crate::sim::aircraft::dispatch_mission`]
/// gates it on the mission timer and restarts the timer). Dormant in retail: read
/// through `RuleSet::from_ini`, no `[AircraftTypes]` entry has `Passengers=`.
/// The Nighthawk `[SHAD]` is a Jumpjet `[VehicleTypes]` entry and unloads
/// through [`unit_mission_unload`].
///
/// The arms without a NavCom (`+0x5A4 == NULL`; the NavCom arms are a
/// residual below):
///
/// - State 0 (`0x004151FB`): `GetHeight() == 0` (`0x004151FF`) and
///   `+0x2E8 == 0.0` (`0x0041520D`), then the NavCom test (`0x00415220`):
///   none → state 3 (`0x00415250`). Not landed → `0x00415290`: the airfield
///   branch needs `Type+0xC95` = `IsDropship=` (`TechnoTypeClass::ReadINI`
///   `0x00712350`..`0x00712373`, key string `0x0084447C`; `AirportBound=` is
///   a different field, `AircraftType+0xE0D`, `0x0041CC6E`), and no retail
///   rulesmd.ini type sets `IsDropship`, so it takes state 2 (`0x0041530C`).
///   Both arms fall into the epilogue at `0x0041525A` (one
///   `RandomRanged(0, 2)` draw).
/// - State 3 early-out: tethered (`+0x418`, [`crate::sim::radio::tether`]) it
///   returns the epilogue before the hold test (`0x004154BB`..`0x004154C3`).
/// - States 1 and 4 are written at `0x0041541F`, inside the NavCom arm
///   (residual below).
/// - State 2 (`0x00415480`): locomotor `Is_Moving` (`+0x10`, `0x0041549D`)
///   false → state 3 (`0x004154A4`); `return 1` either way (`0x004154B1`),
///   NO epilogue draw while it polls.
/// - State 3 (`0x004154BB`..): cargo empty → `Enter_Idle_Mode` (vtable
///   `+0x484` = `0x004176F0`); a Carryall drops its cargo; any other pops the
///   cargo head
///   (`RemoveFirstPassenger @ 0x00473430`), leaves its own cell list, ejects
///   through vtable `+0x100` = `0x00415B10` (see [`eject_from_aircraft`]),
///   re-enters, and — when that emptied the hold — goes idle in the same
///   dispatch; epilogue draw.
/// - State 4 (`0x004155C0`): → 0, `return 1`.
///
/// The empty hold's idle mode (`vt+0x484(0, 1)` at `0x004155B5`, the hold
/// already empty on state-3 entry, and `0x004155A2`, the ejection just
/// emptied it) is `aircraft::idle_entry`'s.
///
/// The transport tether: each ejection leaves the aircraft in radio contact
/// with the passenger (`Transmit_Message(HELLO)` `0x00415C2E`, then UNLOAD
/// `0x00415C3F`, which `TechnoClass::Receive_Radio @ 0x006F4AB0` answers with
/// TETHER `0x18`), so state 3 waits until the passenger's first cell step
/// breaks the tether (radio 8 -> UNTETHER + OVER_OUT) before the next one
/// leaves. After the last one `In_Radio_Contact` steers the idle pass to
/// Enter (7); `AircraftClass::Mission_Enter @ 0x00419C80` idles in states 6/7
/// until that break, after which Enter_Idle_Mode re-runs without contact and
/// lands on Guard.
///
/// RESIDUAL: the NavCom arms are not ported. A landed aircraft compares its
/// NavCom with its own coordinate (`0x0041522A..0x0041524E`) and takes state
/// 3 only on a match. Otherwise, with a NavCom, `0x0041531B..0x00415425`
/// asks vt+0x550 about it and then sets a new destination, with a team call
/// on `+0x5D4` at `0x004153DC`, or writes state 1 or 4. Trigger: an aircraft
/// transport ordered to unload while it has a NavCom. Dormant in retail
/// (above).
///
/// Each passenger ejected here joins the aircraft's team
/// (`0x0041556A..0x00415587`, `TeamClass::Add_Member`). Unlike the vehicle
/// arm (`0x0073DC0C..0x0073DC19`) it is gated on the passenger's own team
/// (`+0x5D4` at `0x00415574`), so a passenger that left its team as it
/// boarded (a reinforcement's keeps it) is not added, and on its
/// IsOnCarryall byte (`+0x424`), which the ejection's success has cleared.
///
/// A `Carryall=` type takes the drop instead of the ejection
/// (`0x004154E7..0x00415506`, `aircraft::carryall`).
pub(crate) fn mission_unload(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> i32 {
    let (entity, hot) = sim
        .substrate
        .entities
        .get_with_hot(id)
        .expect("dispatched aircraft");
    let status = hot.status();
    match hot.mission().handler_state() {
        AIR_STATE_CHECK_LANDED => {
            // Without a NavCom: landed → 3 (`0x00415250`), otherwise → 2
            // (`0x0041530C`). The NavCom arms are a residual above.
            let next = if aircraft_landed(
                entity,
                status.on_bridge(),
                sim.map.resolved_terrain.as_ref(),
            ) {
                AIR_STATE_EJECT
            } else {
                AIR_STATE_WAIT_STOP
            };
            if let Some(mission) = sim.substrate.entities.mission_mut(id) {
                mission.set_handler_state(next);
            }
            unload_epilogue(&mut sim.scenario_rng, &sim.substrate, rules, id)
        }
        AIR_STATE_WAIT_STOP => {
            // `Is_Moving` false (`0x0041549D`) → state 3.
            //
            // RESIDUAL (VERA-only): the landed gate has no native counterpart
            // here; native state 2 asks only Is_Moving. It stays because
            // `eject_from_aircraft` reveals each passenger at the aircraft's
            // own height (the landed-aircraft route), so a still aircraft at
            // altitude would leave its cargo in the air. Dormant in retail
            // (see the doc above). A Carryall, which rests at its loaded
            // landing base and sets its cargo on the ground itself
            // (`aircraft::carryall`), takes the native test alone.
            if crate::sim::movement::motion_query::is_moving(entity) != Some(true)
                && (aircraft_landed(
                    entity,
                    status.on_bridge(),
                    sim.map.resolved_terrain.as_ref(),
                ) || is_carryall(&sim.substrate.entities, &sim.interner, id, rules))
                && let Some(mission) = sim.substrate.entities.mission_mut(id)
            {
                mission.set_handler_state(AIR_STATE_EJECT);
            }
            1
        }
        // `0x004154BB..0x004154C3`: tethered to the last passenger out, it
        // waits for that passenger's first cell step (radio 8) to release it.
        AIR_STATE_EJECT if entity.seldom.tether.partner().is_some() => {
            unload_epilogue(&mut sim.scenario_rng, &sim.substrate, rules, id)
        }
        AIR_STATE_EJECT => {
            if entity.passenger_role().passenger_count() == 0 {
                crate::sim::aircraft::enter_idle_mode_for(sim, id, rules, effects);
            } else if is_carryall(&sim.substrate.entities, &sim.interner, id, rules) {
                // `0x004154E7..0x00415500`: a Carryall sets its cargo down
                // between its Mark(UP) and Mark(DOWN).
                sim.foot_mark_remove(id, rules, overlay_registry);
                sim.carryall_unload(id, rules, overlay_registry, effects);
                sim.foot_mark_put(id, rules, overlay_registry);
            } else {
                let ejected = eject_from_aircraft(sim, rules, overlay_registry, id, effects);
                // `0x00415544..0x00415548`: one that left is no Carryall's
                // cargo (IsOnCarryall `+0x424`).
                if let Some(pax) = ejected.and_then(|pax| sim.substrate.entities.get_mut(pax)) {
                    pax.seldom.on_carryall.set(false);
                    // Ares 3.0 AircraftClass_Mi_Unload_Blocked (10048B30,
                    // hook 0x415544) clears Transporter (`+0x11C`) too. Its
                    // refusal arm re-adds the passenger and enters idle mode,
                    // as VERA's escape below does in every game.
                    if rules.ares_form() {
                        pax.passenger_role_mut().clear_transporter();
                    }
                }
                // `0x0041556A..0x00415587`: a passenger that kept a team joins
                // the aircraft's (`TeamClass::Add_Member(passenger, 0)`).
                // Natively that Add_Member runs on the aircraft's team even
                // when it has none; VERA skips it then.
                if let Some(pax_id) = ejected
                    && sim
                        .substrate
                        .entities
                        .get(pax_id)
                        .is_some_and(|pax| !pax.is_on_carryall())
                    && sim.team_script_vm.team_of(pax_id).is_some()
                    && let Some(team) = sim.team_script_vm.team_of(id)
                {
                    let playfield_bounds = sim.playfield_bounds();
                    sim.team_script_vm.team_add_member(
                        playfield_bounds,
                        &sim.substrate.occupancy,
                        &sim.substrate.raw_cell_occupation,
                        &mut sim.substrate.entities,
                        &mut sim.substrate.slave_managers,
                        &mut sim.substrate.call_follow_ups,
                        &sim.substrate.voxel_anims,
                        &sim.interner,
                        &sim.type_tech_levels,
                        &sim.terrain_objects,
                        &sim.session,
                        &sim.debug_tools,
                        &sim.object_placement_scope,
                        &sim.fog,
                        &sim.house_alliances,
                        &sim.houses,
                        &sim.map,
                        &sim.ares_firestorm,
                        &mut sim.trigger_runtime,
                        team,
                        pax_id,
                        false,
                        rules,
                    );
                    sim.apply_call_follow_ups(rules, effects);
                }
                let hold_empty = sim
                    .substrate
                    .entities
                    .get(id)
                    .is_some_and(|entity| entity.passenger_role().passenger_count() == 0);
                // `ejected` empty: VERA's bounded escape from a refused
                // ejection (native loses the passenger and keeps ejecting the
                // rest; see [`eject_from_aircraft`]). The hold keeps the
                // passenger and the mission leaves through the same
                // empty-hold exit, so this dispatch's epilogue draw is the
                // last one.
                if hold_empty || ejected.is_none() {
                    crate::sim::aircraft::enter_idle_mode_for(sim, id, rules, effects);
                }
            }
            unload_epilogue(&mut sim.scenario_rng, &sim.substrate, rules, id)
        }
        AIR_STATE_RESET => {
            if let Some(mission) = sim.substrate.entities.mission_mut(id) {
                mission.set_handler_state(AIR_STATE_CHECK_LANDED);
            }
            1
        }
        _ => unload_epilogue(&mut sim.scenario_rng, &sim.substrate, rules, id),
    }
}

/// `DAT_00817A58`: the aircraft ejection scan order, octants S, SW, SE, NW,
/// NE, N, W, E. The ninth entry is the dword that follows the table at
/// `0x00817A78` (value 4, read from the binary): the no-neighbour path leaves
/// the loop counter at 8 and `0x00415BB7` indexes the table with it.
const AIRCRAFT_EXIT_SCAN: [usize; 9] = [4, 5, 3, 7, 1, 0, 6, 2, 4];

/// AircraftClass vtable `+0x100` = `0x00415B10` (Ghidra label
/// `AircraftClass__Can_Enter_Cell` is wrong): the state-3 ejector, run between
/// the dispatcher's `Pick_Up` and `Place_Down` of the aircraft
/// (`0x0041552E` / `0x00415565`). Mark lists a landed Jumpjet transport in
/// its Cell with its 0x40, which would otherwise refuse the passenger's
/// placement there.
///
/// `0x00415B32`..`0x00415BAB`: for each table octant, the candidate cell is
/// the aircraft cell plus `g_DirectionOffsets[octant & 7]`, kept in
/// `[ESP+0x10]`, and the passenger's `Can_Enter_Cell(cell, -1, -1, 0, 1)`
/// (vtable `+0x1AC`, `0x00415B8F`) ends the scan on the first zero return.
/// When every neighbour refuses, the counter stops at 8: the facing index
/// reads past the table (octant 4, S) and the destination stays the last
/// scanned cell (E). `0x00415BB1`..`0x00415BF3`: `Unlimbo(aircraft coord,
/// octant * 32)` — always the aircraft's own coordinate, whatever the scan
/// found. `InfantryClass::Unlimbo @ 0x0051DFF0` runs `PlaceInfantryInCell`
/// from that coordinate (ground Z), so the centre-quadrant `RandomRanged(0,
/// 3)` draw happens exactly when the aircraft sits within 0x3C leptons of its
/// cell centre (`0x00481180`), and a full cell fails `Unlimbo`. No A8E7AC is
/// raised, so Object's class +1AC query (`0x005F4F1B`) can refuse the
/// passenger too ([`Simulation::unlimbo_class_entry`]). The caller
/// (`0x0041553E`) tests that result only to clear `passenger+0x424`
/// (`0x00415548`); nothing re-adds a failed passenger — natively it stays
/// popped from the hold (`0x00415511`) and in limbo for good, and the next
/// dispatch ejects the next passenger. VERA-internal bounded escape instead
/// (trigger: three infantry already standing in the aircraft cell, or a cell
/// the passenger's class refuses; dormant on retail data, where no
/// `[AircraftTypes]` entry carries passengers; DRIFT — native loses the unit): the passenger goes back to the cargo head
/// (cargo departure restoration), this returns `false`, and the caller leaves Unload for
/// Guard through the empty-hold exit, so nothing retries and no further
/// epilogue draws happen. Returns the passenger that left the hold. On
/// success: `Queue_Mission(Move)` (`0x00415C05`), `Set_Destination(scan
/// cell, 1)` (`0x00415C21`), then HELLO and UNLOAD (9), which tether the
/// aircraft to it ([`mission_unload`]). No `LeaveTransportSound` on this
/// path.
fn eject_from_aircraft(
    sim: &mut Simulation,
    rules: &RuleSet,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    aircraft_id: u64,
    effects: &mut FrameEffects<'_>,
) -> Option<u64> {
    let mut picked_up = false;
    let mut passenger = None;
    let ejected = depart_cargo_head(
        sim,
        rules,
        aircraft_id,
        DepartureRoute::LandedAircraft,
        |sim, pax_id, effects| {
            // `0x0041552E`: with the head popped, the aircraft leaves its Cell
            // (`MapClass::Pick_Up`), taking its list entry and raw bit along.
            foot_pick_up(
                sim.playfield_bounds(),
                &mut sim.substrate,
                &mut sim.lifecycle_test_events,
                &mut sim.map.zone_grid,
                &mut sim.map.path_grid,
                &sim.map.structure_navigation_cells,
                &mut sim.map.resolved_terrain,
                &mut sim.map.overlay_grid,
                aircraft_id,
                rules,
                overlay_registry,
                true,
            );
            picked_up = true;
            let location = match sim.substrate.entities.get(aircraft_id) {
                Some(aircraft) => aircraft.position,
                None => unreachable!("aircraft resolved before cargo departure"),
            };
            let cell = (location.rx(), location.ry());
            if sim.substrate.entities.get(pax_id).is_none() {
                return Err(DepartureFailure::MissingPassenger);
            }
            passenger = Some(pax_id);

            let mut index = 8usize;
            let mut scan_cell: Option<(u16, u16)> = None;
            // `0x00415B47..0x00415B65`: no direction and no height.
            let args = InfantryEntryArgs {
                direction: -1,
                height: -1,
                previous_cell: None,
            };
            for (i, &octant) in AIRCRAFT_EXIT_SCAN[..8].iter().enumerate() {
                let candidate = cell_from(cell, DIRECTION_DELTAS[octant & 7]);
                scan_cell = candidate;
                if candidate.is_some_and(|cell| {
                    passenger_can_enter(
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
                        pax_id,
                        cell,
                        args,
                    )
                }) {
                    index = i;
                    break;
                }
            }
            let facing = ((AIRCRAFT_EXIT_SCAN[index] & 7) as u8) << 5;

            // No A8E7AC is raised here: the class Unlimbo places an
            // infantryman from the aircraft's coordinate, and Object's class
            // +1AC query judges every passenger.
            let Some((position, placement)) = unlimbo_class_entry(
                sim.playfield_bounds(),
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &mut sim.substrate.entities,
                &mut sim.substrate.slave_managers,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.debug_tools,
                &mut sim.scenario_rng,
                &sim.fog,
                &sim.house_alliances,
                &*sim.team_script_vm,
                &sim.houses,
                sim.map.path_grid.as_deref(),
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                &sim.ares_firestorm,
                pax_id,
                location,
                PlacementEvidence::EvaluateMark,
                rules,
            ) else {
                return Err(DepartureFailure::Placement);
            };
            if let Some(passenger) = sim.substrate.entities.get_mut(pax_id)
                && let Some(loco) = passenger.locomotor.as_mut()
            {
                loco.store_ground_layer(false);
            }
            // Tests make this release and Reveal through `reveal_unloaded_passenger`.
            let request = release_unloading_passenger(
                &mut sim.substrate.entities,
                aircraft_id,
                pax_id,
                position,
                placement,
            );
            let outcome = sim.try_reveal_entity_with_context(
                pax_id,
                request,
                UninitContext::new(rules)
                    .with_effects(effects)
                    .with_unlimbo_facing(Some(facing)),
            );
            DepartureFailure::from_ground_reveal(outcome)?;
            // KickOutUnit leaves the passenger's target alone
            // (`0x00415BF9..0x00415C21`).
            // Aircraft415C05 queues Move directly before destination415C21,
            // followed by its radio callbacks. No Event Archive clear.
            queue_order_mission(
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &sim.substrate.miners,
                &sim.interner,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                pax_id,
                MissionType::Move,
                rules,
            );
            if let Some(dest) = scan_cell
                && let Err(cause) = sim.assign_destination_represented(
                    pax_id,
                    Some(crate::sim::components::NavTargetRef::cell(dest.0, dest.1)),
                    rules,
                    effects,
                )
            {
                log::warn!("Unload destination {pax_id}: {cause}");
            }
            // `0x00415C27..0x00415C3F`: HELLO to the passenger, and on ROGER
            // UNLOAD (9) to the first contact, whose Techno arm (`0x006F4C6F`)
            // tethers both ends until the passenger's first cell step. A
            // Jumpjet sends that step's radio 8 as it lands, which one that
            // stays in the air (`BalloonHover=`, the Rocketeer) never does:
            // VERA leaves it out of contact, or it would hold the aircraft
            // and the rest of its cargo for good.
            let stays_up = sim.substrate.entities.get(pax_id).is_some_and(|passenger| {
                passenger
                    .locomotor
                    .as_ref()
                    .is_some_and(|loco| loco.active_kind() == LocomotorKind::Jumpjet)
                    && sim
                        .object_type(passenger.type_ref(), rules)
                        .is_some_and(|object| object.balloon_hover)
            });
            if !stays_up
                && crate::sim::radio::transmit_object_message(
                    &mut sim.substrate,
                    &sim.interner,
                    &sim.house_alliances,
                    &sim.houses,
                    &sim.ares_tunnels,
                    &sim.terrain_objects,
                    sim.map.resolved_terrain.as_ref(),
                    sim.session.binary_frame(),
                    &mut sim.lifecycle_test_events,
                    aircraft_id,
                    pax_id,
                    crate::sim::radio::RadioMessage::Hello,
                    crate::sim::radio::RadioPayload::default(),
                    rules,
                ) == crate::sim::radio::RadioResponse::Roger
            {
                sim.transmit_object_message_to_contact(
                    aircraft_id,
                    crate::sim::radio::RadioMessage::TetherBack,
                    rules,
                );
            }
            Ok(())
        },
        effects,
    )
    .is_ok();
    // `0x00415565`: and goes back once the ejector returns.
    if picked_up {
        foot_place_down(
            sim.playfield_bounds(),
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &sim.interner,
            &sim.session,
            &sim.fog,
            &mut sim.lifecycle_test_events,
            &mut sim.houses,
            &mut sim.map.zone_grid,
            &mut sim.map.path_grid,
            &sim.map.structure_navigation_cells,
            &mut sim.map.resolved_terrain,
            &mut sim.map.overlay_grid,
            &mut sim.power_states,
            &sim.trigger_runtime,
            aircraft_id,
            rules,
            overlay_registry,
            true,
        );
    }
    passenger.filter(|_| ejected)
}

#[cfg(all(test, tests_sim_t_z))]
mod tests;
