// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The post-move and firing workers own disjoint ranges of candidates.
//! Each local plan lives only until the worker has emitted its changes.
//! Clocks and unchanged infantry sleep decisions take one bit each. Only
//! a change of action, aim or special state needs an individual record.
//! Every commit writes only each candidate's own columns and record, so
//! once each candidate with a write is known to hold a live slot of its
//! own, the commits split by slot range across the workers
//! ([`EntityStore::commit_slot_buckets`]); otherwise they run in candidate
//! order. Hand-outs that feed the entity journals are noted in candidate
//! order ahead of the writes, and sound calls, Gattling sound replays and
//! deferred visits keep candidate order within each phase.

use super::{
    FireAnswer, FireAnswers, GattlingTail, MoveCandidate, MoveSoundPlan, PostMovePlan,
    PostTurnPlan, PureFacingWrite, TailPlan,
};
use crate::map::resolved_terrain::{DetachedRun, SharedCellDummy};
use crate::sim::entity_store::{
    CLOCK_BUCKET_SHIFT, CLOCK_BUCKET_SIZE, EntitySlot, EntityStore, SlotCommit,
};

type Mask = u128;
const WIDTH: usize = Mask::BITS as usize;

#[inline]
fn members(mut mask: Mask) -> impl Iterator<Item = usize> {
    std::iter::from_fn(move || {
        if mask == 0 {
            return None;
        }
        let index = mask.trailing_zeros() as usize;
        mask &= mask - 1;
        Some(index)
    })
}

pub(crate) struct Batch(Vec<Page>);

#[derive(Default)]
struct Page {
    bodies: Mask,
    /// Members whose moving sound's countdown is updated, one entry each in
    /// `countdowns`, in member order.
    counts: Mask,
    countdowns: Vec<i32>,
    sounds: Vec<(usize, u32)>,
    pure: Mask,
    turrets: Mask,
    clear_sleep: Mask,
    edits: Mask,
    infantry: Mask,
    /// Pure infantrymen whose turn sets their team's leaving-map byte.
    latches: Mask,
    /// Pure Gattlings, one tail each in `tails`, in member order.
    gattlings: Mask,
    actions: Vec<Action>,
    units: Vec<Unit>,
    tails: Vec<GattlingTail>,
    deferred: Vec<Deferred>,
    loops: u8,
    blocked: u8,
    disguisers: u8,
}

struct Action {
    decrement_fear: bool,
    clear_latch: bool,
    snap: Option<u8>,
    action: Option<(i32, i32)>,
    sleep: Option<(u32, u8)>,
}

impl Action {
    /// Whether the edit writes the infantryman, beyond his sleep record.
    fn writes(&self) -> bool {
        self.decrement_fear || self.clear_latch || self.snap.is_some() || self.action.is_some()
    }
}

struct Unit {
    clear_lift: bool,
    aim: Option<PureFacingWrite>,
    jumpjet: Option<u16>,
}

#[derive(Clone, Copy)]
pub(crate) struct Deferred {
    pub(crate) index: usize,
    pub(crate) survived: bool,
    pub(crate) answer: Option<FireAnswer>,
}

/// How [`Batch::apply_turns`] committed the pure plans, which says how the
/// caller finishes the Gattling tails ([`Batch::tails`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TurnCommit {
    /// By slot range: the tails' writes are made, and only their sound
    /// calls remain, to replay in candidate order
    /// (`gattling::play_planned_tail_sound`).
    Bucketed,
    /// In candidate order, as a candidate did not hold a live slot of its
    /// own: each tail is still to run whole
    /// (`gattling::unit_fire_update_tail`).
    InOrder,
}

/// One candidate's post-move writes in a bucketed commit.
struct Motion {
    slot: EntitySlot,
    body: bool,
    countdown: Option<i32>,
}

/// One candidate's pure-turn writes in a bucketed commit, in the order the
/// in-order commit makes them for it: the turret count, the sleep record or
/// the edit, then the Gattling tail.
struct Turn<'a> {
    slot: EntitySlot,
    turret: bool,
    clear_sleep: bool,
    edit: Edit<'a>,
    tail: Option<&'a TailPlan>,
}

enum Edit<'a> {
    None,
    Infantry(&'a Action),
    Unit(&'a Unit),
}

impl Turn<'_> {
    fn write_to(&self, commit: &mut SlotCommit<'_>, frame: u32, sleep: bool) {
        if self.turret {
            commit.advance_turret_anim_frame();
        }
        if self.clear_sleep {
            commit.record_sleep_after_turn(frame, None);
        }
        match self.edit {
            Edit::None => {}
            Edit::Infantry(edit) => {
                commit.apply_pure_infantry_turn(
                    frame,
                    edit.decrement_fear,
                    edit.clear_latch,
                    edit.snap,
                    edit.action,
                );
                if sleep {
                    commit.record_sleep_after_turn(frame, edit.sleep);
                }
            }
            Edit::Unit(edit) => {
                if edit.clear_lift {
                    commit.clear_ion_blast_lift();
                }
                if let Some(write) = edit.aim {
                    commit.apply_pure_unit_facing(write);
                }
                if let Some(facing) = edit.jumpjet {
                    commit.aim_jumpjet_facing(facing, frame);
                }
            }
        }
        if let Some(plan) = self.tail {
            commit.commit_gattling_tail(plan.stage_call, plan.write, plan.advance_turret);
        }
    }
}

/// Work listed by bucket of [`CLOCK_BUCKET_SIZE`] slots for
/// [`EntityStore::commit_slot_buckets`], one entry per candidate. Listing
/// fails once a candidate no longer holds its slot or shares it with one
/// listed before: only the in-order commit is known to be exact there.
struct SlotLists<T> {
    lists: Vec<Vec<T>>,
    listed: Vec<u64>,
}

impl<T> SlotLists<T> {
    fn new(entities: &EntityStore) -> Self {
        let slots = entities.slot_len();
        Self {
            lists: std::iter::repeat_with(Vec::new)
                .take(slots.div_ceil(CLOCK_BUCKET_SIZE))
                .collect(),
            listed: vec![0; slots.div_ceil(64)],
        }
    }

    /// List `work` for `candidate`'s slot; `false`, listing nothing, when
    /// the slot no longer holds the candidate or is listed already.
    #[must_use]
    fn list(&mut self, entities: &EntityStore, candidate: MoveCandidate, work: T) -> bool {
        let index = candidate.slot.index();
        let bit = 1u64 << (index % 64);
        if !entities.holds_at_slot(candidate.slot, candidate.id) || self.listed[index / 64] & bit != 0
        {
            return false;
        }
        self.listed[index / 64] |= bit;
        self.lists[index >> CLOCK_BUCKET_SHIFT].push(work);
        true
    }
}

impl Page {
    #[inline]
    fn push(
        &mut self,
        entities: &EntityStore,
        index: usize,
        candidate: MoveCandidate,
        motion: PostMovePlan,
        turn: PostTurnPlan,
    ) {
        let local = index % WIDTH;
        let bit = 1 << local;
        if let Some(slot) = motion.slot {
            if motion.body_frame_due {
                self.bodies |= bit;
            }
            match motion.move_sound {
                MoveSoundPlan::NoOp => {}
                MoveSoundPlan::UpdateCountdown(count) => {
                    self.counts |= bit;
                    self.countdowns.push(count);
                }
                MoveSoundPlan::RunFull => {
                    let before = candidate
                        .body_frame_before_process
                        .unwrap_or_else(|| entities.body_frame_counter_at(slot).get());
                    self.sounds.push((index, before));
                }
            }
        }
        match turn {
            PostTurnPlan::PureUnit {
                clear_ion_lift,
                advance_turret_anim,
                facing_write,
                jumpjet_facing,
                gattling,
                disguiser,
                ..
            } => {
                self.disguisers += u8::from(disguiser);
                if advance_turret_anim {
                    self.turrets |= bit;
                }
                if let Some(plan) = gattling {
                    self.gattlings |= bit;
                    self.tails.push(GattlingTail {
                        id: candidate.id,
                        plan,
                    });
                }
                if clear_ion_lift || facing_write.is_some() || jumpjet_facing.is_some() {
                    self.edits |= bit;
                    self.units.push(Unit {
                        clear_lift: clear_ion_lift,
                        aim: facing_write,
                        jumpjet: jumpjet_facing,
                    });
                }
            }
            PostTurnPlan::PureInfantry {
                decrement_fear,
                clear_firing_latch,
                snap_facing,
                action,
                sleep,
                loop_over,
                blocked,
                latch_team,
                ..
            } => {
                self.loops += u8::from(loop_over);
                self.blocked += u8::from(blocked);
                if latch_team {
                    self.latches |= bit;
                }
                if decrement_fear
                    || clear_firing_latch
                    || snap_facing.is_some()
                    || action.is_some()
                    || sleep.is_some()
                {
                    self.edits |= bit;
                    self.infantry |= bit;
                    self.actions.push(Action {
                        decrement_fear,
                        clear_latch: clear_firing_latch,
                        snap: snap_facing,
                        action,
                        sleep,
                    });
                } else {
                    self.clear_sleep |= bit;
                }
            }
            PostTurnPlan::Deferred | PostTurnPlan::DeferredFire(_) => {
                self.deferred.push(Deferred {
                    index,
                    survived: motion.slot.is_some(),
                    answer: match turn {
                        PostTurnPlan::DeferredFire(answer) => Some(answer),
                        _ => None,
                    },
                });
                return;
            }
        }
        self.pure |= bit;
    }

    fn apply_turns(
        &self,
        entities: &mut EntityStore,
        candidates: &[MoveCandidate],
        frame: u32,
        sleep: bool,
    ) {
        // These counters touch only the actor's own auxiliary columns.
        // None of them enter the hand-out journals.
        for offset in members(self.turrets) {
            let c = candidates[offset];
            entities.advance_turret_anim_frame_at_slot(c.slot, c.id);
        }
        if sleep {
            for offset in members(self.clear_sleep) {
                let c = candidates[offset];
                entities.record_sleep_after_turn_at_slot(c.slot, c.id, frame, None);
            }
        }
        let mut actions = self.actions.iter();
        let mut units = self.units.iter();
        for offset in members(self.edits) {
            let c = candidates[offset];
            if self.infantry >> offset & 1 != 0 {
                let edit = actions.next().expect("one action per marked infantryman");
                entities.apply_pure_infantry_turn_at_slot(
                    c.slot,
                    c.id,
                    frame,
                    edit.decrement_fear,
                    edit.clear_latch,
                    edit.snap,
                    edit.action,
                );
                if sleep {
                    entities.record_sleep_after_turn_at_slot(c.slot, c.id, frame, edit.sleep);
                }
            } else {
                let edit = units.next().expect("one update per marked vehicle");
                if edit.clear_lift {
                    entities.clear_ion_blast_lift_at_slot(c.slot, c.id);
                }
                if let Some(write) = edit.aim {
                    entities.apply_pure_unit_facing_at_slot(c.slot, c.id, write);
                }
                if let Some(facing) = edit.jumpjet
                    && let Some(loco) = entities.get_mut(c.id).and_then(|e| e.locomotor.as_mut())
                {
                    loco.aim_jumpjet_facing(facing, frame);
                }
            }
        }
        debug_assert!(actions.next().is_none() && units.next().is_none());
    }

    /// Note in the touch logs the hand-outs that [`Self::apply_turns`]
    /// notes, in its order, ahead of a bucketed commit of the same edits.
    fn note_edits(&self, entities: &mut EntityStore, candidates: &[MoveCandidate]) {
        let mut actions = self.actions.iter();
        let mut units = self.units.iter();
        for offset in members(self.edits) {
            let c = candidates[offset];
            let bit: Mask = 1 << offset;
            if self.infantry & bit != 0 {
                if actions.next().is_some_and(Action::writes) {
                    entities.note_hand_out_without_expiry_at_slot(c.slot, c.id);
                }
            } else if let Some(edit) = units.next() {
                if edit.aim.is_some_and(PureFacingWrite::facing_changed) {
                    entities.note_hand_out_without_expiry_at_slot(c.slot, c.id);
                }
                if edit.jumpjet.is_some() {
                    entities.note_hand_out_at_slot(c.slot, c.id);
                }
            }
        }
    }
}

impl Batch {
    pub(super) fn build(
        entities: &EntityStore,
        candidates: &[MoveCandidate],
        dummy: &SharedCellDummy,
        plan: impl Fn(&mut DetachedRun, usize) -> (PostMovePlan, PostTurnPlan) + Sync,
    ) -> Self {
        Self(crate::sim::parallel::map_indices_with_worker_init(
            candidates.len().div_ceil(WIDTH),
            || dummy.detach(),
            |detached, page| {
                let start = page * WIDTH;
                let end = (start + WIDTH).min(candidates.len());
                let mut out = Page::default();
                for index in start..end {
                    let (motion, turn) = plan(detached, index);
                    out.push(entities, index, candidates[index], motion, turn);
                }
                out
            },
        ))
    }

    /// The Foot body frame ticks and the moving sounds' countdowns, by slot
    /// range when every candidate with one holds a slot of its own, else in
    /// candidate order. Neither enters the hand-out journals.
    pub(crate) fn apply_motion(&self, entities: &mut EntityStore, candidates: &[MoveCandidate]) {
        if let Some(lists) = self.motion_lists(entities, candidates) {
            entities.commit_slot_buckets(
                &lists,
                |motion| motion.slot,
                |motion, commit| {
                    if motion.body {
                        commit.tick_body_frame();
                    }
                    if let Some(count) = motion.countdown {
                        commit.update_move_sound_countdown(count);
                    }
                },
            );
            return;
        }
        for (page, actors) in self.0.iter().zip(candidates.chunks(WIDTH)) {
            for offset in members(page.bodies) {
                let c = actors[offset];
                if let Some(counter) = entities.body_frame_counter_mut_at_slot(c.slot, c.id) {
                    crate::sim::animation::tick_foot_body_frame_counter(counter, true);
                }
            }
            for (offset, &count) in members(page.counts).zip(&page.countdowns) {
                let c = actors[offset];
                if let Some(state) = entities.move_sound_mut_at_slot(c.slot, c.id) {
                    state.update_countdown(count);
                }
            }
        }
    }

    /// The post-move writes by bucket of slots, or `None` when the in-order
    /// commit has to make them.
    fn motion_lists(
        &self,
        entities: &EntityStore,
        candidates: &[MoveCandidate],
    ) -> Option<Vec<Vec<Motion>>> {
        let mut lists = SlotLists::new(entities);
        for (page, actors) in self.0.iter().zip(candidates.chunks(WIDTH)) {
            debug_assert_eq!(page.counts.count_ones() as usize, page.countdowns.len());
            let mut countdowns = members(page.counts)
                .zip(page.countdowns.iter().copied())
                .peekable();
            for offset in members(page.bodies | page.counts) {
                let bit: Mask = 1 << offset;
                let motion = Motion {
                    slot: actors[offset].slot,
                    body: page.bodies & bit != 0,
                    countdown: countdowns
                        .next_if(|&(at, _)| at == offset)
                        .map(|(_, count)| count),
                };
                if !lists.list(entities, actors[offset], motion) {
                    return None;
                }
            }
        }
        Some(lists.lists)
    }

    pub(crate) fn sounds(&self) -> impl Iterator<Item = (usize, u32)> + '_ {
        self.0.iter().flat_map(|page| page.sounds.iter().copied())
    }

    /// The pure plans' writes and the planned Gattling tails' state, after
    /// the pass counters. When every candidate with a write holds a live
    /// slot of its own, the hand-outs are noted in the in-order commit's
    /// order and the writes are made by slot range ([`TurnCommit::Bucketed`]);
    /// otherwise the pure plans commit in candidate order and the tails are
    /// left to run whole ([`TurnCommit::InOrder`]).
    #[must_use = "an in-order commit leaves the Gattling tails to run whole"]
    pub(crate) fn apply_turns(
        &self,
        entities: &mut EntityStore,
        candidates: &[MoveCandidate],
        frame: u32,
        sleep: bool,
        answers: &mut FireAnswers,
    ) -> TurnCommit {
        for page in &self.0 {
            answers.finished_loops += u64::from(page.loops);
            answers.blocked_men += u64::from(page.blocked);
            answers.disguisers += u64::from(page.disguisers);
            answers.team_latches += u64::from(page.latches.count_ones());
            answers.note_gattling_tails(&page.tails);
        }
        let Some(lists) = self.turn_lists(entities, candidates, sleep) else {
            for (page, actors) in self.0.iter().zip(candidates.chunks(WIDTH)) {
                page.apply_turns(entities, actors, frame, sleep);
            }
            return TurnCommit::InOrder;
        };
        // The in-order commit notes the pages' edits, then the serial tails
        // note their stage calls' writes, in candidate order.
        for (page, actors) in self.0.iter().zip(candidates.chunks(WIDTH)) {
            page.note_edits(entities, actors);
        }
        for (page, actors) in self.0.iter().zip(candidates.chunks(WIDTH)) {
            for (offset, tail) in members(page.gattlings).zip(&page.tails) {
                let c = actors[offset];
                debug_assert_eq!(tail.id, c.id, "a tail out of its candidate's place");
                if tail.plan.stage_call {
                    entities.note_hand_out_at_slot(c.slot, c.id);
                }
            }
        }
        entities.commit_slot_buckets(
            &lists,
            |turn| turn.slot,
            |turn, commit| turn.write_to(commit, frame, sleep),
        );
        TurnCommit::Bucketed
    }

    /// The pure turns' writes by bucket of slots, or `None` when the
    /// in-order commit has to make them.
    fn turn_lists(
        &self,
        entities: &EntityStore,
        candidates: &[MoveCandidate],
        sleep: bool,
    ) -> Option<Vec<Vec<Turn<'_>>>> {
        let mut lists = SlotLists::new(entities);
        for (page, actors) in self.0.iter().zip(candidates.chunks(WIDTH)) {
            debug_assert_eq!(
                (page.edits & page.infantry).count_ones() as usize,
                page.actions.len()
            );
            debug_assert_eq!(
                (page.edits & !page.infantry).count_ones() as usize,
                page.units.len()
            );
            debug_assert_eq!(page.gattlings.count_ones() as usize, page.tails.len());
            let clear = if sleep { page.clear_sleep } else { 0 };
            let mut actions = members(page.edits & page.infantry)
                .zip(&page.actions)
                .peekable();
            let mut units = members(page.edits & !page.infantry)
                .zip(&page.units)
                .peekable();
            let mut tails = members(page.gattlings).zip(&page.tails).peekable();
            for offset in members(page.turrets | clear | page.edits | page.gattlings) {
                let bit: Mask = 1 << offset;
                let edit = if let Some((_, action)) = actions.next_if(|&(at, _)| at == offset) {
                    Edit::Infantry(action)
                } else if let Some((_, unit)) = units.next_if(|&(at, _)| at == offset) {
                    Edit::Unit(unit)
                } else {
                    Edit::None
                };
                let turn = Turn {
                    slot: actors[offset].slot,
                    turret: page.turrets & bit != 0,
                    clear_sleep: clear & bit != 0,
                    edit,
                    tail: tails
                        .next_if(|&(at, _)| at == offset)
                        .map(|(_, tail)| &tail.plan),
                };
                if !lists.list(entities, actors[offset], turn) {
                    return None;
                }
            }
        }
        Some(lists.lists)
    }

    pub(crate) fn tails(&self) -> impl Iterator<Item = GattlingTail> + '_ {
        self.0.iter().flat_map(|page| page.tails.iter().copied())
    }

    /// The pure infantrymen whose turn sets their team's leaving-map byte
    /// again, in candidate order, for the world caller to latch after the
    /// pure plans (`PostTurnPlan::PureInfantry::latch_team`).
    pub(crate) fn team_latches<'a>(
        &'a self,
        candidates: &'a [MoveCandidate],
    ) -> impl Iterator<Item = u64> + 'a {
        self.0
            .iter()
            .zip(candidates.chunks(WIDTH))
            .flat_map(|(page, actors)| members(page.latches).map(move |offset| actors[offset].id))
    }

    pub(crate) fn looping_sounds(&self) -> impl Iterator<Item = usize> + '_ {
        self.0.iter().enumerate().flat_map(|(page, changes)| {
            members(changes.pure).map(move |offset| page * WIDTH + offset)
        })
    }

    /// The ordered firing visits need lookahead for prefetch. Retain just
    /// these records when the rest of the batch is released.
    pub(crate) fn into_deferred(self) -> Vec<Deferred> {
        let mut deferred = Vec::with_capacity(self.0.iter().map(|p| p.deferred.len()).sum());
        for page in self.0 {
            deferred.extend(page.deferred);
        }
        deferred
    }
}

#[cfg(all(test, tests_sim_combat_d_z))]
mod tests {
    use super::*;
    use crate::sim::combat::fire_error::FireError;
    use crate::sim::combat::gattling::{
        GattlingState, UnitFireOutcome, plan_unit_fire_tail, play_planned_tail_sound,
        unit_fire_update_tail,
    };
    use crate::sim::movement::parallel_pass::apply_post_move_batch;
    use crate::sim::rng::SimRng;
    use crate::sim::world::{FrameChannel, FrameEffects, SimSoundEvent};

    /// What a commit leaves on one object that the pure plans and the
    /// Gattling tails write, wakes or stamp.
    fn object_after(entities: &EntityStore, id: u64) -> String {
        format!(
            "{:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {} {}",
            entities.get(id).map(|entity| *entity.gattling()),
            entities.body_frame_counter(id),
            entities.move_sound(id),
            entities.turret_anim_frame(id),
            entities.sleeps_until(id),
            entities.stage(id),
            entities.body_facing(id),
            entities.mission(id),
            entities.owed_visits(id),
            entities.written_this_pass(id),
            entities.is_steady(id),
        )
    }

    fn events(sounds: &FrameChannel<SimSoundEvent>) -> Vec<String> {
        sounds.iter().map(|event| format!("{event:?}")).collect()
    }

    #[test]
    fn mixed_pages_match_individual_commits_and_preserve_event_order() {
        let rules = super::super::tests::combat_rules();
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 1617);
        let mut actors = Vec::new();
        let mut motions = Vec::new();
        let mut turns = Vec::new();
        for index in 0..(2 * WIDTH + 13) {
            let infantry = index % 2 == 0;
            let name = if infantry { "E1" } else { "MTNK" };
            let id = sim
                .spawn_object(
                    name,
                    "Americans",
                    3 + (index % 25) as u16,
                    4 + (index / 25) as u16,
                    0,
                    &rules,
                )
                .unwrap();
            let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
            actors.push(MoveCandidate {
                id,
                slot,
                entered_quiet: false,
                body_frame_before_process: (index % 3 == 0).then_some(index as u32),
            });
            let dead = matches!(index, 0 | 127 | 130 | 256);
            motions.push(PostMovePlan {
                slot: (!dead).then_some(slot),
                body_frame_due: !dead && index % 3 != 0,
                move_sound: match index % 4 {
                    0 => MoveSoundPlan::RunFull,
                    1 => MoveSoundPlan::UpdateCountdown(index as i32),
                    _ => MoveSoundPlan::NoOp,
                },
            });
            turns.push(if dead || index % 7 == 0 {
                PostTurnPlan::Deferred
            } else if infantry {
                PostTurnPlan::PureInfantry {
                    slot,
                    decrement_fear: index % 10 == 0,
                    clear_firing_latch: false,
                    snap_facing: (index % 12 == 0).then_some(1),
                    action: (index % 6 == 0).then_some((0, 3)),
                    sleep: (index % 8 == 0).then_some((370, 1)),
                    loop_over: index % 4 == 0,
                    blocked: index % 10 == 0,
                    latch_team: index % 9 < 2,
                }
            } else {
                // A tank's tail makes no stage call and leaves its turret
                // count alone.
                let gattling = (index % 5 == 0).then(|| {
                    plan_unit_fire_tail(
                        &sim.interner,
                        &rules,
                        sim.substrate.entities.get(id).unwrap(),
                        UnitFireOutcome::NoTarget,
                    )
                });
                PostTurnPlan::PureUnit {
                    slot,
                    clear_ion_lift: index % 5 == 0,
                    advance_turret_anim: index % 3 == 0,
                    facing_write: None,
                    jumpjet_facing: None,
                    gattling,
                    disguiser: index % 3 == 1,
                }
            });
        }
        let dummy = crate::sim::world::effective_shared_cell_dummy(
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
        );
        let mut original = sim.substrate.entities.clone();
        let mut changed = sim.substrate.entities.clone();
        for frame in 40..43 {
            let batch = Batch::build(&changed, &actors, &dummy, |_, i| (motions[i], turns[i]));
            let sounds = apply_post_move_batch(&mut original, &actors, &motions);
            batch.apply_motion(&mut changed, &actors);
            assert_eq!(batch.sounds().collect::<Vec<_>>(), sounds);
            let (deferred, loops, tails) = super::super::apply_pure_post_turn_batch(
                &mut original,
                frame,
                true,
                true,
                &actors,
                &turns,
            );
            let mut answers = FireAnswers::default();
            assert_eq!(
                batch.apply_turns(&mut changed, &actors, frame, true, &mut answers),
                TurnCommit::Bucketed
            );
            assert_eq!(batch.tails().collect::<Vec<_>>(), tails);
            // The team latches, in candidate order across the pages.
            let latches: Vec<u64> = actors
                .iter()
                .zip(&turns)
                .filter(|(_, turn)| {
                    matches!(
                        turn,
                        PostTurnPlan::PureInfantry {
                            latch_team: true,
                            ..
                        }
                    )
                })
                .map(|(actor, _)| actor.id)
                .collect();
            assert!(latches.len() > 2, "pages carry latches");
            assert_eq!(batch.team_latches(&actors).collect::<Vec<_>>(), latches);
            assert_eq!(answers.team_latches(), latches.len() as u64);
            assert_eq!(
                batch
                    .looping_sounds()
                    .map(|i| (actors[i].slot, actors[i].id))
                    .collect::<Vec<_>>(),
                loops
            );
            assert_eq!(
                batch
                    .into_deferred()
                    .into_iter()
                    .map(|visit| (visit.index, visit.answer, visit.survived))
                    .collect::<Vec<_>>(),
                deferred
                    .into_iter()
                    .map(|(i, a)| (i, a, motions[i].slot.is_some()))
                    .collect::<Vec<_>>()
            );
            assert_eq!(original.hand_outs(), changed.hand_outs());
            for actor in &actors {
                assert_eq!(
                    object_after(&original, actor.id),
                    object_after(&changed, actor.id)
                );
            }
            original.begin_pass();
            changed.begin_pass();
        }
    }

    /// Gattling tails planned from the units as they stand, written by slot
    /// range beside the other pure plans and their sound calls replayed in
    /// candidate order, leave what the in-order commit and the serial tails
    /// leave: stage, value and latch, turret counts, wakes, stamps and
    /// hand-outs, the draws on Main and the sound events in order. The
    /// sleepers and owed visits tell a hand-out's wake from a counter's.
    #[test]
    fn bucketed_gattling_tails_match_the_serial_tails() {
        let rules = super::super::tests::gattling_rules();
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 2718);
        let mut actors = Vec::new();
        for index in 0..(WIDTH + 40) {
            let name = if index % 4 == 3 { "MTNK" } else { "GATL" };
            let id = sim
                .spawn_object(
                    name,
                    "Americans",
                    3 + (index % 25) as u16,
                    4 + (index / 25) as u16,
                    0,
                    &rules,
                )
                .unwrap();
            if index % 3 == 0 {
                let entity = sim.substrate.entities.get_mut(id).unwrap();
                *entity.gattling_mut() = GattlingState::from_fields(
                    (index / 3 % 3) as i32,
                    (index % 7) as i32,
                    index % 2 == 0,
                );
                if index % 5 == 0 {
                    entity.veterancy.set_elite();
                }
            }
            if index % 6 == 1 {
                sim.substrate.entities.lift_by_ion_blast_for_test(id, 3);
            }
            let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
            actors.push(MoveCandidate {
                id,
                slot,
                entered_quiet: false,
                body_frame_before_process: None,
            });
        }
        let outcome = |index: usize, frame: u32| match (index + frame as usize) % 6 {
            0 | 1 => UnitFireOutcome::Code(FireError::Ok),
            2 => UnitFireOutcome::Code(FireError::Facing),
            3 => UnitFireOutcome::Code(FireError::Rearm),
            4 => UnitFireOutcome::Code(FireError::Range),
            _ => UnitFireOutcome::NoTarget,
        };
        let dummy = crate::sim::world::effective_shared_cell_dummy(
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
        );
        let motions = vec![
            PostMovePlan {
                slot: None,
                body_frame_due: false,
                move_sound: MoveSoundPlan::NoOp,
            };
            actors.len()
        ];
        let mut original = sim.substrate.entities.clone();
        let mut changed = sim.substrate.entities.clone();
        let (mut serial_rng, mut planned_rng) = (SimRng::new(0x5EED), SimRng::new(0x5EED));
        let mut serial_sounds = FrameChannel::<SimSoundEvent>::default();
        let mut planned_sounds = FrameChannel::<SimSoundEvent>::default();
        let (mut charges, mut draws) = (0, 0);
        for frame in 50..62 {
            for (index, actor) in actors.iter().enumerate() {
                for store in [&mut original, &mut changed] {
                    if (index + frame as usize) % 5 == 0 {
                        store.sleep_until(actor.id, frame + 30, 1);
                    }
                    if index % 4 == 1 {
                        store.owe_visit(actor.id);
                    }
                }
            }
            let turns: Vec<PostTurnPlan> = actors
                .iter()
                .enumerate()
                .map(|(index, actor)| {
                    let entity = changed.get(actor.id).unwrap();
                    PostTurnPlan::PureUnit {
                        slot: actor.slot,
                        clear_ion_lift: index % 6 == 1,
                        advance_turret_anim: index % 8 == 3,
                        facing_write: None,
                        jumpjet_facing: (index % 9 == 2).then_some(64),
                        gattling: (index % 4 != 3).then(|| {
                            plan_unit_fire_tail(
                                &sim.interner,
                                &rules,
                                entity,
                                outcome(index, frame),
                            )
                        }),
                        disguiser: false,
                    }
                })
                .collect();
            let batch = Batch::build(&changed, &actors, &dummy, |_, i| (motions[i], turns[i]));

            let (_, _, tails) = super::super::apply_pure_post_turn_batch(
                &mut original,
                frame,
                true,
                false,
                &actors,
                &turns,
            );
            for tail in &tails {
                unit_fire_update_tail(
                    &mut original,
                    &sim.interner,
                    &sim.session,
                    &mut serial_rng,
                    &sim.fog,
                    &sim.house_alliances,
                    &mut serial_sounds,
                    &sim.houses,
                    sim.map.resolved_terrain.as_ref(),
                    &sim.super_weapons,
                    tail.id,
                    tail.plan.outcome,
                    &rules,
                    &mut FrameEffects::default(),
                );
            }

            let mut answers = FireAnswers::default();
            assert_eq!(
                batch.apply_turns(&mut changed, &actors, frame, true, &mut answers),
                TurnCommit::Bucketed
            );
            for tail in batch.tails() {
                play_planned_tail_sound(
                    &mut planned_rng,
                    &mut planned_sounds,
                    &rules,
                    tail.id,
                    tail.plan.sound,
                    |_| {},
                );
            }
            assert_eq!(batch.tails().collect::<Vec<_>>(), tails);
            let (planned, charging) = answers.gattling_tails();
            assert_eq!(planned, tails.len() as u64);
            charges += charging;
            draws += tails
                .iter()
                .filter(|tail| {
                    matches!(
                        tail.plan.sound,
                        crate::sim::combat::gattling::TailSound::Charge {
                            report: Some(_),
                            ..
                        }
                    )
                })
                .count();

            assert_eq!(original.hand_outs(), changed.hand_outs(), "frame {frame}");
            assert_eq!(serial_rng.state(), planned_rng.state(), "frame {frame}");
            assert_eq!(
                events(&serial_sounds),
                events(&planned_sounds),
                "frame {frame}"
            );
            for actor in &actors {
                assert_eq!(
                    object_after(&original, actor.id),
                    object_after(&changed, actor.id),
                    "frame {frame}"
                );
            }
            original.begin_pass();
            changed.begin_pass();
        }
        assert!(
            charges > 100 && draws > 20,
            "{charges} charging tails, {draws} report draws"
        );
        assert!(
            planned_sounds
                .iter()
                .any(|event| matches!(event, SimSoundEvent::GattlingLoopStop { .. })),
            "a stage-up stops a loop"
        );
    }

    /// A candidate listed twice shares its slot: the commits fall back to
    /// candidate order, and the tails are left to run whole.
    #[test]
    fn a_shared_slot_commits_in_candidate_order() {
        let rules = super::super::tests::gattling_rules();
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 3141);
        let mut actors = Vec::new();
        for index in 0..6u16 {
            let id = sim
                .spawn_object("GATL", "Americans", 5 + index, 6, 0, &rules)
                .unwrap();
            let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
            actors.push(MoveCandidate {
                id,
                slot,
                entered_quiet: false,
                body_frame_before_process: None,
            });
        }
        actors.push(actors[2]);
        let motions: Vec<PostMovePlan> = actors
            .iter()
            .map(|actor| PostMovePlan {
                slot: Some(actor.slot),
                body_frame_due: true,
                move_sound: MoveSoundPlan::UpdateCountdown(4),
            })
            .collect();
        let turns: Vec<PostTurnPlan> = actors
            .iter()
            .map(|actor| PostTurnPlan::PureUnit {
                slot: actor.slot,
                clear_ion_lift: false,
                advance_turret_anim: false,
                facing_write: None,
                jumpjet_facing: None,
                gattling: Some(plan_unit_fire_tail(
                    &sim.interner,
                    &rules,
                    sim.substrate.entities.get(actor.id).unwrap(),
                    UnitFireOutcome::Code(FireError::Rearm),
                )),
                disguiser: false,
            })
            .collect();
        let dummy = crate::sim::world::effective_shared_cell_dummy(
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
        );
        let mut original = sim.substrate.entities.clone();
        let mut changed = sim.substrate.entities.clone();
        let batch = Batch::build(&changed, &actors, &dummy, |_, i| (motions[i], turns[i]));
        assert!(batch.motion_lists(&changed, &actors).is_none());
        apply_post_move_batch(&mut original, &actors, &motions);
        batch.apply_motion(&mut changed, &actors);
        let (_, _, tails) = super::super::apply_pure_post_turn_batch(
            &mut original,
            70,
            true,
            false,
            &actors,
            &turns,
        );
        let mut answers = FireAnswers::default();
        assert_eq!(
            batch.apply_turns(&mut changed, &actors, 70, true, &mut answers),
            TurnCommit::InOrder
        );
        let mut rngs = [SimRng::new(7), SimRng::new(7)];
        let mut sounds = [
            FrameChannel::<SimSoundEvent>::default(),
            FrameChannel::<SimSoundEvent>::default(),
        ];
        for ((store, rng), channel) in [&mut original, &mut changed]
            .into_iter()
            .zip(&mut rngs)
            .zip(&mut sounds)
        {
            for tail in &tails {
                unit_fire_update_tail(
                    store,
                    &sim.interner,
                    &sim.session,
                    rng,
                    &sim.fog,
                    &sim.house_alliances,
                    channel,
                    &sim.houses,
                    sim.map.resolved_terrain.as_ref(),
                    &sim.super_weapons,
                    tail.id,
                    tail.plan.outcome,
                    &rules,
                    &mut FrameEffects::default(),
                );
            }
        }
        assert_eq!(original.hand_outs(), changed.hand_outs());
        assert_eq!(rngs[0].state(), rngs[1].state());
        assert_eq!(events(&sounds[0]), events(&sounds[1]));
        for actor in &actors {
            assert_eq!(
                object_after(&original, actor.id),
                object_after(&changed, actor.id)
            );
        }
    }
}
