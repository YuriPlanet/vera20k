// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The post-move and firing workers own disjoint ranges of candidates.
//! Each local plan lives only until the worker has emitted its changes.
//! Clocks and unchanged infantry sleep decisions take one bit each. Only
//! a change of action, aim or special state needs an individual record.
//! Hand-outs that feed the entity journals stay in candidate order, as
//! do sound calls, Gattling updates and deferred visits within each phase.

use super::{
    FireAnswer, FireAnswers, GattlingTail, MoveCandidate, MoveSoundPlan, PostMovePlan,
    PostTurnPlan, PureFacingWrite,
};
use crate::map::resolved_terrain::{DetachedRun, SharedCellDummy};
use crate::sim::entity_store::EntityStore;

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
    countdowns: Vec<(u8, i32)>,
    sounds: Vec<(usize, u32)>,
    pure: Mask,
    turrets: Mask,
    clear_sleep: Mask,
    edits: Mask,
    infantry: Mask,
    /// Pure infantrymen whose turn sets their team's leaving-map byte.
    latches: Mask,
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
                MoveSoundPlan::UpdateCountdown(count) => self.countdowns.push((local as u8, count)),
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
                if let Some(outcome) = gattling {
                    self.tails.push(GattlingTail {
                        id: candidate.id,
                        outcome,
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

    pub(crate) fn apply_motion(&self, entities: &mut EntityStore, candidates: &[MoveCandidate]) {
        for (page, actors) in self.0.iter().zip(candidates.chunks(WIDTH)) {
            for offset in members(page.bodies) {
                let c = actors[offset];
                if let Some(counter) = entities.body_frame_counter_mut_at_slot(c.slot, c.id) {
                    crate::sim::animation::tick_foot_body_frame_counter(counter, true);
                }
            }
            for &(offset, count) in &page.countdowns {
                let c = actors[usize::from(offset)];
                if let Some(state) = entities.move_sound_mut_at_slot(c.slot, c.id) {
                    state.update_countdown(count);
                }
            }
        }
    }

    pub(crate) fn sounds(&self) -> impl Iterator<Item = (usize, u32)> + '_ {
        self.0.iter().flat_map(|page| page.sounds.iter().copied())
    }

    pub(crate) fn apply_turns(
        &self,
        entities: &mut EntityStore,
        candidates: &[MoveCandidate],
        frame: u32,
        sleep: bool,
        answers: &mut FireAnswers,
    ) {
        for (page, actors) in self.0.iter().zip(candidates.chunks(WIDTH)) {
            answers.finished_loops += u64::from(page.loops);
            answers.blocked_men += u64::from(page.blocked);
            answers.disguisers += u64::from(page.disguisers);
            answers.team_latches += u64::from(page.latches.count_ones());
            answers.note_gattling_tails(&page.tails);
            page.apply_turns(entities, actors, frame, sleep);
        }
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
    use crate::sim::combat::gattling::UnitFireOutcome;
    use crate::sim::movement::parallel_pass::apply_post_move_batch;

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
                PostTurnPlan::PureUnit {
                    slot,
                    clear_ion_lift: index % 5 == 0,
                    advance_turret_anim: index % 3 == 0,
                    facing_write: None,
                    jumpjet_facing: None,
                    gattling: (index % 5 == 0).then_some(UnitFireOutcome::NoTarget),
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
            batch.apply_turns(&mut changed, &actors, frame, true, &mut answers);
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
            for actor in &actors {
                let id = actor.id;
                assert_eq!(
                    original.body_frame_counter(id),
                    changed.body_frame_counter(id)
                );
                assert_eq!(original.move_sound(id), changed.move_sound(id));
                assert_eq!(
                    original.turret_anim_frame(id),
                    changed.turret_anim_frame(id)
                );
                assert_eq!(original.sleeps_until(id), changed.sleeps_until(id));
                assert_eq!(original.stage(id), changed.stage(id));
                assert_eq!(original.body_facing(id), changed.body_facing(id));
            }
        }
    }
}
