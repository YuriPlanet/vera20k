//! Verb-driven retasking on [`Simulation`] — the single funnel the player-command
//! sites use to queue a fresh mission.
//!
//! The mission write is the native event-execute shape: synchronized command
//! execution queues the selected mission with `commence_now = 0`
//! (`EventClass` execute, Queue callsite `0x004C73B9=dynamic/0`); the
//! per-object AI host promotes it via Ready→Commence on its next update. The
//! legacy `Option<T>` machines stay the behavior drivers; the per-site target
//! and destination writes stay inline at the call site — the sites cancel
//! different field subsets, so they cannot be folded into a fixed teardown
//! without diverging.

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::mega_mission::foot_assign_target_command;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::assign_null_destination;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::radio::RadioMessage;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::slave_manager::reset_slave_manager;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::team_script_vm::leave_team;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::world::FrameChannel;
use crate::sim::world::FrameEffects;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::Simulation;
use crate::sim::world::WorldMap;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::ObjectPlacementScope;

/// Accepted MEGAMISSION's shared prefix, EventClass4C72E8..4C7380.
/// Untethered actors break slot zero (vt27465ACB0 at4C72F8). Tethered
/// actors do so only for a natively alive DockUnload Building, then clear
/// tether+418 at4C7342. Health is not part of that contact test.
/// Pending entry+500 clears at4C7353, before Team removal and Queue.
/// Original executable controls: building_repair.depot_service.json,
/// pending_entry_lifecycle (declared Event slices, full Scenario RNG).
///
/// Then `Assign_Target_Command` (vt+0x4A4, `0x004C73AA`) answers the
/// mission to queue ([`foot_assign_target_command`]). `target` and
/// `destination` are the event's tokens, which it stores for an
/// attack-move; no other mission reads them.
///
/// It leaves no notes: the team removal takes no idle entry and the radio
/// Break leaves none.
pub(crate) fn begin_megamission_retask(
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    teams: &mut TeamScriptVm,
    houses: &Houses,
    map: &WorldMap,
    ares_tunnels: &AresTunnels,
    triggers: &mut TriggerRuntime,
    id: u64,
    mission: MissionType,
    target: Option<crate::sim::combat::TargetKind>,
    destination: Option<crate::sim::combat::TargetKind>,
    rules: &crate::rules::ruleset::RuleSet,
) -> MissionType {
    let Some(entity) = substrate.entities.get(id) else {
        return mission;
    };
    let tethered = entity.seldom.tether.partner().is_some();
    let foot = matches!(
        entity.category(),
        crate::map::entities::EntityCategory::Unit
            | crate::map::entities::EntityCategory::Infantry
            | crate::map::entities::EntityCategory::Aircraft
    );
    let break_tether = tethered
        && entity
            .seldom
            .radio_contacts
            .slot(0)
            .and_then(|contact| substrate.entities.get(contact))
            .filter(|contact| {
                contact.is_object_alive()
                    && contact.category() == crate::map::entities::EntityCategory::Structure
            })
            .and_then(|contact| interner.object_type(contact.type_ref(), rules))
            .is_some_and(|object| object.dock_unload);
    if !tethered || break_tether {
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
            RadioMessage::Break,
            rules,
        );
    }
    if let Some(entity) = substrate.entities.get_mut(id) {
        if break_tether {
            // `0x004C7342`.
            entity.seldom.tether.release();
        }
        // `0x004C7353`.
        entity.pending_entry.clear();
    }
    // Native4C735D..4C7380: Foot membership removal without an idle
    // order, except Unload. The existing Team owner checks membership.
    if foot && mission != MissionType::Unload {
        leave_team(
            object_placement_scope.depth(),
            &mut substrate.entities,
            &mut substrate.call_follow_ups,
            session,
            &mut *teams,
            houses,
            &mut *triggers,
            id,
            true,
        );
    }
    foot_assign_target_command(
        &mut *substrate,
        interner,
        terrain_objects,
        map.resolved_terrain.as_ref(),
        id,
        mission,
        target,
        destination,
        rules,
    )
}

impl Simulation {
    /// The applier's call of [`reset_orders_to_guard`]
    /// ([`CallFollowUp::GuardOrders`](crate::sim::world::CallFollowUp::GuardOrders)),
    /// out of line: its owners would widen the applier's frame, which the
    /// 2 MB Tag chain test bounds in unoptimized builds.
    #[inline(never)]
    pub(crate) fn reset_orders_to_guard(
        &mut self,
        id: u64,
        rules: &crate::rules::ruleset::RuleSet,
    ) {
        reset_orders_to_guard(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &mut self.substrate,
            &mut self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &self.object_placement_scope,
            &mut self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &self.team_script_vm,
            &self.houses,
            &self.map,
            &self.ares_firestorm,
            &self.ares_tunnels,
            &self.trigger_runtime,
            id,
            rules,
        );
    }
}

/// `TechnoClass::ResetOrdersToGuard` (`vt+0x3D0` = `0x0070F850`, no
/// class override): the class setter `vt+0x480(0, 1)` (`0x0070F859`),
/// class `vt+0x3C8(0)` (`0x0070F865`), ArchiveTarget (`+0x218`)
/// cleared (`0x0070F871`), then `Assign_Mission(Guard)` (`0x0070F87B`).
/// Callers include the capture reset (`0x00471EA5`), the slave manager
/// (the deploy hand-off `0x006B0D10` and the release `0x006B0BC5`) and
/// SetInOpenTransport (`0x00710484`, which leaves it as
/// [`CallFollowUp::GuardOrders`](crate::sim::world::CallFollowUp::GuardOrders)).
pub(crate) fn reset_orders_to_guard(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut crate::sim::world::ObjectSubstrate,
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
    teams: &TeamScriptVm,
    houses: &Houses,
    map: &WorldMap,
    ares_firestorm: &FirestormHouses,
    ares_tunnels: &AresTunnels,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
) {
    let now = session.binary_frame();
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
    // Sim-scale deviation (notes wait for the world caller): the null
    // setter's notes (a Fly stop's re-target, a Wasm deploy), then the
    // Target clear, apply after the ArchiveTarget clear and Guard
    // (0x0070F865..0x0070F87B), which gamemd makes last; the Target clear
    // reads neither.
    let _ = crate::sim::mission::authority::leave_target_represented(
        &substrate.entities,
        &mut substrate.call_follow_ups,
        &substrate.voxel_anims,
        &*interner,
        terrain_objects,
        session,
        alliances,
        houses,
        map.resolved_terrain.as_ref(),
        map.overlay_grid.as_ref(),
        id,
        None,
        rules,
        false,
    );
    if let Some(entity) = substrate.entities.get_mut(id) {
        entity.set_archive_target(None);
    }
    let _ = substrate.mission_assign_exact(id, MissionId::from_known(MissionType::Guard), now);
}

impl Simulation {
    /// game.exe's capture (`CaptureManagerClass::Capture @ 0x00467FF0`,
    /// RA2 Mode) orders its victim as [`reset_orders_to_guard`] does
    /// (`vt+0x410(0, 1)`, `vt+0x370(0)`, ArchiveTarget cleared at
    /// `0x006D6E50`) but queues Guard and commences it (`vt+0x1D0(5, 1)`,
    /// Queue_Mission) in place of Assign_Mission. Unlike
    /// `reset_orders_to_guard`, `mission_queue_exact` evaluates
    /// `Ready_To_Commence` synchronously and reads `attack_target`, so the
    /// null destination and target-clear follow-ups flush before queueing
    /// Guard, matching game.exe (`0x004680D1..0x004680F5`).
    pub(crate) fn queue_guard_orders(
        &mut self,
        id: u64,
        rules: &crate::rules::ruleset::RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let now = self.session.binary_frame();
        assign_null_destination(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope.depth(),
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
            &self.team_script_vm,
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
            rules,
        );
        self.apply_call_follow_ups(rules, frame_effects);
        let _ = crate::sim::mission::authority::leave_target_represented(
            &self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            id,
            None,
            rules,
            false,
        );
        self.apply_call_follow_ups(rules, frame_effects);
        if let Some(entity) = self.substrate.entities.get_mut(id) {
            entity.set_archive_target(None);
        }
        let _ = mission_queue_exact(
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &self.interner,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            now,
            id,
            MissionId::from_known(MissionType::Guard),
            1,
            now,
            &LiveReadyInputProvider { rules },
        );
    }
}

impl Simulation {
    /// Retask `id` onto a fresh `mission`: queue the mission through the
    /// exact authority with `commence_now = 0` — the
    /// native event-execute shape (Queue `0x004C73B9=dynamic/0`). Promotion to
    /// `current` happens at the per-object AI host's Ready→Commence. Used by
    /// the MEGAMISSION event arm (`Simulation::apply_megamission_command`,
    /// through [`queue_megamission`]) and the transport unload's
    /// passenger moves. Stop has its own no-queue Event6 route above.
    pub fn queue_order_mission(
        &mut self,
        id: u64,
        mission: MissionType,
        rules: &crate::rules::ruleset::RuleSet,
    ) {
        queue_order_mission(
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &self.interner,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            id,
            mission,
            rules,
        )
    }
}

/// Retask `id` onto a fresh `mission`: queue the mission through the
/// exact authority with `commence_now = 0` — the
/// native event-execute shape (Queue `0x004C73B9=dynamic/0`). Promotion to
/// `current` happens at the per-object AI host's Ready→Commence. Used by
/// the MEGAMISSION event arm (`Simulation::apply_megamission_command`,
/// through [`queue_megamission`]) and the transport unload's
/// passenger moves. Stop has its own no-queue Event6 route above.
pub fn queue_order_mission(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    mission: MissionType,
    rules: &crate::rules::ruleset::RuleSet,
) {
    let now = binary_frame;
    // A missing receiver performs no write (same as the native event path
    // skipping a dead target); Queue's own guards decide the rest.
    let _ = mission_queue_exact(
        occupancy,
        entities,
        interner,
        houses,
        terrain,
        binary_frame,
        id,
        MissionId::from_known(mission),
        0,
        now,
        &LiveReadyInputProvider { rules },
    );
}

/// The same retask, plus the archive clears that belong to the
/// MEGAMISSION event specifically.
///
/// Immediately after its `Queue_Mission` at 0x004C73B9,
/// `EventClass::Execute`'s MEGAMISSION arm empties the archives:
/// `MOV [EDI+0x5A8],0` (SuspendedNavCom) at 0x004C73C7 on the Foot arm the
/// `TEST byte [EDI+0x14],0x4` at 0x004C73BF selects, and
/// `MOV [EDI+0x2B8],0` (SuspendedTarCom) at 0x004C73D7 on the join — which
/// the non-Foot arm also reaches, via `0x004C7440: XOR EBP,EBP;
/// JMP 0x004C73D1`. `SuspendedMission` itself is deliberately left alone, so
/// a later Restore reinstates the old selector with a NULL target and NULL
/// destination.
/// After the Slave Manager reset, the ordinary Foot arm clears
/// ArchiveTarget through TechnoClass70C610 (`0x004C7448..0x004C7451`)
/// and empties the navigation list (`0x004C7453`), before the class
/// target and destination setters. The executed GI `archive_A_B` control
/// in `walk_first_path.json` records that order. Raw event mission 11
/// takes the earlier AreaGuard arm instead, which clears neither.
///
/// This is NOT the shared funnel's business, because not every player order
/// is a MEGAMISSION. Stop is its own opcode — `StopCommandClass::Execute`
/// pushes 6 at 0x00730EE7, and the table at 0x004C8114 routes 6 to
/// 0x004C74CB. That arm DOES queue a mission in one case, the ore miner on
/// Harvest or Return: `PUSH EDI; PUSH 5; CALL [EDX+0x1E8]` at 0x004C7685
/// (EDI is the function's zero register there) then Commence at 0x004C7696,
/// which `commit_stop_miner_guard` below implements. What it does not do,
/// anywhere in 0x004C74CB-0x004C76BB, is
/// store to `+0x2B8` or `+0x5A8`. Clearing there would leave a unit parked
/// after a Stop where retail resumes its archived move on the next Restore.
///
/// A Harvest order also uses this funnel, retaining its unload-latch reset
/// after radio Break. Event9 DEPLOY orders (including the VERA-only
/// bunker-eject record, #3675) and dormant aircraft passenger Unload
/// still bypass the prefix. These pre-existing command routes can Restore
/// a cancelled archive; their complete DTO/mission migration is separate
/// from ordinary Unit depot servicing.
///
/// Without the clear on the sites that DO need it, a unit Overridden by a
/// blocked step or by the retaliation at 0x00702B41, then retasked, then
/// losing its new target, marched back to the destination the player had
/// cancelled or re-latched the cancelled target.
///
/// The Slave Manager reset's notes (`0x004C73E1..0x004C73EA`: each slave's
/// ResetOrdersToGuard) wait for the caller, which applies them right after
/// the call. Sim-scale deviation (native resets the slaves before the
/// actor's archive and navigation clears, `0x004C7448..0x004C7453`): the
/// notes write only the slaves and the clears only the actor.
pub(crate) fn queue_megamission(
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    teams: &mut TeamScriptVm,
    houses: &Houses,
    map: &WorldMap,
    ares_tunnels: &AresTunnels,
    triggers: &mut TriggerRuntime,
    id: u64,
    mission: MissionType,
    target: Option<crate::sim::combat::TargetKind>,
    destination: Option<crate::sim::combat::TargetKind>,
    rules: &crate::rules::ruleset::RuleSet,
) {
    let queued = begin_megamission_retask(
        substrate,
        interner,
        terrain_objects,
        session,
        object_placement_scope,
        alliances,
        lifecycle_test_events,
        teams,
        houses,
        map,
        ares_tunnels,
        triggers,
        id,
        mission,
        target,
        destination,
        rules,
    );
    // Retain the existing miner adapter after radio Break, before Queue.
    // Both ordinary and planned Harvest use this same event prefix.
    if mission == MissionType::Harvest {
        crate::sim::miner::clear_unload_latch(&mut *substrate, id);
    }
    queue_order_mission(
        &substrate.occupancy,
        &mut substrate.entities,
        interner,
        houses,
        map.resolved_terrain.as_ref(),
        session.binary_frame(),
        id,
        queued,
        rules,
    );
    if let Some(entity) = substrate.entities.get_mut(id) {
        entity.seldom.suspended_attack_target.clear();
        if entity.category() != crate::map::entities::EntityCategory::Structure {
            entity.navigation.clear_suspended_nav_com();
        }
    }
    // `0x004C73E1..0x004C73EA`: any queued mission but Attack takes a
    // Slave Miner off its hunt (`sim::slave_manager`).
    if queued != MissionType::Attack {
        reset_slave_manager(&mut *substrate, session, id);
    }
    substrate.megamission_foot_clears(id, mission);
}

/// The ore-miner arm of the Stop command.
///
/// Retail's IDLE event handler ends with, for a `UnitClass` carrying the
/// ore-miner type flag whose committed mission is `Harvest` or `Return`:
/// `Queue_Mission(Guard, 0); Commence();` — an unconditional promotion, not
/// the readiness-gated one the per-object AI host performs. So the miner is
/// on Guard with a zero dispatch delay on the same tick, and the Harvest
/// handler stops being dispatched for it.
///
/// Everything else Stop touches is left alone; this is the only mission
/// write retail's Stop performs on any object.
///
/// The flag is the type's `Harvester=` (`+0xE0E`, `0x004C766B`): every
/// VERA miner but the Slave Miner, whose Miner component is only an
/// order marker (`sim::slave_manager`). The Stop arm calls this only for
/// a Unit (`0x004C7655..0x004C765F`).
pub fn commit_stop_miner_guard(
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
) {
    let is_stoppable_miner = substrate.entities.get(id).is_some_and(|entity| {
        entity.is_harvester()
            && matches!(
                entity.mission.current().known(),
                Some(MissionType::Harvest) | Some(MissionType::Return)
            )
    });
    if !is_stoppable_miner {
        return;
    }
    let now = binary_frame;
    let _ = mission_queue_exact(
        &substrate.occupancy,
        &mut substrate.entities,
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
    let _ = substrate.mission_commence_exact(id, now);
}

impl crate::sim::world::ObjectSubstrate {
    /// The MEGAMISSION event's Foot arm after its Slave Manager reset: the
    /// ArchiveTarget clears through TechnoClass70C610 (`0x004C7448..
    /// 0x004C7451`) and the navigation list empties (`0x004C7453`).
    /// Event4C7446 tests the Foot receiver; non-Foot actors skip these
    /// calls. Raw mission11 (`0x004C73EF` reads the event's own byte) uses
    /// AreaGuard's separate Archive assignment at4C7430.
    pub(crate) fn megamission_foot_clears(&mut self, id: u64, mission: MissionType) {
        if mission != MissionType::AreaGuard
            && let Some(entity) = self.entities.get_mut(id)
            && matches!(
                entity.category(),
                crate::map::entities::EntityCategory::Unit
                    | crate::map::entities::EntityCategory::Infantry
                    | crate::map::entities::EntityCategory::Aircraft
            )
        {
            entity.set_archive_target(None);
            entity.navigation.clear_nav_list();
        }
    }
}
