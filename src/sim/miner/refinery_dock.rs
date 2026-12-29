//! Harvester refinery dock as the native Enter and Unload missions.
//!
//! Mission_Harvest state 3 queues Enter. Each `FootClass::Mission_Enter`
//! dispatch (`0x004D9290`) sends DOCKING (0x0E) to the refinery, whose
//! receiver (`radio::receive`, `0x0043C7E9`) drives the handshake: MOVE_HERE
//! to the pad NW+(3,1), then, once the miner stands in it, TETHER and
//! PREPARE_TO_DOCK, which turns the hull to 0x4000 and sends DOCK_NOW back
//! (or the Drive track end sends it, `Simulation::unit_dock_now`). The refinery
//! answers DOCK_NOW by queueing Unload, whose harvester branch
//! ([`mission_unload`], `0x0073DEE0`) dumps the cargo on the Unit+0xF8
//! StageClass gate and hands back to Harvest.
//!
//! Native evidence: tools/spatial_oracle/refinery_dock.json — `mission_enter`,
//! `mission_unload`, `per_cell` and `stage_tick` rows (original executions of
//! 0x004D9290, 0x0073D630, 0x0073A31F..0x0073A5EA and 0x006FABC4).
//!
//! Both harvester kinds run it. A `Teleporter=` type (the Chrono Miner)
//! reaches the pad by the Unit setter's Teleporter arm (`0x007423CD`): while
//! the refinery is its radio contact the MOVE_HERE keeps the Teleport
//! locomotor and warps onto the pad; every other destination drives.
//! The shared `mission::enter` owner re-runs that setter on each dispatch.
//! Evidence: tools/spatial_oracle/cmin_dock.json.
//!
//! A computer miner standing still on the pad more than 300 frames into its
//! mission is sent off by `UnitClass::AI`'s last block
//! (`miner_system::unit_ai_nudge_off_refinery_pad`, `0x0073681D`).
//!
//! RESIDUALS (named trigger, effect, frequency):
//! - The shared Enter, pending-entry and destination owners handle depot and
//!   refinery consumers; retained controls/histories compare their native
//!   cadence, contact, cargo and cleanup boundaries in refinery_dock.json.
//! - `Weeder=` unload fills the unloader House's `+0x314` weed store through
//!   `GiveWeed 0x004F9700`; a fifth slot index is refused instead of writing
//!   past the four-slot store.
//! - Storage preserves native type identity and slot order, using whole
//!   bales rather than native fractional float amounts. Payment reads each
//!   slot's current signed32 type value and the native income/bonus floats.
//!
//! A refinery sold (`BuildingClass::Mission_Selling`) or destroyed (the
//! NowDead contact loop, `Simulation::building_now_dead_contacts`) under an
//! unloading miner sends it RUN_AWAY (0x17): the latch drops and Harvest takes
//! over (`radio::receive`, Unit `0x00737A98`). A tethered miner on Enter that
//! reaches the pad of a refinery in its Selling mission sends DOCK_NOW, gets
//! NEGATORY and calls Scatter (Per_Cell `0x0073A5CE..0x0073A5E4`,
//! `Simulation::unit_dock_now`), which moves it only when it has no NavCom.
//!
//! ## Dependency rules
//! - Part of sim/ — sim/radio, sim/mission, sim/movement, sim/world.
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

use crate::rules::ruleset::RuleSet;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::components::BaleDepositEvent;
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::ares_tiberium_storage::ares_deposit_tiberium;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::building_art::clear_building_anim_slot;
use crate::sim::building_upgrades::BuildingUpgradeArtNames;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::mission_host_promote;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::authority::mission_ready_to_commence;
use crate::sim::movement::navcom::locomotor_stop_moving;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::ExpiryListeners;
use crate::sim::world::FrameChannel;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::WorldMap;
use crate::sim::world::gated::BaleEvents;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;

pub(crate) use vera20k_sim_world::sim::miner::refinery_dock_state::drain_first_slot;

/// The body facing the Unload window centres on (`0x0073DF8A`).
const UNLOAD_FACING: u16 = crate::sim::radio::receive::DOCK_FACING;

/// Mission_Unload harvester Status (+0xBC) values: dumping and finishing.
const UNLOAD_DUMPING: u32 = 3;
const UNLOAD_FINISHING: u32 = 4;

/// `UnitClass::Mission_Unload @ 0x0073D630`, harvester branch `0x0073DEE0`.
/// Returns the dispatch delay.
pub(crate) fn mission_unload(
    sim: &mut Simulation,
    rules: &RuleSet,
    id: u64,
    effects: &mut FrameEffects<'_>,
) -> i32 {
    let now = sim.session.binary_frame();
    let Some(entity) = sim.substrate.entities.get(id) else {
        return 1;
    };
    // A 0x0073DEE0: without any radio contact the unload is abandoned.
    if entity.seldom.radio_contacts.is_empty() {
        sim.unit_enter_idle_mode(id, rules, false, effects);
        set_unload_latch(&mut sim.interner, &mut sim.substrate, rules, id, false);
        stop_if_moving(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.debug_tools,
            &mut sim.scenario_rng,
            &sim.fog,
            &sim.house_alliances,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &*sim.team_script_vm,
            &sim.houses,
            sim.map.zone_grid.as_ref(),
            &sim.map.path_grid,
            &sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            sim.map.overlay_grid.as_ref(),
            &sim.ares_firestorm,
            &sim.trigger_runtime,
            rules,
            id,
        );
        sim.apply_call_follow_ups(rules, effects);
        commence_if_ready(
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &sim.substrate.miners,
            &sim.interner,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            rules,
            id,
        );
        return 1;
    }
    // B 0x0073DF56: the hull must sit in the 8-bit East window
    // (raw 0x3F80..=0x407F); otherwise turn (unless the turret is mid-swing).
    let Some(raw) = sim.substrate.entities.body_facing_current(id, now) else {
        return 1;
    };
    let turret_latched = sim
        .substrate
        .entities
        .turret_rotation_latch(id)
        .is_some_and(|latch| latch.is_set());
    if rules.ares_form() {
        // Ares 3.0 10014910 (hook 0x0073DF66): the hull must face the dock's
        // DockUnloadFacing exactly, and a mid-swing turret counts as facing it.
        let facing = crate::sim::radio::receive::dock_unload_facing(
            &sim.substrate.entities,
            &sim.interner,
            id,
            rules,
        );
        if raw != facing && !turret_latched {
            if let Some(body_facing) = sim.substrate.entities.body_facing_mut(id) {
                crate::sim::movement::drive_do_turn(body_facing, facing, now);
            }
            return 5;
        }
    } else if (((u32::from(raw) >> 7) + 1) & 0x1FE) != 0x80 {
        if !turret_latched
            && let Some(body_facing) = sim.substrate.entities.body_facing_mut(id)
        {
            crate::sim::movement::drive_do_turn(body_facing, UNLOAD_FACING, now);
        }
        return 5;
    }
    // C 0x0073DFBD: the first pass arms the stage and the latch.
    let unloading = sim.miner(id).is_some_and(|miner| miner.unload_active());
    if !unloading {
        sim.substrate
            .entities
            .restart_native_stage(id, 0, now as i32, 1);
        set_unload_latch(&mut sim.interner, &mut sim.substrate, rules, id, true);
        if let Some(building) = unload_building(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            sim.map.resolved_terrain.as_ref(),
            id,
        ) {
            crate::sim::world::building_anim::start_refinery_unload(
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &mut sim.interner,
                &sim.building_upgrade_art_names,
                &mut sim.terrain_objects,
                &sim.ore_growth_config,
                &mut sim.ore_growth_state,
                &sim.session,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                &mut sim.fog,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &mut sim.projectiles,
                &mut sim.waves,
                &mut sim.expiry_listeners,
                &mut sim.map.resolved_terrain,
                &sim.map.shared_cell_dummy,
                &mut sim.map.overlay_grid,
                &mut sim.map.smudge_grid,
                &mut sim.dirty_cells,
                &sim.power_states,
                &mut sim.alpha_shapes,
                rules,
                building,
            );
        }
        set_status(&mut sim.substrate, id, UNLOAD_DUMPING);
        return epilogue(&mut sim.scenario_rng, &sim.substrate, rules, id);
    }
    let state = sim
        .substrate
        .entities
        .mission(id)
        .expect("live unload unit")
        .handler_state();
    match state {
        UNLOAD_DUMPING => unload_dumping(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &sim.building_upgrade_art_names,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &sim.debug_tools,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.fog,
            &sim.house_alliances,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &mut sim.bale_events,
            &mut sim.houses,
            &mut sim.expiry_listeners,
            &mut sim.map,
            &mut sim.dirty_cells,
            &sim.power_states,
            &sim.ares_tunnels,
            &mut sim.alpha_shapes,
            rules,
            id,
        ),
        UNLOAD_FINISHING => {
            let delay = unload_finishing(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &mut sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.debug_tools,
                &mut sim.scenario_rng,
                &sim.fog,
                &sim.house_alliances,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &*sim.team_script_vm,
                &sim.houses,
                sim.map.zone_grid.as_ref(),
                &sim.map.path_grid,
                &sim.map.resolved_terrain,
                &sim.map.shared_cell_dummy,
                sim.map.overlay_grid.as_ref(),
                &sim.ares_firestorm,
                &sim.ares_tunnels,
                &sim.trigger_runtime,
                rules,
                id,
            );
            sim.apply_call_follow_ups(rules, effects);
            delay
        }
        _ => epilogue(&mut sim.scenario_rng, &sim.substrate, rules, id),
    }
}

/// E 0x0073E2BF: the dump state, re-reading the building west of the miner
/// on every dispatch.
fn unload_dumping(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    debug_tools: &crate::sim::world::gated::DebugTools,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    bale_events: &mut BaleEvents,
    houses: &mut Houses,
    expiry_listeners: &mut ExpiryListeners,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    power_states: &PowerStates,
    ares_tunnels: &AresTunnels,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    id: u64,
) -> i32 {
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = bale_events;
    let now = session.binary_frame();
    let west = unload_building(
        &substrate.occupancy,
        &substrate.entities,
        map.resolved_terrain.as_ref(),
        id,
    );
    let Some(building) = paying_refinery(substrate, interner, rules, id, west) else {
        // 0x0073E311..0x0073E350: no building → OVER_OUT, Queue(Harvest, 1).
        crate::sim::radio::transmit_object_message_to_contact(
            &mut *substrate,
            &*interner,
            alliances,
            &*houses,
            ares_tunnels,
            &*terrain_objects,
            map.resolved_terrain.as_ref(),
            session.binary_frame(),
            &mut *lifecycle_test_events,
            id,
            crate::sim::radio::RadioMessage::Break,
            rules,
        );
        let _ = mission_queue_exact(
            &substrate.occupancy,
            &mut substrate.entities,
            &mut substrate.miners,
            &*interner,
            &*houses,
            map.resolved_terrain.as_ref(),
            session.binary_frame(),
            id,
            MissionId::from_known(MissionType::Harvest),
            1,
            now,
            &LiveReadyInputProvider { rules },
        );
        return epilogue(&mut *rng, &*substrate, rules, id);
    };
    let stage = substrate
        .entities
        .stage(id)
        .map_or(0, |stage| stage.value());
    // 0x0073E355..0x0073E374: `HarvesterDumpRate × 900 <= Value`. The
    // integer stage crosses at ceil(rate × 900) (`GeneralRules`). Phobos
    // `HarvesterDumpRate=` (hook `0x73E361`) replaces the rule with the type's.
    // Phobos `HarvesterDumpAmount=` (hook `0x73E411`) caps the gate's drain; a
    // value <= 0 keeps the whole slot. VERA cargo is whole bales, so a
    // fractional but positive cap drains one bale per gate.
    let (dump_gate, dump_limit) = match substrate.entities.get(id).map(|entity| entity.type_ref())
    {
        Some(type_id) => match interner.object_type(type_id, rules) {
            Some(object) => {
                let dump_frames = if rules.phobos() {
                    object.harvester_dump_frames
                } else {
                    None
                }
                .unwrap_or(rules.general.harvester_dump_frames);
                let amount = if rules.phobos() {
                    object
                        .harvester_dump_amount
                        .unwrap_or(rules.general.phobos_harvester_dump_amount)
                } else {
                    0.0
                };
                (
                    i32::from(dump_frames),
                    if amount <= 0.0 {
                        0
                    } else {
                        (amount as i32).max(1)
                    },
                )
            }
            None => (
                i32::from(rules.general.harvester_dump_frames),
                0,
            ),
        },
        None => (i32::from(rules.general.harvester_dump_frames), 0),
    };
    if stage >= dump_gate {
        crate::sim::world::building_anim::begin_refinery_unload_gate(
            object_placement_scope_depth,
            &mut *substrate,
            &mut *interner,
            building_upgrade_art_names,
            &mut *terrain_objects,
            ore_growth_config,
            &mut *ore_growth_state,
            session,
            &mut *rng,
            &mut *native_unique_ids_slot,
            &mut *fog,
            &mut *lifecycle_test_events,
            &mut *sounds,
            &mut *projectiles,
            &mut *waves,
            &mut *expiry_listeners,
            &mut map.resolved_terrain,
            &map.shared_cell_dummy,
            &mut map.overlay_grid,
            &mut map.smudge_grid,
            &mut *dirty_cells,
            power_states,
            &mut *alpha_shapes,
            rules,
            building,
        );
        let drained = substrate
            .update_miner(id, |miner| miner.drain_cargo(dump_limit))
            .flatten();
        if let Some((slot, bales)) = drained {
            // Only the recorded client's hook asks; it plays no computers, so
            // no `AIVirtualPurifiers=` goes with the count.
            let purifiers_run = !rules.purifiers_need_full_power()
                || substrate
                    .entities
                    .get(building)
                    .and_then(|building| power_states.get(&building.owner()))
                    .is_none_or(|power| power.has_full_power());
            pay_unload(
                &substrate.entities,
                &*interner,
                session,
                debug_tools,
                &mut *houses,
                rules,
                building,
                slot,
                bales,
                Some(id),
                purifiers_run,
            );
            // `Unit+0xF8 = 0` (`0x0073E493`).
            substrate.entities.set_native_stage_value(id, 0);
            #[cfg(any(test, feature = "test-support"))]
            bale_events.push(BaleDepositEvent {
                building_id: building,
                tick: session.tick(),
                drained: true,
                empty: false,
            });
        } else {
            // 0x0073E4DC..0x0073E534: empty → ProductionAnim, state 4,
            // SpecialAnim destroyed.
            crate::sim::world::building_anim::end_refinery_unload_empty(
                object_placement_scope_depth,
                &mut *substrate,
                &mut *interner,
                building_upgrade_art_names,
                &mut *terrain_objects,
                ore_growth_config,
                &mut *ore_growth_state,
                session,
                &mut *rng,
                &mut *native_unique_ids_slot,
                &mut *fog,
                &mut *lifecycle_test_events,
                &mut *sounds,
                &mut *projectiles,
                &mut *waves,
                &mut *expiry_listeners,
                &mut map.resolved_terrain,
                &map.shared_cell_dummy,
                &mut map.overlay_grid,
                &mut map.smudge_grid,
                &mut *dirty_cells,
                power_states,
                &mut *alpha_shapes,
                rules,
                building,
            );
            set_status(&mut *substrate, id, UNLOAD_FINISHING);
            #[cfg(any(test, feature = "test-support"))]
            bale_events.push(BaleDepositEvent {
                building_id: building,
                tick: session.tick(),
                drained: false,
                empty: true,
            });
        }
    }
    // X 0x0073E539..0x0073E5AC: a new order (NavCom and a queued mission
    // other than Harvest) ends the unload early, gate or not.
    if new_order_pending(&substrate.entities, id) {
        crate::sim::world::building_anim::end_refinery_unload_empty(
            object_placement_scope_depth,
            &mut *substrate,
            &mut *interner,
            building_upgrade_art_names,
            &mut *terrain_objects,
            ore_growth_config,
            &mut *ore_growth_state,
            session,
            &mut *rng,
            &mut *native_unique_ids_slot,
            &mut *fog,
            &mut *lifecycle_test_events,
            &mut *sounds,
            &mut *projectiles,
            &mut *waves,
            &mut *expiry_listeners,
            &mut map.resolved_terrain,
            &map.shared_cell_dummy,
            &mut map.overlay_grid,
            &mut map.smudge_grid,
            &mut *dirty_cells,
            power_states,
            &mut *alpha_shapes,
            rules,
            building,
        );
        set_status(&mut *substrate, id, UNLOAD_FINISHING);
    }
    1
}

/// F 0x0073E17F: wait out the refinery's ProductionAnim, drop the latch and
/// hand back to Harvest (or to the new order).
fn unload_finishing(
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
    rules: &RuleSet,
    id: u64,
) -> i32 {
    let now = session.binary_frame();
    if let Some(building) = unload_building(
        &substrate.occupancy,
        &substrate.entities,
        resolved_terrain.as_ref(),
        id,
    ) && let Some(building) = substrate.entities.get(building)
        && interner
            .object_type(building.type_ref(), rules)
            .is_some_and(|object| object.refinery)
        && building.building_art.anim_slots()[8].is_some()
    {
        return 1;
    }
    set_unload_latch(&mut *interner, &mut *substrate, rules, id, false);
    if new_order_pending(&substrate.entities, id) {
        stop_if_moving(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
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
            zone_grid,
            path_grid_slot,
            resolved_terrain,
            shared_cell_dummy,
            overlays,
            ares_firestorm,
            triggers,
            rules,
            id,
        );
        // Sim-scale deviation (notes wait for the world caller): the stop's
        // notes (a Fly, Jumpjet or Tunnel stop's, mods only) apply after the
        // Commence below (F 0x0073E17F).
        commence_if_ready(
            &substrate.occupancy,
            &mut substrate.entities,
            &substrate.miners,
            &*interner,
            houses,
            resolved_terrain.as_ref(),
            session.binary_frame(),
            rules,
            id,
        );
    } else {
        let _ = mission_queue_exact(
            &substrate.occupancy,
            &mut substrate.entities,
            &mut substrate.miners,
            &*interner,
            houses,
            resolved_terrain.as_ref(),
            session.binary_frame(),
            id,
            MissionId::from_known(MissionType::Harvest),
            0,
            now,
            &LiveReadyInputProvider { rules },
        );
        // Not ready (Unit Ready_To_Commence `0x00744270` refuses): no
        // OVER_OUT, so the contact outlives the unload until the AI host
        // commences Harvest. A Chrono Miner's ore destination then keeps the
        // Teleport (the Unit setter's Teleporter arm) and warps, and the
        // warp's Per_Cell release drops the contact. Native reading; no row.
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
            crate::sim::radio::transmit_object_message_to_contact(
                &mut *substrate,
                &*interner,
                alliances,
                houses,
                ares_tunnels,
                terrain_objects,
                resolved_terrain.as_ref(),
                session.binary_frame(),
                &mut *lifecycle_test_events,
                id,
                crate::sim::radio::RadioMessage::Break,
                rules,
            );
            let _ = substrate.mission_commence_exact(id, now);
        }
    }
    epilogue(&mut *rng, &*substrate, rules, id)
}

/// Unit `Per_Cell_Process(2)` after Ready/Commence (`0x0073ACD7..0x0073AD48`)
/// and its Weeder twin (`0x0073AD4E..0x0073ADC4`): a `Harvester=` unit
/// (`Type+0xE0E`) whose effective mission (vt+0x184) is not Unload, whose
/// Mission (+0xAC) and MissionQueue (+0xB4) are not Enter and whose +0x6D1
/// latch is clear sends OVER_OUT (`PUSH 3; CALL [vt+0x274]`) when
/// `Contacts[0]` is a `Refinery=` building (`Type+0x16BB`); a `Weeder=` unit
/// (`Type+0xE0F`) does the same toward a `Weeder=` building (`Type+0x16BC`).
/// So a miner that radioed its refinery while still driving (Mission_Harvest
/// state 2) loses that contact at the next track end unless state 3 has
/// queued Enter first. Evidence: tools/spatial_oracle/refinery_dock.json
/// `per_cell_release` rows.
pub(crate) fn per_cell_release_dock_contact(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    ares_tunnels: &AresTunnels,
    binary_frame: u32,
    rules: &RuleSet,
    id: u64,
) {
    let unload = MissionId::from_known(MissionType::Unload);
    let enter = MissionId::from_known(MissionType::Enter);
    // The Harvester arm, then the Weeder arm; each reads Contacts[0] afresh.
    for weeder in [false, true] {
        let Some((entity, hot)) = substrate.entities.get_with_hot(id) else {
            return;
        };
        let mission = hot.mission();
        let armed = interner
            .object_type(entity.type_ref(), rules)
            .is_some_and(|object| {
                if weeder {
                    object.weeder
                } else {
                    object.harvester
                }
            })
            && mission.effective() != unload
            && mission.current() != enter
            && mission.queued() != enter
            && !substrate
                .miners
                .get(id)
                .is_some_and(|miner| miner.unload_active());
        let dock = armed
            && entity
                .seldom
                .radio_contacts
                .slot(0)
                .and_then(|contact| substrate.entities.get(contact))
                .filter(|contact| contact.category().is_structure())
                .and_then(|contact| interner.object_type(contact.type_ref(), rules))
                .is_some_and(|building| {
                    if weeder {
                        building.weeder
                    } else {
                        building.refinery
                    }
                });
        if dock {
            crate::sim::radio::transmit_object_message_to_contact(
                &mut *substrate,
                interner,
                alliances,
                houses,
                ares_tunnels,
                terrain_objects,
                terrain,
                binary_frame,
                &mut *lifecycle_test_events,
                id,
                crate::sim::radio::RadioMessage::Break,
                rules,
            );
        }
    }
}

/// Unit+0x6D1 with the image it selects: `UnitClass::Draw` (`0x0073D2BA`)
/// draws `UnloadingClass=` while the latch is set.
fn set_unload_latch(
    interner: &mut StringInterner,
    substrate: &mut ObjectSubstrate,
    rules: &RuleSet,
    id: u64,
    active: bool,
) {
    if !active {
        clear_unload_latch(substrate, id);
        return;
    }
    let image = substrate
        .entities
        .get(id)
        .and_then(|entity| {
            interner
                .object_type(entity.type_ref(), rules)
                .and_then(|object| object.unloading_class.clone())
        })
        .map(|name| interner.intern(&name));
    substrate.update_miner(id, super::Miner::start_unload);
    let Some(entity) = substrate.entities.get_mut(id) else {
        return;
    };
    entity.seldom.display_type_override.show(image);
}

/// Drop Unit+0x6D1: the ordinary image returns. The StageClass keeps
/// ticking at its rate until Mission_Harvest re-arms it. Returns whether the
/// latch was set.
pub(crate) fn clear_unload_latch(substrate: &mut ObjectSubstrate, id: u64) -> bool {
    let Some(was_set) = substrate.update_miner(id, super::Miner::end_unload) else {
        return false;
    };
    if let Some(entity) = substrate.entities.get_mut(id) {
        entity.seldom.display_type_override.show(None);
    }
    was_set
}

/// The Unit setter's unload step (`UnitClass::Set_Destination`
/// `0x00741BC7..0x00741C4A`), run for every destination but NULL: while the
/// Unit's mission (vt+0x184) or MissionQueue (`+0xB4`) is Unload, a
/// `Harvester=` type (`+0xE0E`) has the building west of it
/// ([`unload_building`]) delete its Special animation (slot 10,
/// `ClearAnimSlot @ 0x00451E40`), the one the unload gate starts.
pub(crate) fn clear_unload_anim_for_destination(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    fog: &mut FogState,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    expiry_listeners: &mut ExpiryListeners,
    terrain: Option<&ResolvedTerrainGrid>,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    id: u64,
) {
    let unload = MissionId::from_known(MissionType::Unload);
    let Some((entity, hot)) = substrate.entities.get_with_hot(id) else {
        return;
    };
    let mission = hot.mission();
    if mission.effective() != unload && mission.queued() != unload {
        return;
    }
    let harvester = interner
        .object_type(entity.type_ref(), rules)
        .is_some_and(|object| object.harvester);
    let undocked = entity.seldom.radio_contacts.slot(0).is_none();
    let building = unload_building(&substrate.occupancy, &substrate.entities, terrain, id);
    let redirected = mission.queued() == MissionId::from_known(MissionType::Enter)
        && mission.handler_state() == UNLOAD_DUMPING
        && interner
            .object_type(entity.type_ref(), rules)
            .is_some_and(|object| object.teleporter)
        && linked_refinery(substrate, interner, rules, id)
            .is_some_and(|(contact, _)| Some(contact) != building);
    if let Some(building) = building
        && harvester
        && !((undocked || redirected) && rules.undocked_miners_leave_the_unload_anim())
    {
        clear_building_anim_slot(
            substrate,
            terrain_objects,
            fog,
            sounds,
            projectiles,
            expiry_listeners,
            alpha_shapes,
            building,
            10,
        );
    }
}

/// The refinery in radio slot 0 of Unit `id`.
fn linked_refinery<'a>(
    substrate: &'a ObjectSubstrate,
    interner: &StringInterner,
    rules: &'a RuleSet,
    id: u64,
) -> Option<(u64, &'a crate::sim::game_entity::GameEntity)> {
    let contact = substrate.entities.get(id)?.seldom.radio_contacts.slot(0)?;
    let refinery = substrate.entities.get(contact)?;
    interner
        .object_type(refinery.type_ref(), rules)?
        .refinery
        .then_some((contact, refinery))
}

/// The building a dumping Unit pays. The original takes the building `west`
/// of it (`0x0073E2BF`). With [`RuleSet::miners_unload_only_at_their_own_refinery`]
/// a Unit linked to a refinery pays that one alone, and only on its
/// `DockUnloadCell=`.
fn paying_refinery(
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    rules: &RuleSet,
    id: u64,
    west: Option<u64>,
) -> Option<u64> {
    if !rules.miners_unload_only_at_their_own_refinery() {
        return west;
    }
    let Some((contact, refinery)) = linked_refinery(substrate, interner, rules, id) else {
        return west;
    };
    let unit = &substrate.entities.get(id)?.position;
    let offset = [
        i32::from(unit.rx()) - i32::from(refinery.position.rx()),
        i32::from(unit.ry()) - i32::from(refinery.position.ry()),
    ];
    let pad = interner
        .object_type(refinery.type_ref(), rules)?
        .building_type_ext()
        .dock_unload_cell;
    (west.is_none_or(|building| building == contact) && offset == pad).then_some(contact)
}

/// Map5657A0 then building lookup47C520 in the cell west of the Unit.
/// The lookup also runs for non-harvesters in the destination setter's Unload
/// arm741BC7..741C4A, before testing Harvester. Its Dummy stamp can change a
/// retained Cell destination that Foot subsequently reads through virtual+4C.
fn unload_building(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
) -> Option<u64> {
    let entity = entities.get(id)?;
    let location = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
    let x = crate::util::lepton::lepton_to_cell_packed(location.x).wrapping_sub(1) as u16;
    let y = crate::util::lepton::lepton_to_cell_packed(location.y) as u16;
    let (x, y) = if let Some(terrain) = resolved_terrain {
        let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
        let cell = cells.lookup((x as i16, y as i16));
        if cell == crate::map::cell_index::NativeCellIdentity::Dummy {
            return None;
        }
        let (x, y) = cells.coord(cell);
        (x as u16, y as u16)
    } else {
        (x, y)
    };
    occupancy.first_building_on_layer(x, y, MovementLayer::Ground)
}

/// `0x0073E539` / `0x0073E1F0`: a NavCom and a queued mission other than
/// none or Harvest.
fn new_order_pending(entities: &EntityStore, id: u64) -> bool {
    entities.get_with_hot(id).is_some_and(|(entity, hot)| {
        let queued = hot.mission().queued();
        entity.navigation.nav_com().is_some()
            && queued != MissionId::NONE
            && queued != MissionId::from_known(MissionType::Harvest)
    })
}

/// `vt+0x500` when the locomotor still moves (`0x0073DF1C` / `0x0073E22C`).
fn stop_if_moving(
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
    triggers: &TriggerRuntime,
    rules: &RuleSet,
    id: u64,
) {
    if let Some(entity) = substrate.entities.get(id)
        && crate::sim::movement::motion_query::is_moving(entity).unwrap_or(false)
        && let Err(cause) = locomotor_stop_moving(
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
            triggers,
            id,
            rules,
        )
    {
        log::warn!("Harvester {id} could not stop: {cause}");
    }
}

/// `Ready_To_Commence` (`vt+0x200`) then `Commence` (`vt+0x1EC`).
fn commence_if_ready(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    miners: &crate::sim::miner::MinerStore,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    rules: &RuleSet,
    id: u64,
) {
    mission_host_promote(
        occupancy,
        entities,
        miners,
        interner,
        houses,
        terrain,
        binary_frame,
        id,
        binary_frame,
        rules,
    );
}

/// Mission+0xBC: the harvester branch stores 3 at `0x0073E093` and 4 at
/// `0x0073E51C` and `0x0073E594`.
fn set_status(substrate: &mut ObjectSubstrate, id: u64, status: u32) {
    if let Some(mission) = substrate.entities.mission_mut(id) {
        mission.set_handler_state(status);
    }
}

fn epilogue(
    scenario_rng: &mut SimRng,
    substrate: &ObjectSubstrate,
    rules: &RuleSet,
    id: u64,
) -> i32 {
    Simulation::mission_rate_epilogue_for(scenario_rng, substrate, rules, id, MissionType::Unload)
}

/// The two `HouseClass::Add_Tiberium_Credits` calls (`0x004F9610`, at
/// `0x0073E4A9` and `0x0073E4C9`, [`Simulation::give_tiberium`]) for one
/// drained slot, paid to the unload building's owner (`vt+0x3C`): the
/// slot's amount, then the purifier bonus
/// `P × PurifierBonus × amount` when it is above zero, where P counts the
/// owner's purifiers plus `AIVirtualPurifiers[difficulty]` for a computer
/// house outside the campaign (`0x0073E3D5..0x0073E408`) — or `[VeraAIBrain]
/// VirtualPurifiers=` for a Brutal VERA commander (`effective_purifier_count`).
/// A slave's deposit pays its master the same way (`0x00522D71..0x00522E36`).
///
/// A `Weeder=` unloader takes the other arm (`0x0073E474`): `GiveWeed` adds
/// the removed amount to its own House's `+0x314` weed store, capped by
/// `[General] WeedCapacity=`, with no cash or score. Phobos' storage hook at
/// the same address runs before that arm; when it redirects the load it has
/// already zeroed the amount, so the arm stores no weed. `unloader` names the
/// Unit whose `Mission_Unload` type decides that arm and whose House receives
/// the weeds; a slave's `Slave_UnloadAt_Storage` has no Weeder arm and passes
/// `None`. Fixtures also pass `None`, which keeps the cash arm.
///
/// In a game read the Ares way (`RuleSet::ares_form`) both payments are
/// replaced with `TechnoExt::DepositTiberium` (`10044230`; hooks `0x73E4A2`
/// and `0x522D75`, which zero the stock amounts so the stock calls pay
/// nothing): [`Simulation::ares_deposit_tiberium`]. The Weeder arm sits before
/// that hook, so it still fills the House store in an Ares game.
pub(crate) fn pay_refinery_owner(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    debug_tools: &crate::sim::world::gated::DebugTools,
    houses: &mut Houses,
    rules: &RuleSet,
    building: u64,
    slot: crate::rules::tiberium_type::TiberiumTypeId,
    bales: i32,
    unloader: Option<u64>,
) {
    pay_unload(
        entities,
        interner,
        session,
        debug_tools,
        houses,
        rules,
        building,
        slot,
        bales,
        unloader,
        true,
    );
}

/// [`pay_refinery_owner`], with no purifier bonus unless `purifiers_run`.
fn pay_unload(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    debug_tools: &crate::sim::world::gated::DebugTools,
    houses: &mut Houses,
    rules: &RuleSet,
    building: u64,
    slot: crate::rules::tiberium_type::TiberiumTypeId,
    bales: i32,
    unloader: Option<u64>,
    purifiers_run: bool,
) {
    use crate::util::native_x87::MaskedX87Chop53 as X87;
    let Some(owner) = entities.get(building).map(|b| b.owner()) else {
        return;
    };
    let weeder_owner = unloader
        .and_then(|id| entities.get(id))
        .filter(|entity| {
            interner
                .object_type(entity.type_ref(), rules)
                .is_some_and(|object| object.weeder)
        })
        .map(|entity| entity.owner());
    if let Some(weeder_owner) = weeder_owner {
        // Phobos' `0x0073E474` hook runs before the native Weeder arm and can
        // redirect a Weeder's load too; it then leaves a zero amount, so the
        // arm must give no weed.
        let redirected = rules.ares_form()
            && crate::sim::ares_tiberium_storage::phobos_store_tiberium(
                entities,
                interner,
                session,
                houses,
                building,
                slot,
                X87::store_f32_masked_chop(X87::load_i32(bales)),
                rules,
            );
        if !redirected && bales > 0 {
            if let Some(house) = houses.get_mut(&weeder_owner) {
                house.economy_mut().give_weed(
                    bales,
                    usize::from(slot.0),
                    rules.general.weed_capacity,
                );
            }
        }
        return;
    }
    // The trainer's AI income scale belongs to the payment itself, so an
    // ordinary unload and a slave's deposit to its master both take it.
    let bales =
        crate::sim::cheats::scaled_ai_deposit_bales(bales, owner, debug_tools, session, &*houses);
    let purifiers = if purifiers_run {
        super::miner_system::effective_purifier_count(
            entities, interner, session, &*houses, rules, owner,
        )
    } else {
        0
    };
    let amount = X87::store_f32_masked_chop(X87::load_i32(bales));
    //73E42B..73E441 /522DCD..522DE3: count * bonus * amount,
    //stored to float BEFORE the base payment and positive-bonus test.
    let bonus = purifier_bonus_amount(amount, purifiers, rules.general.purifier_bonus);
    if rules.ares_form() {
        let amount = if unloader.is_some()
            && crate::sim::ares_tiberium_storage::phobos_store_tiberium(
                entities, interner, session, houses, building, slot, amount, rules,
            ) {
            // Phobos' `0x0073E474` hook (six bytes) stores the configured type
            // and zeroes the raw amount before native resumes at `0x0073E47A`;
            // a non-Weeder unloader then reaches `DepositTiberium` for the
            // bonus.
            crate::util::native_x87::NativeF32Bits::from_bits(0)
        } else {
            amount
        };
        ares_deposit_tiberium(
            entities, interner, session, houses, building, slot, amount, bonus, rules,
        );
    } else {
        use crate::util::native_x87::MaskedX87Ordering;
        let slot = usize::from(slot.0);
        crate::sim::ares_tiberium_storage::give_stock_harvest(
            entities, interner, session, houses, owner, amount, slot, rules,
        );
        if X87::compare(X87::load_f32(bonus), X87::load_i32(0)) == MaskedX87Ordering::Greater {
            crate::sim::ares_tiberium_storage::give_stock_harvest(
                entities, interner, session, houses, owner, bonus, slot, rules,
            );
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Simulation {
    /// [`pay_refinery_owner`] for `bales` of tiberium slot `slot` unloaded at
    /// `refinery`, as a harvester's unload at the dock pays its owner.
    pub fn pay_refinery_owner_for_test(
        &mut self,
        rules: &RuleSet,
        refinery: u64,
        slot: u8,
        bales: i32,
    ) {
        pay_refinery_owner(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.debug_tools,
            &mut self.houses,
            rules,
            refinery,
            crate::rules::tiberium_type::TiberiumTypeId(slot),
            bales,
            None,
        );
    }
}

fn purifier_bonus_amount(
    amount: crate::util::native_x87::NativeF32Bits,
    purifiers: i32,
    bonus: crate::util::native_x87::NativeF32Bits,
) -> crate::util::native_x87::NativeF32Bits {
    use crate::util::native_x87::MaskedX87Chop53 as X87;
    X87::store_f32_masked_chop(X87::mul(
        X87::mul(X87::load_i32(purifiers), X87::load_f32(bonus)),
        X87::load_f32(amount),
    ))
}

#[cfg(all(test, tests_sim_h_o))]
mod income_tests {
    use super::purifier_bonus_amount;
    use crate::util::native_x87::NativeF32Bits;

    #[test]
    fn original_bonus_float_store_matches_all_numeric_caller_controls() {
        let corpus = crate::test_fixture::json("tools/spatial_oracle/refinery_income.json");
        let bits = |value: &serde_json::Value| {
            NativeF32Bits::from_bits(u32::from_str_radix(value.as_str().unwrap(), 16).unwrap())
        };
        let rows = corpus["unit_rows"].as_array().unwrap();
        assert_eq!(rows.len(), 258);
        for row in rows {
            let input = &row["input"];
            assert_eq!(
                purifier_bonus_amount(
                    bits(&input["amount_bits"]),
                    input["effective_purifiers"].as_i64().unwrap() as i32,
                    bits(&input["purifier_bits"]),
                ),
                bits(&row["output"]["bonus_bits"]),
                "{}",
                input["name"]
            );
        }
    }
}

#[cfg(all(test, tests_sim_h_o))]
mod weeder_tests {
    use super::pay_refinery_owner;
    use crate::rules::ruleset::RuleSet;
    use crate::rules::tiberium_type::TiberiumTypeId;

    /// `Weeder=` unload (`0x0073E474`): `GiveWeed` fills the unloader's
    /// House `+0x314` store up to `[General] WeedCapacity=`, pays no cash,
    /// and a full store loses the excess.
    #[test]
    fn weeder_unload_fills_the_unloader_house_store_without_paying_cash() {
        let ini = crate::sim::arena_fixture::clear_ground_ini(
            "[General]\nWeedCapacity=56\n\
             [VehicleTypes]\n0=WEEDER\n[WEEDER]\nStrength=100\nWeeder=yes\nStorage=200\n\
             [BuildingTypes]\n0=WEEDBLD\n\
             [WEEDBLD]\nStrength=100\nWeeder=yes\nStorage=200\nFoundation=2x2\n",
        );
        let rules = RuleSet::from_ini(&ini).expect("custom weeder rules");
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x51EED);
        let building = sim
            .spawn_object("WEEDBLD", "Americans", 8, 8, 0, &rules)
            .expect("weeder building placement");
        let unloader = sim
            .spawn_object("WEEDER", "Americans", 9, 8, 0, &rules)
            .expect("weeder unit placement");
        let owner = sim.interner().get("Americans").expect("arena house");
        let money_before = sim.houses.get(&owner).unwrap().economy().available_money();

        pay_refinery_owner(
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.debug_tools,
            &mut sim.houses,
            &rules,
            building,
            TiberiumTypeId(0),
            14,
            Some(unloader),
        );
        assert_eq!(
            sim.houses.get(&owner).unwrap().economy().available_money(),
            money_before,
            "weeds pay no cash"
        );
        assert_eq!(
            sim.houses
                .get(&owner)
                .unwrap()
                .economy()
                .weed_storage_total(),
            14
        );

        pay_refinery_owner(
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.debug_tools,
            &mut sim.houses,
            &rules,
            building,
            TiberiumTypeId(1),
            100,
            Some(unloader),
        );
        assert_eq!(
            sim.houses
                .get(&owner)
                .unwrap()
                .economy()
                .weed_storage_total(),
            56,
            "the native GiveWeed loop stops at WeedCapacity"
        );
    }
}

/// Phobos `HarvesterDumpAmount` (hook `0x73E411`): a positive cap drains that
/// many bales of the first slot, the slot's remainder stays, and a cap above
/// the slot drains only what the slot holds.
#[cfg(all(test, tests_sim_h_o))]
mod phobos_dump_limit_tests {
    use super::drain_first_slot;
    use crate::rules::tiberium_type::TiberiumTypeId;
    use crate::sim::miner::{CargoBale, ResourceType};

    fn bale(tiberium_type: u8) -> CargoBale {
        CargoBale {
            tiberium_type: TiberiumTypeId(tiberium_type),
            resource_type: ResourceType::Ore,
            value: 25,
        }
    }

    #[test]
    fn a_dump_limit_drains_only_part_of_the_first_slot() {
        let mut cargo = vec![bale(0), bale(0), bale(0), bale(1)];
        assert_eq!(drain_first_slot(&mut cargo, 2), Some((TiberiumTypeId(0), 2)));
        assert_eq!(
            cargo.iter().map(|bale| bale.tiberium_type).collect::<Vec<_>>(),
            vec![TiberiumTypeId(0), TiberiumTypeId(1)]
        );
        assert_eq!(drain_first_slot(&mut cargo, 5), Some((TiberiumTypeId(0), 1)));
        assert_eq!(drain_first_slot(&mut cargo, 0), Some((TiberiumTypeId(1), 1)));
        assert_eq!(drain_first_slot(&mut cargo, 3), None);
    }
}
