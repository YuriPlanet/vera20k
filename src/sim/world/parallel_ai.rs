// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Narrow-component parallel ECS Phase 1: pre-movement entity AI admission.
//!
//! Evaluates sleeping objects (`world::idle_sleep`) and steady Foot AI visits
//! (`world::steady_ai`) plus their read-only Foot prelude gates across worker
//! threads without borrowing `Simulation`. Any object that wakes, acts beyond
//! its mission counter/stage clock, its estimated health's recover, a due
//! Move handler that only draws its cadence and a due passive block whose
//! batched scan picked nothing, enters
//! Ares/radiation/balloon/high-flying side effects, or stamps the shared cell
//! Dummy defers to the deterministic serial Phase 1 path.

use std::collections::{BTreeMap, BTreeSet};

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::{ResolvedTerrainGrid, SharedCellDummy};
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::rules::sound_ini::SoundReference;
use crate::sim::ares_firestorm::{FirestormHouses, ares_foot_firestorm_could_apply};
use crate::sim::bomb::BombList;
use crate::sim::combat::world_receiver::{radiation_reaches_building, radiation_reaches_foot};
use crate::sim::entity_store::{EntitySlot, EntityStore};
use crate::sim::ext_modules::ExtModules;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::StringInterner;
use crate::sim::mission::MissionId;
use crate::sim::mission::authority::rate_epilogue;
use crate::sim::movement::air_movement::is_high_flying;
use crate::sim::movement::parallel_pass::MoveCandidate;
use crate::sim::occupancy::{HiddenOccupationGrid, OccupancyGrid};
use crate::sim::power_system::PowerStates;
use crate::sim::radiation::RadiationState;
use crate::sim::rng::SimRng;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::gated::ReceiverFixture;
use crate::sim::world::idle_sleep::{IdleSleep, infantry_disturbed, power_note};
use crate::sim::world::planning::PlanningState;
#[cfg(debug_assertions)]
use crate::sim::world::quiet_units::check_quiet;
use crate::sim::world::steady_ai::{
    LOCAL_TICK_CHARGE, LOCAL_TICK_FIRING_COUNTER, LOCAL_TICK_FLASHING, LOCAL_TICK_ROCKING,
    LOCAL_TICK_VOXEL_RECOIL, passive_block_due, planned_local_ticks, steady_visit,
};
use crate::sim::world::techno_ai::{
    Healing, PlannedPassiveScan, ScanAnswer, ScanBatch, SteadyHandler, area_guard_rate_epilogue,
    commit_planned_passive_scan, plan_passive_scan, steady_due_handler,
};
use crate::sim::world::turn_streams::{enter_turn_stream, leave_turn_stream};

/// Bitflags recording which external Phase 1 world mutations can invalidate a
/// planned `PreMovePlan::SteadyFoot` commit.
pub(super) const DEP_HAS_TARGET: u8 = 1 << 0;
pub(super) const DEP_HAS_QUEUED: u8 = 1 << 1;
pub(super) const DEP_HURT: u8 = 1 << 2;
pub(super) const DEP_ON_BRIDGE: u8 = 1 << 3;
/// The target must still exist, but its owner is the only field read.
const DEP_TARGET_OWNER_ONLY: u8 = 1 << 4;

/// Narrowed Phase 1 world invalidation flags sampled before committing one
/// `PreMovePlan::SteadyFoot`.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Phase1WorldInvalidation {
    pub(super) radiation_changed: bool,
    pub(super) ownership_changed: bool,
    pub(super) bridge_state_changed: bool,
    pub(super) building_entries_changed: bool,
    pub(super) destroyed_structure: bool,
    pub(super) zone_grid_changed: bool,
    pub(super) house_heal_due: bool,
    pub(super) firestorm_active: bool,
}

impl Phase1WorldInvalidation {
    #[inline]
    fn affects(self, plan_deps: u8) -> bool {
        (self.ownership_changed && (plan_deps & (DEP_HAS_TARGET | DEP_HAS_QUEUED | DEP_HURT)) != 0)
            || (self.bridge_state_changed
                && (plan_deps & (DEP_ON_BRIDGE | DEP_HAS_TARGET | DEP_HAS_QUEUED)) != 0)
            || ((self.building_entries_changed || self.destroyed_structure)
                && (plan_deps & DEP_HAS_QUEUED) != 0)
            || (self.zone_grid_changed && (plan_deps & DEP_HAS_TARGET) != 0)
            || (self.house_heal_due
                && (self.building_entries_changed || self.destroyed_structure)
                && (plan_deps & DEP_HURT) != 0)
    }
}

/// Read-only world references needed only on the rare fallback path where
/// `radiation_changed` or `firestorm_active` flipped during Phase 1's serial
/// walk, so we check per-entity radiation/firestorm instead of waking every
/// steady Foot on the map.
pub(super) struct Phase1EnvCheck<'a> {
    pub(super) occupancy: &'a OccupancyGrid,
    pub(super) voxel_anims: &'a VoxelAnimStore,
    pub(super) interner: &'a StringInterner,
    pub(super) terrain_objects: &'a TerrainObjectStore,
    pub(super) receiver_fixture: &'a ReceiverFixture,
    pub(super) resolved_terrain: Option<&'a ResolvedTerrainGrid>,
    pub(super) radiation: &'a RadiationState,
    pub(super) ares_firestorm: &'a FirestormHouses,
    pub(super) rules: &'a RuleSet,
}

/// The actor pass borrows these components again after movement.
/// Each borrow ends before the next ordered commit.
pub(crate) struct ActorView<'a> {
    pub(in crate::sim) world: crate::sim::combat::greatest_threat::ScanWorld<'a>,
    pub(super) healing: Healing,
    pub(in crate::sim) hidden_occupation: &'a HiddenOccupationGrid,
    pub(in crate::sim) slave_managers: &'a crate::sim::slave_manager::SlaveManagerStore,
    pub(in crate::sim) miners: &'a crate::sim::miner::MinerStore,
    pub(in crate::sim) fog: &'a FogState,
    pub(in crate::sim) object_custom_sounds: &'a BTreeMap<u64, SoundReference>,
    pub(in crate::sim) planning: &'a PlanningState,
    pub(in crate::sim) receiver_fixture: &'a ReceiverFixture,
    pub(super) check_foot_radiation: bool,
    pub(super) radiation: &'a RadiationState,
    pub(in crate::sim) ares_firestorm: &'a FirestormHouses,
    pub(in crate::sim) ext_modules: &'a ExtModules,
    pub(super) module_mission_step_active: bool,
    pub(super) overlay_registry: Option<&'a OverlayTypeRegistry>,
    pub(super) check_sleep: bool,
    pub(in crate::sim) idle_sleep_on: bool,
    pub(in crate::sim) triggers: &'a crate::sim::trigger_runtime::TriggerRuntime,
    pub(in crate::sim) debug_tools: &'a crate::sim::world::gated::DebugTools,
    pub(in crate::sim) placement_depth: u32,
    /// The pass's batched scan answers (`techno_ai::scan_batch`), which a
    /// due passive scan's plan reads.
    #[cfg(test)]
    pub(super) scan_batch: Option<&'a ScanBatch>,
    pub(super) check_gattling_sound: bool,
    pub(in crate::sim) rules: &'a RuleSet,
    pub(in crate::sim) dummy: &'a SharedCellDummy,
}
impl ActorView<'_> {
    #[inline]
    pub(super) fn irradiated(&self, id: u64) -> bool {
        self.check_foot_radiation
            && radiation_reaches_foot(
                self.world.entities,
                self.world.voxel_anims,
                self.world.terrain_objects,
                self.receiver_fixture,
                self.world.terrain,
                self.radiation,
                self.world.session.binary_frame(),
                self.rules,
                id,
            )
    }
}

/// Deterministic Phase 1 plan produced for one `LogicVector` slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PreMovePlan {
    /// Slot is a non-Entity Logic object (Bullet, Wave, Anim, etc.) for Phase 4.
    NonEntity,
    /// Count a sleeping actor's visit directly in its mission. A
    /// building's visit is its whole turn, so the count also runs the world
    /// work the turn ends with at its slot. An infantryman's turn goes on in
    /// Phases 2 and 3, so the count wakes him and hands him on
    /// ([`counted_infantry_candidate`]).
    SleepCounted {
        slot: EntitySlot,
        wake_at: u32,
        note: u8,
        category: EntityCategory,
    },
    /// One visit with its clocks and any due mission or scan.
    SteadyFoot(FootVisit),
    /// Needs serial Phase 1 execution (`visit_live_object(PreMovement)`).
    Deferred,
    /// Needs serial Phase 1 execution after parallel planning already proved
    /// this steady object's AI visit must run in full (`mission_handler_due`,
    /// `steady_visit`, or `passive_block_due`), so the serial walk skips
    /// re-running `steady_visit`.
    DeferredFullAi,
}

/// Carried unchanged from the worker to the ordered turn. Only a
/// newly steady actor needs to publish its eligibility before the turns begin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FootVisit {
    slot: EntitySlot,
    entered_quiet: bool,
    newly_steady: bool,
    advance_stage: bool,
    recover_health: bool,
    target_check_counted: bool,
    pub(super) gattling: bool,
    due_handler: SteadyHandler,
    /// The handler and passive scan both read the actor's current target.
    watch_target_slot: Option<EntitySlot>,
    plan_deps: u8,
    passive_scan: Option<PlannedPassiveScan>,
    local_ticks: u8,
}

mod admission;
pub(super) use admission::{Batch, WorkPage};

/// Full plans for the field-by-field comparison tests.
#[cfg(test)]
pub(super) fn compute_pre_move_batch(view: &ActorView<'_>, logic_ids: &[u64]) -> Vec<PreMovePlan> {
    let decide = planner(view);
    Batch::plan(logic_ids.len(), view.dummy, |index| {
        let id = logic_ids[index];
        let Some(slot) = view.world.entities.slot_of(id) else {
            return PreMovePlan::NonEntity;
        };
        decide(
            id,
            slot,
            view.scan_batch
                .and_then(|batch| batch.answer_record(logic_ids[index])),
        )
    })
    .ordered()
    .collect()
}

/// Capture the owner thread's switches once, before distributing pages.
/// A page's scans are independent of all other pages and of route searches.
pub(super) fn planner(
    view: &ActorView<'_>,
) -> impl Fn(u64, EntitySlot, Option<&ScanAnswer>) -> PreMovePlan + Sync {
    let serial_handler = serial_move_handler();
    let serial_scan = serial_passive_scan();
    let counted_recover = super::steady_ai::counted_recover();
    let target_check = super::steady_ai::planned_target_check();
    #[cfg(any(test, feature = "test-support"))]
    let observe_fire_visit = crate::sim::combat::receiver_fixture::is_observing_fire_visit();
    #[cfg(not(any(test, feature = "test-support")))]
    let observe_fire_visit = false;
    #[cfg(test)]
    let approach_oracle_active = crate::sim::movement::approach_oracle_seam::has_approach_returns();
    #[cfg(not(test))]
    let approach_oracle_active = false;
    move |stable_id, slot, scan| {
        compute_pre_move_one(
            view,
            stable_id,
            slot,
            scan,
            serial_handler,
            serial_scan,
            counted_recover,
            target_check,
            observe_fire_visit,
            approach_oracle_active,
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn compute_pre_move_one(
    view: &ActorView<'_>,
    stable_id: u64,
    slot: EntitySlot,
    scan: Option<&ScanAnswer>,
    serial_handler: bool,
    serial_scan: bool,
    counted_recover: bool,
    target_check: bool,
    observe_fire_visit: bool,
    approach_oracle_active: bool,
) -> PreMovePlan {
    let world = &view.world;
    if cfg!(feature = "debug-tools") {
        return PreMovePlan::Deferred;
    }
    let frame = world.session.binary_frame();
    let category = world.entities.category_at(slot);
    if view.idle_sleep_on
        && let Some((wake_at, note)) = world.entities.sleeps_until_at(slot)
    {
        // A pending voice is one peer's (the local player's units, with
        // sound on): it must not choose where a visit runs, or an object
        // would run at its Logic place on that peer and at the commit on
        // the others. The commit falls back to the full visit for it, at
        // the same place on every peer.
        let sleeps_on = frame < wake_at
            && !world.bombs.has_bomb(stable_id)
            && match category {
                EntityCategory::Structure => {
                    power_note(world.power_states, frame, world.entities.owner_at(slot)) == note
                        && !radiation_reaches_building(
                            world.entities,
                            world.interner,
                            view.receiver_fixture,
                            view.radiation,
                            frame,
                            view.rules,
                            stable_id,
                        )
                }
                EntityCategory::Infantry => !infantry_disturbed(
                    world.occupancy,
                    world.entities,
                    world.voxel_anims,
                    world.interner,
                    world.terrain_objects,
                    view.receiver_fixture,
                    world.terrain,
                    view.radiation,
                    view.ares_firestorm,
                    frame,
                    stable_id,
                    view.rules,
                ),
                _ => false,
            };
        return if sleeps_on {
            PreMovePlan::SleepCounted {
                slot,
                wake_at,
                note,
                category,
            }
        } else {
            PreMovePlan::Deferred
        };
    }

    if !matches!(category, EntityCategory::Unit | EntityCategory::Infantry) {
        return PreMovePlan::Deferred;
    }
    let already_steady = world.entities.is_steady_at(slot);
    if !already_steady && world.entities.is_steady_impossible_at(slot) {
        return PreMovePlan::Deferred;
    }
    let Some(entity) = world.entities.get_slot(slot) else {
        return PreMovePlan::NonEntity;
    };
    let Some(handle) = world.interner.type_handle(entity.type_ref(), view.rules) else {
        return PreMovePlan::Deferred;
    };
    let object = view.rules.object_by_handle(handle);
    let local_ticks = if already_steady {
        0
    } else if let Some(ticks) = planned_local_ticks(view, slot, entity, object, handle) {
        ticks
    } else {
        return PreMovePlan::Deferred;
    };
    let newly_steady = !already_steady && local_ticks == 0;
    let entered_quiet = already_steady && world.entities.is_quiet_at(slot);
    #[cfg(debug_assertions)]
    if entered_quiet {
        check_quiet(
            world.entities,
            world.spawn_managers,
            view.slave_managers,
            view.miners,
            world.bombs,
            world.interner,
            world.houses,
            frame,
            stable_id,
            view.rules,
        );
    }
    let status = world.entities.status_at(slot);
    if status.is_dying() || !status.is_object_alive() {
        return PreMovePlan::Deferred;
    }
    // Both the cached decision and a fresh plan require an actor outside
    // tunnels with no warp work. Entering either wakes the actor.
    debug_assert!(!entity.ai_frozen(status) && entity.active_tube().is_none());
    let retry = if already_steady {
        PreMovePlan::DeferredFullAi
    } else {
        PreMovePlan::Deferred
    };
    // A due handler that only arms the dispatch timer (Move, Guard/Sticky,
    // no-op Attack, or no-op targeted AreaGuard) is planned with the visit;
    // any other due handler sends the object to the serial walk.
    let due_handler = if world.entities.mission_handler_due_at(slot, frame) {
        if serial_handler {
            return retry;
        }
        let Some(handler) = steady_due_handler(
            view,
            slot,
            entity,
            object,
            observe_fire_visit,
            approach_oracle_active,
        ) else {
            return retry;
        };
        handler
    } else {
        SteadyHandler::None
    };
    // No pending voices here, as for the sleeper above: the commit falls
    // back for them.
    let Some(watch) = steady_visit(view, slot, entity, false, counted_recover, target_check) else {
        return retry;
    };
    // A due passive block whose batched scan found nothing or whose held target
    // stays valid is planned on the worker and committed directly without
    // re-running the acquisition gate on the main thread.
    let passive_due = passive_block_due(view, slot, entity);
    let passive_scan = if passive_due {
        if serial_scan {
            return retry;
        }
        let Some(planned) = plan_passive_scan(view, slot, entity, object, scan) else {
            return retry;
        };
        Some(planned)
    } else {
        None
    };
    if view.rules.ares()
        && ares_foot_firestorm_could_apply(
            world.occupancy,
            world.entities,
            world.interner,
            world.terrain,
            view.ares_firestorm,
            stable_id,
            view.rules,
        )
    {
        return PreMovePlan::Deferred;
    }
    if !entered_quiet && entity.mission_leaf.foot_idle_entry_latch() != 0 {
        return PreMovePlan::Deferred;
    }
    if entity.seldom.phobos_delayed_fire.is_some() {
        return PreMovePlan::Deferred;
    }
    if view.irradiated(stable_id) {
        return PreMovePlan::Deferred;
    }
    if !status.in_playfield() && object.balloon_hover {
        return PreMovePlan::Deferred;
    }
    if is_high_flying(
        entity,
        status,
        world.terrain,
        Some((view.rules, world.interner)),
    ) {
        return PreMovePlan::Deferred;
    }

    let advance_stage = !entered_quiet && world.entities.stage_at(slot).advances(frame as i32);
    // The commit recovers the estimate (Techno6F9F6E) as the counted visit
    // does. An object no visit writes before its commit reads the same
    // estimate and health there.
    let core = world.entities.core_at(slot);
    let actual_health = core.health().current();
    let recover_health = world
        .entities
        .estimated_health_at(slot)
        .recovers(actual_health, frame);
    let attack_target = core.attack_target().target();
    let has_target = attack_target.is_some();
    let watch_target_slot = watch.slot;
    if matches!(
        attack_target,
        Some(crate::sim::combat::TargetKind::Entity(_))
    ) && watch_target_slot.is_none()
    {
        return PreMovePlan::Deferred;
    }
    let target_check_counted = super::techno_ai::illegal_target_drop_frame(frame) && has_target;
    // Between legality checks a team member or a unit already navigating
    // skips the reachability test. For a non-allied target the stock drop
    // check then reads only ownership. Keep the full dependency for riders,
    // extensions, handlers and Guard's weapon-dependent acquisition gate.
    let mission = world.entities.mission_at(slot);
    let owner_only = watch.owner_only
        && !target_check_counted
        && matches!(due_handler, SteadyHandler::None)
        && passive_scan.is_none()
        && mission.queued() == MissionId::NONE
        && (mission.known_current() != crate::sim::mission::MissionType::Guard
            || !world.entities.passive_scan_at(slot).timer().due(frame));
    let plan_deps = (u8::from(has_target) * DEP_HAS_TARGET)
        | (u8::from(owner_only) * DEP_TARGET_OWNER_ONLY)
        | (u8::from(mission.queued() != MissionId::NONE) * DEP_HAS_QUEUED)
        | (u8::from(actual_health < object.strength) * DEP_HURT)
        | (u8::from(status.on_bridge()) * DEP_ON_BRIDGE);
    let gattling = view.check_gattling_sound && object.is_gattling;
    PreMovePlan::SteadyFoot(FootVisit {
        slot,
        entered_quiet,
        newly_steady,
        advance_stage,
        recover_health,
        target_check_counted,
        gattling,
        due_handler,
        plan_deps,
        watch_target_slot,
        passive_scan,
        local_ticks,
    })
}

#[cfg(test)]
thread_local! {
    static SERIAL_MOVE_HANDLER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Tests: send every steady object whose Move handler is due to the serial
/// walk, as before the plan took them.
#[cfg(test)]
pub(crate) fn serial_move_handler_for_test(serial: bool) {
    SERIAL_MOVE_HANDLER.set(serial);
}

/// Whether a due Move handler goes to the serial walk (tests only). The
/// planner runs on worker threads, so the switch is read from the thread
/// that starts the pass ([`compute_pre_move_batch`]).
#[cfg(test)]
fn serial_move_handler() -> bool {
    SERIAL_MOVE_HANDLER.get()
}

#[cfg(not(test))]
const fn serial_move_handler() -> bool {
    false
}

#[cfg(test)]
thread_local! {
    static SERIAL_PASSIVE_SCAN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Tests: send every steady object whose passive block is due to the serial
/// walk, as before the plan took the empty scans.
#[cfg(test)]
pub(crate) fn serial_passive_scan_for_test(serial: bool) {
    SERIAL_PASSIVE_SCAN.set(serial);
}

/// Whether a due passive block goes to the serial walk (tests only), read
/// on the thread that starts the pass ([`compute_pre_move_batch`]).
#[cfg(test)]
fn serial_passive_scan() -> bool {
    SERIAL_PASSIVE_SCAN.get()
}

#[cfg(not(test))]
const fn serial_passive_scan() -> bool {
    false
}

/// Apply one validated `PreMovePlan::SleepCounted` directly at its slot when no
/// earlier deferred Phase 1 turn disturbed it. Returns `true` if handled purely,
/// or `false` if the caller must fall back to serial `visit_live_object`.
#[allow(clippy::too_many_arguments)]
pub(super) fn try_commit_pure_sleeper(
    entities: &mut EntityStore,
    bombs: &BombList,
    power_states: &PowerStates,
    unit_voice_visit_interest: &BTreeSet<u64>,
    idle_sleep: &mut IdleSleep,
    binary_frame: u32,
    radiation_changed: bool,
    phobos_rules: bool,
    building_placed: bool,
    stable_id: u64,
    slot: EntitySlot,
    expected_wake_at: u32,
    expected_note: u8,
    category: EntityCategory,
) -> bool {
    if bombs.has_bomb(stable_id) {
        entities.wake(stable_id);
        return false;
    }
    if !unit_voice_visit_interest.is_empty() && unit_voice_visit_interest.contains(&stable_id) {
        return false;
    }
    if (radiation_changed || building_placed) && category == EntityCategory::Infantry {
        return false;
    }
    if radiation_changed && phobos_rules && category == EntityCategory::Structure {
        return false;
    }
    let Some(actual_slot) = entities.resolve_slot(Some(slot), stable_id) else {
        return false;
    };
    if entities.sleeps_until_at(actual_slot) != Some((expected_wake_at, expected_note)) {
        return false;
    }
    if category == EntityCategory::Structure
        && power_note(power_states, binary_frame, entities.owner_at(actual_slot)) != expected_note
    {
        return false;
    }
    entities.count_mission_ai_visit_at_slot(actual_slot, stable_id);
    idle_sleep.counted += 1;
    true
}

/// A sleeping infantryman skips only his first visit. Wake him before
/// movement so an order arriving later this frame can still start. He can
/// rest again after movement if nothing changed.
pub(super) fn counted_infantry_candidate(
    entities: &mut EntityStore,
    binary_frame: u32,
    stable_id: u64,
    slot: EntitySlot,
) -> Option<MoveCandidate> {
    let slot = entities.wake_for_counted_infantry_at_slot(slot, stable_id, binary_frame)?;
    Some(MoveCandidate::new(stable_id, slot, false))
}

/// The owners that commit an actor's local writes. World effects run
/// through the ordinary visit when any dependency has changed.
pub(super) struct VisitCommit<'a> {
    pub(super) entities: &'a mut EntityStore,
    pub(super) bombs: &'a BombList,
    pub(super) unit_voice_visit_interest: &'a BTreeSet<u64>,
    pub(super) idle_sleep: &'a mut IdleSleep,
    pub(super) binary_frame: u32,
    pub(super) scenario_rng: &'a mut SimRng,
    pub(super) rules: &'a RuleSet,
    pub(super) interner: &'a StringInterner,
    pub(super) scan_batch: &'a mut Option<ScanBatch>,
}

impl FootVisit {
    pub(super) fn commit(
        self,
        stable_id: u64,
        commit: VisitCommit<'_>,
        invalidation: Phase1WorldInvalidation,
        env: Option<&Phase1EnvCheck<'_>>,
    ) -> Option<MoveCandidate> {
        let Self {
            slot,
            entered_quiet,
            advance_stage,
            recover_health,
            target_check_counted,
            plan_deps,
            watch_target_slot,
            due_handler,
            passive_scan,
            local_ticks,
            ..
        } = self;
        let VisitCommit {
            entities,
            bombs,
            unit_voice_visit_interest,
            idle_sleep,
            binary_frame,
            scenario_rng,
            rules,
            interner,
            scan_batch,
        } = commit;
        if bombs.has_bomb(stable_id) {
            entities.wake(stable_id);
            return None;
        }
        // Narrowed world invalidation: only fall back when a world change earlier
        // in this Phase 1 pass could actually alter what this Foot's plan read.
        if invalidation.affects(plan_deps)
            || (!unit_voice_visit_interest.is_empty()
                && unit_voice_visit_interest.contains(&stable_id))
        {
            return None;
        }
        if invalidation.radiation_changed {
            let Some(env) = env else {
                return None;
            };
            if !env.radiation.is_empty()
                && radiation_reaches_foot(
                    entities,
                    env.voxel_anims,
                    env.terrain_objects,
                    env.receiver_fixture,
                    env.resolved_terrain,
                    env.radiation,
                    binary_frame,
                    env.rules,
                    stable_id,
                )
            {
                return None;
            }
        }
        if invalidation.firestorm_active
            && let Some(env) = env
            && env.rules.ares()
            && ares_foot_firestorm_could_apply(
                env.occupancy,
                entities,
                env.interner,
                env.resolved_terrain,
                env.ares_firestorm,
                stable_id,
                env.rules,
            )
        {
            return None;
        }
        let actual_slot = entities.resolve_slot(Some(slot), stable_id)?;
        if local_ticks == 0 {
            if !entities.is_steady_at(actual_slot) {
                return None;
            }
        } else {
            let status = entities.status_at(actual_slot);
            if entities.written_this_pass_at(actual_slot)
                || !status.is_object_alive()
                || status.is_dying()
                || status.in_limbo()
            {
                return None;
            }
        }
        if let Some(target) = watch_target_slot
            && (!entities.slot_matches(target)
                || (plan_deps & DEP_TARGET_OWNER_ONLY == 0
                    && entities.written_this_pass_at(target)))
        {
            return None;
        }
        if let SteadyHandler::Cadence {
            mission:
                crate::sim::mission::MissionType::Attack | crate::sim::mission::MissionType::AreaGuard,
            nav,
            ..
        } = due_handler
            && (invalidation.building_entries_changed
                || invalidation.destroyed_structure
                || invalidation.bridge_state_changed
                || invalidation.zone_grid_changed
                || nav.is_some_and(|slot| {
                    !entities.slot_matches(slot) || entities.written_this_pass_at(slot)
                }))
        {
            return None;
        }
        if let Some(planned) = passive_scan {
            if invalidation.ownership_changed {
                return None;
            }
            if planned.met_idle_disguise
                && scan_batch.as_ref().is_some_and(ScanBatch::blink_started)
            {
                return None;
            }
            let live_scan = entities.passive_scan_at(actual_slot);
            let live_target = entities.attack_target_at(actual_slot).target();
            if !live_scan.timer().due(binary_frame)
                || live_target.is_some() != planned.requires_held_target
                || (planned.passively_acquired && !live_scan.acquired())
            {
                return None;
            }
        }
        if target_check_counted {
            idle_sleep.steady_target_checks += 1;
        }
        // Keep visual changes before the mission counter as in the full visit.
        if local_ticks != 0 {
            entities.focus_slot(actual_slot, stable_id);
            if local_ticks & LOCAL_TICK_FIRING_COUNTER != 0
                && let Some(counter) =
                    entities.unit_firing_counter_mut_if(stable_id, |counter| counter.counting())
            {
                crate::sim::animation::tick_unit_firing_counter(counter);
            }
            if local_ticks & LOCAL_TICK_ROCKING != 0 {
                let body_facing = entities.body_facing_at(actual_slot).current(binary_frame);
                if let Some(entity) = entities.get_mut_if(stable_id, crate::sim::rocking::updates)
                    && let Some(object) = interner.object_type(entity.type_ref(), rules)
                {
                    let needs_damage = crate::sim::rocking::update(
                        entity,
                        object,
                        rules.general.fallback_coefficient,
                        body_facing,
                    );
                    debug_assert!(
                        !needs_damage,
                        "planned local rocking tick for {stable_id} must not require self-damage"
                    );
                }
            }
            if local_ticks & LOCAL_TICK_VOXEL_RECOIL != 0
                && let Some(entity) = entities.get_mut_if(stable_id, GameEntity::voxel_recoil_moves)
            {
                entity.update_voxel_recoil();
            }
            if local_ticks & LOCAL_TICK_CHARGE != 0 {
                super::techno_ai::charge_turret_step(
                    interner,
                    binary_frame,
                    entities,
                    stable_id,
                    rules,
                );
            }
        }
        // The estimate's recover, then the counter and the stage clock — all in
        // dense SoA columns without loading the cold `GameEntity`.
        if recover_health
            && entities.recover_estimated_health(stable_id, Some(actual_slot), binary_frame)
        {
            idle_sleep.steady_recovers += 1;
        }
        entities.count_visit_and_tick_stage_at_slot(
            actual_slot,
            stable_id,
            advance_stage.then_some(binary_frame as i32),
        );
        let draws_rng =
            passive_scan.is_some() || matches!(due_handler, SteadyHandler::Cadence { .. });
        if draws_rng {
            enter_turn_stream(scenario_rng, true, stable_id);
        }
        let delay = match due_handler {
            SteadyHandler::None => None,
            SteadyHandler::FixedDelay { delay } => Some(delay),
            SteadyHandler::Cadence {
                mission: crate::sim::mission::MissionType::AreaGuard,
                close,
                ..
            } => Some(area_guard_rate_epilogue(rules, scenario_rng, close)),
            SteadyHandler::Cadence { mission, close, .. } => {
                let cadence = rate_epilogue(rules, mission, scenario_rng);
                Some(if close { cadence / 2 } else { cadence })
            }
        };
        if let Some(delay) = delay {
            entities.write_steady_dispatch_epilogue_at_slot(
                actual_slot,
                stable_id,
                binary_frame as i32,
                delay,
            );
            idle_sleep.steady_move_handlers += u64::from(local_ticks == 0);
        }
        if let Some(planned) = passive_scan {
            commit_planned_passive_scan(
                entities,
                scenario_rng,
                scan_batch,
                planned,
                actual_slot,
                binary_frame,
                stable_id,
            );
            idle_sleep.steady_scans += u64::from(local_ticks == 0);
        }
        if draws_rng {
            leave_turn_stream(scenario_rng, true, stable_id);
        }
        if local_ticks & LOCAL_TICK_FLASHING != 0 {
            entities.focus_slot(actual_slot, stable_id);
            if let Some(flashing) = entities.flashing_mut(stable_id) {
                flashing.tick();
            }
        }
        if local_ticks == 0 && delay.is_none() && passive_scan.is_none() {
            idle_sleep.steady += 1;
        }
        Some(MoveCandidate::new(stable_id, actual_slot, entered_quiet))
    }
}

#[cfg(test)]
pub(super) fn make_view<'a>(
    sim: &'a crate::sim::world::Simulation,
    rules: &'a RuleSet,
    dummy: &'a SharedCellDummy,
) -> ActorView<'a> {
    sim.actor_view(rules, dummy, None, true)
}

#[cfg(all(test, tests_sim_world_p_s))]
mod tests {
    use super::*;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};

    fn local_visit(slot: EntitySlot) -> FootVisit {
        FootVisit {
            slot,
            entered_quiet: false,
            newly_steady: false,
            advance_stage: false,
            recover_health: false,
            target_check_counted: false,
            gattling: false,
            due_handler: SteadyHandler::None,
            plan_deps: 0,
            watch_target_slot: None,
            passive_scan: None,
            local_ticks: 0,
        }
    }

    fn commit_visit(
        frame: u32,
        sim: &mut crate::sim::world::Simulation,
        rules: &RuleSet,
        id: u64,
        visit: FootVisit,
        invalidation: Phase1WorldInvalidation,
    ) -> Option<MoveCandidate> {
        visit.commit(
            id,
            VisitCommit {
                entities: &mut sim.substrate.entities,
                bombs: &sim.bombs,
                unit_voice_visit_interest: &sim.unit_voice_visit_interest,
                idle_sleep: &mut sim.idle_sleep,
                binary_frame: frame,
                scenario_rng: &mut sim.scenario_rng,
                rules,
                interner: &sim.interner,
                scan_batch: &mut sim.scan_batch,
            },
            invalidation,
            None,
        )
    }

    fn minimal_rules() -> RuleSet {
        RuleSet::from_ini(&clear_ground_ini(
            "[VehicleTypes]\n0=MTNK\n\
             [InfantryTypes]\n0=E1\n\
             [BuildingTypes]\n0=GAPOWR\n\
             [MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\nROT=5\nSpeedType=Track\n\
             MovementZone=Normal\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
             [E1]\nStrength=125\nArmor=none\nSpeed=4\nLocomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n\
             [GAPOWR]\nStrength=750\nPower=200\nHasStupidGuardMode=yes\n",
        ))
        .expect("parse rules")
    }

    #[test]
    fn non_entity_and_sleeping_structure_classify_cleanly() {
        let rules = minimal_rules();
        let mut sim = rival_arena(&rules, 0x11);
        sim.sleep_idle_objects(true);
        let bld = sim
            .spawn_object("GAPOWR", "Americans", 10, 10, 0, &rules)
            .expect("spawn power plant");
        let slot = sim.substrate.entities.get_in_hot_slot(bld).expect("slot").0;
        let owner = sim.substrate.entities.owner_at(slot);
        let note = power_note(&sim.power_states, sim.session.binary_frame(), owner);
        sim.substrate.entities.sleep_until(bld, 50, note);

        let dummy = crate::sim::world::sim_state_access::effective_shared_cell_dummy(
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
        );
        let view = make_view(&sim, &rules, &dummy);
        let plans = compute_pre_move_batch(&view, &[999_999, bld]);
        assert_eq!(plans[0], PreMovePlan::NonEntity);
        assert_eq!(
            plans[1],
            PreMovePlan::SleepCounted {
                slot,
                wake_at: 50,
                note,
                category: EntityCategory::Structure,
            }
        );

        let counted_before = sim.idle_sleep.counted;
        assert!(try_commit_pure_sleeper(
            &mut sim.substrate.entities,
            &sim.bombs,
            &sim.power_states,
            &sim.unit_voice_visit_interest,
            &mut sim.idle_sleep,
            sim.session.binary_frame(),
            false,
            false,
            false,
            bld,
            slot,
            50,
            note,
            EntityCategory::Structure,
        ));
        assert_eq!(sim.idle_sleep.counted, counted_before + 1);
        assert_eq!(sim.substrate.entities.mission_ai_counter(bld), Some(1));

        // Waking the sleeper invalidates a stale SleepCounted plan cleanly.
        sim.substrate.entities.wake(bld);
        assert!(!try_commit_pure_sleeper(
            &mut sim.substrate.entities,
            &sim.bombs,
            &sim.power_states,
            &sim.unit_voice_visit_interest,
            &mut sim.idle_sleep,
            sim.session.binary_frame(),
            false,
            false,
            false,
            bld,
            slot,
            50,
            note,
            EntityCategory::Structure,
        ));
    }

    #[test]
    fn steady_unit_plans_pure_foot_and_advances_visit_counter() {
        let rules = minimal_rules();
        let mut sim = rival_arena(&rules, 0x22);
        sim.session_mut_for_test()
            .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
        sim.sleep_idle_objects(true);
        let tank = sim
            .spawn_object("MTNK", "Americans", 12, 12, 0, &rules)
            .expect("spawn tank");
        // Advance frames until the tank naturally settles into steady state
        // with armed mission/scan timers and cleared entry latches.
        let mut settled = false;
        for _ in 0..8 {
            sim.advance_app_frame(
                &[],
                &rules,
                33,
                crate::sim::world::TickLane::Ordinary,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("frame advances");
            if sim.substrate.entities.is_steady(tank) {
                let dummy = crate::sim::world::sim_state_access::effective_shared_cell_dummy(
                    sim.map.resolved_terrain.as_ref(),
                    &sim.map.shared_cell_dummy,
                );
                let view = make_view(&sim, &rules, &dummy);
                if matches!(
                    compute_pre_move_batch(&view, &[tank])[0],
                    PreMovePlan::SteadyFoot(_)
                ) {
                    settled = true;
                    break;
                }
            }
        }
        assert!(settled, "tank should settle into a pure SteadyFoot frame");
        let frame = sim.session.binary_frame();
        let slot = sim
            .substrate
            .entities
            .get_in_hot_slot(tank)
            .expect("slot")
            .0;

        let dummy = crate::sim::world::sim_state_access::effective_shared_cell_dummy(
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
        );
        let view = make_view(&sim, &rules, &dummy);
        let plans = compute_pre_move_batch(&view, &[tank]);
        let PreMovePlan::SteadyFoot(visit) = plans[0] else {
            panic!("expected SteadyFoot, got {:?}", plans[0]);
        };
        assert_eq!(visit.slot, slot);
        assert!(!visit.newly_steady);
        assert!(!visit.gattling);
        assert_eq!(visit.due_handler, SteadyHandler::None);
        assert!(visit.passive_scan.is_none());
        assert_eq!(visit.local_ticks, 0);

        let before_visits = sim
            .substrate
            .entities
            .mission_ai_counter(tank)
            .expect("tank");
        let candidate = commit_visit(
            frame,
            &mut sim,
            &rules,
            tank,
            visit,
            Phase1WorldInvalidation::default(),
        )
        .expect("pure steady foot commits");
        assert_eq!(candidate.id, tank);
        let after_visits = sim
            .substrate
            .entities
            .mission_ai_counter(tank)
            .expect("tank");
        assert_eq!(after_visits, before_visits + 1);

        // Even if a pre-pass system (e.g. `team_ai`) wakes `tank` via `get_mut`,
        // parallel Phase 1 still rediscovers it via `steady_candidate` (`newly_steady = true`).
        let _ = sim.substrate.entities.get_mut(tank);
        assert!(!sim.substrate.entities.is_steady_at(slot));
        let plans_rediscovered = {
            let dummy = crate::sim::world::sim_state_access::effective_shared_cell_dummy(
                sim.map.resolved_terrain.as_ref(),
                &sim.map.shared_cell_dummy,
            );
            let view = make_view(&sim, &rules, &dummy);
            compute_pre_move_batch(&view, &[tank])
        };
        assert!(matches!(
            plans_rediscovered[0],
            PreMovePlan::SteadyFoot(FootVisit {slot: s, newly_steady: true, ..}) if s == slot
        ));
    }

    #[test]
    fn both_warp_writers_cancel_a_steady_turn_before_planning() {
        let rules = minimal_rules();
        for delayed in [false, true] {
            let mut sim = rival_arena(&rules, 0x33);
            sim.session_mut_for_test()
                .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
            sim.sleep_idle_objects(true);
            let tank = sim
                .spawn_object("MTNK", "Americans", 12, 12, 0, &rules)
                .unwrap();
            let entities = &mut sim.substrate.entities;
            entities.set_steady(tank);
            assert!(entities.is_steady(tank));
            if delayed {
                entities
                    .get_mut(tank)
                    .unwrap()
                    .seldom
                    .warp_in_extra_delay
                    .keep_until(2);
            } else {
                entities.status_mut(tank).unwrap().enter_warp_out();
            }
            assert!(!entities.is_steady(tank));
            let dummy = sim.effective_shared_cell_dummy();
            let view = make_view(&sim, &rules, &dummy);
            assert!(matches!(
                compute_pre_move_batch(&view, &[tank])[0],
                PreMovePlan::Deferred
            ));
        }
    }

    #[test]
    fn mutated_steady_unit_rejects_pure_commit_and_falls_back() {
        let rules = minimal_rules();
        let mut sim = rival_arena(&rules, 0x33);
        sim.sleep_idle_objects(true);
        let tank = sim
            .spawn_object("MTNK", "Americans", 12, 12, 0, &rules)
            .expect("spawn tank");
        sim.substrate.entities.set_steady(tank);
        let slot = sim
            .substrate
            .entities
            .get_in_hot_slot(tank)
            .expect("slot")
            .0;
        // Simulate an earlier deferred Phase 1 entity mutating (waking) `tank`.
        let _ = sim.substrate.entities.get_mut(tank);
        assert!(!sim.substrate.entities.is_steady_at(slot));
        assert!(
            commit_visit(
                sim.session.binary_frame(),
                &mut sim,
                &rules,
                tank,
                local_visit(slot),
                Phase1WorldInvalidation::default()
            )
            .is_none()
        );
    }

    #[test]
    fn sleeper_invalidates_on_radiation_or_building_placement_and_keeps_structure_sleep() {
        let rules = minimal_rules();
        let mut sim = rival_arena(&rules, 0x34);
        sim.sleep_idle_objects(true);
        let inf = sim
            .spawn_object("E1", "Americans", 10, 10, 0, &rules)
            .expect("spawn infantry");
        let bld = sim
            .spawn_object("GAPOWR", "Americans", 14, 14, 0, &rules)
            .expect("spawn building");
        let frame = sim.session.binary_frame();
        let wake_at = frame + 16;
        let power = crate::sim::world::idle_sleep::power_note(
            &sim.power_states,
            frame,
            sim.substrate.entities.owner_of(bld).expect("bld owner"),
        );
        sim.substrate.entities.sleep_until(inf, wake_at, 0);
        sim.substrate.entities.sleep_until(bld, wake_at, power);
        let inf_slot = sim.substrate.entities.get_in_hot_slot(inf).unwrap().0;
        let bld_slot = sim.substrate.entities.get_in_hot_slot(bld).unwrap().0;

        // Radiation generation change invalidates sleeping Infantry.
        assert!(!try_commit_pure_sleeper(
            &mut sim.substrate.entities,
            &sim.bombs,
            &sim.power_states,
            &sim.unit_voice_visit_interest,
            &mut sim.idle_sleep,
            frame,
            true,
            false,
            false,
            inf,
            inf_slot,
            wake_at,
            0,
            EntityCategory::Infantry,
        ));
        // CanHideThings=no building placement invalidates sleeping Infantry.
        assert!(!try_commit_pure_sleeper(
            &mut sim.substrate.entities,
            &sim.bombs,
            &sim.power_states,
            &sim.unit_voice_visit_interest,
            &mut sim.idle_sleep,
            frame,
            false,
            false,
            true,
            inf,
            inf_slot,
            wake_at,
            0,
            EntityCategory::Infantry,
        ));
        // Neither disturbs a sleeping Structure whose power_note matches (non-Phobos).
        assert!(try_commit_pure_sleeper(
            &mut sim.substrate.entities,
            &sim.bombs,
            &sim.power_states,
            &sim.unit_voice_visit_interest,
            &mut sim.idle_sleep,
            frame,
            true,
            false,
            true,
            bld,
            bld_slot,
            wake_at,
            power,
            EntityCategory::Structure,
        ));
        assert_eq!(sim.substrate.entities.mission_ai_counter(bld), Some(1));
    }

    #[test]
    fn radiation_generation_bumps_even_with_existing_site_and_owner_changes_bump_on_transfer() {
        let rules = minimal_rules();
        let mut sim = rival_arena(&rules, 0x35);
        let det1 = crate::sim::radiation::RadDetonation {
            rx: 5,
            ry: 5,
            rad_level: 100,
            spread: 2,
            rad_type: None,
            firing_house: None,
            invoker: None,
        };
        let det2 = crate::sim::radiation::RadDetonation {
            rx: 12,
            ry: 12,
            ..det1.clone()
        };
        let mut light_deltas = Vec::new();
        sim.radiation.apply_detonation(
            det1,
            sim.session.binary_frame(),
            "TEMPERATE",
            &rules,
            sim.map.resolved_terrain.as_ref(),
            &mut light_deltas,
        );
        sim.lighting_sources.apply_radiation_deltas(light_deltas);
        let gen_after_first = sim.radiation.generation();
        assert!(!sim.radiation.is_empty());
        let mut light_deltas = Vec::new();
        sim.radiation.apply_detonation(
            det2,
            sim.session.binary_frame(),
            "TEMPERATE",
            &rules,
            sim.map.resolved_terrain.as_ref(),
            &mut light_deltas,
        );
        sim.lighting_sources.apply_radiation_deltas(light_deltas);
        assert_ne!(
            sim.radiation.generation(),
            gen_after_first,
            "second detonation must bump generation even when radiation was already non-empty"
        );

        let tank = sim
            .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
            .expect("spawn tank");
        let owner_gen_before = sim.substrate.entities.owner_changes();
        let russians = sim.interner.intern("Russians");
        sim.substrate.entities.change_owner(tank, russians);
        assert_ne!(
            sim.substrate.entities.owner_changes(),
            owner_gen_before,
            "change_owner must bump owner_changes counter"
        );
    }

    #[test]
    fn logic_remove_and_reappend_is_filtered_by_initial_append_watermark() {
        let mut logic = crate::sim::world::LogicVector::new();
        logic
            .try_push_for_test(10, crate::sim::world::ObjectKind::Entity)
            .unwrap();
        logic
            .try_push_for_test(20, crate::sim::world::ObjectKind::Entity)
            .unwrap();
        let initial_mark = logic.append_watermark();
        let removals_before = logic.removals();

        assert_eq!(logic.first_append_number(20), Some(1));
        assert!(logic.first_append_number(20).unwrap() < initial_mark);

        assert!(logic.remove_first(20));
        logic
            .try_push_for_test(20, crate::sim::world::ObjectKind::Entity)
            .unwrap();
        assert_ne!(logic.removals(), removals_before);
        // Re-appended id has append_number >= initial_mark, so Phase 1-3 skips
        // the stale pre-pass slot and Phase 4 visits the tail slot exactly once.
        assert!(
            !logic
                .first_append_number(20)
                .is_some_and(|n| n < initial_mark)
        );
        let mut mark = initial_mark;
        let mut cursor = 0;
        assert_eq!(
            logic.next_appended_entry_at(&mut mark, &mut cursor),
            Some((20, initial_mark))
        );
        assert_eq!(logic.next_appended_entry_at(&mut mark, &mut cursor), None);
    }

    #[test]
    fn parallel_phase1_runs_ordinary_units_under_ares_and_defers_only_affected_single_object() {
        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[General]\nAres=yes\n\
             [VehicleTypes]\n0=MTNK\n1=LTNK\n\
             [MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\nROT=5\n\
             SpeedType=Track\nMovementZone=Normal\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
             [LTNK]\nStrength=300\nArmor=heavy\nSpeed=6\nROT=5\nAlphaImage=ALPHALGT\n\
             SpeedType=Track\nMovementZone=Normal\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n",
        ))
        .expect("parse ares rules");
        assert!(rules.ares());
        let mut sim = rival_arena(&rules, 0x36);
        sim.session_mut_for_test()
            .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
        sim.sleep_idle_objects(true);
        let plain = sim
            .spawn_object("MTNK", "Americans", 12, 12, 0, &rules)
            .expect("spawn plain tank");
        let alpha = sim
            .spawn_object("LTNK", "Americans", 14, 12, 0, &rules)
            .expect("spawn alpha tank");
        for _ in 0..8 {
            sim.advance_app_frame(
                &[],
                &rules,
                33,
                crate::sim::world::TickLane::Ordinary,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("frame advances");
            if sim.substrate.entities.is_steady(plain) {
                break;
            }
        }
        assert!(
            sim.substrate.entities.is_steady(plain),
            "ordinary Ares unit must become steady in parallel Phase 1"
        );
        assert!(
            !sim.substrate.entities.is_steady(alpha),
            "AlphaImage Ares unit must defer individually rather than becoming steady"
        );
        let dummy = crate::sim::world::sim_state_access::effective_shared_cell_dummy(
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
        );
        let view = make_view(&sim, &rules, &dummy);
        let plans = compute_pre_move_batch(&view, &[plain, alpha]);
        assert!(
            matches!(plans[0], PreMovePlan::SteadyFoot(_)),
            "ordinary unit under Ares=yes must run in parallel Phase 1, got {:?}",
            plans[0]
        );
        assert!(
            matches!(plans[1], PreMovePlan::Deferred),
            "AlphaImage unit under Ares=yes must defer individually, got {:?}",
            plans[1]
        );
    }

    #[test]
    fn bombed_steady_unit_wakes_on_attach_and_commit_fallback() {
        let rules = minimal_rules();
        let mut sim = rival_arena(&rules, 0x37);
        sim.sleep_idle_objects(true);
        let planter = sim
            .spawn_object("E1", "Russians", 10, 10, 0, &rules)
            .expect("spawn planter");
        let target = sim
            .spawn_object("MTNK", "Americans", 12, 10, 0, &rules)
            .expect("spawn target");
        let slot = sim
            .substrate
            .entities
            .get_in_hot_slot(target)
            .expect("slot")
            .0;

        // 1. `bomb_attach` wakes a steady carrier immediately.
        sim.substrate.entities.set_steady(target);
        assert!(sim.substrate.entities.is_steady_at(slot));
        crate::sim::bomb::bomb_attach(
            &mut sim.substrate,
            &sim.interner,
            &sim.houses,
            &sim.house_alliances,
            &mut sim.sound_events,
            sim.map.resolved_terrain.as_ref(),
            &mut sim.bombs,
            sim.session.binary_frame(),
            planter,
            Some(target),
            None,
            &rules,
        );
        assert!(sim.bombs.has_bomb(target));
        assert!(
            !sim.substrate.entities.is_steady_at(slot),
            "bomb_attach must wake steady carrier so bomb_fuse_step is not skipped"
        );

        // 2. Defense-in-depth: even if `STEADY` was set while a bomb is present,
        // `a planned visit` wakes the slot and returns `None`.
        sim.substrate.entities.set_steady(target);
        assert!(sim.substrate.entities.is_steady_at(slot));
        assert!(
            commit_visit(
                sim.session.binary_frame(),
                &mut sim,
                &rules,
                target,
                local_visit(slot),
                Phase1WorldInvalidation::default()
            )
            .is_none()
        );
        assert!(
            !sim.substrate.entities.is_steady_at(slot),
            "a planned visit must wake bombed unit before serial fallback"
        );

        // 3. A bomb forces a full visit. The batch refuses
        // `SleepCounted`, `try_commit_pure_sleeper` refuses and wakes both
        // infantry and structure sleepers, and `visit_sleeper` wakes bombed
        // carriers even if marks were manually set.
        let unbombed = sim
            .spawn_object("MTNK", "Americans", 18, 10, 0, &rules)
            .expect("spawn unbombed control");
        let unbombed_slot = sim
            .substrate
            .entities
            .get_in_hot_slot(unbombed)
            .expect("unbombed slot")
            .0;
        sim.substrate.entities.set_steady(unbombed);
        let unbombed_entity = sim.substrate.entities.get(unbombed).expect("unbombed");
        assert!(
            steady_visit(
                &make_view(&sim, &rules, &sim.effective_shared_cell_dummy()),
                unbombed_slot,
                unbombed_entity,
                false,
                true,
                true
            )
            .is_some(),
            "the unbombed control should stay steady"
        );
        sim.substrate.entities.set_steady(target);
        let entity = sim.substrate.entities.get(target).expect("target");
        assert!(
            steady_visit(
                &make_view(&sim, &rules, &sim.effective_shared_cell_dummy()),
                slot,
                entity,
                false,
                true,
                true
            )
            .is_none(),
            "steady_visit must not skip a bombed carrier"
        );
        sim.sleep_idle_objects(true);
        let sleeper = sim
            .spawn_object("E1", "Americans", 14, 10, 0, &rules)
            .expect("spawn sleeper");
        let clean_sleeper = sim
            .spawn_object("E1", "Americans", 16, 10, 0, &rules)
            .expect("spawn clean sleeper");
        let bld_sleeper = sim
            .spawn_object("GAPOWR", "Americans", 22, 10, 0, &rules)
            .expect("spawn building sleeper");
        for carrier in [sleeper, bld_sleeper] {
            crate::sim::bomb::bomb_attach(
                &mut sim.substrate,
                &sim.interner,
                &sim.houses,
                &sim.house_alliances,
                &mut sim.sound_events,
                sim.map.resolved_terrain.as_ref(),
                &mut sim.bombs,
                sim.session.binary_frame(),
                planter,
                Some(carrier),
                None,
                &rules,
            );
        }
        let wake_at = sim.session.binary_frame().wrapping_add(30);
        let bld_note = power_note(
            &sim.power_states,
            sim.session.binary_frame(),
            sim.substrate.entities.owner_of(bld_sleeper).unwrap(),
        );
        sim.substrate.entities.sleep_until(sleeper, wake_at, 0);
        sim.substrate
            .entities
            .sleep_until(clean_sleeper, wake_at, 0);
        sim.substrate
            .entities
            .sleep_until(bld_sleeper, wake_at, bld_note);
        let dummy = SharedCellDummy::default();
        let pre_plans = compute_pre_move_batch(
            &make_view(&sim, &rules, &dummy),
            &[sleeper, clean_sleeper, bld_sleeper],
        );
        assert_eq!(
            pre_plans[0],
            PreMovePlan::Deferred,
            "compute_pre_move_one must not sleep-count a bombed infantry sleeper"
        );
        assert!(
            matches!(pre_plans[1], PreMovePlan::SleepCounted { .. }),
            "unbombed sleeper sibling must still be sleep-counted"
        );
        assert_eq!(
            pre_plans[2],
            PreMovePlan::Deferred,
            "compute_pre_move_one must not sleep-count a bombed structure sleeper"
        );
        let bld_slot = sim
            .substrate
            .entities
            .get_in_hot_slot(bld_sleeper)
            .expect("bld slot")
            .0;
        assert!(
            !try_commit_pure_sleeper(
                &mut sim.substrate.entities,
                &sim.bombs,
                &sim.power_states,
                &sim.unit_voice_visit_interest,
                &mut sim.idle_sleep,
                sim.session.binary_frame(),
                false,
                false,
                false,
                bld_sleeper,
                bld_slot,
                wake_at,
                bld_note,
                EntityCategory::Structure,
            ),
            "try_commit_pure_sleeper must reject a bombed structure sleeper"
        );
        assert!(
            sim.substrate.entities.sleeps_until(bld_sleeper).is_none(),
            "try_commit_pure_sleeper must wake a bombed carrier"
        );
        let mut effects = crate::sim::world::FrameEffects::empty();
        assert!(matches!(
            sim.visit_sleeper(sleeper, &rules, &mut effects),
            crate::sim::world::idle_sleep::SleepVisit::Awake
        ));
        assert!(
            sim.substrate.entities.sleeps_until(sleeper).is_none(),
            "visit_sleeper must wake a bombed carrier"
        );
    }

    #[test]
    fn local_selection_does_not_wake_entities() {
        let rules = minimal_rules();
        let mut sim = rival_arena(&rules, 0x39);
        sim.session
            .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Wol);
        let owner = sim.interner.get("Americans").unwrap();
        sim.session.set_current_house_for_test(Some(owner));
        sim.sleep_idle_objects(true);
        let selected_id = sim
            .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
            .expect("spawn selected");
        let steady_ally = sim
            .spawn_object("MTNK", "Americans", 12, 10, 0, &rules)
            .expect("spawn steady ally");
        let sleeping_enemy = sim
            .spawn_object("E1", "Russians", 14, 10, 0, &rules)
            .expect("spawn sleeping enemy");

        sim.substrate.entities.set_steady(selected_id);
        sim.substrate.entities.set_quiet(selected_id);
        sim.substrate.entities.set_steady(steady_ally);
        sim.substrate.entities.set_quiet(steady_ally);
        let wake_at = sim.session.binary_frame().wrapping_add(30);
        sim.substrate
            .entities
            .sleep_until(sleeping_enemy, wake_at, 0);

        let selected_slot = sim
            .substrate
            .entities
            .get_in_hot_slot(selected_id)
            .expect("selected slot")
            .0;
        let ally_slot = sim
            .substrate
            .entities
            .get_in_hot_slot(steady_ally)
            .expect("ally slot")
            .0;

        // Drain touch logs and snapshot hand_outs before any client-local UI ops.
        let _ = sim.substrate.entities.take_blocker_sources(false);
        let _ = sim.substrate.entities.take_expiry_touches_for_test();
        let hand_outs_before = sim.substrate.entities.hand_outs();

        // Selecting a steady+quiet unit via Command::Select must not wake it,
        // disturb resting neighbors, or record any touch-log hand-outs.
        assert!(sim.apply_command(
            "Americans",
            &crate::sim::command::Command::Select {
                entity_ids: vec![selected_id],
                additive: false,
            },
            Some(&rules),
        ));
        assert!(
            sim.substrate
                .entities
                .hot_of(selected_id)
                .expect("selected")
                .is_selected()
        );
        assert!(sim.substrate.entities.is_steady_at(selected_slot));
        assert!(sim.substrate.entities.is_quiet_at(selected_slot));
        assert!(sim.substrate.entities.is_steady_at(ally_slot));
        assert!(sim.substrate.entities.is_quiet_at(ally_slot));
        assert_eq!(
            sim.substrate.entities.sleeps_until(sleeping_enemy),
            Some((wake_at, 0))
        );

        // Assigning a lockstep control group (Ctrl+1) must also preserve all
        // resting marks and touch logs.
        assert!(sim.apply_command(
            "Americans",
            &crate::sim::command::Command::AssignControlGroup {
                group: 1,
                entity_ids: vec![selected_id],
            },
            Some(&rules),
        ));
        assert_eq!(
            sim.substrate
                .entities
                .get(selected_id)
                .expect("selected")
                .control_group(),
            1
        );
        assert!(sim.substrate.entities.is_steady_at(selected_slot));
        assert!(sim.substrate.entities.is_quiet_at(selected_slot));

        // Direct `object_deselect` emits FollowReleased only when selected and
        // preserves all resting marks.
        sim.lifecycle_outputs.clear_for_test();
        crate::sim::world::world_commands::object_deselect(
            &mut sim.substrate.entities,
            &mut sim.lifecycle_outputs,
            selected_id,
        );
        assert_eq!(
            sim.lifecycle_outputs.as_slice(),
            &[crate::sim::world::LifecycleOutput::FollowReleased {
                stable_id: selected_id
            }]
        );
        sim.lifecycle_outputs.clear_for_test();
        crate::sim::world::world_commands::object_deselect(
            &mut sim.substrate.entities,
            &mut sim.lifecycle_outputs,
            selected_id,
        );
        assert!(sim.lifecycle_outputs.is_empty());

        // Re-select and deselect via an empty Command::Select snapshot.
        assert!(sim.apply_command(
            "Americans",
            &crate::sim::command::Command::Select {
                entity_ids: vec![selected_id],
                additive: false,
            },
            Some(&rules),
        ));
        assert!(sim.apply_command(
            "Americans",
            &crate::sim::command::Command::Select {
                entity_ids: vec![],
                additive: false,
            },
            Some(&rules),
        ));
        // Live input changes use the same local bit writes as snapshots.
        use crate::sim::command::{Command, SelectionMutation};
        for mutation in [
            SelectionMutation {
                select: vec![selected_id, steady_ally],
                ..Default::default()
            },
            SelectionMutation {
                deselect: vec![steady_ally],
                ..Default::default()
            },
            SelectionMutation {
                clear: true,
                ..Default::default()
            },
        ] {
            assert!(sim.apply_command(
                "Americans",
                &Command::SelectGesture {
                    mutation,
                    planning: false
                },
                Some(&rules),
            ));
        }
        assert!(!sim.substrate.entities.is_selected(steady_ally));
        assert!(
            !sim.substrate
                .entities
                .hot_of(selected_id)
                .expect("selected")
                .is_selected()
        );
        assert!(sim.substrate.entities.is_steady_at(selected_slot));
        assert!(sim.substrate.entities.is_quiet_at(selected_slot));
        assert!(sim.substrate.entities.is_steady_at(ally_slot));
        assert!(sim.substrate.entities.is_quiet_at(ally_slot));
        assert_eq!(
            sim.substrate.entities.sleeps_until(sleeping_enemy),
            Some((wake_at, 0))
        );
        assert_eq!(
            sim.substrate.entities.hand_outs(),
            hand_outs_before,
            "client-local selection and lockstep control groups must not record entity hand-outs"
        );
        assert!(matches!(
            sim.substrate
                .entities
                .take_blocker_sources(false),
            crate::sim::touch_log::Touched::Ids(ref list) if list.is_empty()
        ));
        assert!(matches!(
            sim.substrate
                .entities
                .take_expiry_touches_for_test(),
            crate::sim::touch_log::Touched::Ids(ref list) if list.is_empty()
        ));
    }

    #[test]
    fn narrowed_world_invalidation_keeps_unaffected_steady_foot_pure() {
        let rules = minimal_rules();
        let mut sim = rival_arena(&rules, 0x38);
        sim.sleep_idle_objects(true);
        let tank = sim
            .spawn_object("MTNK", "Americans", 12, 12, 0, &rules)
            .expect("spawn tank");
        sim.substrate.entities.set_steady(tank);
        let slot = sim
            .substrate
            .entities
            .get_in_hot_slot(tank)
            .expect("slot")
            .0;

        // Ownership, bridge, and house-heal building changes do NOT invalidate
        // a full-health targetless ground unit (`plan_deps == 0`).
        let inv = Phase1WorldInvalidation {
            radiation_changed: false,
            ownership_changed: true,
            bridge_state_changed: true,
            building_entries_changed: true,
            destroyed_structure: true,
            zone_grid_changed: true,
            house_heal_due: true,
            firestorm_active: false,
        };
        let committed = commit_visit(
            sim.session.binary_frame(),
            &mut sim,
            &rules,
            tank,
            local_visit(slot),
            inv,
        );
        assert!(
            committed.is_some(),
            "unrelated world changes must not invalidate a targetless full-health ground SteadyFoot"
        );
        // Conversely, `DEP_HAS_TARGET` DOES invalidate on `ownership_changed`.
        let rejected = commit_visit(
            sim.session.binary_frame(),
            &mut sim,
            &rules,
            tank,
            FootVisit {
                plan_deps: DEP_HAS_TARGET,
                ..local_visit(slot)
            },
            Phase1WorldInvalidation {
                ownership_changed: true,
                ..Phase1WorldInvalidation::default()
            },
        );
        assert!(
            rejected.is_none(),
            "DEP_HAS_TARGET must fall back when ownership changed"
        );
        // `DEP_HAS_QUEUED` falls back on building/structure changes (weapons-factory hold).
        assert!(
            commit_visit(
                sim.session.binary_frame(),
                &mut sim,
                &rules,
                tank,
                FootVisit {
                    plan_deps: DEP_HAS_QUEUED,
                    ..local_visit(slot)
                },
                Phase1WorldInvalidation {
                    destroyed_structure: true,
                    ..Phase1WorldInvalidation::default()
                }
            )
            .is_none(),
            "DEP_HAS_QUEUED must fall back when a structure is destroyed"
        );
        // `DEP_HAS_TARGET` falls back when `zone_grid_changed` or when the watched target
        // was written earlier in Phase 1 (even on non-dispatch frames).
        assert!(
            commit_visit(
                sim.session.binary_frame(),
                &mut sim,
                &rules,
                tank,
                FootVisit {
                    plan_deps: DEP_HAS_TARGET,
                    ..local_visit(slot)
                },
                Phase1WorldInvalidation {
                    zone_grid_changed: true,
                    ..Phase1WorldInvalidation::default()
                }
            )
            .is_none(),
            "DEP_HAS_TARGET must fall back when zone_grid changed"
        );
        let foe = sim
            .spawn_object("MTNK", "Russians", 14, 12, 0, &rules)
            .expect("spawn foe");
        let nav_ent = sim
            .spawn_object("MTNK", "Americans", 16, 12, 0, &rules)
            .expect("spawn nav entity");
        let foe_slot = sim.substrate.entities.slot_of(foe);
        sim.substrate.entities.begin_pass();
        let _ = sim.substrate.entities.get_mut(foe);
        assert!(
            commit_visit(
                sim.session.binary_frame(),
                &mut sim,
                &rules,
                tank,
                FootVisit {
                    plan_deps: DEP_HAS_TARGET,
                    watch_target_slot: foe_slot,
                    ..local_visit(slot)
                },
                Phase1WorldInvalidation::default()
            )
            .is_none(),
            "the watched target mutated earlier in Phase 1 must fall back even with SteadyHandler::None"
        );
        // A non-dispatch turn that only checked the target's owner can
        // tolerate an unrelated write. It must still reject a capture or
        // the disappearance of that target.
        let removed = sim
            .spawn_object("MTNK", "Russians", 17, 12, 0, &rules)
            .unwrap();
        let stale = sim.substrate.entities.slot_of(removed);
        sim.substrate.entities.remove(removed).unwrap();
        let mut try_owner_only = |target_slot, ownership_changed| {
            commit_visit(
                sim.session.binary_frame(),
                &mut sim,
                &rules,
                tank,
                FootVisit {
                    plan_deps: DEP_HAS_TARGET | DEP_TARGET_OWNER_ONLY,
                    watch_target_slot: target_slot,
                    ..local_visit(slot)
                },
                Phase1WorldInvalidation {
                    ownership_changed,
                    ..Phase1WorldInvalidation::default()
                },
            )
        };
        assert!(try_owner_only(foe_slot, true).is_none());
        assert!(try_owner_only(stale, false).is_none());
        assert!(try_owner_only(foe_slot, false).is_some());
        // `SteadyHandler::Cadence` reads a distinct navigation object and must notice a write to it.
        sim.substrate.entities.begin_pass();
        let nav = sim.substrate.entities.slot_of(nav_ent);
        let _ = sim.substrate.entities.get_mut(nav_ent);
        assert!(
            commit_visit(
                sim.session.binary_frame(),
                &mut sim,
                &rules,
                tank,
                FootVisit {
                    plan_deps: DEP_HAS_TARGET,
                    watch_target_slot: foe_slot,
                    due_handler: SteadyHandler::Cadence {
                        mission: crate::sim::mission::MissionType::Attack,
                        close: false,
                        nav,
                    },
                    ..local_visit(slot)
                },
                Phase1WorldInvalidation::default()
            )
            .is_none(),
            "navigation object mutated earlier in Phase 1 must fall back"
        );
    }

    #[test]
    fn steady_guard_due_handler_commits_rearm_and_cadence_matching_serial() {
        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[Guard]\nRate=.010\n\
             [Attack]\nRate=.010\n\
             [Warheads]\n0=AP\n\
             [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [Projectiles]\n0=Cannon\n\
             [Cannon]\nSpeed=40\n\
             [Weapons]\n0=105mm\n\
             [105mm]\nDamage=1\nROF=60\nRange=8\nProjectile=Cannon\nWarhead=AP\nSpeed=40\n\
             [BuildingTypes]\n0=GAPOWR\n\
             [GAPOWR]\nStrength=750\nPower=200\nHasStupidGuardMode=yes\n\
             [VehicleTypes]\n0=MTNK\n\
             [MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\nROT=5\nTurret=yes\nPrimary=105mm\n\
             SpeedType=Track\nMovementZone=Normal\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n",
        ))
        .expect("parse guard/attack rules");
        let mut sim_par = rival_arena(&rules, 0x39);
        let mut sim_ser = rival_arena(&rules, 0x39);
        for sim in [&mut sim_par, &mut sim_ser] {
            sim.session_mut_for_test()
                .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
            sim.sleep_idle_objects(true);
            sim.separate_turn_streams(true);
            // Houses without buildings lose on the first skirmish frame.
            sim.spawn_object("GAPOWR", "Americans", 4, 4, 0, &rules)
                .expect("spawn americans power");
            sim.spawn_object("GAPOWR", "Russians", 20, 20, 0, &rules)
                .expect("spawn russians power");
        }
        let guard_par = sim_par
            .spawn_object("MTNK", "Americans", 8, 8, 0, &rules)
            .expect("spawn guard tank");
        let guard_ser = sim_ser
            .spawn_object("MTNK", "Americans", 8, 8, 0, &rules)
            .expect("spawn guard tank");
        let atk_par = sim_par
            .spawn_object("MTNK", "Americans", 12, 12, 0, &rules)
            .expect("spawn attack tank");
        let atk_ser = sim_ser
            .spawn_object("MTNK", "Americans", 12, 12, 0, &rules)
            .expect("spawn attack tank");
        let foe_par = sim_par
            .spawn_object("MTNK", "Russians", 14, 12, 0, &rules)
            .expect("spawn foe tank");
        let foe_ser = sim_ser
            .spawn_object("MTNK", "Russians", 14, 12, 0, &rules)
            .expect("spawn foe tank");
        assert_eq!((guard_par, atk_par, foe_par), (guard_ser, atk_ser, foe_ser));
        for (sim, atk, foe) in [
            (&mut sim_par, atk_par, foe_par),
            (&mut sim_ser, atk_ser, foe_ser),
        ] {
            sim.assign_target_represented(
                atk,
                Some(crate::sim::combat::TargetKind::Entity(foe)),
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("assign attack target");
            sim.substrate
                .entities
                .mission_mut_for_test(atk)
                .unwrap()
                .set_current_for_test(
                    MissionId::from_known(crate::sim::mission::MissionType::Attack),
                    0,
                );
        }

        // Run parallel vs serial-handler over 120 frames so both Guard and
        // Attack dispatches come due repeatedly; verify identical per-frame hashes.
        for _ in 0..120 {
            sim_par
                .advance_app_frame(
                    &[],
                    &rules,
                    33,
                    crate::sim::world::TickLane::Ordinary,
                    &mut crate::sim::world::FrameEffects::default(),
                )
                .expect("par frame");
            serial_move_handler_for_test(true);
            let res = sim_ser.advance_app_frame(
                &[],
                &rules,
                33,
                crate::sim::world::TickLane::Ordinary,
                &mut crate::sim::world::FrameEffects::default(),
            );
            serial_move_handler_for_test(false);
            res.expect("ser frame");
            assert_eq!(sim_par.state_hash(), sim_ser.state_hash());
        }
        assert!(
            sim_par.steady_move_handlers() > 0,
            "pure steady Guard/Attack handlers must commit during skirmish frames"
        );
    }

    #[test]
    fn phobos_shield_autodeath_and_ares_firestorm_wall_stay_awake_under_idle_sleep() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[General]\nAres=yes\n\
             [Guard]\nRate=.010\n\
             [ShieldTypes]\n0=TestShield\n\
             [TestShield]\nStrength=100\nInitialStrength=50\nArmor=none\nSelfHealing=10\nSelfHealing.Rate=0.01\n\
             [BuildingTypes]\n0=GAPOWR\n1=SHLD\n2=ADTH\n3=FWALL\n\
             [GAPOWR]\nStrength=750\nPower=200\nHasStupidGuardMode=yes\n\
             [SHLD]\nStrength=400\nHasStupidGuardMode=yes\nShieldType=TestShield\n\
             [ADTH]\nStrength=400\nHasStupidGuardMode=yes\nAutoDeath.Behavior=kill\nAutoDeath.AfterDelay=5\n\
             [FWALL]\nStrength=100\nFoundation=1x1\nHasStupidGuardMode=yes\nFirestorm.Wall=yes\n",
        ))
        .expect("parse phobos/ares sleep rules");
        assert!(rules.ares());
        assert!(
            rules
                .object("FWALL")
                .is_some_and(|o| o.building_type_ext().firestorm_wall)
        );

        let mut sim_sleep = rival_arena(&rules, 0x41);
        let mut sim_awake = rival_arena(&rules, 0x41);
        sim_sleep.sleep_idle_objects(true);
        sim_awake.sleep_idle_objects(false);

        let mut ids_sleep = (0u64, 0u64, 0u64);
        let mut ids_awake = (0u64, 0u64, 0u64);
        for (sim, out) in [
            (&mut sim_sleep, &mut ids_sleep),
            (&mut sim_awake, &mut ids_awake),
        ] {
            sim.session_mut_for_test()
                .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
            sim.spawn_object("GAPOWR", "Americans", 4, 4, 0, &rules)
                .expect("americans power");
            sim.spawn_object("GAPOWR", "Russians", 20, 20, 0, &rules)
                .expect("russians power");
            let shld = sim
                .spawn_object("SHLD", "Americans", 8, 8, 0, &rules)
                .expect("spawn shielded");
            let adth = sim
                .spawn_object("ADTH", "Americans", 12, 8, 0, &rules)
                .expect("spawn autodeath");
            let fwall = sim
                .spawn_object("FWALL", "Americans", 16, 8, 0, &rules)
                .expect("spawn firestorm wall");
            let americans = sim.interner.intern("Americans");
            sim.ares_set_firestorm_state(
                americans,
                true,
                &rules,
                None,
                &mut crate::sim::world::FrameEffects::default(),
            );
            *out = (shld, adth, fwall);
        }
        assert_eq!(ids_sleep, ids_awake);
        let (shld, adth, fwall) = ids_sleep;

        // Run 20 frames: AutoDeath must die identically, Shield must heal
        // identically, and active Firestorm wall must never sleep (preserving
        // flicker RNG draws).
        for _ in 0..20 {
            for sim in [&mut sim_sleep, &mut sim_awake] {
                sim.advance_app_frame(
                    &[],
                    &rules,
                    33,
                    crate::sim::world::TickLane::Ordinary,
                    &mut crate::sim::world::FrameEffects::default(),
                )
                .expect("frame advances");
            }
            assert_eq!(sim_sleep.state_hash(), sim_awake.state_hash());
            assert!(
                sim_sleep
                    .substrate
                    .entities
                    .get_in_hot_slot(fwall)
                    .is_some_and(|(slot, _)| sim_sleep
                        .substrate
                        .entities
                        .sleeps_until_at(slot)
                        .is_none()),
                "Ares Firestorm.Wall building must not sleep"
            );
            assert!(
                sim_sleep
                    .substrate
                    .entities
                    .get_in_hot_slot(shld)
                    .is_some_and(|(slot, _)| sim_sleep
                        .substrate
                        .entities
                        .sleeps_until_at(slot)
                        .is_none()),
                "Phobos shielded building must not sleep"
            );
        }
        assert!(
            sim_sleep.substrate.entities.get(adth).is_none(),
            "AutoDeath building must die on schedule even with idle sleep on"
        );
    }

    #[test]
    fn zone_hierarchy_generation_advances_across_full_dynamic_navigation_rebuild() {
        let rules = minimal_rules();
        let mut sim = rival_arena(&rules, 0x42);
        let gen_before = sim
            .map
            .zone_grid
            .as_ref()
            .expect("initial zone grid")
            .hierarchy_generation();
        // Exercise `NavigationCaches::rebuild_zones_full`'s non-user-load branch
        // directly (the same path used mid-pass on ice/overlay/firestorm changes).
        assert!(
            crate::sim::world::sim_navigation_rebuild::rebuild_dynamic_navigation_full(
                sim.playfield_bounds(),
                &sim.substrate.entities,
                &sim.interner,
                &mut sim.map.zone_grid,
                &mut sim.map.path_grid,
                &mut sim.map.structure_navigation_cells,
                sim.map.resolved_terrain.as_ref(),
                sim.map.bridge_state.as_ref(),
                sim.map.overlay_grid.as_ref(),
                &rules,
            )
        );
        let gen_after = sim
            .map
            .zone_grid
            .as_ref()
            .expect("rebuilt zone grid")
            .hierarchy_generation();
        assert_eq!(
            gen_after.0,
            gen_before.0 + 1,
            "rebuild_zones_full must advance ZoneGrid::hierarchy_replaces so ApproachThreatMemoCache never serves stale memos"
        );
    }

    #[test]
    fn deferred_full_ai_for_due_steady_handler_matches_sleep_check_twin() {
        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[Area Guard]\nRate=0.01\n\
             [VehicleTypes]\n0=MTNK\n\
             [MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\nROT=5\nSpeedType=Track\n\
             MovementZone=Normal\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n",
        ))
        .expect("parse rules");
        let mut sim = rival_arena(&rules, 0x55);
        sim.session_mut_for_test()
            .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
        sim.session.game_options_mut_for_test().short_game = false;
        sim.sleep_idle_objects(true);
        sim.separate_turn_streams(true);
        let unit = sim
            .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
            .expect("spawn tank");
        let _enemy = sim
            .spawn_object("MTNK", "Russians", 18, 10, 0, &rules)
            .expect("spawn enemy");
        {
            let health = sim.substrate.entities.health_mut_for_test(unit).unwrap();
            // A slightly damaged tank stays awake (never sleeps) while still
            // becoming STEADY, so its upcoming AreaGuard dispatch runs through
            // `compute_pre_move_one`'s steady due-handler arm -> DeferredFullAi.
            let hp = health.current();
            health.set_for_test(hp - 1);
        }
        let now = sim.session.binary_frame();
        let _ = sim.mission_queue_exact(
            unit,
            MissionId::from_known(crate::sim::mission::MissionType::AreaGuard),
            1,
            now,
            &crate::sim::mission::authority::LiveReadyInputProvider { rules: &rules },
        );
        let step = |s: &mut crate::sim::world::Simulation| {
            s.advance_app_frame(
                &[],
                &rules,
                33,
                crate::sim::world::TickLane::Ordinary,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("frame advances");
        };
        // Frame 0 commences and runs AreaGuard, arming its 9-frame dispatch timer;
        // Frame 1 marks the tank STEADY so the upcoming dispatch plans DeferredFullAi.
        step(&mut sim);
        step(&mut sim);
        assert_eq!(
            sim.substrate
                .entities
                .mission(unit)
                .expect("unit alive")
                .current()
                .known(),
            Some(crate::sim::mission::MissionType::AreaGuard),
            "tank should remain on AreaGuard"
        );
        let mut twin = sim.clone();
        twin.idle_sleep.check = true;

        let dummy = crate::sim::world::sim_state_access::effective_shared_cell_dummy(
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
        );
        let mut saw_deferred_full_ai = false;
        for _ in 0..30 {
            if sim.substrate.entities.is_steady(unit) {
                let view = make_view(&sim, &rules, &dummy);
                let plans = compute_pre_move_batch(&view, &[unit]);
                if matches!(plans[0], PreMovePlan::DeferredFullAi) {
                    saw_deferred_full_ai = true;
                }
            }
            step(&mut sim);
            step(&mut twin);
            assert_eq!(
                sim.state_hash(),
                twin.state_hash(),
                "DeferredFullAi path must stay bit-identical to idle_sleep.check twin"
            );
        }
        assert!(
            saw_deferred_full_ai,
            "expected a steady AreaGuard tank with a due handler to plan DeferredFullAi"
        );
    }

    #[test]
    fn steady_foot_targeting_lower_id_steady_foot_commits_purely() {
        let rules = RuleSet::from_ini(&clear_ground_ini(
                "[VehicleTypes]\n0=MTNK\n\
                 [MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\nROT=5\nSpeedType=Track\n\
                 MovementZone=Normal\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\nPrimary=Vulcan\nSight=6\n\
                 [Vulcan]\nDamage=10\nROF=30\nRange=5\nProjectile=Invisible\nWarhead=SA\n\
                 [Invisible]\nInviso=yes\n\
                 [SA]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
            ))
            .expect("rules");
        let mut sim = rival_arena(&rules, 0x77);
        let target_id = sim
            .spawn_object("MTNK", "Russians", 6, 6, 0, &rules)
            .expect("spawn target");
        let watcher_id = sim
            .spawn_object("MTNK", "Americans", 8, 6, 0, &rules)
            .expect("spawn watcher");
        assert!(
            target_id < watcher_id,
            "target runs before watcher in Logic order"
        );
        sim.substrate
            .entities
            .attack_target_mut_for_test(watcher_id)
            .expect("watcher")
            .set_for_test(Some(crate::sim::combat::TargetKind::Entity(target_id)));
        let target_slot = sim.substrate.entities.slot_of(target_id).unwrap();
        let watcher_slot = sim.substrate.entities.slot_of(watcher_id).unwrap();
        // Debit estimated health before marking steady so the target's pure
        // commit exercises `recover_estimated_health` as well as
        // `count_visit_and_tick_stage_at_slot`.
        sim.substrate.entities.debit_estimated_health(target_id, 10);
        sim.substrate.entities.publish_resting_marks_at_slot(
            target_slot,
            target_id,
            crate::sim::entity_store::RestDecision::STEADY,
        );
        sim.substrate.entities.publish_resting_marks_at_slot(
            watcher_slot,
            watcher_id,
            crate::sim::entity_store::RestDecision::STEADY,
        );
        sim.substrate.entities.begin_pass();

        // Lower-ID target commits purely (counting visit, ticking stage, and
        // recovering estimated health): none of these should mark `target_id`
        // written for other entities' Phase 1 target validity checks.
        assert!(!sim.substrate.entities.written_this_pass(target_id));
        let target_commit = commit_visit(
            10,
            &mut sim,
            &rules,
            target_id,
            FootVisit {
                advance_stage: true,
                recover_health: true,
                ..local_visit(target_slot)
            },
            Phase1WorldInvalidation::default(),
        );
        assert!(target_commit.is_some(), "target commits purely");
        assert!(
            !sim.substrate.entities.written_this_pass(target_id),
            "pure steady commit must not falsely mark target written"
        );

        let watcher_commit = commit_visit(
            10,
            &mut sim,
            &rules,
            watcher_id,
            FootVisit {
                plan_deps: DEP_HAS_TARGET,
                watch_target_slot: Some(target_slot),
                ..local_visit(watcher_slot)
            },
            Phase1WorldInvalidation::default(),
        );
        assert!(
            watcher_commit.is_some(),
            "watcher targeting lower-ID pure steady Foot must commit purely instead of falling back"
        );

        // Counting a sleeping target via `count_mission_ai_visit_at_slot`, waking a counted
        // infantryman via `wake_for_counted_infantry_at_slot`, stale-slot
        // `count_visit_and_tick_stage_at_slot`, and serial
        // `tick_non_building_stage_if_due` must all leave `written_this_pass`
        // false so lower-ID pure counters/wakes never cause false fallbacks.
        sim.substrate.entities.sleep_until(target_id, 50, 0);
        sim.substrate.entities.begin_pass();
        sim.substrate
            .entities
            .count_mission_ai_visit_at_slot(target_slot, target_id);
        assert!(
            !sim.substrate.entities.written_this_pass(target_id),
            "count_mission_ai_visit_at_slot must not mark sleeping target written"
        );
        assert!(
            sim.substrate
                .entities
                .wake_for_counted_infantry_at_slot(target_slot, target_id, 10)
                .is_some()
        );
        assert!(
            !sim.substrate.entities.written_this_pass(target_id),
            "wake_for_counted_infantry_at_slot must not mark target written"
        );
        // Stale slot hint (retired entity's slot) falls back by ID without stamping `written`.
        let tmp_id = sim
            .spawn_object("MTNK", "Russians", 10, 10, 0, &rules)
            .expect("spawn temp");
        let stale_slot = sim.substrate.entities.slot_of(tmp_id).unwrap();
        let _ = sim.substrate.entities.remove(tmp_id);
        sim.substrate.entities.begin_pass();
        sim.substrate
            .entities
            .count_visit_and_tick_stage_at_slot(stale_slot, target_id, Some(20));
        assert!(
            !sim.substrate.entities.written_this_pass(target_id),
            "stale-slot count_visit_and_tick_stage_at_slot must not mark target written"
        );
        sim.substrate
            .entities
            .tick_non_building_stage_if_due(target_id, 30);
        assert!(
            !sim.substrate.entities.written_this_pass(target_id),
            "tick_non_building_stage_if_due must not mark target written"
        );
    }
}
