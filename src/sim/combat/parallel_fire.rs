// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Narrow-component parallel ECS Phase 3: post-movement Unit and Infantry tail,
//! firing legality, turret facing, action/sequencer checks, and idle sleep.
//!
//! Runs across worker threads without borrowing `Simulation`. Units and
//! Infantry whose firing visit does not discharge a shot, mutate world state,
//! or trigger a class side effect commit their local state deltas (optional
//! turret animation advance, pure hull/barrel facing write, ion-blast lift
//! clear, and infantry sleep update) in actor order. A Gattling's stage,
//! animation and sound use the ordinary firing update. Active shooters, Aircraft,
//! and any task that stamps the shared cell Dummy defer to the serial
//! `visit_live_object(PostMovement)` corridor.

mod changes;
pub(crate) use changes::Batch;

#[cfg(test)]
use crate::map::resolved_terrain::SharedCellDummy;
#[cfg(test)]
use crate::rules::sound_ini::SoundReference;
#[cfg(test)]
use crate::sim::world::PlanningState;
#[cfg(test)]
use std::collections::BTreeMap;

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::rules::infantry_sequence::completion_facing;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::object_type::ObjectCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::cloak_disguise::unit_disguise_update_writes_nothing;
use crate::sim::combat::TargetKind;
use crate::sim::combat::combat_weapon;
use crate::sim::combat::combat_weapon::SelectedWeapon;
use crate::sim::combat::fire_error::FireError;
use crate::sim::combat::fire_error_world::{FireSubject, ResolvedTarget};
use crate::sim::combat::gattling::{UnitFireOutcome, unit_turret_anim_advances};
use crate::sim::combat::world_fire::{
    PreparedShot, heal_weapon_drops_target, infantry_fire_frame, shot_target, try_prepare_shot,
    unit_fire_visit_admitted_entity,
};
use crate::sim::combat::world_receiver::fog_enabled_in;
use crate::sim::components::NavTargetRef;
use crate::sim::entity_store::{EntitySlot, EntityStore};
use crate::sim::ext_modules::module_claims;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::StringInterner;
use crate::sim::miner::miner_system::native_mission_is_harvest;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::SpeedRules;
use crate::sim::movement::air_movement::current_fly_height;
use crate::sim::movement::air_movement::is_high_flying;
use crate::sim::movement::ground_pose::{
    position_world_coord, query_object_cell, terrain_projection_differs,
};
use crate::sim::movement::infantry_action::{
    ActionInput, DO_PARADROP, DefaultArm, default_arm_request, guard_outside_map, movement_request,
    sequence_complete, sequencer_takes_default_arm,
};
use crate::sim::movement::jumpjet_movement::jumpjet_flight::{STATE_GROUND, STATE_TRANSLATE};
use crate::sim::movement::locomotor_owner::piggyback_end_admitted;
use crate::sim::movement::motion_query::{is_moving, is_moving_now};
use crate::sim::movement::parallel_pass::MoveCandidate;
use crate::sim::movement::turret::{facing_toward_lepton, facing_update_at_slot};
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::world::unit_post::{PureFacingWrite, compute_pure_unit_facing};
use crate::sim::world::{
    ActorView, MoveSoundPlan, PostMovePlan, ground_building_in_cell, infantry_sleep_at_slot,
};
use crate::util::fixed_math::SimFixed;

/// A fire decision Phase 3 made for a shooter it leaves to the serial walk:
/// the weapon the selection ladder chose against `target`
/// (`TechnoClass::What_Weapon_Should_I_Use @ 0x006F3330`) and the code
/// GetFireError answered for it, which the shooter's fire visit reuses while
/// neither object has been written since ([`FireAnswers`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FireAnswer {
    pub(crate) target: TargetKind,
    pub(crate) weapon_index: i32,
    pub(crate) code: FireError,
    /// Phobos `OmniFire.TurnToTarget=`: the Jumpjet locomotor aim the fire
    /// visit applies before it fires.
    pub(crate) jumpjet_facing: Option<u16>,
    /// Phobos `OmniFire.TurnToTarget=` on a non-Jumpjet: the body aim to set.
    pub(crate) body_facing: Option<u16>,
}

/// Owned by a single visit. The projectile data travels with its decision.
#[derive(Debug)]
struct FireOffer {
    shooter: u64,
    answer: FireAnswer,
    prepared: Option<Box<PreparedShot>>,
}

impl FireAnswer {
    fn target_unchanged(self, entities: &EntityStore) -> bool {
        matches!(self.target, TargetKind::Entity(id) if entities.unchanged_in_pass(id))
    }
}

/// The fire decision offered to the shooter whose deferred Phase 3 visit is
/// running (VERA-only, answers unchanged). Phase 3 decides every shooter's
/// fire from the state after movement, side by side; the serial walk then
/// visits the shooters in order, and an earlier visit can change what a
/// later decision read. The entity store stamps every write from the end of
/// the pure plans on ([`EntityStore::begin_pass`]): those write only an
/// object's own turret animation, facing, fear, sleep and ion-blast lift,
/// none of which a fire decision reads, and a pure Gattling's tail its own
/// stage, value, latch and `+0x148`. A decision reads a stage only of its
/// own shooter (the weapon it picks), and a shooter with a pure plan has no
/// decision this pass; none reads another object's Gattling state. Nor does one read the estimated
/// health a shot debits, which stamps nothing
/// (`EntityStore::debit_estimated_health`). A shooter is offered its
/// decision only if no earlier visit has written it or its target, and its
/// fire visit takes it only while the target is still unwritten; otherwise
/// it decides again. Its own visit's writes before it asks (the ion-blast
/// lift clear, fear decay, a Mirage's disguise update) are again none a
/// fire decision reads. A cell
/// target is never offered, since the stamps cover only objects, nor a
/// decision that read other state an earlier visit can change
/// (`answer_reads_only_stamped`), nor one whose lookups wrote the shared
/// cell Dummy: the visit's own lookups would stamp it again over what the
/// visits before it left. Debug
/// builds decide again every time, apart from the Dummy, and check the
/// answers match. Never saved or hashed; a copy of the world starts without
/// one.
#[derive(Debug, Default)]
pub struct FireAnswers {
    /// Gattling tails the passes planned side by side so far
    /// ([`GattlingTail`]), and those that charge the stage, for sim-bench
    /// and tests.
    gattling_tails: (u64, u64),
    offered: Option<FireOffer>,
    /// Decisions offered and decisions taken so far, for sim-bench.
    counts: (u64, u64),
    /// Infantrymen whose action's loop was over that the pass planned side
    /// by side so far ([`PostTurnPlan::PureInfantry`]'s `loop_over`), for
    /// sim-bench and tests.
    finished_loops: u64,
    /// Infantrymen whose failed-path byte was set that the pass planned side
    /// by side so far ([`PostTurnPlan::PureInfantry`]'s `blocked`), for
    /// sim-bench and tests.
    blocked_men: u64,
    /// `CanDisguise=` Units whose disguise update wrote nothing that the
    /// pass planned side by side so far ([`PostTurnPlan::PureUnit`]'s
    /// `disguiser`), for sim-bench and tests.
    disguisers: u64,
    /// Infantrymen whose turn set their team's leaving-map byte that the
    /// pass planned side by side so far ([`PostTurnPlan::PureInfantry`]'s
    /// `latch_team`), for sim-bench and tests.
    team_latches: u64,
    /// Tests: offer nothing, so every fire visit decides again.
    #[cfg(test)]
    off: bool,
    /// Tests: number of shots emitted using a worker-precomputed `PreparedShot`.
    #[cfg(test)]
    prepared_hits: u64,
}

impl Clone for FireAnswers {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl FireAnswers {
    /// Count one pass's planned Gattling tails.
    pub(crate) fn note_gattling_tails(&mut self, tails: &[GattlingTail]) {
        let charging = tails
            .iter()
            .filter(|tail| {
                crate::sim::combat::gattling::unit_fire_tail(tail.outcome)
                    == crate::sim::combat::gattling::StageCall::Increase
            })
            .count();
        self.gattling_tails.0 += tails.len() as u64;
        self.gattling_tails.1 += charging as u64;
    }

    /// How many Gattling tails the passes planned side by side so far, and
    /// how many of them charged the stage (`IncreaseGattlingStage`).
    pub(crate) fn gattling_tails(&self) -> (u64, u64) {
        self.gattling_tails
    }

    /// Reuse a decision only while both actors still match the worker's view.
    pub(crate) fn offer_phase3(
        &mut self,
        entities: &EntityStore,
        shooter: u64,
        answer: Option<FireAnswer>,
        prepared: Option<Box<PreparedShot>>,
    ) {
        self.counts.0 += u64::from(answer.is_some());
        #[cfg(test)]
        let (answer, prepared) = if self.off {
            (None, None)
        } else {
            (answer, prepared)
        };
        self.offered = answer
            .filter(|answer| {
                entities.unchanged_in_pass(shooter) && answer.target_unchanged(entities)
            })
            .map(|answer| FireOffer {
                shooter,
                answer,
                prepared,
            });
    }

    /// Tests: offer nothing from here on.
    #[cfg(test)]
    pub(crate) fn turn_off_for_test(&mut self) {
        self.off = true;
    }

    /// How many decisions were offered and how many taken so far.
    pub(crate) fn counts(&self) -> (u64, u64) {
        self.counts
    }

    /// How many infantrymen whose action's loop was over the passes planned
    /// side by side so far.
    pub(crate) fn finished_loops(&self) -> u64 {
        self.finished_loops
    }

    /// How many infantrymen whose failed-path byte was set the passes
    /// planned side by side so far.
    pub(crate) fn blocked_men(&self) -> u64 {
        self.blocked_men
    }

    /// How many `CanDisguise=` Units the passes planned side by side so far.
    pub(crate) fn disguisers(&self) -> u64 {
        self.disguisers
    }

    /// How many infantrymen whose turn set their team's leaving-map byte the
    /// passes planned side by side so far.
    pub(crate) fn team_latches(&self) -> u64 {
        self.team_latches
    }

    /// Drop the offer, once its visit has ended.
    pub(crate) fn withdraw(&mut self) {
        self.offered = None;
    }

    #[cfg(test)]
    pub(crate) fn note_prepared_hit(&mut self) {
        self.prepared_hits += 1;
    }

    /// Tests: number of shots emitted through a worker-precomputed `PreparedShot`.
    #[cfg(test)]
    pub(crate) fn prepared_hits_for_test(&self) -> u64 {
        self.prepared_hits
    }

    /// Take the Phase 3 decision and any worker-precomputed `PreparedShot`
    /// offered to `shooter` against `target`.
    pub(crate) fn take_with_prepared(
        &mut self,
        entities: &EntityStore,
        shooter: u64,
        target: TargetKind,
    ) -> Option<(FireAnswer, Option<Box<PreparedShot>>)> {
        let FireOffer {
            answer, prepared, ..
        } = self.offered.take_if(|offer| offer.shooter == shooter)?;
        let holds = answer.target == target && answer.target_unchanged(entities);
        self.counts.1 += u64::from(holds);
        holds.then_some((answer, prepared))
    }
}

#[cfg(test)]
thread_local! {
    static SERIAL_GATTLING_TAIL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static SERIAL_DEFAULT_ARM: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static SERIAL_BLOCKED_ENTRY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static SERIAL_DISGUISE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Tests: on this thread, leave every Gattling unit's post-movement turn to
/// the serial walk, as before its tail was planned.
#[cfg(test)]
pub(crate) fn serial_gattling_tail_for_test(serial: bool) {
    SERIAL_GATTLING_TAIL.set(serial);
}

/// Tests: on this thread, leave every infantryman whose sequence completed
/// to the serial walk, as before the default arm was planned.
#[cfg(test)]
pub(crate) fn serial_default_arm_for_test(serial: bool) {
    SERIAL_DEFAULT_ARM.set(serial);
}

/// Whether Gattling units go to the serial walk (tests only). The planner
/// runs on worker threads, so [`compute_post_move_and_turn_batch`] (and the
/// test-only [`compute_post_turn_batch`]) read the switch on the thread that
/// starts the pass.
#[cfg(test)]
fn serial_gattling_tail() -> bool {
    SERIAL_GATTLING_TAIL.get()
}

#[cfg(not(test))]
const fn serial_gattling_tail() -> bool {
    false
}

/// Tests: on this thread, leave every infantryman with a NavCom whose
/// failed-path byte is set to the serial walk, as before such men were
/// planned.
#[cfg(test)]
pub(crate) fn serial_blocked_entry_for_test(serial: bool) {
    SERIAL_BLOCKED_ENTRY.set(serial);
}

/// Tests: on this thread, leave every `CanDisguise=` Unit to the serial
/// walk, as before its disguise update was planned.
#[cfg(test)]
pub(crate) fn serial_disguise_for_test(serial: bool) {
    SERIAL_DISGUISE.set(serial);
}

/// The test switches, read on the calling thread for the planners on the
/// workers.
#[derive(Clone, Copy)]
struct PlanSwitches {
    serial_gattling: bool,
    default_arm: bool,
    blocked_entry: bool,
    disguise: bool,
    latched_choice_counting: bool,
}

/// A firing decision whose stage and sound still run in actor order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GattlingTail {
    pub(crate) id: u64,
    pub(crate) outcome: UnitFireOutcome,
}

/// Deterministic Phase 3 plan for one surviving `MoveCandidate`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum PostTurnPlan {
    /// Unit post-movement turn has no world side effects beyond optional local
    /// ion-blast lift clear, `+0x148` turret animation advance, pure facing
    /// and a Gattling's tail.
    PureUnit {
        slot: EntitySlot,
        clear_ion_lift: bool,
        advance_turret_anim: bool,
        facing_write: Option<PureFacingWrite>,
        /// Phobos: a firing jumpjet's locomotor facing destination.
        jumpjet_facing: Option<u16>,
        gattling: Option<UnitFireOutcome>,
        /// A `CanDisguise=` Unit, whose disguise update writes nothing.
        disguiser: bool,
    },
    /// Infantry post-movement turn has no world side effects beyond optional
    /// fear decay, firing-latch clear, pure sequencer/locomotion `Do_Action`,
    /// sleep state recording and his team's leaving-map latch.
    PureInfantry {
        slot: EntitySlot,
        decrement_fear: bool,
        clear_firing_latch: bool,
        snap_facing: Option<u8>,
        action: Option<(i32, i32)>,
        sleep: Option<(u32, u8)>,
        /// His action's loop was over and the sequencer's default arm ran
        /// side by side.
        loop_over: bool,
        /// His failed-path byte (`+0x6DC`) was set, with a NavCom.
        blocked: bool,
        /// He stands in the playfield and his team's leaving-map byte is
        /// clear, so his turn sets it again. The commit sets it after the
        /// pure plans and ahead of the deferred visits, in candidate order
        /// (`Batch::team_latches`). These writes only ever set the byte,
        /// so their order among themselves leaves the same team.
        latch_team: bool,
    },
    /// Needs serial `visit_live_object(PostMovement)`.
    Deferred,
    /// Needs the serial visit, whose fire visit is offered this decision
    /// ([`FireAnswers`]).
    DeferredFire(FireAnswer),
    /// Needs the serial visit, whose fire visit is offered both the fire
    /// decision and precomputed standard-projectile shot parameters.
    DeferredPrepared(FireAnswer, Box<PreparedShot>),
}

impl PostTurnPlan {
    /// A dummy write needs an ordered visit. Even a read prevents
    /// reusing a fire answer after earlier visits can have written it.
    fn after_query(self, stamped: bool, touched: bool) -> Self {
        match self {
            _ if stamped => Self::Deferred,
            Self::DeferredFire(_) | Self::DeferredPrepared(..) if touched => Self::Deferred,
            plan => plan,
        }
    }
}

/// Phobos `UnitClass_UpdateFiring_OmniFireTurnToTarget @ 0x00736E6E`:
/// `GetFireError` must answer OK or REARM, the unit must be turretless,
/// the selected weapon must be `OmniFire=yes`, the type or global
/// `OmniFire.TurnToTarget=` must allow it, and the unit must not be moving.
/// `true` selects the Jumpjet locomotor aim; `false` the body's PrimaryFacing.
pub(crate) fn omni_fire_turn(
    entity: &GameEntity,
    body_facing: crate::sim::movement::FacingClass,
    mission: crate::sim::mission::MissionCom,
    obj: &crate::rules::object_type::ObjectType,
    selected: Option<&SelectedWeapon<'_>>,
    rules: &RuleSet,
    speed_rules: SpeedRules<'_>,
    binary_frame: u32,
    code: FireError,
    target: (u16, u16, SimFixed, SimFixed),
) -> Option<(bool, u16)> {
    if !matches!(code, FireError::Ok | FireError::Rearm) {
        return None;
    }
    // Phobos `FootExt::CannotMove`: a stationary Vehicle turns neither its
    // hull nor a Jumpjet's locomotion facing, even for OmniFire.
    if rules.fixed_vehicle_for(obj) {
        return None;
    }
    if code == FireError::Rearm && !rules.no_turret_track_target_for(obj) {
        return None;
    }
    let weapon = selected?.weapon;
    if !weapon.omni_fire
        || !rules.phobos()
        || !weapon
            .omni_fire_turn_to_target
            .unwrap_or(rules.general.omni_fire_turn_to_target)
        || is_moving_now(entity, body_facing, speed_rules, binary_frame)
        || entity.is_warping_in()
        || obj.turret_spins
        || obj.has_turret
    {
        return None;
    }
    if (obj.deploy_fire || obj.deploy_fire_weapon == selected?.index)
        && mission.current().known() == Some(crate::sim::mission::MissionType::Unload)
    {
        return None;
    }
    let jumpjet = entity
        .locomotor
        .as_ref()
        .is_some_and(|locomotor| locomotor.active_kind() == LocomotorKind::Jumpjet);
    let facing = facing_toward_lepton(
        entity.position.rx(),
        entity.position.ry(),
        entity.position.sub_x(),
        entity.position.sub_y(),
        target.0,
        target.1,
        target.2,
        target.3,
    );
    // Native compares `GetRealFacing()` before writing the facing. `set`
    // is already a no-op for an equal desired word; this keeps the
    // non-Jumpjet answer from being reported as a turn at all.
    if !jumpjet && body_facing.current(binary_frame) == facing {
        return None;
    }
    Some((jumpjet, facing))
}

fn current_plan_switches() -> PlanSwitches {
    #[cfg(test)]
    {
        PlanSwitches {
            serial_gattling: serial_gattling_tail(),
            default_arm: !SERIAL_DEFAULT_ARM.get(),
            blocked_entry: !SERIAL_BLOCKED_ENTRY.get(),
            disguise: !SERIAL_DISGUISE.get(),
            latched_choice_counting:
                crate::sim::combat::world_fire::latched_choice::is_counting_for_test(),
        }
    }
    #[cfg(not(test))]
    {
        PlanSwitches {
            serial_gattling: serial_gattling_tail(),
            default_arm: true,
            blocked_entry: true,
            disguise: true,
            latched_choice_counting: false,
        }
    }
}

/// Evaluate Phase 2 post-move (`foot_body_frame_due`, `MoveSound`) and Phase 3
/// post-turn (`PostTurnPlan`) together in one parallel sweep over `candidates`,
/// loading each surviving `GameEntity` once instead of twice and reusing
/// `batch`'s pre-allocated pages.
pub(crate) fn compute_post_move_and_turn_batch_into(
    view: &ActorView<'_>,
    candidates: &[MoveCandidate],
    batch: &mut changes::Batch,
) {
    batch.build_into(candidates, view.dummy, post_planner(view, candidates));
}

fn post_planner<'a>(
    view: &'a ActorView<'_>,
    candidates: &'a [MoveCandidate],
) -> impl Fn(
    &mut crate::map::resolved_terrain::DetachedRun,
    usize,
) -> (Option<PostMovePlan>, PostTurnPlan)
+ Sync
+ 'a {
    let world = &view.world;
    let switches = current_plan_switches();
    let speed_rules = SpeedRules::new(view.rules, world.interner, world.houses);
    let binary_frame = world.session.binary_frame();
    move |detached, idx| {
        if let Some(ahead) = candidates.get(idx + 4) {
            world.entities.warm_at_slot(ahead.slot);
        }
        let candidate = candidates[idx];
        if candidate.ended() {
            return (None, PostTurnPlan::Deferred);
        }
        let Some((slot, entity)) = world.entities.get_at_slot(candidate.slot, candidate.id) else {
            return (None, PostTurnPlan::Deferred);
        };
        let status = world.entities.status_at(slot);
        if !status.is_active() {
            return (None, PostTurnPlan::Deferred);
        }
        let quiet = candidate.entered_quiet && world.entities.is_quiet_at(slot);
        let (post_move, move_sound_active_after) = if quiet {
            (
                PostMovePlan::STILL,
                world.entities.move_sound_at(slot).is_active(),
            )
        } else {
            detached.scope_detached(|| {
                PostMovePlan::read(
                    world.entities,
                    slot,
                    entity,
                    world.interner.object_type(entity.type_ref(), view.rules),
                    speed_rules,
                    view.rules,
                    world.terrain,
                    binary_frame,
                    candidate.admitted(),
                    None,
                )
            })
        };
        let post_turn = if cfg!(feature = "debug-tools") {
            PostTurnPlan::Deferred
        } else {
            let (plan, stamped, touched) = detached.scope_touches(|| {
                compute_post_turn_one_resolved(
                    view,
                    candidate.id,
                    slot,
                    entity,
                    quiet,
                    move_sound_active_after,
                    speed_rules,
                    switches,
                    true,
                )
            });
            plan.after_query(stamped, touched)
        };
        (Some(post_move), post_turn)
    }
}

/// Evaluate all Phase 3 candidates in parallel inside `SharedCellDummy::`
/// `detached_stamps`, deferring any candidate that emits world effects or
/// stamps the shared cell Dummy.
#[cfg(test)]
pub(crate) fn compute_post_turn_batch(
    view: &ActorView<'_>,
    candidates: &[MoveCandidate],
    post_survived: &[bool],
) -> Vec<PostTurnPlan> {
    let world = &view.world;
    let switches = current_plan_switches();
    let speed_rules = SpeedRules::new(view.rules, world.interner, world.houses);
    crate::sim::parallel::filter_map_indices(candidates.len(), |idx| {
        let candidate = candidates[idx];
        let survived = post_survived.get(idx).copied().unwrap_or(false);
        if !survived || cfg!(feature = "debug-tools") {
            return Some(PostTurnPlan::Deferred);
        }
        let Some((slot, entity)) = world.entities.get_at_slot(candidate.slot, candidate.id) else {
            return Some(PostTurnPlan::Deferred);
        };
        let status = world.entities.status_at(slot);
        if !status.is_active() {
            return Some(PostTurnPlan::Deferred);
        }
        let quiet = candidate.entered_quiet && world.entities.is_quiet_at(slot);
        let move_sound_active = world.entities.move_sound_at(slot).is_active();
        let (plan, stamped, touched) = view.dummy.detached_touches(|| {
            compute_post_turn_one_resolved(
                view,
                candidate.id,
                slot,
                entity,
                quiet,
                move_sound_active,
                speed_rules,
                switches,
                false,
            )
        });
        Some(plan.after_query(stamped, touched))
    })
}

/// Apply all pure Phase 3 plans in exact `candidates` order and return the
/// indices of deferred candidates with the fire decisions made for them
/// (plus optional pure Foot ids whose looping sound position must update
/// when a sound boundary is active, and the pure Gattlings' tails for the
/// caller to run, in the same order).
#[cfg(all(test, tests_sim_combat_d_z))]
#[allow(clippy::type_complexity)]
pub(crate) fn apply_pure_post_turn_batch(
    entities: &mut EntityStore,
    binary_frame: u32,
    idle_sleep_on: bool,
    collect_sound_ids: bool,
    candidates: &[MoveCandidate],
    plans: impl IntoIterator<Item = impl std::borrow::Borrow<PostTurnPlan>>,
) -> (
    Vec<(usize, Option<FireAnswer>)>,
    Vec<(EntitySlot, u64)>,
    Vec<GattlingTail>,
) {
    let mut deferred = Vec::new();
    let mut sound_updates = Vec::new();
    let mut gattling_tails = Vec::new();
    for (idx, (&candidate, plan)) in candidates.iter().zip(plans).enumerate() {
        match plan.borrow() {
            &PostTurnPlan::PureUnit {
                slot,
                clear_ion_lift,
                advance_turret_anim,
                facing_write,
                jumpjet_facing,
                gattling,
                disguiser: _,
            } => {
                if let Some(outcome) = gattling {
                    gattling_tails.push(GattlingTail {
                        id: candidate.id,
                        outcome,
                    });
                }
                if collect_sound_ids {
                    sound_updates.push((slot, candidate.id));
                }
                if clear_ion_lift {
                    entities.clear_ion_blast_lift_at_slot(slot, candidate.id);
                }
                if advance_turret_anim {
                    entities.advance_turret_anim_frame_at_slot(slot, candidate.id);
                }
                if let Some(write) = facing_write {
                    entities.apply_pure_unit_facing_at_slot(slot, candidate.id, write);
                }
                if let Some(facing) = jumpjet_facing
                    && let Some(locomotor) = entities
                        .get_mut(candidate.id)
                        .and_then(|entity| entity.locomotor.as_mut())
                {
                    locomotor.aim_jumpjet_facing(facing, binary_frame);
                }
            }
            &PostTurnPlan::PureInfantry {
                slot,
                decrement_fear,
                clear_firing_latch,
                snap_facing,
                action,
                sleep,
                loop_over: _,
                blocked: _,
                // The team's latch is the world caller's (`Batch::team_latches`).
                latch_team: _,
            } => {
                if collect_sound_ids {
                    sound_updates.push((slot, candidate.id));
                }
                if decrement_fear || clear_firing_latch || snap_facing.is_some() || action.is_some()
                {
                    entities.apply_pure_infantry_turn_at_slot(
                        slot,
                        candidate.id,
                        binary_frame,
                        decrement_fear,
                        clear_firing_latch,
                        snap_facing,
                        action,
                    );
                }
                if idle_sleep_on {
                    entities.record_sleep_after_turn_at_slot(
                        slot,
                        candidate.id,
                        binary_frame,
                        sleep,
                    );
                }
            }
            PostTurnPlan::Deferred => deferred.push((idx, None)),
            &PostTurnPlan::DeferredFire(answer)
            | &PostTurnPlan::DeferredPrepared(answer, _) => deferred.push((idx, Some(answer))),
        }
    }
    (deferred, sound_updates, gattling_tails)
}

fn answer_reads_only_stamped(
    view: &ActorView<'_>,
    shooter: &GameEntity,
    shooter_on_bridge: bool,
    answer: &FireAnswer,
) -> bool {
    let world = &view.world;
    PairReads {
        entities: world.entities,
        spawn_managers: world.spawn_managers,
        interner: world.interner,
        session: world.session,
        rules: view.rules,
    }
    .covers(
        shooter,
        shooter_on_bridge,
        answer.target,
        answer.weapon_index,
    )
}

/// Read dependencies shared by the target scan and the combat phase.
pub struct PairReads<'a> {
    pub entities: &'a EntityStore,
    pub spawn_managers: &'a crate::sim::spawn_manager::SpawnManagerStore,
    pub interner: &'a StringInterner,
    pub session: &'a ScenarioSession,
    pub rules: &'a RuleSet,
}

impl PairReads<'_> {
    /// Reuse a pair only when changes to other actors cannot affect
    /// the answer. Transports, sensors, launched spawns, different bridge
    /// levels and bomb handoffs need live queries. Mods can also read a
    /// supporting building, a solid obstacle or the house balance.
    ///
    /// The combat phase samples walls and cliffs at phase start. Target
    /// scans additionally recheck terrain and overlay revisions.
    pub fn covers(
        &self,
        shooter: &GameEntity,
        shooter_on_bridge: bool,
        target: TargetKind,
        weapon_index: i32,
    ) -> bool {
        // A transport is a third actor. Its effects can change range
        // after planning, even when aircraft unload left only the link.
        if self.spawn_managers.get(shooter.stable_id()).is_some()
            || shooter.passenger_role().transporter().is_some()
        {
            return false;
        }
        if self.rules.ares()
            && (shooter.passenger_role().inside_transport_id().is_some()
                || shooter.seldom.ares.ares_prism.support_target().is_some())
        {
            return false;
        }
        let Some(weapon) = self
            .interner
            .object_type(shooter.type_ref(), self.rules)
            .and_then(|obj| {
                combat_weapon::get_weapon(
                    shooter,
                    obj,
                    weapon_index,
                    self.entities,
                    self.rules,
                    self.interner,
                )
            })
        else {
            return false;
        };
        if self.rules.kratos() && !weapon.dont_need_money && weapon.no_money_no_talk != 0 {
            return false;
        }
        if self.rules.ares()
            && self
                .rules
                .weapon_projectile(weapon)
                .is_some_and(|projectile| projectile.bullet_type_ext.subject_to_solid)
        {
            return false;
        }
        let bomb_shot = self
            .rules
            .weapon_warhead(weapon)
            .is_none_or(|warhead| warhead.ivan_bomb || warhead.bomb_disarm);
        if bomb_shot {
            return false;
        }
        let TargetKind::Entity(id) = target else {
            return false;
        };
        let Some((target, target_status)) = self.entities.get_with_status(id) else {
            return false;
        };
        if target_status.on_bridge() != shooter_on_bridge {
            return false;
        }
        let Some(obj) = self.interner.object_type(target.type_ref(), self.rules) else {
            return false;
        };
        let invisible = obj.invisible
            || target.category().is_structure() && obj.invisible_in_game;
        let owned = crate::sim::world::shared_owned_by_current_house(self.session, target);
        ![false, true].into_iter().any(|sensed| {
            target.visual_character(
                obj.cloaking_stages(self.rules.general.cloaking_stages),
                invisible,
                owned,
                crate::sim::cloak_disguise::VisualCharacterQuery::sensor(true, sensed, false),
            ) == 5
        })
    }
}

fn compute_post_turn_one_resolved(
    view: &ActorView<'_>,
    stable_id: u64,
    slot: EntitySlot,
    entity: &GameEntity,
    quiet: bool,
    move_sound_active: bool,
    speed_rules: SpeedRules<'_>,
    switches: PlanSwitches,
    prepare_shots: bool,
) -> PostTurnPlan {
    if !quiet && entity.ai_frozen(view.world.entities.status_at(slot)) {
        return PostTurnPlan::Deferred;
    }
    match entity.category() {
        EntityCategory::Unit => compute_pure_unit(
            view,
            stable_id,
            slot,
            entity,
            quiet,
            speed_rules,
            switches,
            prepare_shots,
        ),
        EntityCategory::Infantry => compute_pure_infantry(
            view,
            stable_id,
            slot,
            entity,
            quiet,
            move_sound_active,
            speed_rules,
            switches,
            prepare_shots,
        ),
        _ => PostTurnPlan::Deferred,
    }
}

/// Shared Foot post-movement checks (`object_turn.rs` lines 2683-2716).
/// Returns `false` if any shared Foot callback would run and require deferral.
fn shared_foot_tail_is_pure(
    view: &ActorView<'_>,
    entity: &GameEntity,
    status: crate::sim::entity_store::HotStatus,
    quiet: bool,
) -> bool {
    if (!quiet && entity.falling_edge_pending())
        || entity.sinking().sound_edge_pending()
        || entity.crash.sound_edge_pending()
    {
        return false;
    }
    let binary_frame = view.world.session.binary_frame();
    if binary_frame & 0x3F == 0x3F
        && entity.navigation.nav_com().is_none()
        && !status.on_bridge()
        && let Some(terrain) = view.world.terrain
    {
        let cells = NativeCellQuery::canonical(terrain);
        let location = position_world_coord(&entity.position);
        let cell = query_object_cell(&cells, location);
        if cells.ground_fields(cell).1 == 0
            && terrain_projection_differs(&cells, [location.x, location.y])
            && current_fly_height(entity, status.on_bridge(), Some(terrain)) == 0
        {
            return false;
        }
    }
    if piggyback_end_admitted(entity) {
        return false;
    }
    if !quiet
        && ((!entity.is_warping_in() && entity.pending_entry().is_some())
            || entity.parasite().eater().is_some())
    {
        return false;
    }
    true
}

fn compute_pure_unit(
    view: &ActorView<'_>,
    stable_id: u64,
    slot: EntitySlot,
    entity: &GameEntity,
    quiet: bool,
    speed_rules: SpeedRules<'_>,
    switches: PlanSwitches,
    prepare_shots: bool,
) -> PostTurnPlan {
    let world = &view.world;
    let status = world.entities.status_at(slot);
    let health = world.entities.health_at(slot);
    let mission = world.entities.mission_at(slot);
    if !shared_foot_tail_is_pure(view, entity, status, quiet) {
        return PostTurnPlan::Deferred;
    }
    let Some(obj) = world.interner.object_type_in_category(
        entity.type_ref(),
        ObjectCategory::Vehicle,
        view.rules,
    ) else {
        return PostTurnPlan::Deferred;
    };
    // The disguise update follows the Foot tail (`0x0073649C`) and
    // precedes the firing suffix; a Unit it writes, or one that draws its
    // pick, goes to the serial walk, which runs it.
    let disguiser = obj.can_disguise && !obj.perma_disguise;
    if (disguiser
        && !(switches.disguise
            && unit_disguise_update_writes_nothing(
                world.occupancy,
                world.entities,
                world.interner,
                world.session,
                world.alliances,
                world.terrain,
                stable_id,
                view.rules,
            )))
        || entity.sinking().is_active()
        || obj.small_visceroid
        || obj.large_visceroid
        || (obj.is_limpet_drone && world.entities.stage_at(slot).value() >= 10)
    {
        return PostTurnPlan::Deferred;
    }
    if !quiet
        && !native_mission_is_harvest(mission)
        && view
            .miners
            .get(stable_id)
            .is_some_and(|miner| miner.harvesting())
    {
        return PostTurnPlan::Deferred;
    }
    let binary_frame = world.session.binary_frame();
    let now = binary_frame as i32;
    // The Reload (`0x00736689`) and the second Ready/Commence
    // (`0x007366FD`) follow the fire visit. Of what the planned visit
    // writes, only the hull's facing reaches either: readiness asks whether
    // the hull turns (checked with the facing write below).
    // Only a Drive/Ship vehicle whose `LOCOMOTOR_RESTS` proof is set answers
    // `is_moving` false: `ground_process_rests` rules out the locomotor,
    // destination and head that the query reads. A `QUIET`-only mark (or
    // Walk/Mech) may still report moving or a missing locomotor.
    let locomotor_rests = quiet
        && world.entities.is_locomotor_resting_at(slot)
        && entity.locomotor.as_ref().is_some_and(|locomotor| {
            matches!(
                locomotor.active_kind(),
                LocomotorKind::Drive | LocomotorKind::Ship
            )
        });
    let reload_writes = if locomotor_rests {
        entity.reload_unit_ammo_writes_when_locomotor_rests(obj, now)
    } else {
        entity.reload_unit_ammo_writes(obj, now, crate::sim::movement::motion_query::is_moving)
    };
    if reload_writes || queued_mission_commences_after_move(view, mission, stable_id) {
        return PostTurnPlan::Deferred;
    }
    // `unit_ai_seek_repair` (`unit_repair_seek.rs:212-238`) runs on `frame & 0xF == 0`
    // for damaged AI units on Guard/AreaGuard. A quiet unit's health is still
    // full (`quiet_candidate`), so the damaged gate cannot fire.
    if !quiet && binary_frame & 0xF == 0 {
        let current = mission.current();
        let area_guard = current == MissionId::from_known(MissionType::AreaGuard);
        let guard_or_area = area_guard || current == MissionId::from_known(MissionType::Guard);
        if guard_or_area
            && health.current() < obj.strength
            && !(entity.archive_target().is_some() && !area_guard)
            && !obj.harvester
            && !obj.weeder
            && world
                .houses
                .get(&entity.owner())
                .is_some_and(|house| !house.is_controlled_by_human(world.session.rule_policy()))
            && !module_claims(
                world.houses,
                view.ext_modules,
                entity.owner(),
                vera20k_wasm_ext_abi::DOMAIN_FORCES,
            )
        {
            return PostTurnPlan::Deferred;
        }
    }
    // `unit_ai_nudge_off_refinery_pad` (`miner_system.rs:389-398`).
    if obj.harvester
        && world
            .houses
            .get(&entity.owner())
            .is_some_and(|house| !house.is_controlled_by_human(world.session.rule_policy()))
        && now.wrapping_sub(mission.mission_start_frame() as i32) > 300
        && is_moving(entity) == Some(false)
    {
        return PostTurnPlan::Deferred;
    }

    let clear_ion_lift = world.entities.ion_blast_lift_pixels_at(slot) != 0;
    if quiet || !unit_fire_visit_admitted_entity(entity, status, health, view.rules) {
        return PostTurnPlan::PureUnit {
            slot,
            clear_ion_lift,
            advance_turret_anim: false,
            facing_write: None,
            jumpjet_facing: None,
            gattling: None,
            disguiser,
        };
    }
    if obj.is_gattling && switches.serial_gattling {
        return PostTurnPlan::Deferred;
    }

    let mut fire_code: Option<FireError> = None;
    let initial_latch = world.entities.turret_rotation_latch_at(slot);
    let mut shot_facing = None;
    let mut pre_barrel_dest: Option<u16> = None;
    let mut fire_hull: Option<u16> = None;
    let mut jumpjet_facing: Option<u16> = None;

    if let Some(target) = shot_target(world.entities.attack_target_at(slot), None) {
        let sonic_blocked = world.active_wave_links.wave_of(stable_id).is_some()
            && combat_weapon::own_primary(entity, obj, view.rules)
                .is_some_and(|weapon| weapon.is_sonic);
        if !sonic_blocked {
            let Some(((target_rx, target_ry, target_sub_x, target_sub_y), resolved_entity)) =
                resolve_live_target(view, target)
            else {
                return PostTurnPlan::Deferred;
            };
            let Some(shot) =
                Shot::select(view, slot, entity, obj, mission, target, resolved_entity)
            else {
                return PostTurnPlan::Deferred;
            };
            let selected = &shot.selected;
            let weapon_index = shot.subject.weapon_index;
            let code = shot.code();
            if let Some(web) = selected
                .as_ref()
                .and_then(|selected| selected.warhead.webby())
                && resolved_entity
                    .actor_type()
                    .is_some_and(|(target, _)| target.web_outlasts_quarter(now, web.duration))
            {
                return PostTurnPlan::Deferred;
            }
            let jumpjet_loco = entity
                .locomotor
                .as_ref()
                .is_some_and(|locomotor| locomotor.active_kind() == LocomotorKind::Jumpjet);
            let omni_turn = omni_fire_turn(
                entity,
                world.entities.body_facing_at(slot),
                mission,
                obj,
                selected.as_ref(),
                view.rules,
                speed_rules,
                binary_frame,
                code,
                (target_rx, target_ry, target_sub_x, target_sub_y),
            );
            let (omni_jumpjet_facing, omni_body_facing) = match omni_turn {
                Some((true, facing)) => (Some(facing), None),
                Some((false, facing)) => (None, Some(facing)),
                None => (None, None),
            };
            let order = || {
                let answer = FireAnswer {
                    target,
                    weapon_index,
                    code,
                    jumpjet_facing: omni_jumpjet_facing,
                    body_facing: omni_body_facing,
                };
                shot.ordered(
                    view,
                    answer,
                    (target_rx, target_ry, target_sub_x, target_sub_y),
                    prepare_shots && omni_turn.is_none(),
                )
            };
            // The shot and the turret refer to the same live target here.
            // A held arc needs no direction unless firing turns the hull.
            let direction = || {
                facing_toward_lepton(
                    entity.position.rx(),
                    entity.position.ry(),
                    entity.position.sub_x(),
                    entity.position.sub_y(),
                    target_rx,
                    target_ry,
                    target_sub_x,
                    target_sub_y,
                )
            };
            if !initial_latch.is_set() {
                shot_facing = Some(direction());
            }
            match code {
                FireError::Ok | FireError::Cant => return order(),
                FireError::Rearm if omni_turn.is_some() => return order(),
                FireError::Cloaked => {
                    if shot.subject.in_range() {
                        return PostTurnPlan::Deferred;
                    }
                }
                FireError::Illegal => {
                    if heal_weapon_drops_target(
                        world.entities,
                        world.interner,
                        view.rules,
                        selected.as_ref().map(|selected| selected.weapon),
                        target,
                        EntityCategory::Unit,
                    ) {
                        return PostTurnPlan::Deferred;
                    }
                }
                FireError::Facing if view.rules.refused_shots_turn_as_phobos() => {
                    return PostTurnPlan::Deferred;
                }
                FireError::Facing => {
                    let dir = shot_facing.unwrap_or_else(direction);
                    if jumpjet_loco {
                        // Phobos `UnitClass_UpdateFiring_FireErrorIsFACING
                        // @ 0x00736F78`: the `Turret && !HasTurret` arm is the
                        // turreted arm because `UnitTypeClass::ReadINI
                        // @ 0x00747759` writes `HasTurret = !Turret`. It writes
                        // only SecondaryFacing. The turretless jumpjet arm turns
                        // off Cruising, Grounded also turns the body, and the
                        // turretless ordinary arm writes body and secondary
                        // only while stationary with no destination.
                        if obj.has_turret {
                            if let Some(barrel) = &entity.barrel_facing {
                                // A Wasm module's turret limit holds here too.
                                let held = entity.module_turret().unwrap_or_default();
                                pre_barrel_dest = Some(held.aim(
                                    world.entities.body_facing_at(slot).current(binary_frame),
                                    barrel.current(binary_frame),
                                    dir,
                                ));
                            }
                        } else {
                            let phase = entity
                                .locomotor
                                .as_ref()
                                .and_then(|locomotor| locomotor.jumpjet_runtime())
                                .map(|runtime| runtime.phase());
                            if phase != Some(STATE_TRANSLATE) {
                                jumpjet_facing = Some(dir);
                                if phase == Some(STATE_GROUND) {
                                    fire_hull = Some(dir);
                                }
                                if entity.barrel_facing.is_some() {
                                    pre_barrel_dest = Some(dir);
                                }
                            }
                        }
                    } else if !obj.has_turret
                        && entity.navigation.nav_com().is_none()
                        && is_moving(entity) != Some(true)
                    {
                        // The non-locomotor arm of the same hook writes the
                        // body and the secondary only while stationary with
                        // no destination; it applies to turretless units.
                        fire_hull = Some(dir);
                        if entity.barrel_facing.is_some() {
                            pre_barrel_dest = Some(dir);
                        }
                    }
                }
                FireError::Ammo
                | FireError::Rearm
                | FireError::Rotating
                | FireError::Moving
                | FireError::Range
                | FireError::Busy
                | FireError::MustDeploy => {}
            }
            fire_code = Some(code);
        }
    }

    // Only a unit that reaches its firing update reads the outcome, and
    // without a code it takes the no-target arm whatever slot 0 holds, so
    // slot 0's weapon is looked up only for a code that update reads.
    let outcome = match fire_code {
        Some(code) if combat_weapon::own_primary_named(entity, obj, view.rules) => {
            UnitFireOutcome::Code(code)
        }
        _ => UnitFireOutcome::NoTarget,
    };
    let gattling = obj.is_gattling.then_some(outcome);
    let advance_turret_anim = !obj.is_gattling && unit_turret_anim_advances(false, outcome, 0);

    let mut facing = facing_update_at_slot(
        slot,
        entity,
        world.entities,
        world.terrain_objects,
        world.terrain,
        view.rules,
        world.interner,
        binary_frame,
        shot_facing,
    );
    if fire_hull.is_some() {
        facing.hull_destination = fire_hull;
    }
    let body_facing = world.entities.body_facing_at(slot);
    let facing_write = compute_pure_unit_facing(
        entity,
        body_facing,
        initial_latch,
        pre_barrel_dest,
        &facing,
        obj.turret_rot,
        binary_frame,
        view.rules.ra2(),
        view.rules.fixed_vehicle_for(obj),
    );
    // A Drive or Ship unit whose hull turns is moving
    // (`DriveLocomotionClass::Is_Moving_Now`), and a mover is not ready to
    // commence. The second Ready/Commence asks after the facing write, which
    // can start a turn or end one (a retarget within one frame's turn), so
    // readiness asked above holds only while the write leaves the hull
    // turning or not as it was.
    if mission.queued() != MissionId::NONE
        && facing_write.is_some_and(|write| {
            write.facing_changed()
                && write.hull().is_rotating(binary_frame)
                    != body_facing.is_rotating(binary_frame)
        })
    {
        return PostTurnPlan::Deferred;
    }

    PostTurnPlan::PureUnit {
        slot,
        clear_ion_lift,
        advance_turret_anim,
        facing_write,
        jumpjet_facing,
        gattling,
        disguiser,
    }
}

/// The second Ready/Commence (`UnitClass::AI` at `0x007366FD`,
/// `InfantryClass::AI` at `0x0051BF03`) commences a queued mission
/// ([`queued_mission_commences`]): the visit goes to the serial walk. A mover
/// on another mission is not ready, and its visit stays on the plan.
///
/// [`queued_mission_commences`]: crate::sim::mission::authority::queued_mission_commences
fn queued_mission_commences_after_move(
    view: &ActorView<'_>,
    mission: crate::sim::mission::MissionCom,
    stable_id: u64,
) -> bool {
    let world = &view.world;
    mission.queued() != MissionId::NONE
        && crate::sim::mission::authority::queued_mission_commences(
            world.occupancy,
            world.entities,
            &view.miners,
            world.interner,
            world.houses,
            world.terrain,
            world.session.binary_frame(),
            stable_id,
            view.rules,
        )
}

fn compute_pure_infantry(
    view: &ActorView<'_>,
    stable_id: u64,
    slot: EntitySlot,
    entity: &GameEntity,
    quiet: bool,
    move_sound_active: bool,
    speed_rules: SpeedRules<'_>,
    switches: PlanSwitches,
    prepare_shots: bool,
) -> PostTurnPlan {
    let world = &view.world;
    let status = world.entities.status_at(slot);
    let health = world.entities.health_at(slot);
    let mission = world.entities.mission_at(slot);
    if !shared_foot_tail_is_pure(view, entity, status, quiet)
        || world.entities.ion_blast_lift_pixels_at(slot) != 0
        || guard_outside_map(
            entity,
            mission,
            world.playfield_bounds,
            world.playfield_size_height,
            world.terrain,
        )
    {
        return PostTurnPlan::Deferred;
    }
    let (Some(infantry), Some(leaf)) =
        (entity.infantry.as_ref(), entity.mission_leaf.as_infantry())
    else {
        return PostTurnPlan::Deferred;
    };
    let Some(obj) = world.interner.object_type_in_category(
        entity.type_ref(),
        ObjectCategory::Infantry,
        view.rules,
    ) else {
        return PostTurnPlan::Deferred;
    };
    let binary_frame = world.session.binary_frame();
    // Per-object Ares gates (never deferring the whole phase on `rules.ares()`):
    // Ares infantry ammo reload (`object_turn.rs:3483`) and deactivated fear
    // handling (`infantry.rs:507`).
    if view.rules.ares()
        && (entity.techno_ammo_reloads(obj, binary_frame as i32)
            || (status.is_offline() && infantry.fear_level() > 0))
    {
        return PostTurnPlan::Deferred;
    }
    // `scatter_idle_infantry_from_building` (`object_turn.rs:281-297`).
    if !status.in_limbo()
        && matches!(
            mission.effective().known(),
            Some(MissionType::Guard | MissionType::AreaGuard)
        )
        && ground_building_in_cell(world.occupancy, world.terrain, entity).is_some()
    {
        return PostTurnPlan::Deferred;
    }
    // `infantry_action_turn` early guards (`infantry_action.rs:886-968`).
    // The team's leaving-map byte, which an infantryman in the playfield sets
    // on his turn, is not one: the plan carries the write (`latch_team`).
    let latch_team =
        status.in_playfield() && world.teams.member_team_leaving_map(stable_id) == Some(false);
    if (matches!(
        entity.navigation.nav_com(),
        Some(NavTargetRef::Object { .. })
    ) && obj.thief)
        || queued_mission_commences_after_move(view, mission, stable_id)
    {
        return PostTurnPlan::Deferred;
    }

    let stage = world.entities.stage_at(slot);
    let initial_latched = leaf.firing_sequence_latch() != 0;
    // `0x0051BDE7`: a rate-zero clock unlatches `+0x68D` and requests Deployed/Ready
    // ahead of fear and fire.
    if initial_latched && stage.rate() == 0 {
        return PostTurnPlan::Deferred;
    }

    // `infantry_fear_turn` (`infantry.rs:520-715`): when fear decays without
    // refilling empty ammo (non-Ares `next_fear == 0 && ammo == 0`) or
    // triggering a prone/stand-up/panic transition, the only write is
    // `fear_level -= 1`.
    let ares_form = view.rules.ares_form();
    if ares_form && status.is_offline() && infantry.fear_level() > 0 {
        return PostTurnPlan::Deferred;
    }
    if obj.fraidycat && infantry.fear_level() != 0 {
        return PostTurnPlan::Deferred;
    }
    let Ok(fear) = crate::sim::infantry::fear_turn(
        infantry,
        entity,
        obj,
        world.session,
        world.houses,
        world.terrain,
        ares_form,
    ) else {
        return PostTurnPlan::Deferred;
    };
    if fear.refill {
        return PostTurnPlan::Deferred;
    }
    let decrement_fear = fear.decrement;
    let next_fear = fear.level;
    let sequences = world.interner.animation_sequence_in_category(
        entity.type_ref(),
        ObjectCategory::Infantry,
        view.rules,
    );
    let input = ActionInput {
        actor: entity,
        on_bridge: status.on_bridge(),
        sequences,
        movement_zone: obj.movement_zone,
        crawls: obj.crawls,
        prone_needs_no_crawls: view.rules.prone_needs_no_crawls(),
        fear: next_fear,
    };
    let plan = |current, request, force| {
        input.plan(
            current,
            request,
            force,
            health,
            world.session.game_options(),
            || {
                is_high_flying(
                    entity,
                    status,
                    world.terrain,
                    Some((view.rules, world.interner)),
                )
            },
        )
    };
    // A real posture change precedes targeting. A missing sequence or
    // an uninterruptible action leaves both the target and the clock alone.
    if let Some(posture) = fear.posture
        && plan(leaf.doing(), posture, false) != Some(None)
    {
        return PostTurnPlan::Deferred;
    }
    let mut clear_firing_latch = false;

    if initial_latched {
        match shot_target(world.entities.attack_target_at(slot), None) {
            None => {
                // `visit_without_target` (`0x00520AD2`): clears `+0x68D` only.
                clear_firing_latch = true;
            }
            Some(target) => {
                let Some((target_coords, resolved_entity)) = resolve_live_target(view, target)
                else {
                    return PostTurnPlan::Deferred;
                };
                let prone = infantry.is_prone();
                let stage_val = stage.value();
                if stage_val != infantry_fire_frame(obj, sequences, 0, prone)
                    && stage_val != infantry_fire_frame(obj, sequences, 1, prone)
                {
                    if switches.latched_choice_counting {
                        return PostTurnPlan::Deferred;
                    }
                    if !crate::sim::combat::world_fire::latched_choice::selection_is_quiet(
                        world.entities,
                        world.interner,
                        world.terrain_objects,
                        world.terrain,
                        view.rules,
                        target,
                    ) {
                        return PostTurnPlan::Deferred;
                    }
                    // Neither weapon fires on this stage and selection is quiet:
                    // fire visit is a no-op; continue straight to sequencer.
                } else {
                    let Some(shot) =
                        Shot::select(view, slot, entity, obj, mission, target, resolved_entity)
                    else {
                        return PostTurnPlan::Deferred;
                    };
                    let weapon_index = shot.subject.weapon_index;
                    if stage_val == infantry_fire_frame(obj, sequences, weapon_index, prone) {
                        let answer = FireAnswer {
                            target,
                            weapon_index,
                            code: shot.code(),
                            jumpjet_facing: None,
                            body_facing: None,
                        };
                        return shot.ordered(view, answer, target_coords, prepare_shots);
                    }
                    // Selected weapon does not fire on this stage: no-op fire visit.
                }
            }
        }
    } else if let Some(target) = shot_target(world.entities.attack_target_at(slot), None) {
        let Some((target_coords, resolved_entity)) = resolve_live_target(view, target) else {
            return PostTurnPlan::Deferred;
        };
        let Some(shot) = Shot::select(view, slot, entity, obj, mission, target, resolved_entity)
        else {
            return PostTurnPlan::Deferred;
        };
        let weapon_index = shot.subject.weapon_index;
        let selected = &shot.selected;
        match shot.code() {
            // The fire visit's first ask (`0x005206F3`); the second, after
            // the firing action, reads the state the action leaves.
            FireError::Ok => {
                let answer = FireAnswer {
                    target,
                    weapon_index,
                    code: FireError::Ok,
                    jumpjet_facing: None,
                    body_facing: None,
                };
                return shot.ordered(view, answer, target_coords, false);
            }
            FireError::Cloaked => {
                if !view.rules.ares() || shot.subject.in_range() {
                    return PostTurnPlan::Deferred;
                }
            }
            FireError::Illegal => {
                if heal_weapon_drops_target(
                    world.entities,
                    world.interner,
                    view.rules,
                    selected.as_ref().map(|selected| selected.weapon),
                    target,
                    EntityCategory::Infantry,
                ) {
                    return PostTurnPlan::Deferred;
                }
            }
            FireError::Ammo
            | FireError::Facing
            | FireError::Rearm
            | FireError::Rotating
            | FireError::Cant
            | FireError::Moving
            | FireError::Range
            | FireError::Busy
            | FireError::MustDeploy => {}
        }
    }

    // `infantry_sequencer` (`infantry_action.rs:1021-1434`).
    let doing = leaf.doing();
    if doing == DO_PARADROP && !entity.is_falling_down() {
        return PostTurnPlan::Deferred;
    }
    let complete = sequence_complete(
        sequences,
        doing,
        stage.value(),
        entity.is_webbed(binary_frame as i32),
    );
    let mut current_doing = doing;
    let mut snap_facing: Option<u8> = None;
    let mut planned_action: Option<(i32, i32)> = None;
    if complete {
        if !switches.default_arm || !sequencer_takes_default_arm(doing) {
            return PostTurnPlan::Deferred;
        }
        snap_facing = sequences
            .and_then(|set| set.infantry_action(doing))
            .and_then(|record| completion_facing(record.facing_hint));
        let DefaultArm::Request(requested) = default_arm_request(
            entity,
            world.entities.attack_target_at(slot).target().is_some(),
            doing,
        ) else {
            return PostTurnPlan::Deferred;
        };
        let Some(decision) = plan(current_doing, requested, true) else {
            return PostTurnPlan::Deferred;
        };
        if let Some((new_doing, new_rate)) = decision {
            current_doing = new_doing;
            planned_action = Some((new_doing, new_rate));
        }
    }
    if stage.changed() && obj.sequence_sounds(current_doing).next().is_some() {
        return PostTurnPlan::Deferred;
    }

    // `infantry_movement_actions` (`infantry_action.rs:1739-1999`).
    if mission.effective().known() == Some(MissionType::Move) && is_moving(entity) == Some(false) {
        return PostTurnPlan::Deferred;
    }
    if entity.navigation.nav_com().is_some()
        && ((!switches.blocked_entry && infantry.cell_entry_blocked())
            || view
                .drops_destination(stable_id, entity, status.in_playfield(), mission)
                .unwrap_or(true))
    {
        return PostTurnPlan::Deferred;
    }
    if let Some(req_move) = movement_request(
        entity,
        current_doing,
        obj.jumpjet,
        initial_latched && !clear_firing_latch,
        world.entities.body_facing_at(slot),
        speed_rules,
        binary_frame,
    ) {
        let Some(decision) = plan(current_doing, req_move, false) else {
            return PostTurnPlan::Deferred;
        };
        if let Some((move_doing, move_rate)) = decision {
            planned_action = Some((move_doing, move_rate));
        }
    }

    let sleep = if view.idle_sleep_on
        && next_fear == 0
        && !decrement_fear
        && !clear_firing_latch
        && snap_facing.is_none()
        && planned_action.is_none()
    {
        infantry_sleep_at_slot(view, slot, stable_id, move_sound_active)
    } else {
        None
    };

    PostTurnPlan::PureInfantry {
        slot,
        decrement_fear,
        clear_firing_latch,
        snap_facing,
        action: planned_action,
        sleep,
        loop_over: complete,
        blocked: entity.navigation.nav_com().is_some() && infantry.cell_entry_blocked(),
        latch_team,
    }
}

type TargetCoords = (u16, u16, SimFixed, SimFixed);
/// A target and the weapon chosen against it, from one frozen turn.
/// Infantry can check the selected firing frame before asking for the
/// firing error. The same choice supplies any shot the ordered pass needs.
struct Shot<'a> {
    subject: FireSubject<'a>,
    selected: Option<SelectedWeapon<'a>>,
    victim: ResolvedTarget<'a>,
    slot: EntitySlot,
}

impl<'a> Shot<'a> {
    fn select(
        view: &ActorView<'a>,
        slot: EntitySlot,
        entity: &'a GameEntity,
        obj: &'a crate::rules::object_type::ObjectType,
        mission: crate::sim::mission::MissionCom,
        target: TargetKind,
        victim: ResolvedTarget<'a>,
    ) -> Option<Self> {
        let world = &view.world;
        let fog = fog_enabled_in(view.receiver_fixture);
        let (weapon_index, selected) = combat_weapon::select_weapon_against_resolved(
            view.rules,
            entity,
            obj,
            &combat_weapon::attacker_facts_with_gattling_stage(
                entity,
                mission,
                obj,
                world.entities.gattling_at(slot).stage(),
            ),
            Some(&target),
            victim.actor_type(),
            world.entities,
            world.terrain_objects,
            world.overlays,
            world.session.binary_frame(),
            world.interner,
            world.terrain,
            fog.then_some(world.alliances),
        )?;
        let subject = world.fire_subject(
            view.rules,
            fog.then_some(view.fog),
            entity,
            obj,
            target,
            weapon_index,
        );
        Some(Self {
            subject,
            selected,
            victim,
            slot,
        })
    }

    fn code(&self) -> FireError {
        self.subject.fire_against(
            &self.subject.firer_part_with_slot(Some(self.slot)),
            self.victim,
            self.selected.as_ref(),
            true,
        )
    }

    /// Only hand off a choice when the ordered pass can validate all of
    /// its reads. A unit that first needs to turn and an infantryman
    /// starting a firing action both wait to prepare their actual shot.
    fn ordered(
        &self,
        view: &ActorView<'_>,
        answer: FireAnswer,
        coords: TargetCoords,
        prepare: bool,
    ) -> PostTurnPlan {
        let world = &view.world;
        let firer = self.subject.firer;
        if !answer_reads_only_stamped(
            view,
            firer,
            world.entities.status_at(self.slot).on_bridge(),
            &answer,
        ) {
            return PostTurnPlan::Deferred;
        }
        if prepare
            && answer.code == FireError::Ok
            && let Some(selected) = self.selected.as_ref()
            && let Some(target_status) = self.victim.actor_status()
            && let Some(prepared) = try_prepare_shot(
                world.entities,
                world.voxel_anims,
                world.interner,
                world.terrain_objects,
                world.session,
                world.houses,
                world.terrain,
                view.dummy,
                view.rules,
                self.slot,
                firer,
                self.subject.obj,
                world.entities.mission_at(self.slot),
                answer.target,
                coords,
                target_status,
                selected,
            )
        {
            return PostTurnPlan::DeferredPrepared(answer, Box::new(prepared));
        }
        PostTurnPlan::DeferredFire(answer)
    }
}

fn resolve_live_target<'a>(
    view: &ActorView<'a>,
    target: TargetKind,
) -> Option<(TargetCoords, ResolvedTarget<'a>)> {
    let world = &view.world;
    let victim = ResolvedTarget::read(
        Some(target),
        world.entities,
        world.terrain_objects,
        world.interner,
        view.rules,
    );
    Some((victim.live_coords(target, world.terrain)?, victim))
}

#[cfg(test)]
fn make_view<'a>(
    sim: &'a crate::sim::world::Simulation,
    rules: &'a RuleSet,
    dummy: &'a SharedCellDummy,
    custom_sounds: &'a BTreeMap<u64, SoundReference>,
    planning: &'a PlanningState,
    idle_sleep_on: bool,
) -> ActorView<'a> {
    let mut view = sim.actor_view(rules, dummy, None, false);
    view.object_custom_sounds = custom_sounds;
    view.planning = planning;
    view.idle_sleep_on = idle_sleep_on;
    view
}

/// Tests: Phase 3's plans for `ids`, each a surviving candidate that
/// entered the turn awake, against `sim` as it stands, idle sleep off.
#[cfg(test)]
pub(crate) fn plan_post_turns_for_test(
    sim: &crate::sim::world::Simulation,
    rules: &RuleSet,
    ids: &[u64],
) -> Vec<PostTurnPlan> {
    let dummy = crate::sim::world::effective_shared_cell_dummy(
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
    );
    let custom_sounds = BTreeMap::new();
    let planning = PlanningState::default();
    let view = make_view(sim, rules, &dummy, &custom_sounds, &planning, false);
    let candidates: Vec<MoveCandidate> = ids
        .iter()
        .map(|&id| {
            MoveCandidate::new(
                id,
                sim.substrate
                    .entities
                    .get_in_hot_slot(id)
                    .expect("a stored candidate")
                    .0,
                false,
            )
        })
        .collect();
    compute_post_turn_batch(&view, &candidates, &vec![true; ids.len()])
}

#[cfg(all(test, tests_sim_combat_d_z))]
mod tests {
    use super::*;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
    use crate::sim::movement::FacingClass;
    use crate::sim::movement::infantry_action::{DO_READY, DO_WALK};
    use crate::sim::world::Simulation;

    pub(super) fn combat_rules() -> RuleSet {
        combat_rules_with("")
    }

    /// [`combat_rules`] with `GATL`, a turreted Gattling tank whose stages
    /// rise every few charges: stage 0 fires `GatA` (two `Report=` loops),
    /// stage 1 `GatB` (one) and stage 2 `GatC` (none).
    pub(super) fn gattling_rules() -> RuleSet {
        let mut patch = String::from(
            "[VehicleTypes]\n7=GATL\n\
             [Weapons]\n1=GatA\n2=GatB\n3=GatC\n\
             [GATL]\nStrength=300\nArmor=heavy\nSpeed=6\nROT=5\nTurret=yes\nIsGattling=yes\n\
             TurretCount=1\nWeaponCount=6\nWeaponStages=3\nStage1=2\nStage2=4\nStage3=6\n\
             EliteStage1=1\nEliteStage2=2\nEliteStage3=3\nRateUp=1\nRateDown=1\n\
             Weapon1=GatA\nWeapon2=GatA\nWeapon3=GatB\nWeapon4=GatB\nWeapon5=GatC\nWeapon6=GatC\n\
             SpeedType=Track\nMovementZone=Normal\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n",
        );
        for (weapon, report) in [
            ("GatA", "Report=GatSpinA,GatSpinB\n"),
            ("GatB", "Report=GatSpinC\n"),
            ("GatC", ""),
        ] {
            patch.push_str(&format!(
                "[{weapon}]\nDamage=1\nROF=30\nRange=6\nProjectile=Cannon\nWarhead=AP\nSpeed=40\n{report}"
            ));
        }
        let rules = combat_rules_with(&patch);
        assert!(
            rules.object("GATL").is_some_and(|gatl| gatl.is_gattling),
            "GATL is a Gattling"
        );
        rules
    }

    /// [`combat_rules`] with `patch`'s keys laid over its sections.
    fn combat_rules_with(patch: &str) -> RuleSet {
        let mut ini = clear_ground_ini(
            "[Warheads]\n0=AP\n\
             [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [Projectiles]\n0=Cannon\n\
             [Cannon]\nSpeed=40\n\
             [Weapons]\n0=105mm\n\
             [105mm]\nDamage=50\nROF=60\nRange=6\nProjectile=Cannon\nWarhead=AP\nSpeed=40\n\
             [VehicleTypes]\n0=MTNK\n1=SEC_ONLY\n2=NO_TURR\n3=INVIS\n4=FAST_HULL\n5=JET\n6=JETT\n\
             [InfantryTypes]\n0=E1\n\
             [BuildingTypes]\n0=GAPOWR\n\
             [GAPOWR]\nStrength=750\nArmor=wood\nFoundation=2x2\nPower=100\n\
             [MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\nROT=5\nTurret=yes\nPrimary=105mm\n\
             SpeedType=Track\nMovementZone=Normal\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
             [SEC_ONLY]\nStrength=300\nArmor=heavy\nSpeed=6\nROT=5\nTurret=yes\nTurretCount=2\nWeaponCount=2\nWeapon2=105mm\n\
             SpeedType=Track\nMovementZone=Normal\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
             [NO_TURR]\nStrength=300\nArmor=heavy\nSpeed=6\nROT=5\nTurret=no\nPrimary=105mm\n\
             SpeedType=Track\nMovementZone=Normal\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
             [INVIS]\nStrength=300\nArmor=heavy\nSpeed=6\nROT=5\nTurret=yes\nPrimary=105mm\nInvisible=yes\n\
             SpeedType=Track\nMovementZone=Normal\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
             [FAST_HULL]\nStrength=300\nArmor=heavy\nSpeed=6\nROT=10\nTurret=no\nPrimary=105mm\n\
             SpeedType=Track\nMovementZone=Normal\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
             [JET]\nStrength=300\nArmor=heavy\nSpeed=6\nROT=5\nTurret=no\nPrimary=105mm\n\
             SpeedType=Hover\nMovementZone=Normal\nLocomotor={92612C46-F71F-11D1-AC9F-006008055BB5}\n\
             [JETT]\nStrength=300\nArmor=heavy\nSpeed=6\nROT=5\nTurret=yes\nPrimary=105mm\n\
             SpeedType=Hover\nMovementZone=Normal\nLocomotor={92612C46-F71F-11D1-AC9F-006008055BB5}\n\
             [E1]\nStrength=125\nArmor=none\nSpeed=4\nLocomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n",
        );
        ini.merge(&crate::rules::ini_parser::IniFile::from_str(patch));
        RuleSet::from_ini(&ini).expect("parse combat rules")
    }

    #[test]
    fn omni_fire_turn_selects_body_for_stationary_omni_weapon() {
        let rules = combat_rules_with("[105mm]\nOmniFire=yes\nOmniFire.TurnToTarget=yes\n");
        assert!(rules.phobos(), "OmniFire.TurnToTarget turns Phobos on");
        let mut sim = rival_arena(&rules, 0x42);
        let shooter = sim
            .spawn_object("NO_TURR", "Americans", 10, 10, 0, &rules)
            .expect("spawn shooter");
        let victim = sim
            .spawn_object("MTNK", "Russians", 12, 10, 0, &rules)
            .expect("spawn victim");
        let entity = sim.substrate.entities.get(shooter).expect("shooter entity");
        let target = sim.substrate.entities.get(victim).expect("victim entity");
        let weapon = rules.weapon("105mm").expect("105mm");
        let obj = rules.object("NO_TURR").expect("NO_TURR");
        let selected = SelectedWeapon::for_test(
            "105mm",
            weapon,
            rules.weapon_warhead(weapon).expect("105mm warhead"),
            combat_weapon::WeaponSlot::Primary,
            0,
        );
        let from = (
            entity.position.rx(),
            entity.position.ry(),
            entity.position.sub_x(),
            entity.position.sub_y(),
        );
        let to = (
            target.position.rx(),
            target.position.ry(),
            target.position.sub_x(),
            target.position.sub_y(),
        );
        let dir = facing_toward_lepton(from.0, from.1, from.2, from.3, to.0, to.1, to.2, to.3);
        let speed_rules = crate::sim::movement::SpeedRules::new(&rules, &sim.interner, &sim.houses);
        assert_eq!(
            omni_fire_turn(
                entity,
                sim.substrate.entities.body_facing(shooter).unwrap(),
                sim.substrate.entities.mission(shooter).unwrap(),
                obj,
                Some(&selected),
                &rules,
                speed_rules,
                sim.session.binary_frame(),
                FireError::Ok,
                to
            ),
            Some((false, dir))
        );
    }

    /// Phobos `NoTurret.TrackTarget=` is a UnitType override of the global
    /// `[General]` default; only a Rearm answer uses it.
    #[test]
    fn omni_fire_rearm_uses_the_type_no_turret_override() {
        let rules = combat_rules_with(
            "[105mm]\nOmniFire=yes\nOmniFire.TurnToTarget=yes\n\
             [NO_TURR]\nNoTurret.TrackTarget=yes\n",
        );
        let default_rules = combat_rules_with("[105mm]\nOmniFire=yes\nOmniFire.TurnToTarget=yes\n");
        assert!(!default_rules.general.no_turret_track_target);
        assert_eq!(
            default_rules
                .object("NO_TURR")
                .expect("NO_TURR")
                .no_turret_track_target,
            None
        );
        let mut sim = rival_arena(&rules, 0x43);
        let shooter = sim
            .spawn_object("NO_TURR", "Americans", 10, 10, 0, &rules)
            .expect("spawn shooter");
        let victim = sim
            .spawn_object("MTNK", "Russians", 12, 10, 0, &rules)
            .expect("spawn victim");
        let entity = sim.substrate.entities.get(shooter).expect("shooter entity");
        let target_entity = sim.substrate.entities.get(victim).expect("victim entity");
        let weapon = rules.weapon("105mm").expect("105mm");
        let obj = rules.object("NO_TURR").expect("NO_TURR");
        let selected = SelectedWeapon::for_test(
            "105mm",
            weapon,
            rules.weapon_warhead(weapon).expect("105mm warhead"),
            combat_weapon::WeaponSlot::Primary,
            0,
        );
        let to = (
            target_entity.position.rx(),
            target_entity.position.ry(),
            target_entity.position.sub_x(),
            target_entity.position.sub_y(),
        );
        let dir = facing_toward_lepton(
            entity.position.rx(),
            entity.position.ry(),
            entity.position.sub_x(),
            entity.position.sub_y(),
            to.0,
            to.1,
            to.2,
            to.3,
        );
        let speed_rules = crate::sim::movement::SpeedRules::new(&rules, &sim.interner, &sim.houses);
        assert_eq!(
            omni_fire_turn(
                entity,
                sim.substrate.entities.body_facing(shooter).unwrap(),
                sim.substrate.entities.mission(shooter).unwrap(),
                obj,
                Some(&selected),
                &rules,
                speed_rules,
                sim.session.binary_frame(),
                FireError::Rearm,
                to
            ),
            Some((false, dir))
        );
    }

    #[test]
    fn omni_fire_turn_skips_a_turreted_unit() {
        let rules = combat_rules_with("[105mm]\nOmniFire=yes\nOmniFire.TurnToTarget=yes\n");
        let mut sim = rival_arena(&rules, 0x43);
        let shooter = sim
            .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
            .expect("spawn shooter");
        let victim = sim
            .spawn_object("MTNK", "Russians", 12, 10, 0, &rules)
            .expect("spawn victim");
        let entity = sim.substrate.entities.get(shooter).expect("shooter entity");
        let target_entity = sim.substrate.entities.get(victim).expect("victim entity");
        let weapon = rules.weapon("105mm").expect("105mm");
        let obj = rules.object("MTNK").expect("MTNK");
        let selected = SelectedWeapon::for_test(
            "105mm",
            weapon,
            rules.weapon_warhead(weapon).expect("105mm warhead"),
            combat_weapon::WeaponSlot::Primary,
            0,
        );
        let to = (
            target_entity.position.rx(),
            target_entity.position.ry(),
            target_entity.position.sub_x(),
            target_entity.position.sub_y(),
        );
        let speed_rules = crate::sim::movement::SpeedRules::new(&rules, &sim.interner, &sim.houses);
        assert_eq!(
            omni_fire_turn(
                entity,
                sim.substrate.entities.body_facing(shooter).unwrap(),
                sim.substrate.entities.mission(shooter).unwrap(),
                obj,
                Some(&selected),
                &rules,
                speed_rules,
                sim.session.binary_frame(),
                FireError::Ok,
                to
            ),
            None,
            "native OmniFireTurnToTarget returns for a Turret=yes unit"
        );
    }

    #[test]
    fn reloading_tank_runs_pure_and_advances_turret_anim() {
        let rules = combat_rules();
        let mut sim = rival_arena(&rules, 0x41);
        let shooter = sim
            .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
            .expect("spawn shooter");
        let victim = sim
            .spawn_object("MTNK", "Russians", 12, 10, 0, &rules)
            .expect("spawn victim");
        // Aim turret directly at victim and put weapon on ROF cooldown -> FireError::Rearm.
        let dir = facing_toward_lepton(
            10,
            10,
            SimFixed::ZERO,
            SimFixed::ZERO,
            12,
            10,
            SimFixed::ZERO,
            SimFixed::ZERO,
        );
        let frame = sim.session.binary_frame();
        if let Some(entity) = sim.substrate.entities.get_mut(shooter) {
            entity.set_gunner_selection_for_test(1, 0);
            entity.barrel_facing = Some(FacingClass::new(dir, 5));
        }
        sim.substrate
            .entities
            .attack_target_mut_for_test(shooter)
            .unwrap()
            .set_for_test(Some(TargetKind::Entity(victim)));
        *sim.substrate
            .entities
            .body_facing_mut_for_test(shooter)
            .unwrap() = FacingClass::new(dir, 5);
        sim.substrate
            .entities
            .rearm_timer_mut_for_test(shooter)
            .unwrap()
            .start(frame as i32, 30);
        let slot = sim
            .substrate
            .entities
            .get_in_hot_slot(shooter)
            .expect("slot")
            .0;
        let candidate = MoveCandidate::new(shooter, slot, false);
        let dummy = crate::sim::world::effective_shared_cell_dummy(
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
        );
        let custom_sounds = BTreeMap::new();
        let planning = PlanningState::default();
        let plans = {
            let view = make_view(&sim, &rules, &dummy, &custom_sounds, &planning, false);
            compute_post_turn_batch(&view, &[candidate], &[true])
        };
        let PostTurnPlan::PureUnit {
            advance_turret_anim,
            ..
        } = plans[0]
        else {
            panic!("reloading tank should plan PureUnit, got {:?}", plans[0]);
        };
        assert!(advance_turret_anim, "FireError::Rearm advances +0x148");

        let before = sim.substrate.entities.turret_anim_frame_at(slot).frame();
        let (deferred, _, _) = apply_pure_post_turn_batch(
            &mut sim.substrate.entities,
            frame,
            false,
            false,
            &[candidate],
            &plans,
        );
        assert!(deferred.is_empty());
        assert_eq!(
            sim.substrate.entities.turret_anim_frame_at(slot).frame(),
            before + 1
        );
    }

    #[test]
    fn ready_to_fire_tank_defers_to_serial_fire_visit() {
        let rules = combat_rules();
        let mut sim = rival_arena(&rules, 0x42);
        let shooter = sim
            .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
            .expect("spawn shooter");
        let victim = sim
            .spawn_object("MTNK", "Russians", 12, 10, 0, &rules)
            .expect("spawn victim");
        let dir = facing_toward_lepton(
            10,
            10,
            SimFixed::ZERO,
            SimFixed::ZERO,
            12,
            10,
            SimFixed::ZERO,
            SimFixed::ZERO,
        );
        if let Some(entity) = sim.substrate.entities.get_mut(shooter) {
            entity.barrel_facing = Some(FacingClass::new(dir, 5));
        }
        sim.substrate
            .entities
            .attack_target_mut_for_test(shooter)
            .unwrap()
            .set_for_test(Some(TargetKind::Entity(victim)));
        *sim.substrate
            .entities
            .body_facing_mut_for_test(shooter)
            .unwrap() = FacingClass::new(dir, 5);
        let slot = sim
            .substrate
            .entities
            .get_in_hot_slot(shooter)
            .expect("slot")
            .0;
        let candidate = MoveCandidate::new(shooter, slot, false);
        let dummy = crate::sim::world::effective_shared_cell_dummy(
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
        );
        let custom_sounds = BTreeMap::new();
        let planning = PlanningState::default();
        let plans = {
            let view = make_view(&sim, &rules, &dummy, &custom_sounds, &planning, false);
            compute_post_turn_batch(&view, &[candidate], &[true])
        };
        // Its visit is offered the shot decided here.
        assert_eq!(
            plans[0],
            PostTurnPlan::DeferredFire(FireAnswer {
                target: TargetKind::Entity(victim),
                weapon_index: 0,
                code: FireError::Ok,
                jumpjet_facing: None,
                body_facing: None,
            })
        );
    }

    /// A shooter is offered its fire decision only while no visit so far has
    /// written it or its target, and takes it once, against the target it was
    /// made for, while that target is still unwritten. Its own visit may
    /// write it in between.
    #[test]
    fn a_fire_answer_holds_while_neither_object_is_written() {
        let rules = combat_rules();
        let mut sim = rival_arena(&rules, 0x45);
        let shooter = sim
            .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
            .expect("spawn shooter");
        let victim = sim
            .spawn_object("MTNK", "Russians", 12, 10, 0, &rules)
            .expect("spawn victim");
        let answer = FireAnswer {
            target: TargetKind::Entity(victim),
            weapon_index: 0,
            code: FireError::Ok,
            jumpjet_facing: None,
            body_facing: None,
        };
        let entities = &mut sim.substrate.entities;
        let take = |answers: &mut FireAnswers, entities: &EntityStore, id, target| {
            answers
                .take_with_prepared(entities, id, target)
                .map(|(answer, _)| answer)
        };
        let mut answers = FireAnswers::default();
        entities.begin_pass();
        answers.offer_phase3(entities, shooter, Some(answer), None);
        // Another object's visit leaves the offer, and the shooter's own
        // visit may write it before it asks.
        assert_eq!(take(&mut answers, entities, victim, answer.target), None);
        let _ = entities.get_mut(shooter);
        assert_eq!(
            take(&mut answers, entities, shooter, answer.target),
            Some(answer)
        );
        assert_eq!(take(&mut answers, entities, shooter, answer.target), None);
        // A shooter written before its offer gets none.
        answers.offer_phase3(entities, shooter, Some(answer), None);
        assert_eq!(take(&mut answers, entities, shooter, answer.target), None);
        // Another target than the decision's, then a cell target.
        entities.begin_pass();
        answers.offer_phase3(entities, shooter, Some(answer), None);
        assert_eq!(
            take(&mut answers, entities, shooter, TargetKind::Cell(3, 3)),
            None
        );
        let at_cell = FireAnswer {
            target: TargetKind::Cell(3, 3),
            ..answer
        };
        answers.offer_phase3(entities, shooter, Some(at_cell), None);
        assert_eq!(take(&mut answers, entities, shooter, at_cell.target), None);
        // A target written before the offer, then after it.
        let _ = entities.get_mut(victim);
        answers.offer_phase3(entities, shooter, Some(answer), None);
        assert_eq!(take(&mut answers, entities, shooter, answer.target), None);
        entities.begin_pass();
        answers.offer_phase3(entities, shooter, Some(answer), None);
        let _ = entities.get_mut(victim);
        assert_eq!(take(&mut answers, entities, shooter, answer.target), None);
        // A withdrawn offer, then a new one.
        entities.begin_pass();
        answers.offer_phase3(entities, shooter, Some(answer), None);
        answers.withdraw();
        assert_eq!(take(&mut answers, entities, shooter, answer.target), None);
        answers.offer_phase3(entities, shooter, Some(answer), None);
        assert_eq!(
            take(&mut answers, entities, shooter, answer.target),
            Some(answer)
        );
        assert_eq!(answers.counts(), (8, 2));
    }

    /// A decision is offered only if it read nothing the pass stamps don't
    /// cover: not one against a target that is Hidden (T17 asks the sensors
    /// of the shooter's house), nor one between objects on different bridge
    /// levels (T58 asks the bridge cells between them).
    #[test]
    fn an_answer_is_offered_only_if_it_read_stamped_objects_alone() {
        let rules = combat_rules();
        let mut sim = rival_arena(&rules, 0x46);
        let shooter = sim
            .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
            .expect("spawn shooter");
        let victim = sim
            .spawn_object("MTNK", "Russians", 12, 10, 0, &rules)
            .expect("spawn victim");
        let hidden = sim
            .spawn_object("INVIS", "Russians", 12, 12, 0, &rules)
            .expect("spawn an invisible tank");
        let offered = |sim: &Simulation, target: u64| {
            let dummy = crate::sim::world::effective_shared_cell_dummy(
                sim.map.resolved_terrain.as_ref(),
                &sim.map.shared_cell_dummy,
            );
            let custom_sounds = BTreeMap::new();
            let planning = PlanningState::default();
            let view = make_view(sim, &rules, &dummy, &custom_sounds, &planning, false);
            let answer = FireAnswer {
                target: TargetKind::Entity(target),
                weapon_index: 0,
                code: FireError::Ok,
                jumpjet_facing: None,
                body_facing: None,
            };
            let (shooter_entity, shooter_status) = sim
                .substrate
                .entities
                .get_with_status(shooter)
                .expect("shooter");
            answer_reads_only_stamped(&view, shooter_entity, shooter_status.on_bridge(), &answer)
        };
        assert!(offered(&sim, victim), "a tank on the ground");
        assert!(!offered(&sim, hidden), "an invisible tank");
        sim.substrate
            .entities
            .status_mut_for_test(victim)
            .expect("victim")
            .set_on_bridge_for_test(true);
        assert!(!offered(&sim, victim), "a tank on a bridge deck");
    }

    #[test]
    fn a_link_after_aircraft_unload_requires_a_fresh_fire_decision() {
        use crate::sim::passenger::PassengerRole;
        let mut rules = combat_rules_with(
            "[FAST_HULL]\nOpenTopped=yes\nOpenTopped.UseTransportRangeModifiers=yes\n",
        );
        let mut sim = rival_arena(&rules, 0x47);
        let shooter = sim
            .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
            .unwrap();
        let victim = sim
            .spawn_object("MTNK", "Russians", 12, 10, 0, &rules)
            .unwrap();
        let carrier = sim
            .spawn_object("FAST_HULL", "Americans", 8, 10, 0, &rules)
            .unwrap();
        let mut unloaded = PassengerRole::boarded_for_test(carrier, true);
        unloaded.clear_carrier_relation();
        for phobos in [true, false] {
            rules.set_phobos_for_test(phobos);
            rules.set_ares_for_test(!phobos);
            for (role, reusable) in [(PassengerRole::default(), true), (unloaded.clone(), false)] {
                sim.substrate
                    .entities
                    .get_mut(shooter)
                    .unwrap()
                    .set_passenger_role_for_test(role);
                let reads = PairReads {
                    entities: &sim.substrate.entities,
                    spawn_managers: &sim.substrate.spawn_managers,
                    interner: &sim.interner,
                    session: &sim.session,
                    rules: &rules,
                };
                let rider = sim.substrate.entities.get(shooter).unwrap();
                assert_eq!(
                    reads.covers(rider, false, TargetKind::Entity(victim), 0),
                    reusable,
                    "Phobos={phobos}",
                );
            }
        }
    }

    /// A turning turret must reach the same facing and latch through the pure
    /// batch and the serial fire visit, in both engine modes. The
    /// `TurretSpins` runs reach the mode-dependent step: YR's spin arm Sets at
    /// `ROT=` (`0x00736BDD`) and RA2's Snaps (game.exe `0x006FB9D0`), so a
    /// path that lost the mode would disagree with the other.
    fn turret_turning_tank_parity(ra2: bool, spins: bool) {
        let mut rules = combat_rules_with(if spins {
            "[MTNK]\nTurretSpins=yes\n"
        } else {
            ""
        });
        rules.set_ra2_for_test(ra2);
        let mut sim_par = rival_arena(&rules, 0x43);
        let mut sim_ser = rival_arena(&rules, 0x43);
        let mut shooter_id = 0;
        for sim in [&mut sim_par, &mut sim_ser] {
            let shooter = sim
                .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
                .expect("spawn shooter");
            shooter_id = shooter;
            let victim = sim
                .spawn_object("MTNK", "Russians", 10, 13, 0, &rules)
                .expect("spawn victim");
            if let Some(entity) = sim.substrate.entities.get_mut(shooter) {
                entity.barrel_facing = Some(FacingClass::new(0, 5));
            }
            sim.substrate
                .entities
                .attack_target_mut_for_test(shooter)
                .unwrap()
                .set_for_test(Some(TargetKind::Entity(victim)));
            *sim.substrate
                .entities
                .body_facing_mut_for_test(shooter)
                .unwrap() = FacingClass::new(0, 5);
        }
        let shooter = shooter_id;
        let slot = sim_par
            .substrate
            .entities
            .get_in_hot_slot(shooter)
            .expect("slot")
            .0;
        let candidate = MoveCandidate::new(shooter, slot, false);
        let dummy = crate::sim::world::effective_shared_cell_dummy(
            sim_par.map.resolved_terrain.as_ref(),
            &sim_par.map.shared_cell_dummy,
        );
        let custom_sounds = BTreeMap::new();
        let planning = PlanningState::default();
        let plans = {
            let view = make_view(&sim_par, &rules, &dummy, &custom_sounds, &planning, false);
            compute_post_turn_batch(&view, &[candidate], &[true])
        };
        let PostTurnPlan::PureUnit {
            facing_write: Some(_),
            ..
        } = plans[0]
        else {
            panic!(
                "turret-turning tank should produce PureUnit with facing_write, got {:?}",
                plans[0]
            );
        };
        let frame = sim_par.session.binary_frame();
        let (deferred, _, _) = apply_pure_post_turn_batch(
            &mut sim_par.substrate.entities,
            frame,
            false,
            false,
            &[candidate],
            &plans,
        );
        assert!(deferred.is_empty());

        let mut effects = crate::sim::world::FrameEffects::default();
        sim_ser.commit_fire_visit(
            crate::sim::combat::world_fire::FireVisit::UnitTarget(shooter),
            &rules,
            None,
            &mut effects,
        );
        assert_eq!(
            sim_par
                .substrate
                .entities
                .get(shooter)
                .unwrap()
                .barrel_facing,
            sim_ser
                .substrate
                .entities
                .get(shooter)
                .unwrap()
                .barrel_facing
        );
        assert_eq!(
            sim_par.substrate.entities.turret_rotation_latch(shooter),
            sim_ser.substrate.entities.turret_rotation_latch(shooter)
        );
        if spins {
            let barrel = sim_ser
                .substrate
                .entities
                .get(shooter)
                .unwrap()
                .barrel_facing
                .as_ref()
                .expect("turret");
            assert_eq!(
                barrel.is_rotating(frame),
                !ra2,
                "YR turns the spin step at ROT=, RA2 snaps it"
            );
        }
    }

    #[test]
    fn turret_turning_tank_matches_serial_apply_unit_facing_yr() {
        turret_turning_tank_parity(false, false);
    }

    #[test]
    fn turret_turning_tank_matches_serial_apply_unit_facing_ra2() {
        turret_turning_tank_parity(true, false);
    }

    #[test]
    fn spinning_turret_matches_serial_apply_unit_facing_yr() {
        turret_turning_tank_parity(false, true);
    }

    #[test]
    fn spinning_turret_matches_serial_apply_unit_facing_ra2() {
        turret_turning_tank_parity(true, true);
    }

    #[test]
    fn missing_down_frames_leave_the_stance_alone_and_empty_ammo_still_defers() {
        let rules = combat_rules();
        let mut sim = rival_arena(&rules, 0x44);
        let calm = sim
            .spawn_object("E1", "Americans", 8, 8, 0, &rules)
            .expect("spawn calm infantry");
        let fearful_prone = sim
            .spawn_object("E1", "Russians", 9, 9, 0, &rules)
            .expect("spawn fearful infantry crossing prone threshold");
        let fearful_mid = sim
            .spawn_object("E1", "Russians", 10, 10, 0, &rules)
            .expect("spawn fearful infantry decaying purely");
        let fearful_zero = sim
            .spawn_object("E1", "Russians", 11, 11, 0, &rules)
            .expect("spawn fearful infantry reaching zero");
        if let Some((entity, stage)) = sim.substrate.entities.get_mut_with_stage(calm) {
            entity.mission_leaf.set_infantry_doing_verified(0).unwrap();
            stage.set_value(-1);
        }
        if let Some((entity, stage)) = sim.substrate.entities.get_mut_with_stage(fearful_prone) {
            entity.mission_leaf.set_infantry_doing_verified(0).unwrap();
            stage.set_value(-1);
            // The request to lie down has no frames in these rules.
            entity
                .infantry
                .as_mut()
                .unwrap()
                .set_fear_level_for_test(51);
        }
        if let Some((entity, stage)) = sim.substrate.entities.get_mut_with_stage(fearful_mid) {
            entity.mission_leaf.set_infantry_doing_verified(0).unwrap();
            stage.set_value(-1);
            // 30 -> 29 < PRONE_THRESHOLD while standing -> pure decrement_fear.
            entity
                .infantry
                .as_mut()
                .unwrap()
                .set_fear_level_for_test(30);
        }
        if let Some((entity, stage)) = sim.substrate.entities.get_mut_with_stage(fearful_zero) {
            entity.mission_leaf.set_infantry_doing_verified(0).unwrap();
            stage.set_value(-1);
            // 1 -> 0 with empty ammo -> Deferred (ammo refill on fear hitting 0).
            entity.infantry.as_mut().unwrap().set_fear_level_for_test(1);
            entity.install_ammo_for_test(Some(crate::sim::ammo::TechnoAmmo::new(0)));
        }
        let fearful_zero_pure = sim
            .spawn_object("E1", "Russians", 12, 12, 0, &rules)
            .expect("spawn fearful infantry reaching zero purely");
        if let Some((entity, stage)) = sim.substrate.entities.get_mut_with_stage(fearful_zero_pure)
        {
            entity.mission_leaf.set_infantry_doing_verified(0).unwrap();
            stage.set_value(-1);
            // 1 -> 0 with no empty ammo -> PureInfantry decrement_fear.
            entity.infantry.as_mut().unwrap().set_fear_level_for_test(1);
        }
        let make_cand = |sim: &Simulation, id: u64| {
            MoveCandidate::new(
                id,
                sim.substrate.entities.get_in_hot_slot(id).unwrap().0,
                false,
            )
        };
        let candidates = [
            make_cand(&sim, calm),
            make_cand(&sim, fearful_prone),
            make_cand(&sim, fearful_mid),
            make_cand(&sim, fearful_zero),
            make_cand(&sim, fearful_zero_pure),
        ];
        let dummy = crate::sim::world::effective_shared_cell_dummy(
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
        );
        let custom_sounds = BTreeMap::new();
        let planning = PlanningState::default();
        let plans = {
            let view = make_view(&sim, &rules, &dummy, &custom_sounds, &planning, false);
            compute_post_turn_batch(&view, &candidates, &[true; 5])
        };
        assert_eq!(
            plans[0],
            PostTurnPlan::PureInfantry {
                slot: candidates[0].slot,
                decrement_fear: false,
                clear_firing_latch: false,
                snap_facing: None,
                action: None,
                sleep: None,
                loop_over: false,
                blocked: false,
                latch_team: false,
            }
        );
        assert!(matches!(
            plans[1],
            PostTurnPlan::PureInfantry {
                decrement_fear: true,
                action: None,
                ..
            }
        ));
        assert_eq!(
            plans[2],
            PostTurnPlan::PureInfantry {
                slot: candidates[2].slot,
                decrement_fear: true,
                clear_firing_latch: false,
                snap_facing: None,
                action: None,
                sleep: None,
                loop_over: false,
                blocked: false,
                latch_team: false,
            }
        );
        assert_eq!(plans[3], PostTurnPlan::Deferred);
        assert_eq!(
            plans[4],
            PostTurnPlan::PureInfantry {
                slot: candidates[4].slot,
                decrement_fear: true,
                clear_firing_latch: false,
                snap_facing: None,
                action: None,
                sleep: None,
                loop_over: false,
                blocked: false,
                latch_team: false,
            }
        );

        let (deferred, _, _) = apply_pure_post_turn_batch(
            &mut sim.substrate.entities,
            sim.session.binary_frame(),
            false,
            false,
            &candidates,
            &plans,
        );
        assert_eq!(deferred, vec![(3, None)]);
        let standing = sim
            .substrate
            .entities
            .get(fearful_prone)
            .unwrap()
            .infantry
            .as_ref()
            .unwrap();
        assert_eq!(standing.fear_level(), 50);
        assert!(!standing.is_prone());
        assert_eq!(
            sim.substrate
                .entities
                .get(fearful_mid)
                .unwrap()
                .infantry
                .as_ref()
                .unwrap()
                .fear_level(),
            29
        );
        assert_eq!(
            sim.substrate
                .entities
                .get(fearful_zero_pure)
                .unwrap()
                .infantry
                .as_ref()
                .unwrap()
                .fear_level(),
            0
        );
    }

    #[test]
    fn fearful_infantry_panic_remap_prone_transitions_and_fraidycat_classify_accurately() {
        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[InfantryTypes]\n0=E1\n1=CIV\n2=BRUTE\n\
             [E1]\nStrength=125\nArmor=none\nSpeed=4\nLocomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n\
             [CIV]\nStrength=50\nArmor=none\nSpeed=4\nFraidycat=yes\nLocomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n\
             [BRUTE]\nStrength=300\nArmor=none\nSpeed=4\nFearless=yes\nLocomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n",
        ))
        .expect("parse fear rules");
        let mut sim = rival_arena(&rules, 0x48);
        let prone_stay = sim
            .spawn_object("E1", "Russians", 8, 8, 0, &rules)
            .expect("prone staying prone");
        let prone_up = sim
            .spawn_object("E1", "Russians", 9, 8, 0, &rules)
            .expect("prone standing up");
        let fraidy = sim
            .spawn_object("CIV", "Russians", 10, 8, 0, &rules)
            .expect("fraidycat");
        let fearless = sim
            .spawn_object("BRUTE", "Russians", 11, 8, 0, &rules)
            .expect("fearless");
        let human_panic = sim
            .spawn_object("E1", "Americans", 12, 8, 0, &rules)
            .expect("human walking panic");
        let human_walk_under = sim
            .spawn_object("E1", "Americans", 13, 8, 0, &rules)
            .expect("human walking under panic threshold");

        // Prone with fear 60 -> 59 >= PRONE_THRESHOLD: stays prone, pure decrement.
        if let Some((e, stage)) = sim.substrate.entities.get_mut_with_stage(prone_stay) {
            e.mission_leaf.set_infantry_doing_verified(2).unwrap();
            stage.set_value(-1);
            let inf = e.infantry.as_mut().unwrap();
            inf.set_is_prone_for_test(true);
            inf.set_fear_level_for_test(60);
        }
        // The request to stand up has no frames in these rules.
        if let Some((e, stage)) = sim.substrate.entities.get_mut_with_stage(prone_up) {
            e.mission_leaf.set_infantry_doing_verified(2).unwrap();
            stage.set_value(-1);
            let inf = e.infantry.as_mut().unwrap();
            inf.set_is_prone_for_test(true);
            inf.set_fear_level_for_test(50);
        }
        // Fraidycat with fear > 0: always Deferred.
        if let Some((e, stage)) = sim.substrate.entities.get_mut_with_stage(fraidy) {
            e.mission_leaf.set_infantry_doing_verified(0).unwrap();
            stage.set_value(-1);
            e.infantry.as_mut().unwrap().set_fear_level_for_test(30);
        }
        // Fearless with fear 30: does not decay (decrement_fear = false), runs pure.
        if let Some((e, stage)) = sim.substrate.entities.get_mut_with_stage(fearless) {
            e.mission_leaf.set_infantry_doing_verified(0).unwrap();
            stage.set_value(-1);
            e.infantry.as_mut().unwrap().set_fear_level_for_test(30);
        }
        // Standing human walking infantry with fear 201 -> 200 >= PANIC_FEAR_THRESHOLD:
        // must Defer so `infantry_do_action` remaps `DO_WALK -> DO_PANIC`.
        for (id, fear) in [(human_panic, 201), (human_walk_under, 199)] {
            if let Some((e, stage)) = sim.substrate.entities.get_mut_with_stage(id) {
                e.mission_leaf.set_infantry_doing_verified(DO_WALK).unwrap();
                stage.set_value(-1);
                e.navigation
                    .set_nav_com_for_test(Some(NavTargetRef::Cell { rx: 16, ry: 8 }));
                if let Some(loco) = e.locomotor.as_mut() {
                    loco.set_step_head_for_test(Some(crate::sim::components::DriveCoord::cell(
                        14, 8, 0,
                    )));
                    loco.begin_walk_motion();
                }
                e.infantry.as_mut().unwrap().set_fear_level_for_test(fear);
            }
        }

        let make_cand = |sim: &Simulation, id: u64| {
            MoveCandidate::new(
                id,
                sim.substrate.entities.get_in_hot_slot(id).unwrap().0,
                false,
            )
        };
        let candidates = [
            make_cand(&sim, prone_stay),
            make_cand(&sim, prone_up),
            make_cand(&sim, fraidy),
            make_cand(&sim, fearless),
            make_cand(&sim, human_panic),
            make_cand(&sim, human_walk_under),
        ];
        let dummy = crate::sim::world::effective_shared_cell_dummy(
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
        );
        let custom_sounds = BTreeMap::new();
        let planning = PlanningState::default();
        let plans = {
            let view = make_view(&sim, &rules, &dummy, &custom_sounds, &planning, false);
            compute_post_turn_batch(&view, &candidates, &[true; 6])
        };
        assert_eq!(
            plans[0],
            PostTurnPlan::PureInfantry {
                slot: candidates[0].slot,
                decrement_fear: true,
                clear_firing_latch: false,
                snap_facing: None,
                action: None,
                sleep: None,
                loop_over: false,
                blocked: false,
                latch_team: false,
            }
        );
        assert!(matches!(
            plans[1],
            PostTurnPlan::PureInfantry {
                decrement_fear: true,
                action: None,
                ..
            }
        ));
        assert_eq!(plans[2], PostTurnPlan::Deferred);
        assert_eq!(
            plans[3],
            PostTurnPlan::PureInfantry {
                slot: candidates[3].slot,
                decrement_fear: false,
                clear_firing_latch: false,
                snap_facing: None,
                action: None,
                sleep: None,
                loop_over: false,
                blocked: false,
                latch_team: false,
            }
        );
        // Without a Walk sequence in minimal rules, `Do_Action(DO_WALK)` refuses
        // cleanly with zero side effects (matching serial `apply_infantry_do_action`).
        assert_eq!(
            plans[4],
            PostTurnPlan::PureInfantry {
                slot: candidates[4].slot,
                decrement_fear: true,
                clear_firing_latch: false,
                snap_facing: None,
                action: None,
                sleep: None,
                loop_over: false,
                blocked: false,
                latch_team: false,
            }
        );
        assert_eq!(
            plans[5],
            PostTurnPlan::PureInfantry {
                slot: candidates[5].slot,
                decrement_fear: true,
                clear_firing_latch: false,
                snap_facing: None,
                action: None,
                sleep: None,
                loop_over: false,
                blocked: false,
                latch_team: false,
            }
        );
    }

    #[test]
    fn a_real_stance_change_needs_a_live_turn_and_unset_actions_start_on_workers() {
        let ini = clear_ground_ini(
            "[InfantryTypes]\n0=E1\n[E1]\nCrawls=yes\nStrength=125\nSpeed=4\nLocomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n",
        );
        let art = crate::rules::ini_parser::IniFile::from_str(
            "[E1]\nSequence=March\n[March]\nReady=0,1,1\nDown=8,2,2\nUp=24,2,2\nProne=40,1,1\n",
        );
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
        rules.replace_art_registry_for_test(crate::rules::art_data::ArtRegistry::from_ini(&art));
        let mut sim = rival_arena(&rules, 0x49);
        let mut candidates = Vec::new();
        for (doing, prone, fear) in [(0, false, 51), (2, true, 50), (-1, false, 0)] {
            let id = sim
                .spawn_object("E1", "Russians", 8 + candidates.len() as u16, 8, 0, &rules)
                .unwrap();
            let (entity, stage) = sim.substrate.entities.get_mut_with_stage(id).unwrap();
            entity
                .mission_leaf
                .set_infantry_doing_verified(doing)
                .unwrap();
            stage.set_value(-1);
            let runtime = entity.infantry.as_mut().unwrap();
            runtime.set_is_prone_for_test(prone);
            runtime.set_fear_level_for_test(fear);
            candidates.push(MoveCandidate::new(
                id,
                sim.substrate.entities.slot_of(id).unwrap(),
                false,
            ));
        }
        let dummy = sim.effective_shared_cell_dummy();
        let custom = BTreeMap::new();
        let planning = PlanningState::default();
        let view = make_view(&sim, &rules, &dummy, &custom, &planning, false);
        let plans = compute_post_turn_batch(&view, &candidates, &[true; 3]);
        assert_eq!(plans[0], PostTurnPlan::Deferred);
        assert_eq!(plans[1], PostTurnPlan::Deferred);
        assert!(matches!(
            plans[2],
            PostTurnPlan::PureInfantry {
                action: Some((DO_READY, _)),
                loop_over: true,
                ..
            }
        ));
    }

    #[test]
    fn secondary_only_reloading_unit_does_not_advance_turret_anim() {
        let rules = combat_rules();
        let mut sim = rival_arena(&rules, 0x45);
        let shooter = sim
            .spawn_object("SEC_ONLY", "Americans", 10, 10, 0, &rules)
            .expect("spawn secondary-only unit");
        let victim = sim
            .spawn_object("MTNK", "Russians", 12, 10, 0, &rules)
            .expect("spawn victim");
        let dir = facing_toward_lepton(
            10,
            10,
            SimFixed::ZERO,
            SimFixed::ZERO,
            12,
            10,
            SimFixed::ZERO,
            SimFixed::ZERO,
        );
        let frame = sim.session.binary_frame();
        if let Some(entity) = sim.substrate.entities.get_mut(shooter) {
            entity.set_gunner_selection_for_test(1, 0);
            entity.barrel_facing = Some(FacingClass::new(dir, 5));
        }
        sim.substrate
            .entities
            .attack_target_mut_for_test(shooter)
            .unwrap()
            .set_for_test(Some(TargetKind::Entity(victim)));
        *sim.substrate
            .entities
            .body_facing_mut_for_test(shooter)
            .unwrap() = FacingClass::new(dir, 5);
        sim.substrate
            .entities
            .rearm_timer_mut_for_test(shooter)
            .unwrap()
            .start(frame as i32, 30);
        let slot = sim.substrate.entities.get_in_hot_slot(shooter).unwrap().0;
        let candidate = MoveCandidate::new(shooter, slot, false);
        let dummy = crate::sim::world::effective_shared_cell_dummy(
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
        );
        let custom_sounds = BTreeMap::new();
        let planning = PlanningState::default();
        let plans = {
            let view = make_view(&sim, &rules, &dummy, &custom_sounds, &planning, false);
            compute_post_turn_batch(&view, &[candidate], &[true])
        };
        let PostTurnPlan::PureUnit {
            advance_turret_anim,
            ..
        } = plans[0]
        else {
            panic!("expected PureUnit, got {:?}", plans[0]);
        };
        assert!(
            !advance_turret_anim,
            "missing slot-0 weapon forces UnitFireOutcome::NoTarget (0x00736E0C)"
        );
    }

    #[test]
    fn turretless_unit_facing_error_turns_hull_and_collects_sound_update() {
        let rules = combat_rules();
        let mut sim = rival_arena(&rules, 0x46);
        let shooter = sim
            .spawn_object("NO_TURR", "Americans", 10, 10, 0, &rules)
            .expect("spawn turretless unit");
        let victim = sim
            .spawn_object("MTNK", "Russians", 12, 10, 0, &rules)
            .expect("spawn victim");
        sim.substrate
            .entities
            .attack_target_mut_for_test(shooter)
            .unwrap()
            .set_for_test(Some(TargetKind::Entity(victim)));
        *sim.substrate
            .entities
            .body_facing_mut_for_test(shooter)
            .unwrap() = FacingClass::new(0, 5);
        let slot = sim.substrate.entities.get_in_hot_slot(shooter).unwrap().0;
        let candidate = MoveCandidate::new(shooter, slot, false);
        let dummy = crate::sim::world::effective_shared_cell_dummy(
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
        );
        let custom_sounds = BTreeMap::new();
        let planning = PlanningState::default();
        let plans = {
            let view = make_view(&sim, &rules, &dummy, &custom_sounds, &planning, false);
            compute_post_turn_batch(&view, &[candidate], &[true])
        };
        assert!(matches!(plans[0], PostTurnPlan::PureUnit { .. }));
        let (deferred, sound_updates, _) = apply_pure_post_turn_batch(
            &mut sim.substrate.entities,
            sim.session.binary_frame(),
            false,
            true,
            &[candidate],
            &plans,
        );
        assert!(deferred.is_empty());
        assert_eq!(sound_updates, vec![(slot, shooter)]);
        assert_ne!(
            sim.substrate
                .entities
                .body_facing(shooter)
                .unwrap()
                .destination(),
            0,
            "turretless unit on FireError::Facing must turn hull toward target"
        );
    }

    /// Phobos `0x00736F78`: a grounded Jumpjet on `FireError::Facing` turns
    /// both its locomotor and its body (PrimaryFacing). A holding jumpjet
    /// (state 2, which is not native `Cruising`) turns its locomotor and its
    /// secondary, while a true `Cruising` jumpjet is left alone.
    #[test]
    fn grounded_jumpjet_on_facing_turns_its_body() {
        let rules = combat_rules();
        let mut sim = rival_arena(&rules, 0x4A);
        let shooter = sim
            .spawn_object("JET", "Americans", 10, 10, 0, &rules)
            .expect("spawn jumpjet");
        let victim = sim
            .spawn_object("MTNK", "Russians", 12, 10, 0, &rules)
            .expect("spawn victim");
        sim.substrate
            .entities
            .attack_target_mut_for_test(shooter)
            .unwrap()
            .set_for_test(Some(TargetKind::Entity(victim)));
        *sim.substrate
            .entities
            .body_facing_mut_for_test(shooter)
            .unwrap() = FacingClass::new(0, 5);
        let slot = sim.substrate.entities.get_in_hot_slot(shooter).unwrap().0;
        let candidate = MoveCandidate::new(shooter, slot, false);
        let dummy = crate::sim::world::effective_shared_cell_dummy(
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
        );
        let custom_sounds = BTreeMap::new();
        let planning = PlanningState::default();
        let plans = {
            let view = make_view(&sim, &rules, &dummy, &custom_sounds, &planning, false);
            compute_post_turn_batch(&view, &[candidate], &[true])
        };
        assert!(matches!(plans[0], PostTurnPlan::PureUnit { .. }));
        let (deferred, _sound_updates, _) = apply_pure_post_turn_batch(
            &mut sim.substrate.entities,
            sim.session.binary_frame(),
            false,
            true,
            &[candidate],
            &plans,
        );
        assert!(deferred.is_empty());
        assert_ne!(
            sim.substrate
                .entities
                .body_facing(shooter)
                .unwrap()
                .destination(),
            0,
            "a grounded jumpjet on FireError::Facing must turn its body"
        );
    }

    /// A recording's refused turn has its own arithmetic, which only the turn
    /// in place knows.
    #[test]
    fn a_recordings_refused_shot_is_left_to_the_turn_in_place() {
        use crate::rules::cncnet_client::CncnetClient;
        use crate::rules::recording_rules::RecordingRules;
        let mut rules = combat_rules();
        rules.set_phobos_for_test(true);
        let mut sim = rival_arena(&rules, 0x4A);
        let shooter = sim
            .spawn_object("JET", "Americans", 10, 10, 0, &rules)
            .expect("spawn jumpjet");
        let victim = sim
            .spawn_object("MTNK", "Russians", 12, 10, 0, &rules)
            .expect("spawn victim");
        sim.substrate
            .entities
            .attack_target_mut_for_test(shooter)
            .unwrap()
            .set_for_test(Some(TargetKind::Entity(victim)));
        *sim.substrate
            .entities
            .body_facing_mut_for_test(shooter)
            .unwrap() = FacingClass::new(0, 5);
        for client in [None, Some(CncnetClient::V9_5_3), Some(CncnetClient::V9_5_4)] {
            rules.set_recording_for_test(client.map(RecordingRules::new));
            let slot = sim.substrate.entities.get_in_hot_slot(shooter).unwrap().0;
            let dummy = crate::sim::world::effective_shared_cell_dummy(
                sim.map.resolved_terrain.as_ref(),
                &sim.map.shared_cell_dummy,
            );
            let custom_sounds = BTreeMap::new();
            let planning = PlanningState::default();
            let view = make_view(&sim, &rules, &dummy, &custom_sounds, &planning, false);
            let candidate = MoveCandidate::new(shooter, slot, false);
            let plans = compute_post_turn_batch(&view, &[candidate], &[true]);
            assert_eq!(
                matches!(plans[0], PostTurnPlan::Deferred),
                client.is_some(),
                "{client:?}"
            );
        }
    }

    /// A jumpjet off the ground but not translating keeps its body and aims
    /// the locomotor on `FireError::Facing`.
    #[test]
    fn holding_jumpjet_on_facing_aims_its_locomotor() {
        let rules = combat_rules();
        let mut sim = rival_arena(&rules, 0x4E);
        let shooter = sim
            .spawn_object("JET", "Americans", 10, 10, 0, &rules)
            .expect("spawn jumpjet");
        let victim = sim
            .spawn_object("MTNK", "Russians", 12, 10, 0, &rules)
            .expect("spawn victim");
        let dir = facing_toward_lepton(
            10,
            10,
            SimFixed::ZERO,
            SimFixed::ZERO,
            12,
            10,
            SimFixed::ZERO,
            SimFixed::ZERO,
        );
        sim.substrate
            .entities
            .attack_target_mut_for_test(shooter)
            .unwrap()
            .set_for_test(Some(TargetKind::Entity(victim)));
        *sim.substrate
            .entities
            .body_facing_mut_for_test(shooter)
            .unwrap() = FacingClass::new(0, 5);
        if let Some(entity) = sim.substrate.entities.get_mut(shooter)
            && let Some(runtime) = entity
                .locomotor
                .as_mut()
                .and_then(|locomotor| locomotor.jumpjet_runtime_mut())
        {
            *runtime = runtime.clone().with_phase_for_test(
                crate::sim::movement::jumpjet_movement::jumpjet_flight::STATE_HOLD,
            );
        }
        let slot = sim.substrate.entities.get_in_hot_slot(shooter).unwrap().0;
        let candidate = MoveCandidate::new(shooter, slot, false);
        let dummy = crate::sim::world::effective_shared_cell_dummy(
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
        );
        let custom_sounds = BTreeMap::new();
        let planning = PlanningState::default();
        let plans = {
            let view = make_view(&sim, &rules, &dummy, &custom_sounds, &planning, false);
            compute_post_turn_batch(&view, &[candidate], &[true])
        };
        let PostTurnPlan::PureUnit {
            jumpjet_facing,
            facing_write,
            ..
        } = plans[0]
        else {
            panic!("expected PureUnit, got {:?}", plans[0]);
        };
        assert_eq!(
            jumpjet_facing,
            Some(dir),
            "a holding jumpjet on FireError::Facing must aim its locomotor"
        );
        assert!(
            facing_write.is_none(),
            "a holding jumpjet must not also turn its body"
        );
        assert_eq!(
            sim.substrate
                .entities
                .body_facing(shooter)
                .unwrap()
                .destination(),
            0,
            "the body destination stays unchanged before the plan is applied"
        );
    }

    /// The same B36 turreted arm writes only `SecondaryFacing`; it must not
    /// turn the jumpjet locomotor or body.
    #[test]
    fn holding_turreted_jumpjet_on_facing_aims_only_its_barrel() {
        let rules = combat_rules();
        let mut sim = rival_arena(&rules, 0x4F);
        let shooter = sim
            .spawn_object("JETT", "Americans", 10, 10, 0, &rules)
            .expect("spawn turreted jumpjet");
        let victim = sim
            .spawn_object("MTNK", "Russians", 12, 10, 0, &rules)
            .expect("spawn victim");
        let dir = facing_toward_lepton(
            10,
            10,
            SimFixed::ZERO,
            SimFixed::ZERO,
            12,
            10,
            SimFixed::ZERO,
            SimFixed::ZERO,
        );
        sim.substrate
            .entities
            .attack_target_mut_for_test(shooter)
            .unwrap()
            .set_for_test(Some(TargetKind::Entity(victim)));
        *sim.substrate
            .entities
            .body_facing_mut_for_test(shooter)
            .unwrap() = FacingClass::new(0, 5);
        if let Some(entity) = sim.substrate.entities.get_mut(shooter) {
            if let Some(barrel) = entity.barrel_facing.as_mut() {
                barrel.snap(0, 0);
            }
            if let Some(runtime) = entity
                .locomotor
                .as_mut()
                .and_then(|locomotor| locomotor.jumpjet_runtime_mut())
            {
                *runtime = runtime.clone().with_phase_for_test(
                    crate::sim::movement::jumpjet_movement::jumpjet_flight::STATE_HOLD,
                );
            }
        }
        let slot = sim.substrate.entities.get_in_hot_slot(shooter).unwrap().0;
        let candidate = MoveCandidate::new(shooter, slot, false);
        let dummy = crate::sim::world::effective_shared_cell_dummy(
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
        );
        let custom_sounds = BTreeMap::new();
        let planning = PlanningState::default();
        let plans = {
            let view = make_view(&sim, &rules, &dummy, &custom_sounds, &planning, false);
            compute_post_turn_batch(&view, &[candidate], &[true])
        };
        let PostTurnPlan::PureUnit {
            jumpjet_facing,
            facing_write,
            ..
        } = plans[0]
        else {
            panic!("expected PureUnit, got {:?}", plans[0]);
        };
        assert!(
            jumpjet_facing.is_none(),
            "a turreted jumpjet must aim only its secondary, not the locomotor"
        );
        let write = facing_write.expect("the turreted branch must write the secondary");
        assert_eq!(
            write.barrel().map(|barrel| barrel.destination()),
            Some(dir),
            "the secondary destination must be the same facing"
        );
        assert_eq!(
            write.hull().destination(),
            0,
            "the turreted branch must not turn the body"
        );
    }

    /// A true `Cruising` jumpjet (`STATE_TRANSLATE`) writes no facing on
    /// `FireError::Facing`; B36's secondary writer is inside the
    /// non-`Cruising` arm.
    #[test]
    fn cruising_jumpjet_on_facing_is_left_alone() {
        let rules = combat_rules();
        let mut sim = rival_arena(&rules, 0x4F);
        let shooter = sim
            .spawn_object("JET", "Americans", 10, 10, 0, &rules)
            .expect("spawn jumpjet");
        let victim = sim
            .spawn_object("MTNK", "Russians", 12, 10, 0, &rules)
            .expect("spawn victim");
        sim.substrate
            .entities
            .attack_target_mut_for_test(shooter)
            .unwrap()
            .set_for_test(Some(TargetKind::Entity(victim)));
        *sim.substrate
            .entities
            .body_facing_mut_for_test(shooter)
            .unwrap() = FacingClass::new(0, 5);
        if let Some(entity) = sim.substrate.entities.get_mut(shooter)
            && let Some(runtime) = entity
                .locomotor
                .as_mut()
                .and_then(|locomotor| locomotor.jumpjet_runtime_mut())
        {
            *runtime = runtime.clone().with_phase_for_test(
                crate::sim::movement::jumpjet_movement::jumpjet_flight::STATE_TRANSLATE,
            );
        }
        let slot = sim.substrate.entities.get_in_hot_slot(shooter).unwrap().0;
        let candidate = MoveCandidate::new(shooter, slot, false);
        let dummy = crate::sim::world::effective_shared_cell_dummy(
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
        );
        let custom_sounds = BTreeMap::new();
        let planning = PlanningState::default();
        let plans = {
            let view = make_view(&sim, &rules, &dummy, &custom_sounds, &planning, false);
            compute_post_turn_batch(&view, &[candidate], &[true])
        };
        let PostTurnPlan::PureUnit {
            jumpjet_facing,
            facing_write,
            ..
        } = plans[0]
        else {
            panic!("expected PureUnit, got {:?}", plans[0]);
        };
        assert!(
            jumpjet_facing.is_none(),
            "a cruising jumpjet must not turn its locomotor"
        );
        assert!(
            facing_write.is_none(),
            "a cruising jumpjet must not turn its body or secondary"
        );
    }

    /// B36's turreted arm writes only the barrel; the body remains still even
    /// when there is no destination.
    #[test]
    fn normal_turret_on_facing_turns_only_its_barrel() {
        let rules = combat_rules();
        let mut sim = rival_arena(&rules, 0x50);
        let shooter = sim
            .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
            .expect("spawn turreted unit");
        let victim = sim
            .spawn_object("NO_TURR", "Russians", 12, 12, 0, &rules)
            .expect("spawn victim");
        sim.substrate
            .entities
            .attack_target_mut_for_test(shooter)
            .unwrap()
            .set_for_test(Some(TargetKind::Entity(victim)));
        *sim.substrate
            .entities
            .body_facing_mut_for_test(shooter)
            .unwrap() = FacingClass::new(0, 5);
        if let Some(entity) = sim.substrate.entities.get_mut(shooter)
            && let Some(barrel) = entity.barrel_facing.as_mut()
        {
            barrel.snap(0, 0);
        }
        let slot = sim.substrate.entities.get_in_hot_slot(shooter).unwrap().0;
        let candidate = MoveCandidate::new(shooter, slot, false);
        let dummy = crate::sim::world::effective_shared_cell_dummy(
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
        );
        let custom_sounds = BTreeMap::new();
        let planning = PlanningState::default();
        let plans = {
            let view = make_view(&sim, &rules, &dummy, &custom_sounds, &planning, false);
            compute_post_turn_batch(&view, &[candidate], &[true])
        };
        assert!(matches!(plans[0], PostTurnPlan::PureUnit { .. }));
        let (deferred, _sound_updates, _) = apply_pure_post_turn_batch(
            &mut sim.substrate.entities,
            sim.session.binary_frame(),
            false,
            true,
            &[candidate],
            &plans,
        );
        assert!(deferred.is_empty());
        let body = sim.substrate.entities.get(shooter).unwrap();
        assert_eq!(
            sim.substrate
                .entities
                .body_facing(shooter)
                .unwrap()
                .destination(),
            0,
            "a turreted unit must not turn its hull on FireError::Facing"
        );
        assert!(
            body.barrel_facing
                .is_some_and(|barrel| barrel.destination() != 0),
            "the turreted branch must turn the secondary"
        );
    }

    /// The second Ready/Commence (`UnitClass::AI` at `0x007366FD`) asks
    /// after the fire visit, whose facing update can end a hull turn: a
    /// turretless tank (ROT 10, one frame's turn `0x0A00`) turning away
    /// from its target, `0x0900` off it (`GetFireError`'s Facing, over
    /// `0x0800`), retargets within one frame's turn and stops turning. It is
    /// then no longer moving (`DriveLocomotionClass::Is_Moving_Now`), so the
    /// mission queued behind its Attack commences. The plan, which asked
    /// readiness before that write, goes to the serial walk; without a
    /// queued mission the same turn stays on the plan.
    #[test]
    fn a_hull_turn_ending_in_the_fire_visit_sends_a_queued_mission_to_the_serial_walk() {
        let rules = combat_rules();
        let mut sim = rival_arena(&rules, 0x4B);
        let shooter = sim
            .spawn_object("FAST_HULL", "Americans", 10, 10, 0, &rules)
            .expect("spawn turretless unit");
        let victim = sim
            .spawn_object("MTNK", "Russians", 12, 10, 0, &rules)
            .expect("spawn victim");
        let now = sim.session.binary_frame();
        let aim = facing_toward_lepton(
            10,
            10,
            SimFixed::ZERO,
            SimFixed::ZERO,
            12,
            10,
            SimFixed::ZERO,
            SimFixed::ZERO,
        );
        let heading = aim.wrapping_add(0x0900);
        sim.substrate
            .entities
            .attack_target_mut_for_test(shooter)
            .unwrap()
            .set_for_test(Some(TargetKind::Entity(victim)));
        if let Some(mission) = sim.substrate.entities.mission_mut_for_test(shooter) {
            mission.set_current_for_test(MissionId::from_known(MissionType::Attack), 0);
        }
        // Four frames' turn away from the target, begun this frame: the
        // hull still points `0x0900` off it.
        let mut hull = FacingClass::new(heading, 10);
        hull.set(heading.wrapping_sub(0x2800), now);
        assert_eq!(hull.current(now), heading);
        assert!(hull.is_rotating(now));
        *sim.substrate
            .entities
            .body_facing_mut_for_test(shooter)
            .unwrap() = hull;
        let slot = sim.substrate.entities.get_in_hot_slot(shooter).unwrap().0;
        let candidate = MoveCandidate::new(shooter, slot, false);
        let dummy = crate::sim::world::effective_shared_cell_dummy(
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
        );
        let custom_sounds = BTreeMap::new();
        let planning = PlanningState::default();
        let plan = |sim: &Simulation| {
            let view = make_view(sim, &rules, &dummy, &custom_sounds, &planning, false);
            compute_post_turn_batch(&view, &[candidate], &[true]).remove(0)
        };
        let commences = |sim: &Simulation| {
            crate::sim::mission::authority::queued_mission_commences(
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                &sim.substrate.miners,
                &sim.interner,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                now,
                shooter,
                &rules,
            )
        };
        let PostTurnPlan::PureUnit {
            facing_write: Some(write),
            ..
        } = plan(&sim)
        else {
            panic!("with no mission queued the aim stays on the plan");
        };
        assert_eq!(write.hull().destination(), aim);
        assert!(
            !write.hull().is_rotating(now),
            "the retarget within one frame's turn ends the turn"
        );

        crate::sim::mission::authority::queue_mission(
            &mut sim.substrate.entities,
            shooter,
            MissionType::Guard,
        );
        assert!(
            !commences(&sim),
            "turning, the tank is not ready to commence before its fire visit"
        );
        assert!(
            matches!(plan(&sim), PostTurnPlan::Deferred),
            "the turn the fire visit ends sends the visit to the serial walk"
        );
        *sim.substrate
            .entities
            .body_facing_mut_for_test(shooter)
            .unwrap() = write.hull();
        assert!(
            commences(&sim),
            "after the fire visit's write the serial visit commences the queued Guard"
        );
    }

    #[test]
    fn pure_infantry_records_sleep_when_idle_sleep_is_on() {
        let rules = combat_rules();
        let mut sim = rival_arena(&rules, 0x47);
        sim.session_mut_for_test()
            .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
        sim.spawn_object("GAPOWR", "Americans", 4, 4, 0, &rules)
            .expect("spawn allied power plant");
        sim.spawn_object("GAPOWR", "Russians", 20, 20, 0, &rules)
            .expect("spawn rival power plant");
        let inf = sim
            .spawn_object("E1", "Americans", 8, 8, 0, &rules)
            .expect("spawn infantry");
        // Advance a few frames with idle_sleep off so the newly spawned E1 promotes
        // to Guard, clears its entry latch, and settles estimated_health.
        for _ in 0..4 {
            sim.advance_app_frame(
                &[],
                &rules,
                33,
                crate::sim::world::TickLane::Ordinary,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("advance frame");
        }
        sim.sleep_idle_objects(true);
        let frame = sim.session.binary_frame();
        if let Some((entity, mut hot)) = sim.substrate.entities.hot_slot_mut(inf) {
            entity.mission_leaf.set_infantry_doing_verified(0).unwrap();
            let (stage, mission) = hot.stage_and_mission_mut();
            stage.set_value(-1);
            mission.write_dispatch_epilogue(frame as i32, 20);
        }
        if let Some(scan) = sim.substrate.entities.passive_scan_mut(inf) {
            scan.arm_timer(frame, 20);
        }
        let slot = sim.substrate.entities.get_in_hot_slot(inf).unwrap().0;
        let candidate = MoveCandidate::new(inf, slot, false);
        let dummy = crate::sim::world::effective_shared_cell_dummy(
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
        );
        let custom_sounds = BTreeMap::new();
        let planning = PlanningState::default();
        let plans = {
            let view = make_view(&sim, &rules, &dummy, &custom_sounds, &planning, true);
            compute_post_turn_batch(&view, &[candidate], &[true])
        };
        assert!(matches!(
            plans[0],
            PostTurnPlan::PureInfantry { sleep: Some(_), .. }
        ));
        let (deferred, sound_updates, _) = apply_pure_post_turn_batch(
            &mut sim.substrate.entities,
            frame,
            true,
            true,
            &[candidate],
            &plans,
        );
        assert!(deferred.is_empty());
        assert_eq!(sound_updates, vec![(slot, inf)]);
        // First consecutive idle frame arms fit_until = frame + 1 (stays awake);
        // second consecutive idle frame at frame + 1 transitions to sleeping.
        assert!(sim.substrate.entities.sleeps_until_at(slot).is_none());
        let (deferred2, _, _) = apply_pure_post_turn_batch(
            &mut sim.substrate.entities,
            frame + 1,
            true,
            false,
            &[candidate],
            &plans,
        );
        assert!(deferred2.is_empty());
        assert!(sim.substrate.entities.sleeps_until_at(slot).is_some());
    }

    #[test]
    fn fused_post_move_and_turn_batch_propagates_quiet_and_move_sound_handoff() {
        let rules = combat_rules();
        let mut sim = rival_arena(&rules, 0x51);
        sim.session_mut_for_test()
            .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
        sim.spawn_object("GAPOWR", "Americans", 4, 4, 0, &rules)
            .expect("spawn allied power plant");
        sim.spawn_object("GAPOWR", "Russians", 20, 20, 0, &rules)
            .expect("spawn rival power plant");
        let inf = sim
            .spawn_object("E1", "Americans", 8, 8, 0, &rules)
            .expect("spawn infantry");
        let ended_inf = sim
            .spawn_object("E1", "Americans", 9, 8, 0, &rules)
            .expect("spawn ended infantry");
        for _ in 0..4 {
            sim.advance_app_frame(
                &[],
                &rules,
                33,
                crate::sim::world::TickLane::Ordinary,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("advance frame");
        }
        sim.sleep_idle_objects(true);
        let frame = sim.session.binary_frame();
        if let Some((entity, mut hot)) = sim.substrate.entities.hot_slot_mut(inf) {
            entity.mission_leaf.set_infantry_doing_verified(0).unwrap();
            let (stage, mission) = hot.stage_and_mission_mut();
            stage.set_value(-1);
            mission.write_dispatch_epilogue(frame as i32, 20);
        }
        if let Some(scan) = sim.substrate.entities.passive_scan_mut(inf) {
            scan.arm_timer(frame, 20);
        }
        // Seed active MoveSound with countdown=2 on the idle infantryman:
        // post-move plans `UpdateCountdown(1)` with `active_after = true`, which
        // keeps `infantry_sleep_at_slot` from putting the infantryman to sleep.
        *sim.substrate.entities.move_sound_mut_for_test(inf).unwrap() =
            crate::sim::world::MoveSoundState::from_raw_for_test(true, 2);
        let slot_inf = sim.substrate.entities.get_in_hot_slot(inf).unwrap().0;
        let slot_ended = sim.substrate.entities.get_in_hot_slot(ended_inf).unwrap().0;
        let mut candidates = [
            MoveCandidate::new(inf, slot_inf, false),
            MoveCandidate::new(ended_inf, slot_ended, false),
        ];
        candidates[1].finish(true, true);
        let dummy = crate::sim::world::effective_shared_cell_dummy(
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
        );
        let custom_sounds = BTreeMap::new();
        let planning = PlanningState::default();
        let fused_active = {
            let view = make_view(&sim, &rules, &dummy, &custom_sounds, &planning, true);
            let plan = post_planner(&view, &candidates);
            let mut work = dummy.detach();
            [plan(&mut work, 0), plan(&mut work, 1)]
        };
        assert_eq!(fused_active.len(), 2);
        assert_eq!(
            fused_active[0].0.unwrap().move_sound,
            crate::sim::world::MoveSoundPlan::UpdateCountdown(1)
        );
        assert!(matches!(
            fused_active[0].1,
            PostTurnPlan::PureInfantry { sleep: None, .. }
        ));
        // Ended candidate is skipped in both post-move and post-turn.
        assert!(fused_active[1].0.is_none());
        assert_eq!(fused_active[1].1, PostTurnPlan::Deferred);

        // Now with countdown=0 while stationary: post-move plans a release
        // (release -> active_after = false) and hands `false` to Phase 3 so
        // `sleep` is planned.
        *sim.substrate.entities.move_sound_mut_for_test(inf).unwrap() =
            crate::sim::world::MoveSoundState::from_raw_for_test(true, 0);
        let fused_release = {
            let view = make_view(&sim, &rules, &dummy, &custom_sounds, &planning, true);
            let plan = post_planner(&view, &candidates);
            let mut work = dummy.detach();
            [plan(&mut work, 0), plan(&mut work, 1)]
        };
        assert_eq!(
            fused_release[0].0.unwrap().move_sound,
            crate::sim::world::MoveSoundPlan::Release
        );
        assert!(matches!(
            fused_release[0].1,
            PostTurnPlan::PureInfantry { sleep: Some(_), .. }
        ));
    }

    #[test]
    fn ares_infantry_runs_pure_and_defers_only_reloading_object() {
        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[General]\nAres=yes\n\
             [InfantryTypes]\n0=E1\n1=RELOAD\n\
             [E1]\nStrength=125\nArmor=none\nSpeed=4\nLocomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n\
             [RELOAD]\nStrength=125\nArmor=none\nSpeed=4\nAmmo=5\nReload=10\nLocomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n",
        ))
        .expect("parse ares infantry rules");
        assert!(rules.ares());
        let mut sim = rival_arena(&rules, 0x49);
        let plain = sim
            .spawn_object("E1", "Americans", 10, 10, 0, &rules)
            .expect("spawn plain");
        let reloading = sim
            .spawn_object("RELOAD", "Americans", 11, 10, 0, &rules)
            .expect("spawn reloading");
        for id in [plain, reloading] {
            if let Some((e, stage)) = sim.substrate.entities.get_mut_with_stage(id) {
                e.mission_leaf
                    .set_infantry_doing_verified(DO_READY)
                    .unwrap();
                stage.set_value(-1);
            }
        }
        sim.substrate
            .entities
            .get_mut(reloading)
            .unwrap()
            .install_ammo_for_test(Some(crate::sim::ammo::TechnoAmmo::new(2)));

        let candidates = [plain, reloading].map(|id| {
            MoveCandidate::new(
                id,
                sim.substrate.entities.get_in_hot_slot(id).unwrap().0,
                false,
            )
        });
        let dummy = crate::sim::world::effective_shared_cell_dummy(
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
        );
        let custom_sounds = BTreeMap::new();
        let planning = PlanningState::default();
        let plans = {
            let view = make_view(&sim, &rules, &dummy, &custom_sounds, &planning, false);
            compute_post_turn_batch(&view, &candidates, &[true, true])
        };
        assert!(matches!(plans[0], PostTurnPlan::PureInfantry { .. }));
        assert_eq!(plans[1], PostTurnPlan::Deferred);
    }

    #[test]
    fn quiet_without_locomotor_rests_defers_reload_timer_reanchor() {
        use crate::sim::components::DriveCoord;
        use crate::sim::movement::DriveLocomotionRuntime;
        use crate::sim::movement::locomotor::LocomotorState;
        use crate::sim::movement::track_process::TrackFamily;

        let rules = combat_rules_with("[MTNK]\nAmmo=5\nReload=10\nMobileFire=no\n");
        let mut sim = rival_arena(&rules, 0x52);
        let id = sim
            .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
            .expect("spawn tank");
        let now = sim.session.binary_frame() as i32;
        let obj = rules.object("MTNK").expect("MTNK");
        {
            let entity = sim.substrate.entities.get_mut(id).expect("tank");
            entity.install_ammo_for_test(Some(crate::sim::ammo::TechnoAmmo::new(2)));
            entity.start_reloading_ammo(obj, now);
            let mut loco = LocomotorState::for_test_kind(LocomotorKind::Drive);
            loco.install_drive_state_for_test(Some(DriveLocomotionRuntime::default()));
            assert!(loco.store_track_destination(
                TrackFamily::Drive,
                Some(DriveCoord::cell(12, 10, 0))
            ));
            entity.locomotor = Some(loco);
        }
        sim.substrate.entities.set_quiet_for_test(id, false);
        let slot = sim.substrate.entities.get_in_hot_slot(id).expect("slot").0;
        assert!(sim.substrate.entities.is_quiet_at(slot));
        assert!(!sim.substrate.entities.is_locomotor_resting_at(slot));
        let entity = sim.substrate.entities.get(id).expect("tank");
        assert_eq!(
            crate::sim::movement::motion_query::is_moving(entity),
            Some(true)
        );
        assert!(entity.reload_unit_ammo_writes(
            obj,
            now,
            crate::sim::movement::motion_query::is_moving
        ));

        let dummy = crate::sim::world::effective_shared_cell_dummy(
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
        );
        let custom_sounds = BTreeMap::new();
        let planning = PlanningState::default();
        let view = make_view(&sim, &rules, &dummy, &custom_sounds, &planning, false);
        let candidates = [MoveCandidate::new(id, slot, true)];
        let plans = compute_post_turn_batch(&view, &candidates, &[true]);
        assert_eq!(
            plans[0],
            PostTurnPlan::Deferred,
            "a QUIET-only unit that is still moving must defer for serial reload clock re-anchoring"
        );

        // Once the locomotor-rests proof holds, the same unit stays pure.
        sim.substrate.entities.set_quiet_for_test(id, true);
        assert!(sim.substrate.entities.is_locomotor_resting_at(slot));
        let view = make_view(&sim, &rules, &dummy, &custom_sounds, &planning, false);
        let plans = compute_post_turn_batch(&view, &candidates, &[true]);
        assert!(matches!(plans[0], PostTurnPlan::PureUnit { .. }));
    }

    #[test]
    fn latched_infantry_non_fire_frame_and_latch_clear_run_pure_matching_serial() {
        let rules = combat_rules();
        let mut sim_par = rival_arena(&rules, 0x4A);
        let mut sim_ser = rival_arena(&rules, 0x4A);
        let shooter_par = sim_par
            .spawn_object("E1", "Americans", 10, 10, 0, &rules)
            .expect("spawn shooter");
        let shooter_ser = sim_ser
            .spawn_object("E1", "Americans", 10, 10, 0, &rules)
            .expect("spawn shooter");
        let target_par = sim_par
            .spawn_object("E1", "Russians", 12, 10, 0, &rules)
            .expect("spawn target");
        let target_ser = sim_ser
            .spawn_object("E1", "Russians", 12, 10, 0, &rules)
            .expect("spawn target");

        // Case 1: latched with live target, stage (-1) != fire frame (0), rate > 0 -> PureInfantry no-op.
        for (sim, shooter, target) in [
            (&mut sim_par, shooter_par, target_par),
            (&mut sim_ser, shooter_ser, target_ser),
        ] {
            let frame = sim.session.binary_frame() as i32;
            if let Some((e, stage)) = sim.substrate.entities.get_mut_with_stage(shooter) {
                e.mission_leaf
                    .set_infantry_doing_verified(DO_READY)
                    .unwrap();
                e.mission_leaf.set_foot_firing_sequence(1);
                stage.restart(-1, frame, 4);
            }
            sim.substrate
                .entities
                .attack_target_mut_for_test(shooter)
                .unwrap()
                .set_for_test(Some(TargetKind::Entity(target)));
        }
        let cand = MoveCandidate::new(
            shooter_par,
            sim_par
                .substrate
                .entities
                .get_in_hot_slot(shooter_par)
                .unwrap()
                .0,
            false,
        );
        let dummy = crate::sim::world::effective_shared_cell_dummy(
            sim_par.map.resolved_terrain.as_ref(),
            &sim_par.map.shared_cell_dummy,
        );
        let custom_sounds = BTreeMap::new();
        let planning = PlanningState::default();
        let plans = {
            let view = make_view(&sim_par, &rules, &dummy, &custom_sounds, &planning, false);
            compute_post_turn_batch(&view, &[cand], &[true])
        };
        assert!(matches!(
            plans[0],
            PostTurnPlan::PureInfantry {
                clear_firing_latch: false,
                action: None,
                ..
            }
        ));

        // Case 2: latched with no target, rate > 0 -> PureInfantry clears latch matching serial.
        for (sim, shooter) in [(&mut sim_par, shooter_par), (&mut sim_ser, shooter_ser)] {
            sim.substrate
                .entities
                .attack_target_mut_for_test(shooter)
                .unwrap()
                .set_for_test(None);
        }
        let plans2 = {
            let view = make_view(&sim_par, &rules, &dummy, &custom_sounds, &planning, false);
            compute_post_turn_batch(&view, &[cand], &[true])
        };
        assert!(matches!(
            plans2[0],
            PostTurnPlan::PureInfantry {
                clear_firing_latch: true,
                ..
            }
        ));
        let (deferred, _, _) = apply_pure_post_turn_batch(
            &mut sim_par.substrate.entities,
            sim_par.session.binary_frame(),
            false,
            false,
            &[cand],
            &plans2,
        );
        assert!(deferred.is_empty());
        sim_ser
            .infantry_action_turn(
                shooter_ser,
                &rules,
                None,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("serial turn");
        assert_eq!(
            sim_par
                .substrate
                .entities
                .get(shooter_par)
                .unwrap()
                .mission_leaf
                .foot_firing_sequence_latch(),
            0
        );
        assert_eq!(
            sim_par
                .substrate
                .entities
                .get(shooter_par)
                .unwrap()
                .mission_leaf
                .foot_firing_sequence_latch(),
            sim_ser
                .substrate
                .entities
                .get(shooter_ser)
                .unwrap()
                .mission_leaf
                .foot_firing_sequence_latch()
        );
    }

    /// Each Gattling loop's events in `events`, in order, with the report's
    /// random choice of report omitted. The loop events still occur in
    /// actor order ahead of the deferred visits.
    fn gattling_loop_events(
        events: &[crate::sim::world::SimSoundEvent],
    ) -> BTreeMap<u64, Vec<String>> {
        let mut loops = BTreeMap::<u64, Vec<String>>::new();
        for event in events {
            let (owner, what) = match event {
                crate::sim::world::SimSoundEvent::GattlingLoop { owner, world, .. } => {
                    (*owner, format!("loop at {world:?}"))
                }
                crate::sim::world::SimSoundEvent::GattlingLoopStop { owner } => {
                    (*owner, "stop".to_owned())
                }
                crate::sim::world::SimSoundEvent::GattlingLoopRelease { owner } => {
                    (*owner, "release".to_owned())
                }
                _ => continue,
            };
            loops.entry(owner).or_default().push(what);
        }
        loops
    }

    /// Compare planned and serial firing decisions through spin-up,
    /// rearming and target loss, including sound order and RNG.
    #[test]
    fn planned_gattling_tails_match_the_serial_walk_frame_by_frame() {
        let rules = gattling_rules();
        let run = |serial: bool| {
            serial_gattling_tail_for_test(serial);
            let mut sim = rival_arena(&rules, 0x4C);
            sim.separate_turn_streams(true);
            let plant = sim
                .spawn_object("GAPOWR", "Russians", 12, 13, 0, &rules)
                .expect("spawn the target plant");
            let tanks: Vec<u64> = (0..6)
                .map(|n| {
                    sim.spawn_object("GATL", "Americans", 9 + n, 9, 0, &rules)
                        .expect("spawn a Gattling tank")
                })
                .collect();
            for (n, &tank) in tanks.iter().enumerate() {
                sim.substrate.entities.set_gattling(
                    tank,
                    crate::sim::combat::gattling::GattlingState::from_fields(
                        (n % 3) as i32,
                        6,
                        n % 2 == 0,
                    ),
                );
                if n % 2 == 1 {
                    sim.substrate
                        .entities
                        .get_mut(tank)
                        .expect("a stored tank")
                        .veterancy
                        .set_elite();
                }
            }
            let mut frames = Vec::new();
            for frame in 0..140 {
                let order = match frame {
                    12 => Some(Some(TargetKind::Entity(plant))),
                    100 => Some(None),
                    _ => None,
                };
                if let Some(target) = order {
                    for &tank in &tanks {
                        sim.substrate
                            .entities
                            .attack_target_mut_for_test(tank)
                            .expect("a stored tank")
                            .set_for_test(target);
                    }
                }
                let events = sim
                    .advance_app_frame(
                        &[],
                        &rules,
                        33,
                        crate::sim::world::TickLane::Ordinary,
                        &mut crate::sim::world::FrameEffects::default(),
                    )
                    .expect("advance frame")
                    .sound_events;
                let standing: Vec<String> = tanks
                    .iter()
                    .map(|&tank| {
                        format!(
                            "{:?} {:?}",
                            sim.substrate
                                .entities
                                .contains(tank)
                                .then(|| *sim.substrate.entities.gattling(tank)),
                            sim.substrate.entities.turret_anim_frame(tank)
                        )
                    })
                    .collect();
                frames.push((
                    sim.state_hash(),
                    standing,
                    sim.main_rng.state(),
                    gattling_loop_events(&events),
                ));
            }
            serial_gattling_tail_for_test(false);
            (frames, sim.gattling_tails_planned())
        };
        let (planned, (tails, charging)) = run(false);
        assert!(
            charging > 0 && tails > charging,
            "{tails} Gattling tails planned side by side, {charging} of them charging"
        );
        let heard: usize = planned
            .iter()
            .map(|(.., loops)| loops.values().map(Vec::len).sum::<usize>())
            .sum();
        assert!(heard > 0, "{heard} loop events");
        let (serial, (none, _)) = run(true);
        assert_eq!(none, 0, "the switch sends every Gattling to the serial walk");
        let first_apart = planned.iter().zip(&serial).position(|(a, b)| a != b);
        assert_eq!(first_apart, None, "the first frame that differs");
    }

    /// Mutual fire must give the same result with and without worker
    /// decisions, including after the first shooter has written itself.
    #[test]
    fn prepared_shots_match_serial_fire_and_thread_counts() {
        let rules = combat_rules_with("[105mm]\nDamage=20\nROF=12\n[E1]\nPrimary=105mm\n");
        let run = |serial: bool, threads: usize| {
            let pool = crate::sim::parallel::worker_pool()
                .num_threads(threads)
                .build()
                .expect("worker pool");
            pool.install(|| {
                let mut sim = rival_arena(&rules, 0xD7_03);
                sim.separate_turn_streams(true);
                sim.sleep_idle_objects(true);
                if serial {
                    sim.fire_answers.turn_off_for_test();
                }
                let mut allies = Vec::new();
                let mut soviets = Vec::new();
                for n in 0..6u16 {
                    let kind = if n < 4 { "MTNK" } else { "E1" };
                    allies.push(
                        sim.spawn_object(kind, "Americans", 8 + n, 9, 0, &rules)
                            .expect("spawn allied unit"),
                    );
                    soviets.push(
                        sim.spawn_object(kind, "Russians", 8 + n, 13, 0, &rules)
                            .expect("spawn soviet unit"),
                    );
                }
                for (&a, &s) in allies.iter().zip(&soviets) {
                    sim.substrate
                        .entities
                        .attack_target_mut_for_test(a)
                        .expect("ally")
                        .set_for_test(Some(TargetKind::Entity(s)));
                    sim.substrate
                        .entities
                        .attack_target_mut_for_test(s)
                        .expect("soviet")
                        .set_for_test(Some(TargetKind::Entity(a)));
                }
                let mut hashes = Vec::with_capacity(80);
                for _ in 0..80 {
                    sim.advance_app_frame(
                        &[],
                        &rules,
                        33,
                        crate::sim::world::TickLane::Ordinary,
                        &mut crate::sim::world::FrameEffects::default(),
                    )
                    .expect("advance frame");
                    hashes.push(sim.state_hash());
                }
                (
                    hashes,
                    sim.fire_answers.counts(),
                    sim.fire_answers.prepared_hits_for_test(),
                )
            })
        };
        let (serial_hashes, (_, serial_taken), serial_prepared) = run(true, 1);
        assert_eq!(serial_taken, 0);
        assert_eq!(serial_prepared, 0);
        let (par1_hashes, (offered1, taken1), prepared1) = run(false, 1);
        assert!(
            offered1 > 0 && taken1 > 0,
            "expected Phase 3 fire answers reused (offered={offered1}, taken={taken1})"
        );
        assert!(
            prepared1 > 0,
            "expected worker-precomputed PreparedShot hits (got {prepared1})"
        );
        assert_eq!(
            par1_hashes.iter().zip(&serial_hashes).position(|(a, b)| a != b),
            None,
            "Prepared shots must match serial fire bit-for-bit"
        );
        let (par4_hashes, (_, taken4), prepared4) = run(false, 4);
        assert_eq!(
            par4_hashes.iter().zip(&par1_hashes).position(|(a, b)| a != b),
            None,
            "Phase 3 combat must be deterministic across 1 vs 4 worker threads"
        );
        assert_eq!(taken4, taken1);
        assert_eq!(prepared4, prepared1);
    }

    #[test]
    fn a_reserved_hit_preserves_the_targets_fire_decision_but_a_write_or_wake_invalidates_it() {
        let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
            r#"
[General]
[Sides]
GDI=Americans
Nod=Russians
[Countries]
0=Americans
1=Russians
[Americans]
Side=GDI
[Russians]
Side=Nod
[VehicleTypes]
0=MTNK
[MTNK]
Strength=300
Armor=heavy
Speed=7
Primary=105mm
[105mm]
Damage=90
ROF=20
Range=6
Projectile=Cannon
Speed=40
Warhead=AP
[Cannon]
[AP]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
"#,
        ))
        .expect("rules");
        let mut sim = rival_arena(&rules, 0xD7_99);
        let a = sim
            .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
            .expect("spawn a");
        let b = sim
            .spawn_object("MTNK", "Russians", 12, 10, 0, &rules)
            .expect("spawn b");
        let entities = &mut sim.substrate.entities;
        entities.begin_pass();
        let _ = entities.get_mut(a);
        entities.debit_estimated_health(b, 45);
        assert!(!entities.unchanged_in_pass(a));
        assert!(entities.unchanged_in_pass(b));
        let _ = entities.get_mut(b);
        assert!(!entities.unchanged_in_pass(b));
        entities.begin_pass();
        assert!(entities.unchanged_in_pass(b));
        entities.wake(b);
        assert!(!entities.unchanged_in_pass(b));
    }

    #[test]
    fn a_phobos_effect_invalidates_the_target_even_without_attachments() {
        let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
            r#"
[General]
[Sides]
GDI=Americans
Nod=Russians
[Countries]
0=Americans
1=Russians
[Americans]
Side=GDI
[Russians]
Side=Nod
[VehicleTypes]
0=MTNK
[MTNK]
Strength=300
Armor=heavy
Speed=7
Primary=105mm
[105mm]
Damage=10
ROF=20
Range=6
Projectile=Cannon
Speed=40
Warhead=HIT
[Cannon]
[Warheads]
0=HIT
[HIT]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
AttachEffect.AttachTypes=BUFF
[AttachEffectTypes]
0=BUFF
[BUFF]
Duration=50
ArmorMultiplier=0.5
"#,
        ))
        .expect("rules");
        assert!(rules.phobos());
        let mut sim = rival_arena(&rules, 0xD7_9A);
        let target = sim
            .spawn_object("MTNK", "Russians", 12, 10, 0, &rules)
            .expect("spawn target");
        sim.substrate.entities.begin_pass();
        let answer = FireAnswer {
            target: TargetKind::Entity(target),
            weapon_index: 0,
            code: FireError::Ok,
            jumpjet_facing: None,
            body_facing: None,
        };
        assert!(answer.target_unchanged(&sim.substrate.entities));
        let warhead = sim.interner.intern("HIT");
        let detonations = crate::sim::attach_effect::apply_warhead_attach_effects(
            target,
            warhead,
            None,
            None,
            &rules,
            &mut crate::sim::attach_effect::AttachEffectAnimOwners {
                object_placement_scope_depth: sim.object_placement_scope_depth(),
                substrate: &mut sim.substrate,
                interner: &mut sim.interner,
                building_upgrade_art_names: &sim.building_upgrade_art_names,
                terrain_objects: &mut sim.terrain_objects,
                ore_growth_config: &sim.ore_growth_config,
                ore_growth_state: &mut sim.ore_growth_state,
                houses: &sim.houses,
                session: &sim.session,
                rng: &mut sim.scenario_rng,
                native_unique_ids: &mut sim.native_unique_ids,
                fog: &mut sim.fog,
                lifecycle_test_events: &mut sim.lifecycle_test_events,
                sounds: &mut sim.sound_events,
                projectiles: &mut sim.projectiles,
                waves: &mut sim.waves,
                expiry_listeners: &mut sim.expiry_listeners,
                resolved_terrain: &mut sim.map.resolved_terrain,
                shared_cell_dummy: &sim.map.shared_cell_dummy,
                overlay_grid: &mut sim.map.overlay_grid,
                smudge_grid_slot: &mut sim.map.smudge_grid,
                dirty_cells: &mut sim.dirty_cells,
                power_states: &sim.power_states,
                alpha_shapes: &mut sim.alpha_shapes,
            },
        );
        assert!(detonations.is_empty());
        let entity = sim.substrate.entities.get(target).expect("target");
        assert!(
            !entity.has_attachments(),
            "Phobos attach effects live on Seldom, not Attachments"
        );
        assert!(!entity.phobos_attach_effects().is_empty());
        assert!(!answer.target_unchanged(&sim.substrate.entities));
    }

    #[test]
    fn phase3_safe_target_invalidates_when_simple_deployer_promotes_unload_for_magnetron() {
        let rules_ini = crate::sim::arena_fixture::clear_ground_ini(
            r#"
[General]
[Sides]
GDI=Americans
Nod=Russians
[Countries]
0=Americans
1=Russians
[Americans]
Side=GDI
[Russians]
Side=Nod
[VehicleTypes]
0=SCHP
1=TELE
[Animations]
0=SCHPDEP
[WeaponTypes]
0=MagBeam
[Projectiles]
0=InvisoP
[Warheads]
0=MagWH
[SCHP]
Strength=300
Armor=heavy
Speed=7
SpeedType=Track
MovementZone=Normal
IsSimpleDeployer=yes
DeployTime=0.5
DeployToLand=no
DeployingAnim=SCHPDEP
Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}
[TELE]
Strength=300
Armor=heavy
Speed=5
SpeedType=Track
MovementZone=Normal
Primary=MagBeam
Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}
[MagBeam]
Damage=1
ROF=20
Range=8
Projectile=InvisoP
Speed=100
Warhead=MagWH
[InvisoP]
Inviso=yes
[MagWH]
IsLocomotor=yes
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
"#,
        );
        let art_ini = crate::rules::ini_parser::IniFile::from_str(
            "[SCHPDEP]\nRate=1\nLoopCount=1\n",
        );
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini)
            .expect("rules");
        let mut art = crate::rules::art_data::ArtRegistry::from_ini(&art_ini);
        art.bind_anim_frame_count_for_test("SCHPDEP", 16);
        rules.install_art_data(art);
        let mut sim = rival_arena(&rules, 0xD7_9B);
        sim.separate_turn_streams(true);
        sim.resolve_type_handles(&rules);
        sim.interner.cover_types(&rules);

        // Lower-ID deployer queues Unload (which promotes to MissionType::Unload
        // = 0x10 and begins simple-deployer animation during its own Phase 3
        // visit), while higher-ID Magnetron targets it on Attack. Without
        // snapshotting mission/deploying/locomotor in Phase 3, the deployer was
        // falsely marked safe-target and triggered the world_fire.rs:556 stale
        // FireAnswer debug_assert_eq!.
        let deployer = sim
            .spawn_object("SCHP", "Russians", 12, 10, 0, &rules)
            .expect("spawn deployer");
        let magnetron = sim
            .spawn_object("TELE", "Americans", 10, 10, 0, &rules)
            .expect("spawn magnetron");
        assert!(deployer < magnetron);
        if let Some((entity, mission)) = sim.substrate.entities.get_mut_with_mission(deployer) {
            mission.assign_transition(
                crate::sim::mission::MissionId::from_known(
                    crate::sim::mission::MissionType::Guard,
                ),
                0,
            );
            crate::sim::mission::authority::queue_entity_mission_deferred(
                entity,
                mission,
                crate::sim::mission::MissionId::from_known(
                    crate::sim::mission::MissionType::Unload,
                ),
            );
        }
        sim.substrate
            .entities
            .attack_target_mut_for_test(magnetron)
            .expect("magnetron target")
            .set_for_test(Some(crate::sim::combat::TargetKind::Entity(deployer)));
        if let Some((_, mission)) = sim.substrate.entities.get_mut_with_mission(magnetron) {
            mission.set_current_for_test(
                crate::sim::mission::MissionId::from_known(
                    crate::sim::mission::MissionType::Attack,
                ),
                0,
            );
        }

        let _ = sim.advance_tick(&[], Some(&rules), None, None, 67);
        let deployer_entity = sim.substrate.entities.get(deployer).expect("deployer");
        let promoted = sim
            .substrate
            .entities
            .mission(deployer)
            .map(|m| m.current())
            == Some(crate::sim::mission::MissionId::from_known(
                crate::sim::mission::MissionType::Unload,
            ))
            || deployer_entity.unit_deploying()
            || deployer_entity.is_fully_deployed();
        assert!(
            promoted,
            "deployer must have promoted Unload / started or completed deploy during Phase 3"
        );
    }
}
