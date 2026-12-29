//! Miner state machine — the Harvest mission handler body
//! (SearchOre→Harvest→Return→Unload loop).
//!
//! Since the handler absorption, each live miner is dispatched individually
//! from the per-object AI host (the Unit arm of `techno_ai_shell`, the
//! Mission_Dispatch position): snapshot the miner, run one FSM step, commit
//! the mutations plus the dispatch epilogue back to the entity. The FSM
//! cursor of record is `MissionCom::handler_state`; the snapshot carries a
//! decoded working copy in `MinerSnapshot::state`.
//!
//! ## Dependency rules
//! - Part of sim/ — depends on sim/miner, sim/miner_dock, sim/components,
//!   sim/movement, sim/pathfinding, rules/.
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

use crate::map::entities::EntityCategory;
use crate::rules::locomotor_type::{LocomotorKind, MovementZone};
use crate::rules::overlay_types::TiberiumImageError;
use crate::rules::ruleset::RuleSet;
use crate::sim::miner::ore_scan::{
    SearchMove, SearchScan, search_for_tiberium, search_for_tiberium_move,
};
use crate::sim::miner::{CargoBale, Miner, MinerState};
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::radio::{RadioMessage, RadioPayload, RadioResponse};
use crate::sim::world::Simulation;

use crate::sim::intern::InternedId;

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::find_nearby_cell::techno_nearby_location;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::movement::assign_null_destination;
use crate::sim::movement::ground_pose::{object_get_coords, object_world_z_leptons};
use crate::sim::movement::set_unit_null_destination;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::production::ProductionState;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::WorldMap;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::ObjectPlacementScope;
use crate::util::native_x87::{X87Chop53, sqrt_approx_f32};

/// Native too-far test: `ftol(Sqrt_Approx(d²)) > threshold_cells * 256` is far;
/// `<=` (`JLE @ 0x0073EC19` / `JG @ 0x0073EE4B`) keeps the close radio path.
/// Used by both CMIN (`ChronoHarvTooFarDistance`, Rules+0xD7C) and HARV
/// (`HarvesterTooFarDistance`, Rules+0xD78); caller picks the kind-appropriate
/// threshold. Native shifts the raw Rules int (`SHL EDX,8`) with no clamp, and
/// so does this port.
///
/// `UnitClass::Mission_Harvest @ 0x0073E5E0` state 2 subtracts the candidate's
/// `GetCoords` (vtable +0x48 = `BuildingClass::GetCoords @ 0x00447AC0`, the
/// foundation centre, [`object_get_coords`]) from the miner's `GetCoords`, so
/// the X/Y side is measured to the footprint centre, not the NW cell. Z:
/// native uses the building's stored coordinate Z (`+0xA4`, unchanged by
/// GetCoords), the floor at its Location.
///
/// Distance, read from the disassembly at `0x0073EBB1..0x0073EC19` (HARV) and
/// `0x0073EDE3..0x0073EE4B` (CMIN), identical in both: the three integer
/// differences are `FILD`ed first and squared on the x87 stack, summed as
/// `(dz*dz + dy*dy) + dx*dx`, `FSTP double`, then `Sqrt_Approx @ 0x004CAC40`
/// (`FSTP float` under the chop control word, 14-bit mantissa table at
/// `0x008650BC`) and `ftol @ 0x007C5F00` (`FISTP qword`, truncating). The
/// table lookup rounds down, so the integer verdict is NOT `d² > (T*256)²`:
/// d = 1281 -> 1280.9995 -> 1280 (close), 1282 far; d = 12801 -> 12800.64 ->
/// 12800 (close), 12802 far. Rust reproduces that exact sequence.
fn return_exceeds_too_far_threshold(
    entities: &EntityStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    miner_sid: u64,
    refinery_sid: u64,
    threshold_cells: i32,
) -> Option<bool> {
    let (miner, miner_status) = entities.get_with_status(miner_sid)?;
    let (refinery, refinery_core) = entities.get_with_core(refinery_sid)?;
    let refinery_status = refinery_core.status();
    if refinery_status.is_dying() || refinery_core.health().current() == 0 {
        return None;
    }

    let miner_x = i64::from(miner.position.rx()) * 256 + miner.position.sub_x().to_num::<i64>();
    let miner_y = i64::from(miner.position.ry()) * 256 + miner.position.sub_y().to_num::<i64>();
    // Both GetCoords (vt+0x48): the refinery's foundation centre
    // (`0x00447AC0`) at its Location's Z.
    let terrain = resolved_terrain;
    let refinery_coord = object_get_coords(refinery, refinery_status.on_bridge(), terrain);
    let (refinery_x, refinery_y) = (i64::from(refinery_coord.x), i64::from(refinery_coord.y));
    let miner_z = i64::from(object_world_z_leptons(
        miner,
        miner_status.on_bridge(),
        terrain,
    ));
    let refinery_z = i64::from(refinery_coord.z);

    let dx = X87Chop53::load_i32(i32::try_from(miner_x - refinery_x).ok()?);
    let dy = X87Chop53::load_i32(i32::try_from(miner_y - refinery_y).ok()?);
    let dz = X87Chop53::load_i32(i32::try_from(miner_z - refinery_z).ok()?);
    // `(dz*dz + dy*dy) + dx*dx` in the native x87 operand order, then the
    // table sqrt and the truncating ftol. Every step is finite for map-sized
    // coordinates; a domain error is treated as "no decision" like a missing
    // entity rather than panicking the sim.
    let distance_sq = X87Chop53::add(
        X87Chop53::add(X87Chop53::mul(dz, dz), X87Chop53::mul(dy, dy)),
        X87Chop53::mul(dx, dx),
    );
    let root = sqrt_approx_f32(distance_sq).ok()?;
    let distance = X87Chop53::ftol_i64(X87Chop53::load_f32(root).ok()?).ok()?;
    // `SHL EDX,8` then a signed `JG` (0x0073EC14 / 0x0073EE46).
    Some(distance > i64::from(threshold_cells.wrapping_shl(8)))
}

/// Whether the refinery `free` is at most `cells` farther from the miner than
/// `nearest`, each by `ObjectClass::Distance_To` (`0x005F6440`): level, and
/// less the refinery's own size, not below 0.
pub(super) fn within_detour(
    entities: &EntityStore,
    terrain: Option<&ResolvedTerrainGrid>,
    miner: u64,
    free: u64,
    nearest: u64,
    cells: i32,
) -> bool {
    let coords = |id| {
        let (entity, status) = entities.get_with_status(id)?;
        let at = object_get_coords(entity, status.on_bridge(), terrain);
        Some((entity, [at.x, at.y]))
    };
    let distance = |refinery| {
        let ((_, from), (building, to)) = (coords(miner)?, coords(refinery)?);
        let (width, height) = building.seldom.type_facts.foundation().dimensions();
        let size = Some((i32::from(width), i32::from(height)));
        Some(crate::util::native_x87::object_planar_distance(
            from, to, size,
        ))
    };
    free == nearest
        || distance(free)
            .zip(distance(nearest))
            .is_none_or(|(free, nearest)| free - nearest <= cells.wrapping_shl(8))
}

/// The per-frame handler return. Native Mission_Harvest returns it from the
/// harvesting state (all paths), the enter/dock state, and the productive
/// search paths (ore found and moved toward); every other exit goes through
/// the default `[Harvest] Rate` epilogue or the fixed no-ore wait below.
pub(super) const DISPATCH_NEXT_FRAME: i32 = 1;

/// Install the native default handler epilogue as the dispatch delay:
/// `ftol([Harvest] Rate × 900)` plus one `RandomRanged(0, 2)` drawn on the
/// scenario stream ([`Simulation::mission_rate_epilogue_for`]). Paths that
/// take it: the return/finding-home state on every dispatch, the idle state
/// on every dispatch, the search state whenever the miner is left driving
/// (an archive or scan-hit destination, or one it already held), and any
/// cursor outside the native handler's switch.
pub(super) fn arm_rate_epilogue(
    scenario_rng: &mut SimRng,
    substrate: &ObjectSubstrate,
    rules: &RuleSet,
    snap: &mut MinerSnapshot,
) {
    snap.dispatch_delay = Simulation::mission_rate_epilogue_for(
        scenario_rng,
        substrate,
        rules,
        snap.entity_id,
        crate::sim::mission::MissionType::Harvest,
    );
}

/// Snapshot of one miner entity for one Harvest dispatch.
pub(super) struct MinerSnapshot {
    pub(super) entity_id: u64,
    pub(super) owner: InternedId,
    pub(super) type_id: InternedId,
    pub(super) rx: u16,
    pub(super) ry: u16,
    pub(super) miner: Miner,
    /// FSM cursor working copy — decoded from `MissionCom::handler_state` at
    /// dispatch entry, committed back through it at dispatch commit.
    pub(super) state: MinerState,
    /// Handler return value: frames until the next dispatch, written into the
    /// common mission dispatcher after the handler effects are committed.
    pub(super) dispatch_delay: i32,
}

/// What one Harvest step asks of the world before it goes on. Mission_Harvest's
/// world caller ([`super::harvest_mission`]) answers and steps again where the
/// step asked, with the same snapshot.
pub(super) enum MinerAsk {
    /// The dispatch is over.
    Done,
    /// Apply what the step's last call left for the world (a class setter, a
    /// Queue_Mission), then go on at the point named.
    Drain(MinerAt),
    /// A Wasm module deciding `HarvestCell` has the last word on the scan's
    /// answer `native` ([`crate::sim::ext_modules::control`]); go on where
    /// `then` says with that word.
    HarvestCell {
        native: Option<(u16, u16)>,
        then: HarvestCellThen,
    },
}

/// Where a Harvest step goes on: the native address after the call it asked
/// the world about.
#[derive(Clone, Copy, Debug)]
pub(super) enum MinerAt {
    /// Dispatch entry: the dock gate and the state switch.
    Enter,
    /// State 0 (LOOKING), [`harvest_looking`].
    Looking(LookingAt),
    /// State 1 (HARVESTING), [`harvest_cutting`].
    Cutting(CuttingAt),
    /// The default Rate epilogue (`0x0073EF77`) after the setter a state's
    /// last act left: state 0's archive retake, state 2's destination and
    /// state 4's departure.
    RateEpilogue,
    /// The return itself (`0x0073EFA4`), after the setter of a recorded
    /// match's state 4, which arms its own wait.
    Return,
}

/// Where state 0 goes on.
#[derive(Clone, Copy, Debug)]
pub(super) enum LookingAt {
    /// The full test.
    Enter,
    /// After the archive's destination setter (`0x0073E741`): the archive
    /// clears (`0x0073E750`).
    Archived,
    /// Unit+0x6D2 clears and the Teleport test (`0x0073E75B`).
    Teleport,
    /// After the Teleport's NULL destination (`0x0073E83E`): the long-scan
    /// search (`0x0073E864`).
    Search,
    /// The search after its scan, on the cell the module let stand.
    Decided { cell: Option<(u16, u16)> },
    /// Phobos `HarvesterScanAfterUnload` (`0x73E730`): the long scan over the
    /// recorded cell, before the destination setter picks the nearer one.
    Rescanned {
        archive: crate::sim::combat::TargetKind,
        cell: Option<(u16, u16)>,
    },
    /// The search's answer (`0x0073E869`), after the destination setter when
    /// it sent the miner.
    Searched { found: bool },
}

/// Where state 1 goes on.
#[derive(Clone, Copy, Debug)]
pub(super) enum CuttingAt {
    /// The stage gate.
    Enter,
    /// A full harvester's archive: the short scan's cell the module let
    /// stand (`0x0073EA53..0x0073EA7B`).
    Archive { cell: Option<(u16, u16)> },
    /// The short-scan search after its scan, on the cell the module let stand.
    Decided { cell: Option<(u16, u16)> },
    /// The search's answer (`0x0073EAE0`), after the destination setter when
    /// it sent the miner.
    Searched { found: bool },
}

/// The step a `HarvestCell` answer goes on in.
#[derive(Clone, Copy, Debug)]
pub(super) enum HarvestCellThen {
    /// State 0's search.
    Looking,
    /// State 1's search.
    Cutting,
    /// State 1's full-cargo archive.
    CuttingArchive,
    /// Phobos `HarvesterScanAfterUnload`: state 0's long scan over the archive.
    ScanAfterUnload {
        archive: crate::sim::combat::TargetKind,
    },
}

impl HarvestCellThen {
    /// Where the step goes on with `cell`, the module's word on the scan.
    pub(super) fn resume(self, cell: Option<(u16, u16)>) -> MinerAt {
        match self {
            Self::Looking => MinerAt::Looking(LookingAt::Decided { cell }),
            Self::Cutting => MinerAt::Cutting(CuttingAt::Decided { cell }),
            Self::CuttingArchive => MinerAt::Cutting(CuttingAt::Archive { cell }),
            Self::ScanAfterUnload { archive } => {
                MinerAt::Looking(LookingAt::Rescanned { archive, cell })
            }
        }
    }
}

/// Build the dispatch snapshot for one live, non-dying, non-slave miner.
/// Returns `None` when the object is not a dispatchable miner.
pub(super) fn build_miner_snapshot(
    entities: &EntityStore,
    miners: &crate::sim::miner::MinerStore,
    id: u64,
) -> Option<MinerSnapshot> {
    let (entity, hot) = entities.get_with_hot(id)?;
    let status = hot.status();
    // A Dying miner corpse (sold/captured this tick, awaiting the end-of-tick
    // drain) must not move, harvest, or deposit.
    if status.is_dying() {
        return None;
    }
    // A Slave Miner's own Mission_Harvest is HandleReturnedSlaves
    // (`0x0073E5E9`, chain 6); its slaves harvest through `slave_manager`.
    if !entity.is_harvester(miners.get(id)) {
        return None;
    }
    let miner = miners.get(id)?;
    let cursor = MinerState::from_cursor(hot.mission().handler_state());
    debug_assert!(
        cursor.is_some(),
        "miner {} carries an out-of-vocabulary Harvest cursor {:#x}",
        id,
        hot.mission().handler_state(),
    );
    Some(MinerSnapshot {
        entity_id: id,
        owner: entity.owner(),
        type_id: entity.type_ref(),
        rx: entity.position.rx(),
        ry: entity.position.ry(),
        miner: Miner::clone(miner),
        state: cursor.unwrap_or(MinerState::SearchOre),
        dispatch_delay: DISPATCH_NEXT_FRAME,
    })
}

/// Commit one dispatched snapshot back to the entity: miner mutations and the
/// FSM cursor of record (`MissionCom::handler_state`, which
/// `UnitClass::Mission_Harvest @ 0x0073E5E0` stores at
/// `0x0073E714..0x0073EE68`). The snapshot's working copy of the miner moves
/// back; its dispatch ends here.
pub(super) fn commit_miner_snapshot(substrate: &mut ObjectSubstrate, snap: MinerSnapshot) {
    if substrate.entities.get(snap.entity_id).is_none() {
        return;
    }
    // The owner takes the working copy back onto its record.
    substrate.install_miner_record(snap.entity_id, snap.miner);
    if let Some(mission) = substrate.entities.mission_mut(snap.entity_id) {
        mission.set_handler_state(snap.state.cursor());
    }
}

/// Whether the unit's mission is Harvest, as `UnitClass::AI` asks it at
/// `0x007365CD`: `MissionClass::Get_Mission` (`0x005B3040`), the current
/// mission, else the queued one.
pub(crate) fn native_mission_is_harvest(mission: crate::sim::mission::MissionCom) -> bool {
    mission.effective().known() == Some(MissionType::Harvest)
}

/// `UnitClass::AI` once `FootClass::AI` returns (`0x007365BB..0x007365D8`):
/// a live unit whose mission is not Harvest clears Unit+0x6D2, every frame.
/// Mission_Move, Mission_Patrol and Mission_Repair also clear it on entry
/// (`0x00740A99`, `0x00740B1A`, `0x00740F10`); they run inside FootClass::AI
/// and nothing reads the byte in between, so this clear covers them.
pub(crate) fn unit_ai_clear_harvesting(substrate: &mut ObjectSubstrate, id: u64) {
    // A quiet unit is not harvesting (`world::quiet_units`).
    if substrate.entities.is_quiet(id) {
        return;
    }
    let clears = substrate
        .entities
        .get_with_hot(id)
        .is_some_and(|(entity, hot)| {
            !hot.status().is_dying()
                && entity.category().is_unit()
                && !native_mission_is_harvest(hot.mission())
                && substrate
                    .miners
                    .get(id)
                    .is_some_and(|miner| miner.harvesting())
        });
    if clears {
        substrate.update_miner(id, Miner::end_harvest);
    }
}

/// `UnitClass::AI`'s stuck-harvester nudge (`0x0073681D..0x0073697B`), its
/// last block, every frame. A `Harvester=` Unit (`+0xE0E`) whose House no
/// human controls (`0x0050B730`), whose mission began more than 300 frames
/// ago (`+0xC0`), whose locomotor is not moving (ILocomotion `+0x10`) and
/// which stands on its refinery's dock Cell, the `Refinery=` building's
/// (`+0x16BB`) Cell plus (3, 1) of the first Building in its own Cell
/// (`0x0047C520`), drives off: it says OVER_OUT to its contact when it has
/// one (`0x0065AE30`, vt+0x274(3)), takes the Cell NearbyLocation finds
/// near the refinery (`0x00703590`) as its destination (vt+0x480(cell, 1))
/// and queues Move to commence now (vt+0x1E8(2, 1)).
///
/// A normal unload is safe: DOCK_NOW queues Unload (`0x0043C788`), which
/// restarts the mission clock, and this block follows the frame's second
/// Commence. Before DOCK_NOW a docking miner is still on Enter, whose clock
/// started when Harvest handed over (state 3).
///
/// RESIDUAL (timing, not ported logic): a computer miner whose Enter began
/// more than 300 frames before it stands still on the pad, in the turn
/// before DOCK_NOW, is sent off and docks again. This needs VERA's Enter,
/// warp and queue timing to match native to match retail. Trigger: a Chrono
/// Miner warping from far off (`ChronoHarvTooFarDistance=50`), or a War
/// Miner waiting behind others. Frequency: unmeasured.
pub(crate) fn unit_ai_nudge_off_refinery_pad(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &Houses,
    map: &WorldMap,
    ares_tunnels: &AresTunnels,
    id: u64,
    rules: &RuleSet,
) {
    let Some((entity, hot)) = substrate.entities.get_with_hot(id) else {
        return;
    };
    let frame = session.binary_frame();
    if !entity.category().is_unit()
        || !interner
            .object_type(entity.type_ref(), rules)
            .is_some_and(|object| object.harvester)
        || houses
            .get(&entity.owner())
            .is_none_or(|house| house.is_controlled_by_human(session.rule_policy()))
        || (frame as i32).wrapping_sub(hot.mission().mission_start_frame() as i32) <= 300
        || crate::sim::movement::motion_query::is_moving(entity) != Some(false)
    {
        return;
    }
    let (rx, ry) = (entity.position.rx(), entity.position.ry());
    let in_contact = !entity.seldom.radio_contacts.is_empty();
    let Some(refinery) = substrate
        .occupancy
        .first_building_on_layer(rx, ry, MovementLayer::Ground)
        .filter(|&building| {
            substrate.entities.get(building).is_some_and(|building| {
                interner
                    .object_type(building.type_ref(), rules)
                    .is_some_and(|object| object.refinery)
                    && (
                        building.position.rx().wrapping_add(3),
                        building.position.ry().wrapping_add(1),
                    ) == (rx, ry)
            })
        })
    else {
        return;
    };
    if in_contact {
        crate::sim::radio::transmit_object_message_to_contact(
            &mut *substrate,
            interner,
            alliances,
            houses,
            ares_tunnels,
            terrain_objects,
            map.resolved_terrain.as_ref(),
            session.binary_frame(),
            &mut *lifecycle_test_events,
            id,
            crate::sim::radio::RadioMessage::Break,
            rules,
        );
    }
    drive_off_refinery(
        playfield_bounds,
        playfield_size_height,
        &substrate.occupancy,
        &substrate.raw_cell_occupation,
        &substrate.entities,
        &mut substrate.call_follow_ups,
        &substrate.voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        map,
        rules,
        id,
        refinery,
        false,
    );
    substrate
        .call_follow_ups
        .push(crate::sim::world::CallFollowUp::QueueMission {
            id,
            mission: MissionType::Move,
            commence: true,
        });
}

/// One Mission_Harvest step from `at`: to the dispatch's end, or to the next
/// thing it asks of the world.
pub(super) fn process_miner(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    production: &ProductionState,
    terrain_objects: &TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    teams: &dyn TeamRoster,
    houses: &mut Houses,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    ares_firestorm: &FirestormHouses,
    ares_tunnels: &AresTunnels,
    triggers: &TriggerRuntime,
    rules: &RuleSet,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    snap: &mut MinerSnapshot,
    at: MinerAt,
) -> Result<MinerAsk, TiberiumImageError> {
    match at {
        MinerAt::Enter => {}
        MinerAt::Looking(at) => {
            return harvest_looking(
                playfield_bounds,
                playfield_size_height,
                substrate,
                interner,
                terrain_objects,
                session,
                debug_tools,
                object_placement_scope,
                rng,
                fog,
                alliances,
                lifecycle_test_events,
                sounds,
                teams,
                houses,
                &*map,
                ares_firestorm,
                ares_tunnels,
                triggers,
                rules,
                overlay_registry,
                snap,
                at,
            );
        }
        MinerAt::Cutting(at) => {
            return harvest_cutting(
                playfield_bounds,
                playfield_size_height,
                substrate,
                &*interner,
                terrain_objects,
                ore_growth_config,
                ore_growth_state,
                session,
                debug_tools,
                object_placement_scope,
                rng,
                fog,
                alliances,
                teams,
                &*houses,
                map,
                dirty_cells,
                ares_firestorm,
                rules,
                overlay_registry,
                snap,
                at,
            );
        }
        MinerAt::RateEpilogue => {
            arm_rate_epilogue(&mut *rng, &*substrate, rules, snap);
            return Ok(MinerAsk::Done);
        }
        MinerAt::Return => return Ok(MinerAsk::Done),
    }
    // Mission_Harvest73E5E0 reaches its dock/type gates and state switch even
    // while Drive retains a track. The state's non-null NavCom branch owns
    // the still-driving Rate/RNG epilogue73EF77; a generic track guard here
    // would suppress that dispatch and advance the scenario stream wrongly.
    // `UnitClass::Mission_Harvest @ 0x0073E5E0` preamble (decompiled
    // 2026-09-05): after the non-harvester (`return 0x1C2`) and slave-host
    // exits, the handler walks the type's `Dock=` list (`Type+0x3EC`, count
    // `+0x3F8`) and enters its state switch only for the FIRST dock type with
    // `HouseClass::CountOwnedInstances > 0`. When no entry has one — the
    // house lost its last refinery, or the type lists no `Dock=` at all — it
    // falls out of the loop to `Queue_Mission(Guard, 0); return 1`. The
    // `IsControlledByHuman` test at the head only decides whether the
    // `+0x3F8 == 0` case takes the same Guard queue early or reaches it
    // through the empty loop; both houses end on Guard, so the human test is
    // inert and not modelled.
    // Ares 3.0 1004D6C0 (hook 0x73E66D) jumps over the Dock= loop to
    // 0x73E6CF: only a computer house's harvester with no Dock= at all
    // (0x73E638..0x73E660) still queues Guard.
    let sleeps = if rules.ares_form() {
        interner
            .object_type(snap.type_id, rules)
            .is_some_and(|object| {
                object.dock.is_empty()
                    && !houses
                        .get(&snap.owner)
                        .is_some_and(|house| house.is_controlled_by_human(session.rule_policy()))
            })
    } else {
        !house_owns_dock_instance(&*interner, &*houses, rules, snap)
    };
    if sleeps {
        queue_guard_from_harvest(
            &substrate.occupancy,
            &mut substrate.entities,
            &substrate.miners,
            &*interner,
            &*houses,
            map.resolved_terrain.as_ref(),
            session.binary_frame(),
            snap,
            rules,
        );
        snap.dispatch_delay = DISPATCH_NEXT_FRAME;
        return Ok(MinerAsk::Done);
    }

    match snap.state {
        MinerState::SearchOre => harvest_looking(
            playfield_bounds,
            playfield_size_height,
            substrate,
            interner,
            terrain_objects,
            session,
            debug_tools,
            object_placement_scope,
            rng,
            fog,
            alliances,
            lifecycle_test_events,
            sounds,
            teams,
            houses,
            &*map,
            ares_firestorm,
            ares_tunnels,
            triggers,
            rules,
            overlay_registry,
            snap,
            LookingAt::Enter,
        ),
        MinerState::Harvest => harvest_cutting(
            playfield_bounds,
            playfield_size_height,
            substrate,
            &*interner,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            debug_tools,
            object_placement_scope,
            rng,
            fog,
            alliances,
            teams,
            &*houses,
            map,
            dirty_cells,
            ares_firestorm,
            rules,
            overlay_registry,
            snap,
            CuttingAt::Enter,
        ),
        // Native return/finding-home state has no per-frame exit: every
        // dispatch leaves through the default Rate epilogue, after the
        // destination setter its last act left.
        MinerState::ReturnToRefinery => {
            if handle_return(
                playfield_bounds,
                playfield_size_height,
                substrate,
                interner,
                production,
                terrain_objects,
                session,
                debug_tools,
                object_placement_scope,
                rng,
                fog,
                alliances,
                lifecycle_test_events,
                sounds,
                teams,
                &*houses,
                &*map,
                ares_firestorm,
                ares_tunnels,
                triggers,
                rules,
                snap,
            ) {
                return Ok(MinerAsk::Drain(MinerAt::RateEpilogue));
            }
            arm_rate_epilogue(&mut *rng, &*substrate, rules, snap);
            Ok(MinerAsk::Done)
        }
        MinerState::Dock => {
            handle_handoff(
                &substrate.occupancy,
                &mut substrate.entities,
                &substrate.miners,
                &*interner,
                &*houses,
                map.resolved_terrain.as_ref(),
                session.binary_frame(),
                snap,
                rules,
            );
            Ok(MinerAsk::Done)
        }
        MinerState::WaitNoOre => {
            let looks_again = handle_going_to_idle(
                playfield_bounds,
                playfield_size_height,
                &substrate.occupancy,
                &substrate.raw_cell_occupation,
                &substrate.entities,
                &mut substrate.call_follow_ups,
                &substrate.voxel_anims,
                &*interner,
                terrain_objects,
                session,
                alliances,
                &*houses,
                &*map,
                rules,
                snap,
            );
            if looks_again {
                return Ok(MinerAsk::Drain(MinerAt::Return));
            }
            // Native state 4 has no `return 1` exit: every dispatch falls
            // into the default Rate epilogue (`0x0073EF97`), after the
            // setter and Queue_Mission its notes hold.
            Ok(MinerAsk::Drain(MinerAt::RateEpilogue))
        }
    }
}

// -- State handlers --

/// `UnitClass::Mission_Harvest @ 0x0073E5E0` state 0 (LOOKING),
/// `0x0073E6F1..0x0073E92C`. Native evidence:
/// tools/spatial_oracle/harvest_field.json `harvest` rows `s0_*`.
///
/// - A full miner (Storage% >= 1.0, `0x0073E706`) goes home: state 2,
///   next frame.
/// - The archived ore cell (Techno+0x218) becomes the destination through
///   the class setter and the archive clears (`0x0073E72A..0x0073E750`); the
///   scan's flag argument drops to 0.
/// - Unit+0x6D2 clears (`0x0073E75B`). An active Teleport holding a NavCom
///   takes the NULL destination (`0x0073E793..0x0073E83E`).
/// - `Search_For_Tiberium_And_Move(TiberiumLongScan)` (`0x0073E864`). A
///   miner already on its best cell harvests: Unit+0x6D2 set, the StageClass
///   armed at the literal rate 2, state 1, next frame (`0x0073E87D..
///   0x0073E8BD`).
/// - A miss with no NavCom and no archive parks (state 4, House+0x242, the
///   fixed 105 frames, no draw; `0x0073E8EA..0x0073E91C`). A miss with an
///   archive re-takes it as the destination (`0x0073E8D7`; the clear above
///   leaves this arm dead). Driving, or just sent off, it leaves through the
///   Rate epilogue.
///
/// Each class setter leaves its notes for the world caller to apply right
/// after it, and the search's scan its answer for a Wasm module's word
/// ([`MinerAsk`]); the state goes on from `at`.
///
/// RESIDUAL: `Weeder=` takes this long scan, while native's shorter scan
/// (`0x0073E76C`) is not modeled; an archive that is an object (the
/// base-defence responder's post) is not re-taken as a destination: VERA
/// assigns cell archives only.
fn harvest_looking(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    teams: &dyn TeamRoster,
    houses: &mut Houses,
    map: &WorldMap,
    ares_firestorm: &FirestormHouses,
    ares_tunnels: &AresTunnels,
    triggers: &TriggerRuntime,
    rules: &RuleSet,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    snap: &mut MinerSnapshot,
    mut at: LookingAt,
) -> Result<MinerAsk, TiberiumImageError> {
    let id = snap.entity_id;
    loop {
        at = match at {
            LookingAt::Enter => {
                if snap.miner.is_full() {
                    snap.state = MinerState::ReturnToRefinery;
                    return Ok(MinerAsk::Done);
                }
                let archive = substrate
                    .entities
                    .get(id)
                    .and_then(|entity| entity.archive_target());
                if let Some(archive) = archive {
                    let object = interner.object_type(snap.type_id, rules);
                    // Phobos `UnitClass_MissionHarvest_HarvesterScanAfterUnload`
                    // (`0x73E730`): a non-Weeder harvester with the switch on
                    // rescans and keeps a cell nearer than its recorded one.
                    let rescan = rules.phobos()
                        && object.is_some_and(|object| {
                            !object.weeder
                                && object.harvester_scan_after_unload.unwrap_or(
                                    rules.general.phobos_harvester_scan_after_unload,
                                )
                        });
                    if rescan {
                        // `Scan_For_Tiberium(&cellBuffer, TiberiumLongScan /
                        // LeptonsPerCell, 0)`: the hook reads the stock
                        // RulesClass field, not Ares' `Harvester.LongScan`.
                        let range = super::ore_scan::scan_cells(rules.tiberium_long_scan());
                        let field = harvest_field(interner, snap.type_id, rules);
                        return Ok(MinerAsk::HarvestCell {
                            native: super::ore_scan::scan_for_tiberium(
                                playfield_bounds,
                                playfield_size_height,
                                &substrate.occupancy,
                                &substrate.raw_cell_occupation,
                                &substrate.entities,
                                &substrate.slave_managers,
                                interner,
                                terrain_objects,
                                session,
                                debug_tools,
                                object_placement_scope,
                                fog,
                                alliances,
                                teams,
                                &*houses,
                                &*map,
                                ares_firestorm,
                                rules,
                                overlay_registry,
                                field,
                                id,
                                range,
                            )?,
                            then: HarvestCellThen::ScanAfterUnload { archive },
                        });
                    }
                    assign_archive_destination(
                        &substrate.entities,
                        &mut substrate.call_follow_ups,
                        &substrate.voxel_anims,
                        &*interner,
                        terrain_objects,
                        session,
                        alliances,
                        &*houses,
                        map,
                        rules,
                        id,
                        archive,
                    );
                    return Ok(MinerAsk::Drain(MinerAt::Looking(LookingAt::Archived)));
                }
                LookingAt::Teleport
            }
            LookingAt::Rescanned { archive, cell } => {
                // `0x73E730`: `pCell` replaces the recorded focus when its
                // `DistanceFrom` is above zero and below the focus's.
                let focus = match archive {
                    crate::sim::combat::TargetKind::Cell(x, y) => {
                        Some((i64::from(x), i64::from(y)))
                    }
                    crate::sim::combat::TargetKind::Entity(entity_id) => substrate
                        .entities
                        .get(entity_id)
                        .map(|entity| {
                            (
                                i64::from(entity.position.rx()),
                                i64::from(entity.position.ry()),
                            )
                        }),
                };
                let chosen = match cell {
                    Some((x, y)) => {
                        let distance = (i64::from(x) - i64::from(snap.rx)).pow(2)
                            + (i64::from(y) - i64::from(snap.ry)).pow(2);
                        let nearer = focus.is_none_or(|(fx, fy)| {
                            distance
                                < (fx - i64::from(snap.rx)).pow(2)
                                    + (fy - i64::from(snap.ry)).pow(2)
                        });
                        if distance > 0 && nearer {
                            crate::sim::combat::TargetKind::Cell(x, y)
                        } else {
                            archive
                        }
                    }
                    None => archive,
                };
                assign_archive_destination(
                    &substrate.entities,
                    &mut substrate.call_follow_ups,
                    &substrate.voxel_anims,
                    &*interner,
                    terrain_objects,
                    session,
                    alliances,
                    &*houses,
                    map,
                    rules,
                    id,
                    chosen,
                );
                if let Some(entity) = substrate.entities.get_mut(id) {
                    entity.set_archive_target(None);
                }
                return Ok(MinerAsk::Drain(MinerAt::Looking(LookingAt::Archived)));
            }
            LookingAt::Archived => {
                if let Some(entity) = substrate.entities.get_mut(id) {
                    entity.set_archive_target(None);
                }
                LookingAt::Teleport
            }
            LookingAt::Teleport => {
                snap.miner.end_harvest();
                let teleport_with_nav = substrate.entities.get(id).is_some_and(|entity| {
                    entity.navigation.nav_com().is_some()
                        && entity
                            .locomotor
                            .as_ref()
                            .is_some_and(|loco| loco.active_kind() == LocomotorKind::Teleport)
                });
                if teleport_with_nav {
                    set_unit_null_destination(
                        playfield_bounds,
                        playfield_size_height,
                        object_placement_scope.depth(),
                        &mut *substrate,
                        &mut *interner,
                        terrain_objects,
                        session,
                        debug_tools,
                        &mut *rng,
                        fog,
                        alliances,
                        &mut *lifecycle_test_events,
                        &mut *sounds,
                        teams,
                        &*houses,
                        map.zone_grid.as_ref(),
                        &map.path_grid,
                        &map.resolved_terrain,
                        &map.shared_cell_dummy,
                        map.overlay_grid.as_ref(),
                        ares_firestorm,
                        ares_tunnels,
                        triggers,
                        id,
                        rules,
                    );
                    return Ok(MinerAsk::Drain(MinerAt::Looking(LookingAt::Search)));
                }
                LookingAt::Search
            }
            LookingAt::Search => {
                // Ares 3.0 1004D640 (hooks 0x73E772/0x73E851): Harvester.LongScan.
                let range = super::ore_scan::scan_cells(super::ore_scan::harvester_value(
                    interner.object_type(snap.type_id, rules),
                    super::ore_scan::HarvesterKey::LongScan,
                    rules.tiberium_long_scan(),
                ));
                let field = harvest_field(interner, snap.type_id, rules);
                match search_for_tiberium(
                    playfield_bounds,
                    playfield_size_height,
                    &substrate.occupancy,
                    &substrate.raw_cell_occupation,
                    &substrate.entities,
                    &substrate.slave_managers,
                    &*interner,
                    terrain_objects,
                    session,
                    debug_tools,
                    object_placement_scope,
                    fog,
                    alliances,
                    teams,
                    &*houses,
                    map,
                    ares_firestorm,
                    rules,
                    overlay_registry,
                    field,
                    id,
                    range,
                )? {
                    SearchScan::Skipped => LookingAt::Searched { found: false },
                    SearchScan::Scanned(native) => {
                        return Ok(MinerAsk::HarvestCell {
                            native,
                            then: HarvestCellThen::Looking,
                        });
                    }
                }
            }
            LookingAt::Decided { cell } => match search_for_tiberium_move(
                &substrate.entities,
                &mut substrate.call_follow_ups,
                &substrate.voxel_anims,
                &*interner,
                terrain_objects,
                session,
                alliances,
                &*houses,
                map,
                rules,
                id,
                cell,
            ) {
                SearchMove::Here => LookingAt::Searched { found: true },
                SearchMove::Missed => LookingAt::Searched { found: false },
                SearchMove::Sent => {
                    return Ok(MinerAsk::Drain(MinerAt::Looking(LookingAt::Searched {
                        found: false,
                    })));
                }
            },
            LookingAt::Searched { found: true } => {
                snap.miner.begin_harvest();
                arm_stage(&mut *substrate, snap.entity_id, session.binary_frame(), 2);
                snap.state = MinerState::Harvest;
                return Ok(MinerAsk::Done);
            }
            LookingAt::Searched { found: false } => {
                return Ok(harvest_looking_missed(
                    substrate,
                    &*interner,
                    terrain_objects,
                    session,
                    rng,
                    alliances,
                    houses,
                    map,
                    rules,
                    snap,
                ));
            }
        };
    }
}

/// VERA improvement (docs/en/vera-ai.md, "Harvesters from its war factory"):
/// whether a house that takes the no-ore fixes
/// ([`super::no_ore_rescan::takes_no_ore_fixes`]: VERA AI, and under Fix
/// Original Gameplay Bugs, Original AI too) leaves its no-ore latch
/// (`House+0x242`, RA2 `+0x189`) alone for a miss by miner `id`: one whose radio contact 0 is
/// still the war factory it leaves, the test of the Unit setter's
/// WeaponsFactory arm (`0x00742D46`, RA2 `0x00706601`; mission Harvest is
/// never its Enter exception).
///
/// A new harvester starts Harvest at Unlimbo and scans in the same frame,
/// already linked to its factory. The scan finds ore, but that arm only
/// queues the ore Cell for after the exit and sets no NavCom, so the miss
/// path latches with ore in reach. With no clearing writer, the house's
/// Unit chooser never takes a harvester again. Out of the factory the miner
/// scans again, and a miss there still latches. Human houses, and without
/// the switch Original AI houses, keep the original write.
fn ignores_factory_miss(
    entities: &EntityStore,
    interner: &StringInterner,
    house: &crate::sim::house_state::HouseState,
    id: u64,
    rules: &RuleSet,
    policy: crate::rules::rule_policy::RulePolicy,
) -> bool {
    super::no_ore_rescan::takes_no_ore_fixes(house, rules, policy)
        && entities
            .get(id)
            .and_then(|miner| miner.seldom.radio_contacts.slot(0))
            .is_some_and(|contact| {
                crate::sim::production::is_weapons_factory(entities, interner, contact, rules)
            })
}

/// State 0 after a search that did not answer true (`0x0073E8C3..`).
/// `Mission_Harvest 0x0073E5E0` checks Techno+0x5A4 at `0x0073E8C3` only
/// after its ore-search miss. An ArchiveTarget destination may have installed
/// this NavCom at `0x0073E741`, so read the live field here: `0x0073E8CB`
/// then clears Techno+3D0 at `0x0073E925`.
fn harvest_looking_missed(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    rng: &mut SimRng,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    map: &WorldMap,
    rules: &RuleSet,
    snap: &mut MinerSnapshot,
) -> MinerAsk {
    let id = snap.entity_id;
    let driving = substrate
        .entities
        .get(id)
        .is_some_and(|entity| entity.navigation.nav_com().is_some());
    if driving {
        if let Some(entity) = substrate.entities.get_mut(id) {
            entity.set_useless(false);
        }
        arm_rate_epilogue(&mut *rng, &*substrate, rules, snap);
        return MinerAsk::Done;
    }
    let archive = substrate
        .entities
        .get(id)
        .and_then(|entity| entity.archive_target());
    let Some(archive) = archive else {
        // The no-NavCom/no-archive miss writes Techno+3D0=1 at
        // `0x0073E8FA`. The state-4 RepairBay probe is inert and its
        // dispatch is overwritten by `handle_going_to_idle`.
        if let Some(entity) = substrate.entities.get_mut(id) {
            entity.set_useless(true);
        }
        snap.state = MinerState::WaitNoOre;
        if let Some(house) = houses.get_mut(&snap.owner).filter(|house| {
            !ignores_factory_miss(
                &substrate.entities,
                interner,
                house,
                id,
                rules,
                session.rule_policy(),
            )
        }) {
            // `MOV byte ptr [ECX+0x242], 1` at `0x0073E911`, gated on
            // `UnitType+0xE0E` (`Harvester=yes`) — true for every kind
            // dispatched here (slave hosts never reach this handler).
            house.note_harvester_no_ore();
        }
        snap.dispatch_delay = NO_ORE_DELAY;
        return MinerAsk::Done;
    };
    // `0x0073E8D7..0x0073E8DF`, then the Rate epilogue (`0x0073E8E5`).
    assign_archive_destination(
        &substrate.entities,
        &mut substrate.call_follow_ups,
        &substrate.voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        &*houses,
        map,
        rules,
        id,
        archive,
    );
    MinerAsk::Drain(MinerAt::RateEpilogue)
}

/// The state-0 no-ore return (`return 0x69` at `0x0073E91C`): frames until
/// the GOING-TO-IDLE state dispatches. Not an INI value.
const NO_ORE_DELAY: i32 = 0x69;

/// `vt+0x480(ArchiveTarget, 1)` (`0x0073E741`, `0x0073E8DF`): pass the
/// retained pointer directly. Unlike an ore/departure coordinate, an archive
/// must not perform a fresh Map lookup that restamps the shared Dummy cell.
fn assign_archive_destination(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    map: &WorldMap,
    rules: &RuleSet,
    id: u64,
    archive: crate::sim::combat::TargetKind,
) {
    if let Err(cause) = crate::sim::mission::authority::leave_destination_represented(
        entities,
        &mut *call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        map.resolved_terrain.as_ref(),
        map.overlay_grid.as_ref(),
        id,
        Some(archive.into()),
        rules,
        false,
    ) {
        log::warn!("Miner archive destination {id}: {cause}");
    }
}

/// Arm the Unit+0xF8 StageClass: value 0, timer and rate `rate` from `now`.
fn arm_stage(substrate: &mut ObjectSubstrate, id: u64, now: u32, rate: u32) {
    substrate
        .entities
        .restart_native_stage(id, 0, now as i32, rate as i32);
}

/// `HarvesterLoadRate=` as the StageClass rate (Rules+0x1520). A Weeder's
/// weed arm arms the same stage at three times that (`0x0073D4F4`). Phobos
/// `HarvesterLoadRate=` (`UnitTypeExt`, hooks `0x73D515`/`0x73D5D5`/`0x73E951`)
/// replaces the global with the type's own value.
fn load_rate(
    field: super::ore_scan::HarvestField,
    rules: &RuleSet,
    object: Option<&crate::rules::object_type::ObjectType>,
) -> u32 {
    let rate = if rules.phobos() {
        object.and_then(|object| object.harvester_load_rate)
    } else {
        None
    }
    .unwrap_or(rules.general.harvester_load_rate)
    .max(0) as u32;
    if field == super::ore_scan::HarvestField::Weed {
        rate.saturating_mul(3)
    } else {
        rate
    }
}

/// Whether the miner stands on its resource layer. A trip to another cell
/// can end before the next harvest dispatch rechecks the resource.
pub fn on_harvest_field(
    sim: &Simulation,
    rules: &RuleSet,
    unit: &crate::sim::game_entity::GameEntity,
) -> bool {
    !sim.entities().on_bridge(unit.stable_id())
        && super::ore_scan::cell_has_harvest_field(
            harvest_field(sim.interner(), unit.type_ref(), rules),
            sim.resolved_terrain(),
            sim.overlay_grid(),
            Some(rules.overlay_registry()),
            (unit.position.rx(), unit.position.ry()),
        )
}

/// The resource arm a miner works: a `Weeder=` type reads weeds at three
/// times the stage rate (`0x0073D4F4`), every other `Harvester=` type ore.
fn harvest_field(
    interner: &StringInterner,
    type_id: InternedId,
    rules: &RuleSet,
) -> super::ore_scan::HarvestField {
    if interner
        .object_type(type_id, rules)
        .is_some_and(|object| object.weeder)
    {
        super::ore_scan::HarvestField::Weed
    } else {
        super::ore_scan::HarvestField::Ore
    }
}

/// `UnitClass::Mission_Harvest @ 0x0073E5E0` state 1 (HARVESTING),
/// `0x0073E931..0x0073EB2B`; every exit is the next frame. Native evidence:
/// tools/spatial_oracle/harvest_field.json `harvest` rows `s1_*`.
///
/// - An unarmed StageClass (rate 0) is armed at `HarvesterLoadRate`
///   (`0x0073E93B`). Until the stage reaches 9 nothing else runs
///   (`0x0073E96F`); the TechnoClass::AI stage tick after this dispatch
///   advances it, so a cut comes `9 * rate + 1` frames after an arming.
/// - `Harvest_Ore_Tick` ([`harvest_ore_tick`]); success stays here.
/// - Failure clears Unit+0x6D2. A full harvester (Storage% == 1.0,
///   `0x0073E9B9`) goes home: state 2, and the archive becomes the best cell
///   `Scan_For_Tiberium(TiberiumShortScan)` finds, or none (`0x0073E9E4..
///   0x0073EA7B`).
/// - Otherwise `Search_For_Tiberium_And_Move(TiberiumShortScan)`: a miss
///   with no NavCom clears the archive and goes home (`0x0073EAEE`); a hit
///   stays here with Unit+0x6D2 set (`0x0073EB0E`). The stage is not
///   re-armed, so a miner that hops to the next cell cuts on arrival.
///
/// Both scans' answers wait for a Wasm module's word, and the search's
/// setter leaves its notes for the world caller to apply right after it
/// ([`MinerAsk`]); the state goes on from `at`.
fn harvest_cutting(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    teams: &dyn TeamRoster,
    houses: &Houses,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    ares_firestorm: &FirestormHouses,
    rules: &RuleSet,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    snap: &mut MinerSnapshot,
    mut at: CuttingAt,
) -> Result<MinerAsk, TiberiumImageError> {
    let id = snap.entity_id;
    loop {
        at = match at {
            CuttingAt::Enter => {
                let now = session.binary_frame();
                let field = harvest_field(interner, snap.type_id, rules);
                let object = interner.object_type(snap.type_id, rules);
                if substrate
                    .entities
                    .stage(id)
                    .is_some_and(|stage| stage.rate() == 0)
                {
                    arm_stage(&mut *substrate, id, now, load_rate(field, rules, object));
                }
                if substrate
                    .entities
                    .stage(id)
                    .is_none_or(|stage| stage.value() < 9)
                {
                    return Ok(MinerAsk::Done);
                }
                if harvest_ore_tick(
                    &mut *substrate,
                    interner,
                    terrain_objects,
                    ore_growth_config,
                    &mut *ore_growth_state,
                    session,
                    &mut *rng,
                    &mut map.resolved_terrain,
                    &mut map.overlay_grid,
                    &mut *dirty_cells,
                    rules,
                    overlay_registry,
                    debug_tools,
                    snap,
                )? {
                    return Ok(MinerAsk::Done);
                }
                snap.miner.end_harvest();
                // Ares 3.0 1004D680 (hooks 0x73E9F1/0x73EA17/0x73EAA6/0x73EAC6):
                // Harvester.ShortScan.
                let range = super::ore_scan::scan_cells(super::ore_scan::harvester_value(
                    interner.object_type(snap.type_id, rules),
                    super::ore_scan::HarvesterKey::ShortScan,
                    rules.tiberium_short_scan(),
                ));
                if snap.miner.cargo().len() == usize::from(snap.miner.capacity_bales()) {
                    snap.state = MinerState::ReturnToRefinery;
                    let native = super::ore_scan::scan_for_tiberium(
                        playfield_bounds,
                        playfield_size_height,
                        &substrate.occupancy,
                        &substrate.raw_cell_occupation,
                        &substrate.entities,
                        &substrate.slave_managers,
                        interner,
                        terrain_objects,
                        session,
                        debug_tools,
                        object_placement_scope,
                        fog,
                        alliances,
                        teams,
                        houses,
                        &*map,
                        ares_firestorm,
                        rules,
                        overlay_registry,
                        field,
                        id,
                        range,
                    )?;
                    return Ok(MinerAsk::HarvestCell {
                        native,
                        then: HarvestCellThen::CuttingArchive,
                    });
                }
                match search_for_tiberium(
                    playfield_bounds,
                    playfield_size_height,
                    &substrate.occupancy,
                    &substrate.raw_cell_occupation,
                    &substrate.entities,
                    &substrate.slave_managers,
                    interner,
                    terrain_objects,
                    session,
                    debug_tools,
                    object_placement_scope,
                    fog,
                    alliances,
                    teams,
                    houses,
                    &*map,
                    ares_firestorm,
                    rules,
                    overlay_registry,
                    field,
                    id,
                    range,
                )? {
                    SearchScan::Skipped => CuttingAt::Searched { found: false },
                    SearchScan::Scanned(native) => {
                        return Ok(MinerAsk::HarvestCell {
                            native,
                            then: HarvestCellThen::Cutting,
                        });
                    }
                }
            }
            CuttingAt::Archive { cell } => {
                if let Some(entity) = substrate.entities.get_mut(id) {
                    entity.set_archive_target(
                        cell.map(|(x, y)| crate::sim::combat::TargetKind::Cell(x, y)),
                    );
                }
                return Ok(MinerAsk::Done);
            }
            CuttingAt::Decided { cell } => match search_for_tiberium_move(
                &substrate.entities,
                &mut substrate.call_follow_ups,
                &substrate.voxel_anims,
                interner,
                terrain_objects,
                session,
                alliances,
                houses,
                &*map,
                rules,
                id,
                cell,
            ) {
                SearchMove::Here => CuttingAt::Searched { found: true },
                SearchMove::Missed => CuttingAt::Searched { found: false },
                SearchMove::Sent => {
                    return Ok(MinerAsk::Drain(MinerAt::Cutting(CuttingAt::Searched {
                        found: false,
                    })));
                }
            },
            CuttingAt::Searched { found } => {
                let driving = substrate
                    .entities
                    .get(id)
                    .is_some_and(|entity| entity.navigation.nav_com().is_some());
                if !found && !driving {
                    if let Some(entity) = substrate.entities.get_mut(id) {
                        entity.set_archive_target(None);
                    }
                    snap.state = MinerState::ReturnToRefinery;
                    return Ok(MinerAsk::Done);
                }
                snap.state = MinerState::Harvest;
                snap.miner.begin_harvest();
                return Ok(MinerAsk::Done);
            }
        };
    }
}

/// [`harvest_ore_tick`] on `id` alone, as the oracle calls it.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn harvest_ore_tick_for_test(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<OverlayGrid>,
    dirty_cells: &mut DirtyCells,
    rules: &RuleSet,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    id: u64,
    debug_tools: &crate::sim::world::gated::DebugTools,
) -> bool {
    let mut snap = build_miner_snapshot(&substrate.entities, &substrate.miners, id)
        .expect("a dispatchable miner");
    let result = harvest_ore_tick(
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        resolved_terrain,
        overlay_grid,
        dirty_cells,
        rules,
        overlay_registry,
        debug_tools,
        &mut snap,
    );
    // The owner takes the working copy back onto its record.
    substrate.install_miner_record(id, snap.miner);
    result.expect("valid Tiberium image in harvest fixture")
}

/// `UnitClass::Harvest_Ore_Tick @ 0x0073D450`. Native evidence:
/// tools/spatial_oracle/harvest_field.json `ore_tick` rows.
///
/// - A mover holding a NavCom answers true and touches nothing.
/// - Not `Harvester=`, full (Storage% >= 1.0) or off Tiberium land: the
///   StageClass resets (value 0, rate 0, timer at now for 0) and it answers
///   false.
/// - Otherwise it asks `CellClass::Reduce_Tiberium` for
///   `ftol(min(1.0, Storage - total))` — one level, integer cargo keeping a
///   whole level free below full — and stores what it removed; a positive
///   removal re-arms the stage at `HarvesterLoadRate` and answers true. A
///   density-0 cell clears for nothing: false, stage untouched.
///
/// - `Weeder=` takes the `0x0073D4A6..0x0073D570` arm: `Reduce_Weed` redraws
///   the vein field without reducing Tiberium, then one bale is added, and a
///   second when the hold is still below full. The stage re-arms at
///   `HarvesterLoadRate * 3`.
///
/// Cargo retains native tiberium identities but uses whole bales where native
/// keeps float StorageClass amounts (see the Unload residual).
fn harvest_ore_tick(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<OverlayGrid>,
    dirty_cells: &mut DirtyCells,
    rules: &RuleSet,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    debug_tools: &crate::sim::world::gated::DebugTools,
    snap: &mut MinerSnapshot,
) -> Result<bool, TiberiumImageError> {
    let id = snap.entity_id;
    let now = session.binary_frame();
    if substrate
        .entities
        .get(id)
        .is_some_and(|entity| entity.navigation.nav_com().is_some())
    {
        return Ok(true);
    }
    let on_bridge = substrate.entities.on_bridge(id);
    let cell = (snap.rx, snap.ry);
    let object = interner.object_type(snap.type_id, rules);
    let weeder = object.is_some_and(|object| object.weeder);
    let harvester = object.is_some_and(|object| object.harvester);
    // `0x0073E62F`: a type with neither arm answers non-harvester; the
    // Weeder arm is the stock-dormant `0x0073E9A0` test Phobos clears.
    // A harvester sitting on top of an elevated bridge deck (`on_bridge`) must
    // not extract ore/weeds from the ground plane four levels underneath.
    if (!harvester && !weeder)
        || on_bridge
        || snap.miner.is_full()
        || !super::ore_scan::cell_has_harvest_field(
            if weeder {
                super::ore_scan::HarvestField::Weed
            } else {
                super::ore_scan::HarvestField::Ore
            },
            resolved_terrain.as_ref(),
            overlay_grid.as_ref(),
            overlay_registry,
            cell,
        )
    {
        arm_stage(&mut *substrate, id, now, 0);
        return Ok(false);
    }
    // Infinite Ore: a cut still fills the hold, but the cell keeps its
    // density, so the field never runs dry. A density-0 cell stays empty for
    // the ordinary path and does not feed this one. Weeders already produce
    // without reduction above, and craters keep their ordinary reduction.
    if !weeder
        && crate::sim::cheats::cheat_flags(debug_tools).infinite_ore
        && let Some(view) =
            overlay_grid
                .as_ref()
                .zip(overlay_registry)
                .and_then(|(grid, registry)| {
                    crate::sim::tiberium::tiberium_cell_view(
                        grid,
                        registry,
                        &rules.tiberium_types,
                        cell,
                    )
                    .ok()
                    .flatten()
                })
        && view.overlay_data > 0
        && let Some(bale) = CargoBale::of_type(view.tiberium_type, view.resource_type, rules)
    {
        snap.miner.add_bales(bale, 1);
        arm_stage(
            &mut *substrate,
            id,
            now,
            load_rate(super::ore_scan::HarvestField::Ore, rules, object),
        );
        return Ok(true);
    }
    if weeder {
        // `0x0073D4A6..0x0073D570`: `Reduce_Weed` only redraws the vein
        // field, then one bale is added, and a second when the hold is still
        // below full. No Tiberium reduction and no resource value: the
        // house store counts bales through `GiveWeed`.
        let remaining = snap
            .miner
            .capacity_bales()
            .saturating_sub(snap.miner.cargo().len() as u16);
        let amount = remaining.min(2);
        if amount > 0 {
            snap.miner.add_bales(
                CargoBale {
                    tiberium_type: crate::rules::tiberium_type::TiberiumTypeId(0),
                    resource_type: super::ResourceType::Ore,
                    value: 0,
                },
                amount,
            );
        }
        arm_stage(
            &mut *substrate,
            id,
            now,
            load_rate(super::ore_scan::HarvestField::Weed, rules, object),
        );
        return Ok(amount > 0);
    }
    let request = snap
        .miner
        .capacity_bales()
        .saturating_sub(snap.miner.cargo().len() as u16)
        .min(1);
    let reduction = Simulation::reduce_tiberium_at_with_native_context(
        terrain_objects,
        ore_growth_config,
        &mut *ore_growth_state,
        session,
        &mut *rng,
        &*substrate,
        &mut *resolved_terrain,
        &mut *overlay_grid,
        &mut *dirty_cells,
        cell,
        request,
        rules,
        overlay_registry,
    )?;
    let Some(bale) = CargoBale::from_reduction(reduction, rules) else {
        return Ok(false);
    };
    snap.miner.add_bales(bale, reduction.removed_amount);
    arm_stage(
        &mut *substrate,
        id,
        now,
        load_rate(super::ore_scan::HarvestField::Ore, rules, object),
    );
    Ok(true)
}

/// `UnitClass::Mission_Harvest @ 0x0073E5E0` state 2 (FINDING_HOME),
/// `0x0073EB2C..0x0073EE72`. Every exit is the caller's Rate epilogue. The
/// Teleporter byte (`Type+0xCD4`, loaded at `0x0073E6DE`) changes three steps.
/// Native evidence: tools/spatial_oracle/refinery_dock.json and
/// cmin_dock.json `mission_harvest` rows.
///
/// - With a NavCom (still driving) a War Miner only waits (`0x0073EB5A`). A
///   Teleporter first asks the narrow `Find_Docking_Bay(Dock, 0, 0)`
///   (`0x0073EB3A`): a bay drops NavCom and NavComAux raw (`0x004DF0D0`; no
///   locomotor Stop, so the Drive keeps its destination) and the state runs
///   on in the same dispatch.
/// - The narrow result within `HarvesterTooFarDistance` (Rules+0xD78), for a
///   Teleporter `ChronoHarvTooFarDistance` (+0xD7C), gets HELLO; ROGER writes
///   state 3 (`0x0073EB7E..0x0073EE68`).
/// - Otherwise the wide pass (`0x0073EC1F`) finds the dock to wait by. A War
///   Miner within 0x300 leptons of it waits where it is; a Teleporter never
///   does (`0x0073ECD0`). The miner is sent to the nearby passable cell around
///   the dock's NW cell plus art `QueueingCell=` (`0x0073ECDF..0x0073EDBB`),
///   or its destination is cleared when there is none. Neither destination
///   has a radio contact, so a Teleporter's arm makes it drive.
///
/// Either setter, the Unit's (`0x00741970`) or the NULL one, is the state's
/// last act and is left for the world caller to apply before the Rate
/// epilogue's draw: true when it left one.
fn handle_return(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    production: &ProductionState,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    teams: &dyn TeamRoster,
    houses: &Houses,
    map: &WorldMap,
    ares_firestorm: &FirestormHouses,
    ares_tunnels: &AresTunnels,
    triggers: &TriggerRuntime,
    rules: &RuleSet,
    snap: &mut MinerSnapshot,
) -> bool {
    let id = snap.entity_id;
    let teleporter = interner
        .object_type(snap.type_id, rules)
        .is_some_and(|object| object.teleporter);
    let driving = substrate
        .entities
        .get(id)
        .is_some_and(|entity| entity.navigation.nav_com().is_some());
    if driving && !teleporter {
        return false;
    }
    // The narrow pass takes only a bay with a free contact slot
    // (`FUN_0065ADF0` at `0x004DEF09`), so a driving Teleporter keeps its
    // NavCom while every bay is busy.
    let Some(requester_type) = interner.object_type(snap.type_id, rules) else {
        return false;
    };
    let dock_types = &requester_type.dock;
    let narrow = find_docking_bay(
        playfield_bounds,
        playfield_size_height,
        &mut *substrate,
        &*interner,
        production,
        terrain_objects,
        session,
        alliances,
        &mut *lifecycle_test_events,
        houses,
        map.zone_grid.as_ref(),
        map.resolved_terrain.as_ref(),
        ares_tunnels,
        rules,
        snap.entity_id,
        dock_types,
        false,
        false,
    );
    let detour = rules.chrono_miner_detour().filter(|_| teleporter);
    let narrow = match (narrow, detour) {
        (Some(free), Some(cells)) => find_docking_bay(
            playfield_bounds,
            playfield_size_height,
            &mut *substrate,
            &*interner,
            production,
            terrain_objects,
            session,
            alliances,
            &mut *lifecycle_test_events,
            houses,
            map.zone_grid.as_ref(),
            map.resolved_terrain.as_ref(),
            ares_tunnels,
            rules,
            snap.entity_id,
            dock_types,
            true,
            true,
        )
        .is_none_or(|nearest| {
            let terrain = map.resolved_terrain.as_ref();
            within_detour(&substrate.entities, terrain, id, free, nearest, cells)
        })
        .then_some(free),
        (narrow, _) => narrow,
    };
    if driving {
        if narrow.is_none() {
            return false;
        }
        if let Some(entity) = substrate.entities.get_mut(id) {
            entity.navigation.stop_moving();
        }
    }
    // Ares 3.0 1004D710/1004D6D0 (hooks 0x73EE40/0x73EC0E):
    // Harvester.TooFarDistance over either Rules distance.
    let too_far = super::ore_scan::harvester_value(
        Some(requester_type),
        super::ore_scan::HarvesterKey::TooFarDistance,
        if teleporter {
            rules.general.chrono_harv_too_far_distance
        } else {
            rules.general.harvester_too_far_distance
        },
    );
    if let Some(bay) = narrow
        && return_exceeds_too_far_threshold(
            &substrate.entities,
            map.resolved_terrain.as_ref(),
            id,
            bay,
            too_far,
        ) == Some(false)
        && crate::sim::radio::transmit_object_message(
            &mut *substrate,
            &*interner,
            alliances,
            houses,
            ares_tunnels,
            terrain_objects,
            map.resolved_terrain.as_ref(),
            session.binary_frame(),
            &mut *lifecycle_test_events,
            id,
            bay,
            RadioMessage::Hello,
            RadioPayload::default(),
            rules,
        ) == RadioResponse::Roger
    {
        snap.state = MinerState::Dock;
        return false;
    }
    let Some(bay) = find_docking_bay(
        playfield_bounds,
        playfield_size_height,
        &mut *substrate,
        &*interner,
        production,
        terrain_objects,
        session,
        alliances,
        &mut *lifecycle_test_events,
        houses,
        map.zone_grid.as_ref(),
        map.resolved_terrain.as_ref(),
        ares_tunnels,
        rules,
        snap.entity_id,
        dock_types,
        true,
        true,
    ) else {
        return false;
    };
    if (!teleporter || detour.is_some())
        && return_exceeds_too_far_threshold(
            &substrate.entities,
            map.resolved_terrain.as_ref(),
            id,
            bay,
            STAGING_MIN_CELLS,
        ) != Some(true)
    {
        return false;
    }
    match refinery_staging_cell(
        playfield_bounds,
        playfield_size_height,
        &substrate.occupancy,
        &substrate.raw_cell_occupation,
        &substrate.entities,
        &*interner,
        terrain_objects,
        map.zone_grid.as_ref(),
        map.path_grid.as_deref(),
        map.resolved_terrain.as_ref(),
        map.overlay_grid.as_ref(),
        session.binary_frame(),
        rules,
        id,
        bay,
    ) {
        Some(cell) => {
            substrate
                .call_follow_ups
                .push(crate::sim::world::CallFollowUp::UnitDestination {
                    id,
                    target: crate::sim::components::NavTargetRef::cell(cell.0, cell.1),
                    clear_queue: true,
                });
        }
        None => {
            assign_null_destination(
                playfield_bounds,
                playfield_size_height,
                object_placement_scope.depth(),
                &mut *substrate,
                &mut *interner,
                terrain_objects,
                session,
                debug_tools,
                &mut *rng,
                fog,
                alliances,
                &mut *lifecycle_test_events,
                &mut *sounds,
                teams,
                houses,
                map.zone_grid.as_ref(),
                &map.path_grid,
                &map.resolved_terrain,
                &map.shared_cell_dummy,
                map.overlay_grid.as_ref(),
                ares_firestorm,
                ares_tunnels,
                triggers,
                id,
                rules,
            );
        }
    }
    true
}

/// `0x0073ECD0`: a War Miner whose wide-pass dock is within `0x300` leptons
/// (3 cells) gets no staging destination. Under a
/// [`RuleSet::chrono_miner_detour`] neither does a Chrono Miner.
const STAGING_MIN_CELLS: i32 = 3;

/// `MapClass::Find_Nearby_Passable_Cell @ 0x0056DC20` as Mission_Harvest
/// state 2 calls it at `0x0073ED75`: seeded at the dock's NW cell
/// (`Location / 256`) plus the low words of art `QueueingCell=`, for the
/// movement [`refinery_staging_passability`] gives, bridges allowed, no
/// height or occupancy check and no target cell (frame-modulo pick). `None`
/// is the (0, 0) no-cell answer.
fn refinery_staging_cell(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    rules: &RuleSet,
    miner: u64,
    bay: u64,
) -> Option<(u16, u16)> {
    use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint};
    let (mover, status) = entities.get_with_status(miner)?;
    let mover_type = interner.object_type(mover.type_ref(), rules)?;
    let passability = refinery_staging_passability(rules.phobos(), mover_type, || {
        zone_grid?.get_zone_id_native(
            terrain?,
            (mover.position.rx(), mover.position.ry()),
            mover_type.movement_zone,
            status.on_bridge(),
        )
    });
    let building = entities.get(bay)?;
    let queueing = interner
        .object_type(building.type_ref(), rules)
        .map_or([0, 0], |object| object.queueing_cell);
    let seed = (
        i32::from((building.position.rx() as i16).wrapping_add(queueing[0] as i16)),
        i32::from((building.position.ry() as i16).wrapping_add(queueing[1] as i16)),
    );
    nearby_passable_cell(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        raw_occupation,
        entities,
        terrain_objects,
        zone_grid,
        path_grid,
        terrain,
        overlays,
        binary_frame,
        seed,
        NearbyArgs::plain(passability, NearbyFootprint::SINGLE),
    )
    .filter(|&cell| cell != (0, 0))
}

/// The movement the staging cell must admit. gamemd pushes SpeedType Wheel,
/// MovementZone Normal and no zone for every miner
/// (`0x0073ED56..0x0073ED5E`). Phobos (`UnitClass_Mission_Harvest_PathfindingFix`,
/// `0x0073ED66`) puts the miner's own types there and the zone it stands in,
/// except for a `Teleporter=`.
fn refinery_staging_passability(
    phobos: bool,
    miner: &crate::rules::object_type::ObjectType,
    own_zone: impl FnOnce() -> Option<u32>,
) -> crate::sim::find_nearby_cell::PassabilityArgs {
    use crate::rules::locomotor_type::SpeedType;
    use crate::sim::find_nearby_cell::PassabilityArgs;
    if phobos && !miner.teleporter {
        PassabilityArgs {
            speed_type: miner.speed_type,
            required_zone_id: own_zone(),
            movement_zone: miner.movement_zone,
            bridge_aware_zone: false,
        }
    } else {
        PassabilityArgs {
            speed_type: SpeedType::Wheel,
            required_zone_id: None,
            movement_zone: MovementZone::Normal,
            bridge_aware_zone: false,
        }
    }
}

/// Mission_Harvest state 3 (`0x0073EE8A`): `Queue_Mission(Enter, 0); return
/// 1`. UnitClass::AI's Ready/Commence step promotes it.
fn handle_handoff(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    miners: &crate::sim::miner::MinerStore,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    snap: &MinerSnapshot,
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
        snap.entity_id,
        MissionId::from_known(MissionType::Enter),
        0,
        now,
        &LiveReadyInputProvider { rules },
    );
}

/// `UnitClass::Mission_Harvest @ 0x0073E5E0` state 4 (GOING-TO-IDLE), the
/// cursor the scan-miss return parks in — gamemd's only entry into it. The
/// miss return carries the whole 105-frame wait as the dispatch delay, so the
/// body has no internal gate; the wait expiring *is* this dispatch. Body
/// (decompiled 2026-09-05, `0x0073EEA6..0x0073EF71`):
///
/// 1. `if Techno+0x3D0` (always 1 here, set by the miss return):
///    `Find_Docking_Bay(Rules+0x850 [General]RepairBay=, 0, 1)` →
///    `Queue_Mission(Hunt 0xF, 0)` when null else `Queue_Mission(Repair 0x14,
///    0)`. **Inert, EXCLUDED**: `MissionClass::Queue_Mission @ 0x005B35E0`
///    only overwrites `QueuedMission` (no Commence — `commence_now` is 0 and
///    the guard `current == Wait && mission == Guard || current == Selling`
///    never holds on Harvest), and step 3 below queues Guard over it in the
///    same dispatch. The shared `Find_Docking_Bay @ 0x004DF040` scanner
///    sends CAN_LOAD queries; stock UnitRepair queries only inspect admission
///    and do not reserve a slot or draw RNG. This overwritten repair/hunt
///    query remains outside the ordinary deposit/resume comparison. Stock
///    `RepairBay=GADEPT,NADEPT,CAOUTP` supplies the candidate types.
/// 2. `Look_up_building_in_cell(own cell)`: a building whose type has
///    `+0x16BB` (`Refinery=`) or `+0x16BC` (weeder dock, no stock type) set →
///    `Set_Destination(FUN_00703590(building))` — `Find_Nearby_Passable_Cell`
///    seeded at the building's `GetCoords` cell (foundation centre) for the
///    unit's movement zone. Ownership is not tested.
/// 3. `Queue_Mission(Guard 5, 0)`; fall into the Rate epilogue.
///
/// The queued Guard is promoted by the per-object AI host's
/// Ready-to-Commence step; while the miner is still driving off the refinery
/// the promotion defers and this state simply re-runs (re-queueing Guard is
/// idempotent). Once on Guard the Harvest handler is no longer dispatched;
/// what brings a miner back is `UnitClass::Mission_Guard @ 0x00740810` (the
/// chrono arms in `techno_ai/mission_handlers.rs`) or a player order
/// (MEGAMISSION Harvest or Enter, EventClass MEGAMISSION →
/// `Queue_Mission(mission, 0)` at `0x004C73B9`). A human war miner therefore
/// parks on Guard until re-ordered. State 4 tests no owner, so a computer
/// house's miner parks too. Mission_Guard's AI arm (`0x00740881..
/// 0x00740942`) re-queues Harvest only while `House+0x242` is clear
/// (`0x00740922`), and the miss that led here has just set it, with no
/// clearing writer (`HouseState::harvester_no_ore`). What still moves a
/// parked computer miner back to Harvest is an arm without that test:
/// Enter_Idle_Mode's harvester arm (`0x00738BD8`) after a later stop,
/// AreaGuard (`0x004D6D26`) or RUN_AWAY (`0x00737A98`).
///
/// Step 2 calls the existing `Simulation::techno_nearby_location` owner
/// (703590), including its movement-zone/GetZone/FNPC arguments. Pending
/// entry controls execute that original helper against supplied uniform
/// zones; they do not establish arbitrary map-zone construction. The
/// destination goes through the Unit setter, so a Chrono Miner drives it.
///
/// Where [`RuleSet::miners_keep_looking_for_ore`], neither step 3 nor the
/// epilogue runs. A miner driven off a refinery keeps its queued waypoints and
/// this state, for 15 frames; any other one searches again in 100. True then.
fn handle_going_to_idle(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    map: &WorldMap,
    rules: &RuleSet,
    snap: &mut MinerSnapshot,
) -> bool {
    let looks_again = rules.miners_keep_looking_for_ore();
    // 73EF1F selects the first ground Building before its type flags; no
    // dying filter or later matching refinery can replace that identity.
    // Phobos `UnitClass_MissionHarvest_AllOreGathered` (0x73EEA6) accepts a
    // `Weeder=` building as well, so a weeder parked on its home pad drives
    // off instead of queuing Guard on it.
    let home = occupancy
        .first_building_on_layer(snap.rx, snap.ry, MovementLayer::Ground)
        .filter(|&sid| {
            entities.get(sid).is_some_and(|building| {
                interner
                    .object_type(building.type_ref(), rules)
                    .is_some_and(|kind| kind.refinery || kind.weeder)
            })
        });
    if let Some(home_sid) = home {
        drive_off_refinery(
            playfield_bounds,
            playfield_size_height,
            occupancy,
            raw_occupation,
            entities,
            call_follow_ups,
            voxel_anims,
            interner,
            terrain_objects,
            session,
            alliances,
            houses,
            map,
            rules,
            snap.entity_id,
            home_sid,
            looks_again,
        );
    }
    if looks_again {
        if home.is_some() {
            snap.dispatch_delay = 15;
        } else {
            snap.state = MinerState::SearchOre;
            snap.dispatch_delay = 100;
        }
        return true;
    }
    // Queue_Mission(Guard, 0) after the pad exit's setter, which its note
    // before this one makes.
    call_follow_ups.push(crate::sim::world::CallFollowUp::QueueMission {
        id: snap.entity_id,
        mission: MissionType::Guard,
        commence: false,
    });
    false
}

/// vt+0x480(cell, 1) to the Cell NearbyLocation finds near `refinery`
/// (`0x00703590`), as Mission_Harvest state 4 (`0x0073EF1F..`) and the
/// stuck-harvester nudge (`0x0073690A..0x0073696D`) send a miner off its pad.
///
/// A failed search still returns packed CellStruct::Empty (0,0), not NULL.
/// Both callers freshly look up that cell (`0x0073EF5A`, `0x00736965`) and
/// call the setter even when it is the shared Dummy. Mission selection stays
/// with the caller: Harvest queues Guard; the AI nudge queues Move.
/// `keep_queue` is the setter's second argument 0, which leaves NavQueue.
fn drive_off_refinery(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    map: &WorldMap,
    rules: &RuleSet,
    id: u64,
    refinery: u64,
    keep_queue: bool,
) {
    let exit = techno_nearby_location(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        raw_occupation,
        entities,
        interner,
        terrain_objects,
        map.zone_grid.as_ref(),
        map.path_grid.as_deref(),
        map.resolved_terrain.as_ref(),
        map.overlay_grid.as_ref(),
        session.binary_frame(),
        id,
        Some(refinery),
        rules,
    )
    .map(|(x, y)| (x as u16, y as u16))
    .unwrap_or((0, 0));
    assign_miner_cell_destination(
        entities,
        call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        map,
        rules,
        id,
        exit,
        keep_queue,
    );
}

/// `Queue_Mission(Guard, 0)` from inside the Harvest handler (preamble and
/// state 4). No Commence: the host's Ready-to-Commence step promotes it.
fn queue_guard_from_harvest(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    miners: &crate::sim::miner::MinerStore,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    snap: &MinerSnapshot,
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
        snap.entity_id,
        MissionId::from_known(MissionType::Guard),
        0,
        now,
        &LiveReadyInputProvider { rules },
    );
}

/// The Harvest preamble's loop (`0x0073E67F..0x0073E6B1`): the house owns
/// a tracked instance of an entry of the harvester type's `Dock=` list
/// ([`HouseTracking::owns_any_building`]). A `Dock=` name the interner has
/// never seen has no instances, and a missing house (fixtures only) owns
/// none. A miner whose type is unknown to the rules cannot evaluate the list
/// and reads as "owns one" (fixture tolerance; no production type lacks a
/// rules entry).
///
/// [`HouseTracking::owns_any_building`]: crate::sim::house_tracking::HouseTracking::owns_any_building
fn house_owns_dock_instance(
    interner: &StringInterner,
    houses: &Houses,
    rules: &RuleSet,
    snap: &MinerSnapshot,
) -> bool {
    let Some(harvester) = interner.object_type(snap.type_id, rules) else {
        return true;
    };
    houses.get(&snap.owner).is_some_and(|house| {
        house
            .tracking()
            .owns_any_building(harvester.dock.iter().filter_map(|name| interner.get(name)))
    })
}

// -- Helpers --

/// Extract one bale from a tiberium cell: one density level of the overlay.
pub(crate) fn extract_bale(
    terrain_objects: &TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    scenario_rng: &mut SimRng,
    substrate: &ObjectSubstrate,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<OverlayGrid>,
    dirty_cells: &mut DirtyCells,
    rules: &RuleSet,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    cell: (u16, u16),
) -> Result<Option<CargoBale>, TiberiumImageError> {
    let outcome = Simulation::reduce_tiberium_at_with_native_context(
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        scenario_rng,
        substrate,
        resolved_terrain,
        overlay_grid,
        dirty_cells,
        cell,
        1,
        rules,
        overlay_registry,
    )?;
    Ok(CargoBale::from_reduction(outcome, rules))
}

/// One `FootClass::Find_Docking_Bay @ 0x004DF040` pass for a miner or an
/// aircraft (`AircraftClass::Find_Docking_Bay @ 0x0041BBD0` calls it), and
/// Unit Mission_Repair740EF0: each caller supplies its actual list (`Dock=`
/// or Rules' `RepairBay=`). Each type goes to the scanner ([`scan_docking_type`]),
/// and the pass keeps a type's answer when it has none yet, when that
/// answer is strictly nearer than the best so far, when the best is -1 or
/// when the answer is a primary factory (0x004DF08E..0x004DF0A7).
///
/// `wide` controls the scanner prefilter; `ignore_dock_capacity` is the
/// explicit native A8E7AC receiver context. Harvest73EC1F supplies both for
/// its wide pass. They are distinct: a wide scan without that context still
/// runs ordinary CAN_LOAD capacity admission.
pub(crate) fn find_docking_bay(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    production: &ProductionState,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    ares_tunnels: &AresTunnels,
    rules: &RuleSet,
    requester: u64,
    dock_types: &[String],
    wide: bool,
    ignore_dock_capacity: bool,
) -> Option<u64> {
    let mut result: Option<u64> = None;
    let mut best = -1_i64;
    for dock_type in dock_types {
        if let Some((found, nearest)) = scan_docking_type(
            playfield_bounds,
            playfield_size_height,
            substrate,
            interner,
            production,
            terrain_objects,
            session,
            alliances,
            lifecycle_test_events,
            houses,
            zone_grid,
            terrain,
            ares_tunnels,
            rules,
            requester,
            dock_type,
            wide,
            ignore_dock_capacity,
        ) && (result.is_none()
            || nearest < best
            || best == -1
            || production.is_primary_factory(found))
        {
            result = Some(found);
            best = nearest;
        }
    }
    result
}

/// `FootClass::Find_Docking_Bay(type, 0, 0)` (`0x004DEE50`, Foot vt+0x530):
/// the narrow scanner for one `Dock=` type, its distance dropped. Its caller
/// is the damaged computer miner's retreat
/// (`sim::combat::unit_damage_response`).
pub(crate) fn find_docking_bay_of_type(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    production: &ProductionState,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    ares_tunnels: &AresTunnels,
    rules: &RuleSet,
    requester: u64,
    dock_type: &str,
) -> Option<u64> {
    scan_docking_type(
        playfield_bounds,
        playfield_size_height,
        substrate,
        interner,
        production,
        terrain_objects,
        session,
        alliances,
        lifecycle_test_events,
        houses,
        zone_grid,
        terrain,
        ares_tunnels,
        rules,
        requester,
        dock_type,
        false,
        false,
    )
    .map(|(dock, _)| dock)
}

/// The scanner `FUN_004DEE80` (Foot vt+0x52C) for one `Dock=` type: the
/// nearest of the requester's OWN house's buildings of that type, walked in
/// the house's building list order (`Owner @ TechnoClass+0x21C` → House+0x68,
/// items `+0x6C`, count `+0x78`; VERA's `HouseBaseState::buildings`), with
/// its squared distance. Allies are never candidates, so a miner never
/// deposits into an ally's wallet.
///
/// Per-candidate gates in native order:
/// - non-null and `+0x81 == 0` (`ObjectClass::InLimbo`), type == Dock type
///   (`+0x520`); the whole scan returns null when the house owns no instance
///   of that type (`HouseClass::CountOwnedInstances` at 0x004DEEA5);
/// - narrow pass only (`wide != 1`, 0x004DEF02): `FUN_0065ADF0` on the
///   building with the requester as argument (0x004DEF09) — a free
///   `Contacts[]` slot (`+0xE4`, count `+0xE8`) or the requester already
///   tracked. `+0xE8` is 1 from the `RadioClass` ctor (0x0065A764) and then
///   set by `BuildingClass::Constructor` 0x0043BCBD..0x0043BCD0 to
///   `max([Type+0x1780] NumberOfDocks, 1)` via `Set_Contact_Count`; Rust
///   installs these slots in the shared constructor, and admission reads
///   them through `Contacts::has_free_or` (actual-slot oracle controls);
/// - `MapClass::Can_Reach_Zone` from the requester's cell to the building's
///   `GetCoords` cell, skipped for an Aircraft (`WhatAmI() == 2`,
///   0x004DEF20) — see [`dock_zone_reachable`];
/// - `Receive_Radio(0xF)` must return 1 — the shared building radio receiver;
/// - distance `FUN_005F6500`: `dx² + dy²` in leptons between both objects'
///   `GetCoords` (Z ignored,
///   [`squared_xy_distance_for_map`](crate::util::native_coord::squared_xy_distance_for_map));
///   the candidate
///   replaces the best when the best is still -1, when it is strictly
///   nearer (signed `JL`, so ties keep the earlier building) or when it is a
///   primary factory (`TechnoClass+0x3D3`, 0x004DF004).
fn scan_docking_type(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    production: &ProductionState,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    ares_tunnels: &AresTunnels,
    rules: &RuleSet,
    requester: u64,
    dock_type: &str,
    wide: bool,
    ignore_dock_capacity: bool,
) -> Option<(u64, i64)> {
    let (owner, own_x, own_y, aircraft) = {
        let (entity, status) = substrate.entities.get_with_status(requester)?;
        let coords = object_get_coords(entity, status.on_bridge(), terrain);
        (
            entity.owner(),
            coords.x,
            coords.y,
            entity.category().is_aircraft(),
        )
    };
    // `0x004DEE9B..0x004DEEAC`: a type of which the house tracks no
    // instance (`+0x5500`, `JZ`) finds nothing, whatever the list holds.
    let type_ref = interner.get(dock_type)?;
    if houses
        .get(&owner)?
        .tracking()
        .owned_count(EntityCategory::Structure, type_ref)
        == 0
    {
        return None;
    }
    // CAN_LOAD runs synchronously; retain the House's native scan order
    // without holding its projection across radio owner calls.
    let buildings = houses.get(&owner)?.base_projection().buildings().to_vec();
    let mut found: Option<u64> = None;
    let mut nearest = -1_i64;
    for &sid in &buildings {
        let Some((entity, core)) = substrate.entities.get_with_core(sid) else {
            continue;
        };
        let status = core.status();
        let e_type = interner.resolve(entity.type_ref());
        if !e_type.eq_ignore_ascii_case(dock_type) || status.in_limbo() {
            continue;
        }
        // gamemd removes a dead building from the house list through
        // Limbo; VERA keeps the entity through its death animation.
        if status.is_dying() || core.health().current() == 0 {
            continue;
        }
        if !wide && !entity.seldom.radio_contacts.has_free_or(requester) {
            continue;
        }
        // `BuildingClass::GetCoords @ 0x00447AC0`: foundation centre, the
        // point the zone gate and the distance measure to, and the same point
        // the state-2 too-far test measures to.
        let centre = object_get_coords(entity, status.on_bridge(), terrain);
        if !aircraft
            && !dock_zone_reachable(
                playfield_bounds,
                playfield_size_height,
                &substrate.entities,
                interner,
                zone_grid,
                terrain,
                rules,
                requester,
                centre,
            )
        {
            continue;
        }
        if crate::sim::radio::transmit_object_message(
            &mut *substrate,
            interner,
            alliances,
            houses,
            ares_tunnels,
            terrain_objects,
            terrain,
            session.binary_frame(),
            &mut *lifecycle_test_events,
            requester,
            sid,
            crate::sim::radio::RadioMessage::CanEnter,
            crate::sim::radio::RadioPayload::docking_query(ignore_dock_capacity),
            rules,
        ) != crate::sim::radio::RadioResponse::Roger
        {
            continue;
        }
        let distance = crate::util::native_coord::squared_xy_distance_for_map(
            [own_x, own_y],
            [centre.x, centre.y],
            rules.squares_distance_wide(),
            session.map_exceeds_original_size(),
        );
        if nearest == -1 || distance < nearest || production.is_primary_factory(sid) {
            found = Some(sid);
            nearest = distance;
        }
    }
    found.map(|found| (found, nearest))
}

/// The `MapClass::Can_Reach_Zone @ 0x0056D100` gate of the scanner
/// `FUN_004DEE80` (`0x004DEF29..0x004DEFDD`): from the cell of the
/// requester's `vt+0x4C` coordinate on its ShouldBeOnBridge layer, with its
/// type's MovementZone ([`harvest_reach`], the request Is_Cell_Harvestable
/// makes), to the cell of the building's GetCoords (`building`), with no
/// destination bridge and no fringe shortcut. Native re-queries the source
/// for each candidate. A world without native zone topology, or a requester
/// without a navigation coordinate, skips the gate.
///
/// [`harvest_reach`]: crate::sim::miner::ore_scan::harvest_reach
fn dock_zone_reachable(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    entities: &EntityStore,
    interner: &StringInterner,
    zone_grid: Option<&ZoneGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    requester: u64,
    building: crate::sim::components::DriveCoord,
) -> bool {
    let (Some(terrain), Some(reach)) = (
        resolved_terrain,
        crate::sim::miner::ore_scan::harvest_reach(
            entities,
            interner,
            resolved_terrain,
            rules,
            requester,
        ),
    ) else {
        return true;
    };
    // `CDQ; AND EDX,0xFF; ADD; SAR 8` (`0x004DEF3B..0x004DEF5A`).
    let cell = crate::util::lepton::lepton_to_cell_packed;
    reach
        .reaches(
            playfield_bounds,
            playfield_size_height,
            zone_grid,
            &crate::map::resolved_terrain::NativeCellQuery::canonical(terrain),
            (cell(building.x), cell(building.y)),
        )
        .unwrap_or(true)
}

/// A freshly looked-up miner cell through `vt+0x480(cell, 1)`:
/// Search_For_Tiberium (`0x004DD07E..0x004DD086`), Mission_Harvest state 4
/// (`0x0073EF5A..0x0073EF62`) and the AI nudge. For a Unit
/// that is `0x741970`, which returns on an unchanged NavCom and whose
/// Teleporter arm gives a Chrono Miner out of radio contact a Drive. The
/// setter is void; Map lookup can return the shared Dummy outside the path
/// grid. It precedes even the setter's unchanged-pointer early return.
pub(crate) fn assign_miner_cell_destination(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    map: &WorldMap,
    rules: &RuleSet,
    entity_id: u64,
    target: (u16, u16),
    keep_queue: bool,
) {
    if let Some(terrain) = map.resolved_terrain.as_ref() {
        terrain.native_cell_identity((target.0 as i16, target.1 as i16));
    }
    if let Err(cause) = crate::sim::mission::authority::leave_destination_represented(
        entities,
        &mut *call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        map.resolved_terrain.as_ref(),
        map.overlay_grid.as_ref(),
        entity_id,
        Some(crate::sim::components::NavTargetRef::cell(
            target.0, target.1,
        )),
        rules,
        keep_queue,
    ) {
        log::warn!("Miner destination {entity_id}: {cause}");
    }
}

/// Count completed, alive Ore Purifier buildings owned by `owner`
/// (case-insensitive) — the native `House+0x538C` counter.
///
/// Used by the deposit-bonus formula in `phase_unloading` and by the Slave
/// Miner deposit path. The bonus is `count × PurifierBonus × amount`, so
/// every real purifier stacks the bonus linearly.
///
/// Native writers of `House+0x538C` (gamemd.exe, read 2026-09-06):
/// - `BuildingClass::OnConstructionComplete` 0x0044636C..0x0044637C:
///   `Type+0x16CC` (`OrePurifier=`) → `INC [House+0x538C]` — only when the
///   build-up finishes, so a purifier still in its construction anim pays
///   nothing;
/// - `BuildingClass::ChangeOwner` 0x00448260: `DEC` on the old owner at
///   0x00448AC2 and `INC` on the new owner at 0x004491EB (the same
///   register-with-house tail that appends the building to the house's
///   per-category vectors), so a captured purifier moves with the house;
/// - `BuildingClass::Limbo` 0x00445925: `DEC` when the building leaves the
///   map (sale end, destruction).
///
/// Rust: `building_up.is_some()` is the construction anim (native
/// `BSTATE_CONSTRUCTION` before `OnConstructionComplete`), `dying` is the
/// Limbo'd corpse; a selling building (`building_down`) still counts, as the
/// native `DEC` only lands at Limbo.
///
/// Counted by a walk of the store at each payment, not kept as a House
/// counter: the walk reads the four writers' outcomes (construction end,
/// capture, limbo, death) from the objects themselves, where a counter would
/// need each of their Rust owners to write it. A payment is one harvester
/// unload step, not a per-tick walk.
pub(crate) fn count_purifiers_for_owner(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    owner: InternedId,
) -> i32 {
    entities
        .iter_with_hot()
        .filter(|&(_, e, hot)| {
            e.owner() == owner && counts_as_purifier(interner, rules, e, hot.status(), hot.mission())
        })
        .count() as i32
}

/// The owner-independent half of the `House+0x538C` predicate: a completed,
/// alive, on-map `OrePurifier=` structure, for [`count_purifiers_for_owner`].
pub(crate) fn counts_as_purifier(
    interner: &StringInterner,
    rules: &RuleSet,
    e: &crate::sim::game_entity::GameEntity,
    status: crate::sim::entity_store::HotStatus,
    mission: crate::sim::mission::MissionCom,
) -> bool {
    // A Dying purifier corpse (sold/destroyed this tick) must not keep paying
    // its deposit bonus until the end-of-tick drain; a limbo'd one already
    // took the native Limbo `DEC`.
    !status.is_dying()
        && !status.in_limbo()
        && !e.building_up(mission)
        && e.category().is_structure()
        && e.building_art.actually_placed()
        && interner
            .object_type(e.type_ref(), rules)
            .is_some_and(|obj| obj.ore_purifier)
}

/// Effective purifier count used in the deposit bonus formula.
///
/// Returns `real_purifiers + AI_virtual_purifiers`, where the AI term is
/// `general.ai_virtual_purifiers[refinery_owner.difficulty]` for non-human
/// houses. Both terms are sourced from the refinery's owner — credit
/// destination is a separate concern.
///
/// Native (`0x0073E3D5..0x0073E408`) reads the refinery owner's raw
/// `House+0x1EC` human byte. The stock campaign disables the virtual bonus
/// and skirmish enables it. A Brutal VERA commander on player rules skips
/// retail `AIVirtualPurifiers=` and instead adds `[VeraAIBrain]
/// VirtualPurifiers=` (1 by default) to the real purifiers its house owns.
/// A bot seat's house (RFC 0001 6j) counts its real purifiers alone, as a
/// player's does.
pub(crate) fn effective_purifier_count(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    rules: &RuleSet,
    refinery_owner: InternedId,
) -> i32 {
    let real = count_purifiers_for_owner(entities, interner, rules, refinery_owner);
    // The AI virtual bonus needs the owner's house to say it is a computer.
    let Some(house) = houses.get(&refinery_owner) else {
        return real;
    };
    let policy = session.rule_policy();
    if house.is_human() || !policy.uses_ai_economy() || house.bot_uses_player_economy(policy) {
        return real;
    }
    if house.commander_uses_player_rules(policy) {
        let virtual_count = house
            .ai_rules(rules)
            .vera_brain_tuning()
            .map_or(0, |tuning| tuning.virtual_purifiers.max(0));
        return real.saturating_add(virtual_count);
    }
    let table = rules.general.ai_virtual_purifiers;
    let virtual_count = table[house.difficulty().table_index()];
    real.wrapping_add(virtual_count)
}

#[cfg(all(test, tests_sim_h_o))]
mod refinery_staging_tests {
    use super::refinery_staging_passability;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::locomotor_type::{MovementZone, SpeedType};
    use crate::rules::object_type::{ObjectCategory, ObjectType};

    #[test]
    fn only_phobos_gives_a_driving_miner_its_own_movement() {
        let ini = IniFile::from_str("[HARV]\nMovementZone=Crusher\n");
        let mut miner = ObjectType::from_ini_section(
            "HARV",
            ini.section("HARV").unwrap(),
            ObjectCategory::Vehicle,
        );
        miner.speed_type = SpeedType::Track;
        for (phobos, teleporter) in [(false, false), (false, true), (true, true)] {
            miner.teleporter = teleporter;
            let args = refinery_staging_passability(phobos, &miner, || panic!("zone read"));
            assert_eq!(args.speed_type, SpeedType::Wheel);
            assert_eq!(args.movement_zone, MovementZone::Normal);
            assert_eq!(args.required_zone_id, None);
        }
        miner.teleporter = false;
        let args = refinery_staging_passability(true, &miner, || Some(7));
        assert_eq!(args.speed_type, SpeedType::Track);
        assert_eq!(args.movement_zone, MovementZone::Crusher);
        assert_eq!(args.required_zone_id, Some(7));
    }
}
