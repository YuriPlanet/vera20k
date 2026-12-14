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
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::world_receiver::{foot_radiation_could_apply, radiation_reaches_building};
use crate::sim::entity_store::{EntitySlot, EntityStore};
use crate::sim::ext_modules::ExtModules;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::MissionId;
use crate::sim::mission::authority::rate_epilogue;
use crate::sim::movement::air_movement::is_high_flying;
use crate::sim::movement::parallel_pass::MoveCandidate;
use crate::sim::occupancy::{HiddenOccupationGrid, OccupancyGrid};
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::radiation::RadiationState;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::wave::ActiveWaveLinks;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::gated::ReceiverFixture;
use crate::sim::world::idle_sleep::{IdleSleep, infantry_disturbed, power_note};
use crate::sim::world::planning::PlanningState;
#[cfg(debug_assertions)]
use crate::sim::world::quiet_units::check_quiet;
use crate::sim::game_entity::GameEntity;
use crate::sim::world::steady_ai::{
    LOCAL_TICK_FIRING_COUNTER, LOCAL_TICK_FLASHING, LOCAL_TICK_ROCKING, LOCAL_TICK_VOXEL_RECOIL,
    SteadyOrLocalTicks, passive_block_due, steady_candidate_or_local_ticks, steady_visit_acts,
};
use crate::sim::world::techno_ai::{
    AdmissionScan, PlannedPassiveScan, ScanBatch, SteadyHandler, area_guard_rate_epilogue,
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

/// Narrow read-only component snapshot for parallel Phase 1 pre-movement AI
/// admission. Holds zero `&Simulation` references.
pub(super) struct PreMoveView<'a> {
    pub(super) playfield_bounds: Option<PlayfieldBounds>,
    pub(super) playfield_size_height: Option<i32>,
    pub(super) occupancy: &'a OccupancyGrid,
    pub(super) hidden_occupation: &'a HiddenOccupationGrid,
    pub(super) entities: &'a EntityStore,
    pub(super) spawn_managers: &'a crate::sim::spawn_manager::SpawnManagerStore,
    pub(super) slave_managers: &'a crate::sim::slave_manager::SlaveManagerStore,
    pub(super) miners: &'a crate::sim::miner::MinerStore,
    pub(super) bombs: &'a BombList,
    pub(super) voxel_anims: &'a VoxelAnimStore,
    pub(super) interner: &'a StringInterner,
    pub(super) type_tech_levels: &'a TypeTechLevels,
    pub(super) terrain_objects: &'a TerrainObjectStore,
    pub(super) session: &'a ScenarioSession,
    pub(super) fog: &'a FogState,
    pub(super) alliances: &'a HouseAlliances,
    pub(super) object_custom_sounds: &'a BTreeMap<u64, SoundReference>,
    pub(super) active_wave_links: &'a ActiveWaveLinks,
    pub(super) teams: &'a dyn TeamRoster,
    pub(super) houses: &'a Houses,
    pub(super) zone_grid: Option<&'a crate::sim::pathfinding::zone_map::ZoneGrid>,
    pub(super) resolved_terrain: Option<&'a ResolvedTerrainGrid>,
    pub(super) overlay_grid: Option<&'a OverlayGrid>,
    pub(super) power_states: &'a PowerStates,
    pub(super) planning: &'a PlanningState,
    pub(super) receiver_fixture: &'a ReceiverFixture,
    pub(super) radiation: &'a RadiationState,
    pub(super) ares_firestorm: &'a FirestormHouses,
    pub(super) ext_modules: &'a ExtModules,
    pub(super) module_mission_step_active: bool,
    pub(super) overlay_registry: Option<&'a OverlayTypeRegistry>,
    pub(super) idle_sleep: &'a IdleSleep,
    /// The pass's batched scan answers (`techno_ai::scan_batch`), which a
    /// due passive scan's plan reads.
    pub(super) scan_batch: Option<&'a ScanBatch>,
    pub(super) check_gattling_sound: bool,
    pub(super) rules: &'a RuleSet,
    pub(super) dummy: &'a SharedCellDummy,
}

/// Deterministic Phase 1 plan produced for one `LogicVector` slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PreMovePlan {
    /// Slot is a non-Entity Logic object (Bullet, Wave, Anim, etc.) for Phase 4.
    NonEntity,
    /// A sleeping entity's Phase 1 visit, counted: it owes one AI visit. A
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
    /// Steady Foot skips full Techno AI and Foot prelude, advancing only its
    /// mission AI visit counter, its optional stage tick and its estimated
    /// health's recover (`Techno6F9F6E`) before Phase 2, plus the steps its
    /// plan carries: a due Move handler's cadence and a due passive block's
    /// empty scan. A
    /// Gattling (`gattling`) still makes its sound step after the commit
    /// ([`super::steady_ai::steady_gattling_sound_at`]).
    SteadyFoot {
        slot: EntitySlot,
        entered_quiet: bool,
        newly_steady: bool,
        /// Populated `SteadySummary` when `newly_steady == true`, published
        /// alongside the `STEADY` mark before Phase 1 commits.
        newly_steady_summary: Option<crate::sim::entity_store::SteadySummary>,
        advance_stage: bool,
        /// Actual health when `estimated_health` recovers this frame (`None` on
        /// the ~98% of visits where the estimate stays put), so the commit
        /// skips loading the cold `GameEntity`.
        recover_health: Option<i32>,
        /// Whether this counted visit stands in for a sixteenth-frame target
        /// check (`idle_sleep.steady_target_checks`).
        target_check_counted: bool,
        body_frame_before_process: Option<u32>,
        gattling: bool,
        /// Its due mission handler, if any, when it only arms the dispatch
        /// timer ([`steady_due_handler`]).
        due_handler: SteadyHandler,
        /// Dependency bitmask (`DEP_*`) for narrowed Phase 1 world invalidation.
        plan_deps: u8,
        /// Entity attack target read while planning this steady Foot (even on
        /// non-dispatch frames, where `steady_visit_acts` checked illegal /
        /// allied / reach drops against it).
        watch_target_id: Option<u64>,
        /// Dense slot of `watch_target_id` captured on the Phase 1 worker so
        /// `try_commit_pure_steady_foot` validates the target in O(1) without
        /// hashing `watch_target_id`.
        watch_target_slot: Option<EntitySlot>,
        /// Pre-evaluated passive block commit plan (empty batched scan or
        /// held-target timer re-arm) built on the Phase 1 worker.
        passive_scan: Option<PlannedPassiveScan>,
        /// Bitmask of safe local visual ticks (`LOCAL_TICK_*`) for non-steady
        /// Foots handled via the Phase 1 parallel path (`0` for true steady).
        local_ticks: u8,
    },
    /// Needs serial Phase 1 execution (`visit_live_object(PreMovement)`).
    Deferred,
    /// Needs serial Phase 1 execution after parallel planning already proved
    /// this steady object's AI visit must run in full (`mission_handler_due`,
    /// `steady_visit_acts`, or `passive_block_due`), so the serial walk skips
    /// re-running `steady_visit_acts`.
    DeferredFullAi,
}

mod admission;
pub(super) use admission::{Batch, Visit, WorkPage};

/// Full plans for the field-by-field comparison tests.
#[cfg(test)]
pub(super) fn compute_pre_move_batch(
    view: &PreMoveView<'_>,
    logic_ids: &[u64],
) -> Vec<PreMovePlan> {
    let decide = planner(view);
    Batch::plan(logic_ids.len(), view.dummy, |index| {
        decide(
            logic_ids[index],
            None,
            AdmissionScan::Installed(view.scan_batch),
        )
    })
    .ordered()
    .collect()
}

/// Capture the owner thread's switches once, before distributing pages.
/// A page's scans are independent of all other pages and of route searches.
pub(super) fn planner(
    view: &PreMoveView<'_>,
) -> impl Fn(u64, Option<EntitySlot>, AdmissionScan<'_>) -> PreMovePlan + Sync {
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
    let frame = view.session.binary_frame();
    let firestorm_possible = view.rules.ares() && view.ares_firestorm.any_active();
    let radiation_possible = crate::sim::combat::world_receiver::foot_radiation_globally_possible(
        view.receiver_fixture,
        view.radiation,
        frame,
        view.rules,
    );
    let house_heal_due_frame = super::techno_ai::house_heal_frame(frame, view.rules);
    move |stable_id, cached_slot, scan| {
        compute_pre_move_one(
            view,
            stable_id,
            cached_slot,
            scan,
            serial_handler,
            serial_scan,
            counted_recover,
            target_check,
            observe_fire_visit,
            approach_oracle_active,
            firestorm_possible,
            radiation_possible,
            house_heal_due_frame,
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn compute_pre_move_one(
    view: &PreMoveView<'_>,
    stable_id: u64,
    cached_slot: Option<EntitySlot>,
    scan: AdmissionScan<'_>,
    serial_handler: bool,
    serial_scan: bool,
    counted_recover: bool,
    target_check: bool,
    observe_fire_visit: bool,
    approach_oracle_active: bool,
    firestorm_possible: bool,
    radiation_possible: bool,
    house_heal_due_frame: bool,
) -> PreMovePlan {
    let Some(slot) = view.entities.resolve_slot(cached_slot, stable_id) else {
        return PreMovePlan::NonEntity;
    };
    if cfg!(feature = "debug-tools") {
        return PreMovePlan::Deferred;
    }
    let frame = view.session.binary_frame();
    let category = view.entities.category_at(slot);
    if view.idle_sleep.is_on()
        && let Some((wake_at, note)) = view.entities.sleeps_until_at(slot)
    {
        // A pending voice is one peer's (the local player's units, with
        // sound on): it must not choose where a visit runs, or an object
        // would run at its Logic place on that peer and at the commit on
        // the others. The commit falls back to the full visit for it, at
        // the same place on every peer.
        let sleeps_on = frame < wake_at
            && !view.bombs.has_bomb(stable_id)
            && match category {
                EntityCategory::Structure => {
                    power_note(view.power_states, frame, view.entities.owner_at(slot)) == note
                        && !radiation_reaches_building(
                            view.entities,
                            view.interner,
                            view.receiver_fixture,
                            view.radiation,
                            frame,
                            view.rules,
                            stable_id,
                        )
                }
                EntityCategory::Infantry => !infantry_disturbed(
                    view.occupancy,
                    view.entities,
                    view.voxel_anims,
                    view.interner,
                    view.terrain_objects,
                    view.receiver_fixture,
                    view.resolved_terrain,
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
    let already_steady = view.entities.is_steady_at(slot);
    if !already_steady && view.entities.is_steady_impossible_at(slot) {
        return PreMovePlan::Deferred;
    }
    if already_steady {
        let entered_quiet = view.entities.is_quiet_at(slot);
        let summary = view.entities.steady_summary_at(slot);
        if summary.is_valid() {
            let passive_due = view.entities.passive_scan_at(slot).timer().due(frame);
            if !summary.dispatch_timer().due(frame)
                && !passive_due
                && !summary.has_target()
                && !summary.has_queued()
                && !(summary.is_hurt() && house_heal_due_frame)
                && !view.bombs.has_bomb(stable_id)
                && !firestorm_possible
                && !radiation_possible
                && (entered_quiet || !summary.has_idle_entry_latch())
                && !summary.out_of_playfield_balloon()
                && !summary.may_be_high_or_offmap()
            {
                let actual_health = summary.health();
                let recovers = view
                    .entities
                    .estimated_health_at(slot)
                    .recovers(actual_health, frame);
                if counted_recover || !recovers {
                    #[cfg(debug_assertions)]
                    {
                        if entered_quiet {
                            check_quiet(
                                view.entities,
                                view.spawn_managers,
                                view.slave_managers,
                                view.miners,
                                view.bombs,
                                view.interner,
                                view.houses,
                                frame,
                                stable_id,
                                view.rules,
                            );
                        }
                        if let Some(entity) = view.entities.get_slot(slot)
                            && let Some(object) =
                                view.interner.object_type(entity.type_ref(), view.rules)
                        {
                            let status = view.entities.status_at(slot);
                            debug_assert!(
                                !status.is_dying()
                                    && status.is_object_alive()
                                    && !entity.ai_frozen(status)
                                    && entity.active_tube().is_none(),
                                "steady entity {stable_id} failed basic steady invariants"
                            );
                            debug_assert!(!view.entities.mission_handler_due_at(slot, frame));
                            debug_assert!(view.entities.attack_target_at(slot).target().is_none());
                            debug_assert_eq!(view.entities.mission_at(slot).queued(), MissionId::NONE);
                            debug_assert_eq!(view.entities.health_at(slot).current(), actual_health);
                            debug_assert_eq!(actual_health < object.strength, summary.is_hurt());
                            debug_assert_eq!(status.on_bridge(), summary.on_bridge());
                            debug_assert_eq!(object.is_gattling, summary.is_gattling());
                            debug_assert!(
                                entered_quiet || entity.mission_leaf.foot_idle_entry_latch() == 0
                            );
                            debug_assert!(status.in_playfield() || !object.balloon_hover);
                            debug_assert!(!is_high_flying(
                                entity,
                                status,
                                view.resolved_terrain,
                                Some((view.rules, view.interner)),
                            ));
                        }
                    }
                    let advance_stage =
                        !entered_quiet && view.entities.stage_at(slot).advances(frame as i32);
                    let plan_deps = (u8::from(summary.is_hurt()) * DEP_HURT)
                        | (u8::from(summary.on_bridge()) * DEP_ON_BRIDGE);
                    let body_frame_before_process = if entered_quiet && !recovers {
                        None
                    } else {
                        Some(view.entities.body_frame_counter_at(slot).get())
                    };
                    let gattling = view.check_gattling_sound && summary.is_gattling();
                    return PreMovePlan::SteadyFoot {
                        slot,
                        entered_quiet,
                        newly_steady: false,
                        newly_steady_summary: None,
                        advance_stage,
                        recover_health: recovers.then_some(actual_health),
                        target_check_counted: false,
                        body_frame_before_process,
                        gattling,
                        due_handler: SteadyHandler::None,
                        plan_deps,
                        watch_target_id: None,
                        watch_target_slot: None,
                        passive_scan: None,
                        local_ticks: 0,
                    };
                }
            }
        }
    }
    let Some(entity) = view.entities.get_slot(slot) else {
        return PreMovePlan::NonEntity;
    };
    let mut cached_object = None;
    let (newly_steady, local_ticks) = if already_steady {
        (false, 0u8)
    } else {
        let Some(type_handle) = view.interner.type_handle(entity.type_ref(), view.rules) else {
            return PreMovePlan::Deferred;
        };
        let object = view.rules.object_by_handle(type_handle);
        match steady_candidate_or_local_ticks(
            view.hidden_occupation,
            view.entities,
            view.spawn_managers,
            view.slave_managers,
            slot,
            entity,
            object,
            type_handle,
            view.bombs,
            view.interner,
            view.terrain_objects,
            view.session,
            view.object_custom_sounds,
            view.idle_sleep,
            view.resolved_terrain,
            stable_id,
            view.rules,
        ) {
            SteadyOrLocalTicks::Steady => {
                cached_object = Some(object);
                (true, 0u8)
            }
            SteadyOrLocalTicks::LocalTicks(ticks) => {
                cached_object = Some(object);
                (false, ticks)
            }
            SteadyOrLocalTicks::Deferred => return PreMovePlan::Deferred,
        }
    };
    let entered_quiet = already_steady && view.entities.is_quiet_at(slot);
    #[cfg(debug_assertions)]
    if entered_quiet {
        check_quiet(
            view.entities,
            view.spawn_managers,
            view.slave_managers,
            view.miners,
            view.bombs,
            view.interner,
            view.houses,
            frame,
            stable_id,
            view.rules,
        );
    }
    let ai = view.entities.ai_columns();
    let status = ai.status(slot);
    // `ai_rests_core` guarantees alive, not dying, not warping/frozen, and no
    // active tube for every `newly_steady || local_ticks != 0` entity; keep a
    // lightweight guard only for tests that manually call `set_steady` without
    // `SteadySummary`.
    if already_steady && !view.entities.steady_summary_at(slot).is_valid() {
        if status.is_dying()
            || !status.is_object_alive()
            || (!entered_quiet && (entity.ai_frozen(status) || entity.active_tube().is_some()))
        {
            return PreMovePlan::Deferred;
        }
    } else {
        debug_assert!(
            !status.is_dying()
                && status.is_object_alive()
                && (entered_quiet || (!entity.ai_frozen(status) && entity.active_tube().is_none())),
            "steady entity {stable_id} violated basic ai_rests gates"
        );
    }
    // A due handler that only arms the dispatch timer (Move, Guard/Sticky,
    // no-op Attack, or no-op targeted AreaGuard) is planned with the visit;
    // any other due handler sends the object to the serial walk.
    let due_handler = if view.entities.mission_handler_due_at(slot, frame) {
        if serial_handler {
            return if already_steady {
                PreMovePlan::DeferredFullAi
            } else {
                PreMovePlan::Deferred
            };
        }
        let Some(object) =
            cached_object.or_else(|| view.interner.object_type(entity.type_ref(), view.rules))
        else {
            return if already_steady {
                PreMovePlan::DeferredFullAi
            } else {
                PreMovePlan::Deferred
            };
        };
        cached_object = Some(object);
        let Some(handler) = steady_due_handler(
            view.playfield_bounds,
            view.occupancy,
            view.entities,
            view.slave_managers,
            view.miners,
            view.voxel_anims,
            view.interner,
            view.type_tech_levels,
            view.terrain_objects,
            view.session,
            view.alliances,
            view.houses,
            view.zone_grid,
            view.resolved_terrain,
            view.overlay_grid,
            view.ext_modules,
            view.module_mission_step_active,
            view.overlay_registry,
            entity,
            status,
            view.entities.mission_at(slot),
            object,
            stable_id,
            view.rules,
            observe_fire_visit,
            approach_oracle_active,
        ) else {
            return if already_steady {
                PreMovePlan::DeferredFullAi
            } else {
                PreMovePlan::Deferred
            };
        };
        handler
    } else {
        SteadyHandler::None
    };
    // No pending voices here, as for the sleeper above: the commit falls
    // back for them.
    if steady_visit_acts(
        false,
        false,
        counted_recover,
        target_check,
        view.playfield_bounds,
        view.playfield_size_height,
        view.occupancy,
        view.entities,
        view.spawn_managers,
        &view.miners,
        view.bombs,
        view.voxel_anims,
        view.interner,
        view.type_tech_levels,
        view.terrain_objects,
        view.session,
        view.fog,
        view.alliances,
        &BTreeSet::new(),
        view.active_wave_links,
        view.teams,
        view.houses,
        view.zone_grid,
        view.resolved_terrain,
        view.overlay_grid,
        view.power_states,
        view.planning,
        slot,
        entity,
        stable_id,
        view.rules,
    ) {
        return if already_steady {
            PreMovePlan::DeferredFullAi
        } else {
            PreMovePlan::Deferred
        };
    }
    // A due passive block whose batched scan found nothing or whose held target
    // stays valid is planned on the worker and committed directly without
    // re-running the acquisition gate on the main thread.
    let passive_due = passive_block_due(
        view.occupancy,
        view.entities,
        view.spawn_managers,
        view.bombs,
        view.voxel_anims,
        view.interner,
        view.terrain_objects,
        view.session,
        view.fog,
        view.alliances,
        view.active_wave_links,
        view.teams,
        view.houses,
        view.resolved_terrain,
        view.overlay_grid,
        view.power_states,
        view.planning,
        slot,
        stable_id,
        view.rules,
    );
    let passive_scan = if passive_due {
        if serial_scan {
            return if already_steady {
                PreMovePlan::DeferredFullAi
            } else {
                PreMovePlan::Deferred
            };
        }
        let Some(planned) = plan_passive_scan(
            view.occupancy,
            view.entities,
            view.spawn_managers,
            view.bombs,
            view.voxel_anims,
            view.interner,
            view.terrain_objects,
            view.session,
            view.fog,
            view.alliances,
            view.active_wave_links,
            view.houses,
            view.resolved_terrain,
            view.overlay_grid,
            view.power_states,
            entity,
            view.entities.mission_at(slot),
            view.entities.attack_target_at(slot),
            view.entities.passive_scan_at(slot),
            scan,
            view.rules,
        ) else {
            return if already_steady {
                PreMovePlan::DeferredFullAi
            } else {
                PreMovePlan::Deferred
            };
        };
        Some(planned)
    } else {
        None
    };
    if view.rules.ares()
        && ares_foot_firestorm_could_apply(
            view.occupancy,
            view.entities,
            view.interner,
            view.resolved_terrain,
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
    if foot_radiation_could_apply(
        view.entities,
        view.voxel_anims,
        view.terrain_objects,
        view.receiver_fixture,
        view.resolved_terrain,
        view.radiation,
        frame,
        view.rules,
        stable_id,
    ) {
        return PreMovePlan::Deferred;
    }
    if !status.in_playfield() {
        let object =
            cached_object.or_else(|| view.interner.object_type(entity.type_ref(), view.rules));
        if object.is_some_and(|object| object.balloon_hover) {
            return PreMovePlan::Deferred;
        }
        cached_object = object;
    }
    if is_high_flying(
        entity,
        status,
        view.resolved_terrain,
        Some((view.rules, view.interner)),
    ) {
        return PreMovePlan::Deferred;
    }

    let advance_stage = !entered_quiet && view.entities.stage_at(slot).advances(frame as i32);
    // The commit recovers the estimate (Techno6F9F6E) as the counted visit
    // does. An object no visit writes before its commit reads the same
    // estimate and health there.
    let core = view.entities.core_at(slot);
    let actual_health = core.health().current();
    let recovers = view
        .entities
        .estimated_health_at(slot)
        .recovers(actual_health, frame);
    let recover_health = recovers.then_some(actual_health);
    let attack_target = core.attack_target().target();
    let has_target = attack_target.is_some();
    let watch_target_id = match attack_target {
        Some(crate::sim::combat::TargetKind::Entity(tid)) => Some(tid),
        _ => None,
    };
    let watch_target_slot = watch_target_id.and_then(|tid| view.entities.slot_of(tid));
    let target_check_counted = super::techno_ai::illegal_target_drop_frame(frame) && has_target;
    let object_strength = cached_object
        .or_else(|| view.interner.object_type(entity.type_ref(), view.rules))
        .map_or(i32::MAX, |object| object.strength);
    // Between legality checks a team member or a unit already navigating
    // skips the reachability test. For a non-allied target the stock drop
    // check then reads only ownership. Keep the full dependency for riders,
    // extensions, handlers and Guard's weapon-dependent acquisition gate.
    let mission = view.entities.mission_at(slot);
    let owner_only = watch_target_id.is_some_and(|target| {
        !target_check_counted
            && matches!(due_handler, SteadyHandler::None)
            && passive_scan.is_none()
            && !view.rules.ares()
            && mission.queued() == MissionId::NONE
            && entity.passenger_role().transporter().is_none()
            && (mission.known_current() != crate::sim::mission::MissionType::Guard
                || !view.entities.passive_scan_at(slot).timer().due(frame))
            && !super::techno_ai::target_reach_asks(view.teams, stable_id, entity)
            && view.entities.owner_of(target).is_some_and(|owner| {
                !crate::sim::combat::combat_weapon::is_ally_by_object(
                    Some(view.alliances),
                    view.interner,
                    entity.owner(),
                    owner,
                )
            })
    });
    let plan_deps = (u8::from(has_target) * DEP_HAS_TARGET)
        | (u8::from(owner_only) * DEP_TARGET_OWNER_ONLY)
        | (u8::from(mission.queued() != MissionId::NONE) * DEP_HAS_QUEUED)
        | (u8::from(actual_health < object_strength) * DEP_HURT)
        | (u8::from(status.on_bridge()) * DEP_ON_BRIDGE);
    // The handler's, the scan's and the recover's writes clear the quiet
    // mark, so the Process that follows reads the body frame counter as a
    // loud object's does.
    let body_frame_before_process = if entered_quiet
        && matches!(due_handler, SteadyHandler::None)
        && passive_scan.is_none()
        && !recovers
        && local_ticks == 0
    {
        None
    } else {
        Some(view.entities.body_frame_counter_at(slot).get())
    };
    let gattling = view.check_gattling_sound
        && cached_object
            .or_else(|| view.interner.object_type(entity.type_ref(), view.rules))
            .is_some_and(|object| object.is_gattling);
    let newly_steady_summary = if newly_steady {
        cached_object
            .or_else(|| view.interner.object_type(entity.type_ref(), view.rules))
            .map(|object| {
                crate::sim::entity_store::SteadySummary::of(
                    entity,
                    view.entities.hot_at(slot),
                    object,
                    view.resolved_terrain,
                )
            })
    } else {
        None
    };
    PreMovePlan::SteadyFoot {
        slot,
        entered_quiet,
        newly_steady,
        newly_steady_summary,
        advance_stage,
        recover_health,
        target_check_counted,
        body_frame_before_process,
        gattling,
        due_handler,
        plan_deps,
        watch_target_id,
        watch_target_slot,
        passive_scan,
        local_ticks,
    }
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
    entities.owe_visit_at_slot(actual_slot, stable_id);
    idle_sleep.counted += 1;
    true
}

/// The rest of a counted infantryman's turn. In the phased pass his turn
/// goes on after his Phase 1 visit: his movement turn in Phase 2 and his
/// post-movement turn in Phase 3, where `InfantryClass::AI` asks
/// Ready_To_Commence again (`0x0051BF03`). A count stands for the Phase 1
/// visit alone, so an order that reaches him after it, later in the frame,
/// is commenced on the same frame as when nothing sleeps
/// (`world::idle_sleep`). So the count wakes him, settling the
/// owed counters his later turns may read, and hands him on as his visit
/// would; the wake clears his marks, so he enters them loud. The count
/// stands for a resting turn, as a checked one does
/// (`Simulation::visit_sleeper`), so he stays rested: if his post-movement
/// turn leaves him fit, he sleeps again on this frame, as a sleeper whose
/// visit is counted stays asleep.
pub(super) fn counted_infantry_candidate(
    entities: &mut EntityStore,
    binary_frame: u32,
    stable_id: u64,
    slot: EntitySlot,
) -> Option<MoveCandidate> {
    let slot = entities.wake_for_counted_infantry_at_slot(slot, stable_id, binary_frame)?;
    Some(MoveCandidate {
        id: stable_id,
        slot,
        entered_quiet: false,
        body_frame_before_process: Some(entities.body_frame_counter_at(slot).get()),
    })
}

/// What a `PreMovePlan::SteadyFoot` commit needs for steps beyond the counter,
/// stage clock, and health-estimate recovery: due mission handlers, pre-planned
/// passive scans, and safe local visual ticks.
pub(super) struct SteadyTurnCommit<'a> {
    pub(super) scenario_rng: &'a mut SimRng,
    pub(super) turn_streams: bool,
    pub(super) rules: &'a RuleSet,
    pub(super) interner: &'a StringInterner,
    pub(super) session: &'a ScenarioSession,
    pub(super) houses: &'a Houses,
    pub(super) scan_batch: &'a mut Option<ScanBatch>,
    /// The due handler planned for this Foot (or `SteadyHandler::None`).
    pub(super) due_handler: SteadyHandler,
    /// Pre-evaluated passive scan planned on the Phase 1 worker, if any.
    pub(super) passive_scan: Option<PlannedPassiveScan>,
    /// Bitmask of safe local visual ticks (`LOCAL_TICK_*`) for non-steady Foots.
    pub(super) local_ticks: u8,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn try_commit_pure_steady_foot(
    entities: &mut EntityStore,
    bombs: &BombList,
    unit_voice_visit_interest: &BTreeSet<u64>,
    idle_sleep: &mut IdleSleep,
    binary_frame: u32,
    invalidation: Phase1WorldInvalidation,
    env: Option<&Phase1EnvCheck<'_>>,
    stable_id: u64,
    slot: EntitySlot,
    entered_quiet: bool,
    advance_stage: bool,
    recover_health: Option<i32>,
    target_check_counted: bool,
    plan_deps: u8,
    watch_target_id: Option<u64>,
    watch_target_slot: Option<EntitySlot>,
    body_frame_before_process: Option<u32>,
    turn: Option<SteadyTurnCommit<'_>>,
) -> Option<MoveCandidate> {
    if !bombs.records().is_empty() && bombs.has_bomb(stable_id) {
        entities.wake(stable_id);
        return None;
    }
    let local_ticks = turn.as_ref().map_or(0, |t| t.local_ticks);
    // Narrowed world invalidation: only fall back when a world change earlier
    // in this Phase 1 pass could actually alter what this Foot's plan read.
    if invalidation.affects(plan_deps)
        || (!unit_voice_visit_interest.is_empty() && unit_voice_visit_interest.contains(&stable_id))
        || turn.as_ref().is_some_and(|turn| {
            !turn.turn_streams
                && (turn.passive_scan.is_some()
                    || matches!(
                        turn.due_handler,
                        SteadyHandler::Cadence { .. } | SteadyHandler::AreaGuardCadence { .. }
                    ))
        })
    {
        return None;
    }
    if invalidation.radiation_changed {
        let Some(env) = env else {
            return None;
        };
        if foot_radiation_could_apply(
            entities,
            env.voxel_anims,
            env.terrain_objects,
            env.receiver_fixture,
            env.resolved_terrain,
            env.radiation,
            binary_frame,
            env.rules,
            stable_id,
        ) {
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
    if let Some(tid) = watch_target_id {
        let target = entities.resolve_slot(watch_target_slot, tid)?;
        if plan_deps & DEP_TARGET_OWNER_ONLY == 0 && entities.written_this_pass_at(target) {
            return None;
        }
    }
    if let Some(turn_ref) = turn.as_ref() {
        let (target_id, nav_id, reads_approach) = match turn_ref.due_handler {
            SteadyHandler::None => (None, None, false),
            SteadyHandler::FixedDelay { target_id, .. } => (target_id, None, false),
            SteadyHandler::Cadence {
                target_id,
                nav_id,
                reads_approach,
                ..
            } => (target_id, nav_id, reads_approach),
            SteadyHandler::AreaGuardCadence {
                target_id, nav_id, ..
            } => (target_id, nav_id, true),
        };
        if reads_approach
            && (invalidation.building_entries_changed
                || invalidation.destroyed_structure
                || invalidation.bridge_state_changed
                || invalidation.zone_grid_changed)
        {
            return None;
        }
        if let Some(tid) = target_id
            && watch_target_id != Some(tid)
            && (entities.written_this_pass(tid) || !entities.contains(tid))
        {
            return None;
        }
        if let Some(nid) = nav_id
            && (entities.written_this_pass(nid) || !entities.contains(nid))
        {
            return None;
        }
        if let Some(planned) = turn_ref.passive_scan {
            if invalidation.ownership_changed {
                return None;
            }
            if planned.met_idle_disguise
                && turn_ref
                    .scan_batch
                    .as_ref()
                    .is_some_and(ScanBatch::blink_started)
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
    }
    if target_check_counted {
        idle_sleep.steady_target_checks += 1;
    }
    // Pre-counter local visual ticks (firing counter, rocking, voxel recoil),
    // matching the serial AI bracket order before the mission counter step.
    if local_ticks != 0
        && let Some(turn_ref) = turn.as_ref()
    {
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
                && let Some(object) = turn_ref
                    .interner
                    .object_type(entity.type_ref(), turn_ref.rules)
            {
                let needs_damage = crate::sim::rocking::update(
                    entity,
                    object,
                    turn_ref.rules.general.fallback_coefficient,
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
    }
    // The estimate's recover, then the counter and the stage clock — all in
    // dense SoA columns without loading the cold `GameEntity`.
    if let Some(actual_health) = recover_health
        && entities.apply_estimated_health_recover_at_slot(
            actual_slot,
            stable_id,
            actual_health,
            binary_frame,
        )
    {
        idle_sleep.steady_recovers += 1;
    }
    entities.count_visit_and_tick_stage_at_slot(
        actual_slot,
        stable_id,
        advance_stage.then_some(binary_frame as i32),
    );
    let Some(SteadyTurnCommit {
        scenario_rng,
        turn_streams,
        rules,
        interner,
        session,
        houses,
        scan_batch,
        due_handler,
        passive_scan,
        local_ticks,
    }) = turn
    else {
        idle_sleep.steady += 1;
        return Some(MoveCandidate {
            id: stable_id,
            slot: actual_slot,
            entered_quiet,
            body_frame_before_process,
        });
    };
    let draws_rng = passive_scan.is_some()
        || matches!(
            due_handler,
            SteadyHandler::Cadence { .. } | SteadyHandler::AreaGuardCadence { .. }
        );
    if draws_rng {
        enter_turn_stream(scenario_rng, turn_streams, stable_id);
    }
    match due_handler {
        SteadyHandler::None => {}
        SteadyHandler::FixedDelay { delay, .. } => {
            entities.write_steady_dispatch_epilogue_at_slot(
                actual_slot,
                stable_id,
                binary_frame as i32,
                delay,
            );
            if local_ticks == 0 {
                idle_sleep.steady_move_handlers += 1;
            }
        }
        SteadyHandler::Cadence {
            mission,
            half_cadence,
            ..
        } => {
            let cadence = rate_epilogue(rules, mission, scenario_rng);
            let delay = if half_cadence { cadence / 2 } else { cadence };
            entities.write_steady_dispatch_epilogue_at_slot(
                actual_slot,
                stable_id,
                binary_frame as i32,
                delay,
            );
            if local_ticks == 0 {
                idle_sleep.steady_move_handlers += 1;
            }
        }
        SteadyHandler::AreaGuardCadence { sixth_cadence, .. } => {
            let delay = area_guard_rate_epilogue(rules, scenario_rng, sixth_cadence);
            entities.write_steady_dispatch_epilogue_at_slot(
                actual_slot,
                stable_id,
                binary_frame as i32,
                delay,
            );
            if local_ticks == 0 {
                idle_sleep.steady_move_handlers += 1;
            }
        }
    }
    if let Some(planned) = passive_scan {
        let restore_resting = local_ticks == 0 && matches!(due_handler, SteadyHandler::None);
        commit_planned_passive_scan(
            entities,
            interner,
            session,
            houses,
            scenario_rng,
            scan_batch,
            planned,
            actual_slot,
            binary_frame,
            rules,
            stable_id,
            restore_resting,
        );
        if local_ticks == 0 {
            idle_sleep.steady_scans += 1;
        }
    }
    if draws_rng {
        leave_turn_stream(scenario_rng, turn_streams, stable_id);
    }
    if local_ticks & LOCAL_TICK_FLASHING != 0 {
        entities.focus_slot(actual_slot, stable_id);
        if let Some(flashing) = entities.flashing_mut(stable_id) {
            flashing.tick();
        }
    }
    if local_ticks == 0 && matches!(due_handler, SteadyHandler::None) && passive_scan.is_none() {
        idle_sleep.steady += 1;
    }
    Some(MoveCandidate {
        id: stable_id,
        slot: actual_slot,
        entered_quiet,
        body_frame_before_process,
    })
}

#[cfg(all(test, tests_sim_world_p_s))]
mod tests {
    use super::*;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
    use crate::sim::world::Simulation;

    fn make_view<'a>(
        sim: &'a Simulation,
        rules: &'a RuleSet,
        dummy: &'a SharedCellDummy,
    ) -> PreMoveView<'a> {
        PreMoveView {
            playfield_bounds: sim.playfield_bounds(),
            playfield_size_height: sim.playfield_size_height(),
            occupancy: &sim.substrate.occupancy,
            hidden_occupation: &sim.substrate.hidden_occupation,
            entities: &sim.substrate.entities,
            spawn_managers: &sim.substrate.spawn_managers,
            slave_managers: &sim.substrate.slave_managers,
            miners: &sim.substrate.miners,
            bombs: &sim.bombs,
            voxel_anims: &sim.substrate.voxel_anims,
            interner: &sim.interner,
            type_tech_levels: &sim.type_tech_levels,
            terrain_objects: &sim.terrain_objects,
            session: &sim.session,
            fog: &sim.fog,
            alliances: &sim.house_alliances,
            object_custom_sounds: &sim.object_custom_sounds,
            active_wave_links: &sim.active_wave_links,
            teams: &*sim.team_script_vm,
            houses: &sim.houses,
            zone_grid: sim.map.zone_grid.as_ref(),
            resolved_terrain: sim.map.resolved_terrain.as_ref(),
            overlay_grid: sim.map.overlay_grid.as_ref(),
            power_states: &sim.power_states,
            planning: &sim.planning,
            receiver_fixture: &sim.receiver_fixture,
            radiation: &sim.radiation,
            ares_firestorm: &sim.ares_firestorm,
            ext_modules: &sim.ext_modules,
            module_mission_step_active: sim
                .trigger_runtime
                .module_decides(vera20k_wasm_ext_abi::decide::EVENT_MISSION_STEP),
            overlay_registry: None,
            idle_sleep: &sim.idle_sleep,
            scan_batch: sim.scan_batch.as_ref(),
            check_gattling_sound: true,
            rules,
            dummy,
        }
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
        assert_eq!(sim.substrate.entities.owed_visits(bld), 1);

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
                    PreMovePlan::SteadyFoot { .. }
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
        let PreMovePlan::SteadyFoot {
            slot: planned_slot,
            entered_quiet,
            newly_steady: false,
            newly_steady_summary: _,
            advance_stage,
            recover_health,
            target_check_counted,
            body_frame_before_process,
            gattling: false,
            due_handler: SteadyHandler::None,
            plan_deps,
            watch_target_id,
            watch_target_slot,
            passive_scan: None,
            local_ticks: 0,
        } = plans[0]
        else {
            panic!("expected SteadyFoot, got {:?}", plans[0]);
        };
        assert_eq!(planned_slot, slot);

        let before_visits = sim
            .substrate
            .entities
            .mission_ai_counter(tank)
            .expect("tank");
        let candidate = try_commit_pure_steady_foot(
            &mut sim.substrate.entities,
            &sim.bombs,
            &sim.unit_voice_visit_interest,
            &mut sim.idle_sleep,
            frame,
            Phase1WorldInvalidation::default(),
            None,
            tank,
            planned_slot,
            entered_quiet,
            advance_stage,
            recover_health,
            target_check_counted,
            plan_deps,
            watch_target_id,
            watch_target_slot,
            body_frame_before_process,
            None,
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
            PreMovePlan::SteadyFoot {
                slot: s,
                newly_steady: true,
                ..
            } if s == slot
        ));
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
            try_commit_pure_steady_foot(
                &mut sim.substrate.entities,
                &sim.bombs,
                &sim.unit_voice_visit_interest,
                &mut sim.idle_sleep,
                sim.session.binary_frame(),
                Phase1WorldInvalidation::default(),
                None,
                tank,
                slot,
                false,
                false,
                None,
                false,
                0,
                None,
                None,
                Some(0),
                None,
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
        assert_eq!(sim.substrate.entities.owed_visits(bld), 1);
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
        let mut logic = crate::sim::world::logic_vector::LogicVector::new();
        logic
            .try_push(10, crate::sim::world::ObjectKind::Entity)
            .unwrap();
        logic
            .try_push(20, crate::sim::world::ObjectKind::Entity)
            .unwrap();
        let initial_mark = logic.append_watermark();
        let removals_before = logic.removals();

        assert_eq!(logic.first_append_number(20), Some(1));
        assert!(logic.first_append_number(20).unwrap() < initial_mark);

        assert!(logic.remove_first(20));
        logic
            .try_push(20, crate::sim::world::ObjectKind::Entity)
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
        assert_eq!(logic.next_appended_since(&mut mark), Some(20));
        assert_eq!(logic.next_appended_since(&mut mark), None);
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
            matches!(plans[0], PreMovePlan::SteadyFoot { .. }),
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
        // `try_commit_pure_steady_foot` wakes the slot and returns `None`.
        sim.substrate.entities.set_steady(target);
        assert!(sim.substrate.entities.is_steady_at(slot));
        assert!(
            try_commit_pure_steady_foot(
                &mut sim.substrate.entities,
                &sim.bombs,
                &sim.unit_voice_visit_interest,
                &mut sim.idle_sleep,
                sim.session.binary_frame(),
                Phase1WorldInvalidation::default(),
                None,
                target,
                slot,
                false,
                false,
                None,
                false,
                0,
                None,
                None,
                Some(0),
                None,
            )
            .is_none()
        );
        assert!(
            !sim.substrate.entities.is_steady_at(slot),
            "try_commit_pure_steady_foot must wake bombed unit before serial fallback"
        );

        // 3. Defense-in-depth: `steady_visit_acts` reports `true` (vs `false`
        // for an unbombed sibling), `compute_pre_move_batch` refuses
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
            !steady_visit_acts(
                false,
                false,
                true,
                true,
                None,
                None,
                &sim.substrate.occupancy,
                &sim.substrate.entities,
            &sim.substrate.spawn_managers,
            &sim.substrate.miners,
                &sim.bombs,
                &sim.substrate.voxel_anims,
                &sim.interner,
                &sim.type_tech_levels,
                &sim.terrain_objects,
                &sim.session,
                &sim.fog,
                &sim.house_alliances,
                &sim.unit_voice_visit_interest,
                &sim.active_wave_links,
                &*sim.team_script_vm,
                &sim.houses,
                sim.map.zone_grid.as_ref(),
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                &sim.power_states,
                &sim.planning,
                unbombed_slot,
                unbombed_entity,
                unbombed,
                &rules,
            ),
            "unbombed steady control should return false"
        );
        sim.substrate.entities.set_steady(target);
        let entity = sim.substrate.entities.get(target).expect("target");
        assert!(
            steady_visit_acts(
                false,
                false,
                true,
                true,
                None,
                None,
                &sim.substrate.occupancy,
                &sim.substrate.entities,
            &sim.substrate.spawn_managers,
            &sim.substrate.miners,
                &sim.bombs,
                &sim.substrate.voxel_anims,
                &sim.interner,
                &sim.type_tech_levels,
                &sim.terrain_objects,
                &sim.session,
                &sim.fog,
                &sim.house_alliances,
                &sim.unit_voice_visit_interest,
                &sim.active_wave_links,
                &*sim.team_script_vm,
                &sim.houses,
                sim.map.zone_grid.as_ref(),
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                &sim.power_states,
                &sim.planning,
                slot,
                entity,
                target,
                &rules,
            ),
            "steady_visit_acts must not skip a bombed carrier"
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
        let _ = sim
            .substrate
            .entities
            .take_touched(crate::sim::entity_store::TouchReader::BlockerPlane);
        let _ = sim
            .substrate
            .entities
            .take_touched(crate::sim::entity_store::TouchReader::ExpiryListeners);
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
                .get(selected_id)
                .expect("selected")
                .seldom
                .selection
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
        assert!(
            !sim.substrate
                .entities
                .get(selected_id)
                .expect("selected")
                .seldom
                .selection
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
                .take_touched(crate::sim::entity_store::TouchReader::BlockerPlane),
            crate::sim::touch_log::Touched::Ids(ref list) if list.is_empty()
        ));
        assert!(matches!(
            sim.substrate
                .entities
                .take_touched(crate::sim::entity_store::TouchReader::ExpiryListeners),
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
        let committed = try_commit_pure_steady_foot(
            &mut sim.substrate.entities,
            &sim.bombs,
            &sim.unit_voice_visit_interest,
            &mut sim.idle_sleep,
            sim.session.binary_frame(),
            inv,
            None,
            tank,
            slot,
            false,
            false,
            None,
            false,
            0,
            None,
            None,
            Some(0),
            None,
        );
        assert!(
            committed.is_some(),
            "unrelated world changes must not invalidate a targetless full-health ground SteadyFoot"
        );
        // Conversely, `DEP_HAS_TARGET` DOES invalidate on `ownership_changed`.
        let rejected = try_commit_pure_steady_foot(
            &mut sim.substrate.entities,
            &sim.bombs,
            &sim.unit_voice_visit_interest,
            &mut sim.idle_sleep,
            sim.session.binary_frame(),
            Phase1WorldInvalidation {
                ownership_changed: true,
                ..Phase1WorldInvalidation::default()
            },
            None,
            tank,
            slot,
            false,
            false,
            None,
            false,
            DEP_HAS_TARGET,
            None,
            None,
            Some(0),
            None,
        );
        assert!(
            rejected.is_none(),
            "DEP_HAS_TARGET must fall back when ownership changed"
        );
        // `DEP_HAS_QUEUED` falls back on building/structure changes (weapons-factory hold).
        assert!(
            try_commit_pure_steady_foot(
                &mut sim.substrate.entities,
                &sim.bombs,
                &sim.unit_voice_visit_interest,
                &mut sim.idle_sleep,
                sim.session.binary_frame(),
                Phase1WorldInvalidation {
                    destroyed_structure: true,
                    ..Phase1WorldInvalidation::default()
                },
                None,
                tank,
                slot,
                false,
                false,
                None,
                false,
                DEP_HAS_QUEUED,
                None,
                None,
                Some(0),
                None,
            )
            .is_none(),
            "DEP_HAS_QUEUED must fall back when a structure is destroyed"
        );
        // `DEP_HAS_TARGET` falls back when `zone_grid_changed` or when `watch_target_id`
        // was written earlier in Phase 1 (even on non-dispatch frames).
        assert!(
            try_commit_pure_steady_foot(
                &mut sim.substrate.entities,
                &sim.bombs,
                &sim.unit_voice_visit_interest,
                &mut sim.idle_sleep,
                sim.session.binary_frame(),
                Phase1WorldInvalidation {
                    zone_grid_changed: true,
                    ..Phase1WorldInvalidation::default()
                },
                None,
                tank,
                slot,
                false,
                false,
                None,
                false,
                DEP_HAS_TARGET,
                None,
                None,
                Some(0),
                None,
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
            try_commit_pure_steady_foot(
                &mut sim.substrate.entities,
                &sim.bombs,
                &sim.unit_voice_visit_interest,
                &mut sim.idle_sleep,
                sim.session.binary_frame(),
                Phase1WorldInvalidation::default(),
                None,
                tank,
                slot,
                false,
                false,
                None,
                false,
                DEP_HAS_TARGET,
                Some(foe),
                foe_slot,
                Some(0),
                None,
            )
            .is_none(),
            "watch_target_id mutated earlier in Phase 1 must fall back even with SteadyHandler::None"
        );
        // A non-dispatch turn that only checked the target's owner can
        // tolerate an unrelated write. It must still reject a capture or
        // the disappearance of that target.
        let mut try_owner_only = |target, ownership_changed| {
            let target_slot = sim.substrate.entities.slot_of(target);
            try_commit_pure_steady_foot(
                &mut sim.substrate.entities,
                &sim.bombs,
                &sim.unit_voice_visit_interest,
                &mut sim.idle_sleep,
                sim.session.binary_frame(),
                Phase1WorldInvalidation {
                    ownership_changed,
                    ..Phase1WorldInvalidation::default()
                },
                None,
                tank,
                slot,
                false,
                false,
                None,
                false,
                DEP_HAS_TARGET | DEP_TARGET_OWNER_ONLY,
                Some(target),
                target_slot,
                Some(0),
                None,
            )
        };
        assert!(try_owner_only(foe, true).is_none());
        assert!(try_owner_only(u64::MAX, false).is_none());
        assert!(try_owner_only(foe, false).is_some());
        // `SteadyHandler::Cadence` with `nav_id != target_id` falls back when `nav_id` is written.
        sim.substrate.entities.begin_pass();
        let _ = sim.substrate.entities.get_mut(nav_ent);
        assert!(
            try_commit_pure_steady_foot(
                &mut sim.substrate.entities,
                &sim.bombs,
                &sim.unit_voice_visit_interest,
                &mut sim.idle_sleep,
                sim.session.binary_frame(),
                Phase1WorldInvalidation::default(),
                None,
                tank,
                slot,
                false,
                false,
                None,
                false,
                DEP_HAS_TARGET,
                Some(foe),
                foe_slot,
                Some(0),
                Some(SteadyTurnCommit {
                    scenario_rng: &mut sim.scenario_rng,
                    turn_streams: true,
                    rules: &rules,
                    interner: &sim.interner,
                    session: &sim.session,
                    houses: &sim.houses,
                    scan_batch: &mut sim.scan_batch,
                    due_handler: SteadyHandler::Cadence {
                        mission: crate::sim::mission::MissionType::Attack,
                        half_cadence: false,
                        target_id: Some(foe),
                        nav_id: Some(nav_ent),
                        reads_approach: true,
                    },
                    passive_scan: None,
                    local_ticks: 0,
                }),
            )
            .is_none(),
            "SteadyHandler::Cadence nav_id mutated earlier in Phase 1 must fall back"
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
        // commit exercises `apply_estimated_health_recover_at_slot` as well as
        // `count_visit_and_tick_stage_at_slot`.
        sim.substrate.entities.debit_estimated_health(target_id, 10);
        sim.substrate.entities.publish_resting_marks_at_slot(
            target_slot,
            target_id,
            None,
            true,
            false,
            false,
            None,
        );
        sim.substrate.entities.publish_resting_marks_at_slot(
            watcher_slot,
            watcher_id,
            None,
            true,
            false,
            false,
            None,
        );
        sim.substrate.entities.begin_pass();

        // Lower-ID target commits purely (counting visit, ticking stage, and
        // recovering estimated health): none of these should mark `target_id`
        // written for other entities' Phase 1 target validity checks.
        assert!(!sim.substrate.entities.written_this_pass(target_id));
        let target_commit = try_commit_pure_steady_foot(
            &mut sim.substrate.entities,
            &sim.bombs,
            &sim.unit_voice_visit_interest,
            &mut sim.idle_sleep,
            10,
            Phase1WorldInvalidation::default(),
            None,
            target_id,
            target_slot,
            false,
            true,
            Some(300),
            false,
            0,
            None,
            None,
            Some(0),
            None,
        );
        assert!(target_commit.is_some(), "target commits purely");
        assert!(
            !sim.substrate.entities.written_this_pass(target_id),
            "pure steady commit must not falsely mark target written"
        );

        let watcher_commit = try_commit_pure_steady_foot(
            &mut sim.substrate.entities,
            &sim.bombs,
            &sim.unit_voice_visit_interest,
            &mut sim.idle_sleep,
            10,
            Phase1WorldInvalidation::default(),
            None,
            watcher_id,
            watcher_slot,
            false,
            false,
            None,
            false,
            DEP_HAS_TARGET,
            Some(target_id),
            Some(target_slot),
            Some(0),
            None,
        );
        assert!(
            watcher_commit.is_some(),
            "watcher targeting lower-ID pure steady Foot must commit purely instead of falling back"
        );

        // Counting a sleeping target via `owe_visit_at_slot`, waking a counted
        // infantryman via `wake_for_counted_infantry_at_slot`, stale-slot
        // `count_visit_and_tick_stage_at_slot`, and serial
        // `tick_non_building_stage_if_due` must all leave `written_this_pass`
        // false so lower-ID pure counters/wakes never cause false fallbacks.
        sim.substrate.entities.sleep_until(target_id, 50, 0);
        sim.substrate.entities.begin_pass();
        sim.substrate
            .entities
            .owe_visit_at_slot(target_slot, target_id);
        assert!(
            !sim.substrate.entities.written_this_pass(target_id),
            "owe_visit_at_slot must not mark sleeping target written"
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
