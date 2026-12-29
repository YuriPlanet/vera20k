// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The post-move and firing workers own disjoint ranges of candidates.
//! Each local plan lives only until the worker has emitted its changes.
//! Clocks and unchanged infantry sleep decisions take one bit each. Only
//! a change of action, aim or special state needs an individual record.
//! Consume the page masks in actor order. The entity store records
//! each write as it happens, including repeated visits to the same slot.

use super::{
    FireAnswer, FireAnswers, GattlingTail, MoveCandidate, MoveSoundPlan, PostMovePlan,
    PostTurnPlan, PreparedShot, PureFacingWrite,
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

#[derive(Default)]
pub(crate) struct Batch {
    pages: Vec<Page>,
    deferred: Vec<Deferred>,
}

#[derive(Default)]
struct Page {
    page_idx: usize,
    bodies: Mask,
    /// Members whose moving sound's countdown is updated, one entry each in
    /// `countdowns`, in member order.
    counts: Mask,
    countdowns: Vec<i32>,
    sounds: Vec<(usize, MoveSoundPlan)>,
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

#[derive(Clone)]
pub(crate) struct Deferred {
    pub(crate) index: usize,
    pub(crate) survived: bool,
    pub(crate) answer: Option<FireAnswer>,
    pub(crate) prepared: Option<Box<PreparedShot>>,
}

impl Page {
    fn new(page_idx: usize) -> Self {
        Self {
            page_idx,
            ..Self::default()
        }
    }

    fn clear(&mut self) {
        self.bodies = 0;
        self.counts = 0;
        self.countdowns.clear();
        self.sounds.clear();
        self.pure = 0;
        self.turrets = 0;
        self.clear_sleep = 0;
        self.edits = 0;
        self.infantry = 0;
        self.latches = 0;
        self.actions.clear();
        self.units.clear();
        self.tails.clear();
        self.deferred.clear();
        self.loops = 0;
        self.blocked = 0;
        self.disguisers = 0;
    }
    #[inline]
    fn push(
        &mut self,
        index: usize,
        candidate: MoveCandidate,
        motion: Option<PostMovePlan>,
        turn: PostTurnPlan,
    ) {
        let local = index % WIDTH;
        let bit = 1 << local;
        if let Some(motion) = motion {
            if motion.body_frame_due {
                self.bodies |= bit;
            }
            match motion.move_sound {
                MoveSoundPlan::NoOp => {}
                MoveSoundPlan::UpdateCountdown(count) => {
                    self.counts |= bit;
                    self.countdowns.push(count);
                }
                edge @ (MoveSoundPlan::Start | MoveSoundPlan::Release) => {
                    self.sounds.push((index, edge))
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
            PostTurnPlan::Deferred
            | PostTurnPlan::DeferredFire(_)
            | PostTurnPlan::DeferredPrepared(..) => {
                let (answer, prepared) = match turn {
                    PostTurnPlan::DeferredFire(answer) => (Some(answer), None),
                    PostTurnPlan::DeferredPrepared(answer, prepared) => {
                        (Some(answer), Some(prepared))
                    }
                    _ => (None, None),
                };
                self.deferred.push(Deferred {
                    index,
                    survived: motion.is_some(),
                    answer,
                    prepared,
                });
                return;
            }
        }
        self.pure |= bit;
    }

    /// Preserve the existing page publication sequence. The regional
    /// receiver will reject the entire stream before any note if a grant
    /// cannot be resolved or if two main edits alias the same actor.
    fn collect_regional_turn_edits(
        &self,
        entities: &EntityStore,
        candidates: &[MoveCandidate],
        sleep: bool,
        edits: &mut Vec<(crate::sim::entity_store::RegionalAddress, crate::sim::entity_store::RegionalTurnEdit)>,
    ) -> Option<()> {
        use crate::sim::entity_store::RegionalTurnEdit as Edit;
        let mut push = |offset: usize, edit| {
            let c = candidates[offset];
            edits.push((entities.regional_address(c.id)?, edit));
            Some(())
        };
        for offset in members(self.turrets) {
            push(offset, Edit::Turret)?;
        }
        if sleep {
            for offset in members(self.clear_sleep) {
                push(offset, Edit::Sleep)?;
            }
        }
        let mut actions = self.actions.iter();
        let mut units = self.units.iter();
        for offset in members(self.edits) {
            if self.infantry >> offset & 1 != 0 {
                let action = actions.next().expect("one action per marked infantryman");
                push(offset, Edit::Infantry {
                    decrement_fear: action.decrement_fear, clear_latch: action.clear_latch,
                    snap: action.snap, action: action.action, sleep: action.sleep,
                })?;
            } else {
                let unit = units.next().expect("one update per marked vehicle");
                push(offset, Edit::Unit {
                    clear_lift: unit.clear_lift, aim: unit.aim, jumpjet: unit.jumpjet,
                })?;
            }
        }
        debug_assert!(actions.next().is_none() && units.next().is_none());
        Some(())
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
    pub(super) fn build_into(
        &mut self,
        candidates: &[MoveCandidate],
        dummy: &SharedCellDummy,
        plan: impl Fn(&mut DetachedRun, usize) -> (Option<PostMovePlan>, PostTurnPlan) + Sync,
    ) {
        let count = candidates.len();
        let needed = count.div_ceil(WIDTH);
        self.pages.truncate(needed);
        self.pages.extend((self.pages.len()..needed).map(Page::new));
        crate::sim::parallel::for_each_mut(&mut self.pages, |out| {
            out.clear();
            let start = out.page_idx * WIDTH;
            let end = (start + WIDTH).min(count);
            let mut detached = dummy.detach();
            for index in start..end {
                let (motion, turn) = plan(&mut detached, index);
                out.push(index, candidates[index], motion, turn);
            }
        });
    }

    pub(super) fn build_spatial_into(
        &mut self,
        candidates: &[MoveCandidate],
        dummy: &SharedCellDummy,
        config: crate::sim::world::spatial_compute::ComputeConfig,
        schedule: &crate::sim::entity_store::RegionalCohortSchedule,
        tile_of: impl Fn(usize) -> Option<(u16, u16)>,
        plan: impl Fn(&mut DetachedRun, usize) -> (Option<PostMovePlan>, PostTurnPlan) + Sync,
    ) -> crate::sim::world::spatial_compute::PlanReport {
        let (decisions, report) = crate::sim::world::spatial_compute::plan_with_cohorts(
            config, schedule, candidates.len(), tile_of, || dummy.detach(), plan,
        );
        let needed = candidates.len().div_ceil(WIDTH);
        self.pages.truncate(needed);
        self.pages.extend((self.pages.len()..needed).map(Page::new));
        for page in &mut self.pages { page.clear(); }
        for (index, (motion, turn)) in decisions.into_iter().enumerate() {
            self.pages[index / WIDTH].push(index, candidates[index], motion, turn);
        }
        report
    }

    #[cfg(test)]
    pub(super) fn build(
        candidates: &[MoveCandidate],
        dummy: &SharedCellDummy,
        plan: impl Fn(&mut DetachedRun, usize) -> (Option<PostMovePlan>, PostTurnPlan) + Sync,
    ) -> Self {
        let mut batch = Self::default();
        batch.build_into(candidates, dummy, plan);
        batch
    }

    /// Apply the motion clocks before delivering sounds.
    pub(crate) fn apply_motion(&self, entities: &mut EntityStore, candidates: &[MoveCandidate]) {
        if entities.regional_storage_enabled() {
            use crate::sim::entity_store::RegionalMotionEdit;
            let edits=self.pages.iter().zip(candidates.chunks(WIDTH)).flat_map(|(page,actors)| {
                let body=members(page.bodies).map(move |offset| {
                    let c=actors[offset];(c.slot,c.id,RegionalMotionEdit::AdvanceBody)
                });
                let sound=members(page.counts).zip(&page.countdowns).map(move |(offset,&count)| {
                    let c=actors[offset];(c.slot,c.id,RegionalMotionEdit::SoundCountdown(count))
                });
                body.chain(sound)
            });
            entities.publish_regional_motion_edits(edits);
            return;
        }
        for (page, actors) in self.pages.iter().zip(candidates.chunks(WIDTH)) {
            for offset in members(page.bodies) {
                let c = actors[offset];
                entities.advance_body_frame_at(c.slot, c.id);
            }
            for (offset, &count) in members(page.counts).zip(&page.countdowns) {
                let c = actors[offset];
                entities.update_move_sound_countdown_at(c.slot, c.id, count);
            }
        }
    }

    pub(crate) fn sounds(&self) -> impl Iterator<Item = (usize, MoveSoundPlan)> + '_ {
        self.pages
            .iter()
            .flat_map(|page| page.sounds.iter().copied())
    }

    pub(crate) fn apply_turns(
        &self,
        entities: &mut EntityStore,
        candidates: &[MoveCandidate],
        frame: u32,
        sleep: bool,
        answers: &mut FireAnswers,
    ) {
        let published = if entities.regional_storage_enabled() {
            let mut edits = Vec::new();
            // All physical row grants are taken after movement/sound callbacks,
            // never retained from the worker's earlier planning snapshot.
            let admitted = self.pages.iter().zip(candidates.chunks(WIDTH)).all(|(page, actors)|
                page.collect_regional_turn_edits(entities, actors, sleep, &mut edits).is_some());
            admitted && entities.publish_regional_turn_edits(&edits, frame, sleep).is_some()
        } else {
            false
        };
        for (page, actors) in self.pages.iter().zip(candidates.chunks(WIDTH)) {
            answers.finished_loops += u64::from(page.loops);
            answers.blocked_men += u64::from(page.blocked);
            answers.disguisers += u64::from(page.disguisers);
            answers.team_latches += u64::from(page.latches.count_ones());
            if !page.tails.is_empty() {
                answers.note_gattling_tails(&page.tails);
            }
            if !published {
                page.apply_turns(entities, actors, frame, sleep);
            }
        }
    }

    pub(crate) fn tails(&self) -> impl Iterator<Item = GattlingTail> + '_ {
        self.pages
            .iter()
            .flat_map(|page| page.tails.iter().copied())
    }

    /// The pure infantrymen whose turn sets their team's leaving-map byte
    /// again, in candidate order, for the world caller to latch after the
    /// pure plans (`PostTurnPlan::PureInfantry::latch_team`).
    pub(crate) fn team_latches<'a>(
        &'a self,
        candidates: &'a [MoveCandidate],
    ) -> impl Iterator<Item = u64> + 'a {
        self.pages
            .iter()
            .zip(candidates.chunks(WIDTH))
            .flat_map(|(page, actors)| members(page.latches).map(move |offset| actors[offset].id))
    }

    pub(crate) fn looping_sounds(&self) -> impl Iterator<Item = usize> + '_ {
        self.pages.iter().enumerate().flat_map(|(page, changes)| {
            members(changes.pure).map(move |offset| page * WIDTH + offset)
        })
    }

    /// Flatten each page's deferred firing records into `self.deferred` in
    /// candidate order while retaining both page and deferred capacities.
    pub(crate) fn collect_deferred(&mut self) {
        self.deferred.clear();
        let total: usize = self.pages.iter().map(|p| p.deferred.len()).sum();
        self.deferred.reserve(total);
        for page in &mut self.pages {
            self.deferred.extend(page.deferred.drain(..));
        }
    }

    /// Mutable view of the flattened deferred records populated by
    /// [`Self::collect_deferred`].
    #[inline]
    pub(crate) fn deferred_mut(&mut self) -> &mut [Deferred] {
        &mut self.deferred
    }
}

#[cfg(all(test, tests_sim_combat_d_z))]
mod tests {
    use super::*;
    use crate::sim::combat::fire_error::FireError;
    use crate::sim::combat::gattling::{GattlingState, UnitFireOutcome, unit_fire_update_tail};
    use crate::sim::movement::parallel_pass::apply_post_move_batch;
    use crate::sim::rng::SimRng;
    use crate::sim::world::{FrameChannel, FrameEffects, SimSoundEvent};

    /// What a commit leaves on one object that the pure plans and the
    /// Gattling tails write, wakes or stamp.
    fn object_after(entities: &EntityStore, id: u64) -> String {
        format!(
            "{:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {} {}",
            entities.get(id).map(|entity| *entity.gattling()),
            entities.body_frame_counter(id),
            entities.move_sound(id),
            entities.turret_anim_frame(id),
            entities.sleeps_until(id),
            entities.stage(id),
            entities.body_facing(id),
            entities.mission(id),
            entities.written_this_pass(id),
            entities.is_steady(id),
        )
    }

    fn events(sounds: &FrameChannel<SimSoundEvent>) -> Vec<String> {
        sounds.iter().map(|event| format!("{event:?}")).collect()
    }

    #[test]
    fn spatial_pure_turn_mixed_pages_match_individual_commits_and_preserve_event_order() {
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
            if !infantry && index % 5 == 0 {
                sim.substrate.entities.lift_by_ion_blast(id, 5);
            }
            let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
            actors.push(MoveCandidate::new(id, slot, false));
            let dead = matches!(index, 0 | 127 | 130 | 256);
            motions.push((!dead).then_some(PostMovePlan {
                body_frame_due: index % 3 != 0,
                move_sound: match index % 4 {
                    0 => MoveSoundPlan::Start,
                    2 => MoveSoundPlan::Release,
                    1 => MoveSoundPlan::UpdateCountdown(index as i32),
                    _ => MoveSoundPlan::NoOp,
                },
            }));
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
                let gattling = (index % 5 == 0).then_some(UnitFireOutcome::NoTarget);
                PostTurnPlan::PureUnit {
                    slot,
                    clear_ion_lift: index % 5 == 0,
                    advance_turret_anim: index % 3 == 0,
                    facing_write: (index % 5 == 1).then_some(PureFacingWrite::new(
                        crate::sim::movement::FacingClass::new(0x2000, 5),
                        Some(crate::sim::movement::FacingClass::new(0x6000, 5)),
                        true, true, true,
                    )),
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
        let mut peers = [sim.substrate.entities.clone(), sim.substrate.entities.clone()];
        for (peer, parallel) in peers.iter_mut().zip([false, true]) {
            assert!(peer.enable_regional_storage(8, parallel));
        }
        let save = |store: &EntityStore| crate::util::save_codec::serialize(store).unwrap();
        let mut batch = Batch::default();
        for frame in 40..43 {
            batch.build_into(&actors, &dummy, |_, i| (motions[i], turns[i].clone()));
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
            for peer in &mut peers {
                batch.apply_motion(peer, &actors);
                let mut peer_answers = FireAnswers::default();
                batch.apply_turns(peer, &actors, frame, true, &mut peer_answers);
                assert_eq!(peer_answers.team_latches(), answers.team_latches());
                assert_eq!(peer_answers.finished_loops(), answers.finished_loops());
                assert_eq!(peer.hand_outs(), changed.hand_outs());
                assert_eq!(save(peer), save(&changed));
                for actor in &actors {
                    assert_eq!(object_after(peer, actor.id), object_after(&changed, actor.id));
                }
                let evidence = peer.regional_turn_write_evidence();
                assert_eq!(evidence.phases, u64::from(frame - 39));
                assert_eq!(evidence.multi_region_phases, evidence.phases);
                assert!(evidence.writes > 0);
                peer.begin_pass();
            }
            assert_eq!(peers[0].regional_turn_write_evidence().max_threads, 1);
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
            batch.collect_deferred();
            assert_eq!(
                batch
                    .deferred_mut()
                    .iter()
                    .map(|visit| (visit.index, visit.answer, visit.survived))
                    .collect::<Vec<_>>(),
                deferred
                    .into_iter()
                    .map(|(i, a)| (i, a, motions[i].is_some()))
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
        batch.build_into(&[], &dummy, |_, _| unreachable!());
        batch.collect_deferred();
        assert!(batch.deferred_mut().is_empty());
        assert!(batch.sounds().next().is_none());
        assert!(batch.tails().next().is_none());
    }

    /// Compare the page stream with an individual visit, including the
    /// order of stage changes, sound events and the main RNG.
    #[test]
    fn gattling_tails_keep_candidate_order() {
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
            actors.push(MoveCandidate::new(id, slot, false));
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
        let motions = vec![None; actors.len()];
        let mut original = sim.substrate.entities.clone();
        let mut changed = sim.substrate.entities.clone();
        let (mut serial_rng, mut planned_rng) = (SimRng::new(0x5EED), SimRng::new(0x5EED));
        let mut serial_sounds = FrameChannel::<SimSoundEvent>::default();
        let mut planned_sounds = FrameChannel::<SimSoundEvent>::default();
        let mut charges = 0;
        for frame in 50..62 {
            for (index, actor) in actors.iter().enumerate() {
                for store in [&mut original, &mut changed] {
                    if (index + frame as usize) % 5 == 0 {
                        store.sleep_until(actor.id, frame + 30, 1);
                    }
                    if index % 4 == 1 {
                        store.count_mission_ai_visit(actor.id);
                    }
                }
            }
            let turns: Vec<PostTurnPlan> = actors
                .iter()
                .enumerate()
                .map(|(index, actor)| PostTurnPlan::PureUnit {
                    slot: actor.slot,
                    clear_ion_lift: index % 6 == 1,
                    advance_turret_anim: index % 8 == 3,
                    facing_write: None,
                    jumpjet_facing: (index % 9 == 2).then_some(64),
                    gattling: (index % 4 != 3).then(|| outcome(index, frame)),
                    disguiser: false,
                })
                .collect();
            let batch = Batch::build(&actors, &dummy, |_, i| (motions[i], turns[i].clone()));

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
                    tail.outcome,
                    &rules,
                    &mut FrameEffects::default(),
                );
            }

            let mut answers = FireAnswers::default();
            batch.apply_turns(&mut changed, &actors, frame, true, &mut answers);
            for tail in batch.tails() {
                unit_fire_update_tail(
                    &mut changed,
                    &sim.interner,
                    &sim.session,
                    &mut planned_rng,
                    &sim.fog,
                    &sim.house_alliances,
                    &mut planned_sounds,
                    &sim.houses,
                    sim.map.resolved_terrain.as_ref(),
                    &sim.super_weapons,
                    tail.id,
                    tail.outcome,
                    &rules,
                    &mut FrameEffects::default(),
                );
            }

            assert_eq!(batch.tails().collect::<Vec<_>>(), tails);
            let (planned, charging) = answers.gattling_tails();
            assert_eq!(planned, tails.len() as u64);
            charges += charging;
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
        let reports = planned_sounds
            .iter()
            .filter(|event| matches!(event, SimSoundEvent::GattlingLoop { .. }))
            .count();
        assert!(
            charges > 100 && reports > 20,
            "{charges} charging tails, {reports} reports"
        );
        assert!(
            planned_sounds
                .iter()
                .any(|event| matches!(event, SimSoundEvent::GattlingLoopStop { .. })),
            "a stage-up stops a loop"
        );
    }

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
            actors.push(MoveCandidate::new(id, slot, false));
        }
        actors.push(actors[2]);
        let motions = vec![
            Some(PostMovePlan {
                body_frame_due: true,
                move_sound: MoveSoundPlan::UpdateCountdown(4)
            });
            actors.len()
        ];
        let turns: Vec<PostTurnPlan> = actors
            .iter()
            .map(|actor| PostTurnPlan::PureUnit {
                slot: actor.slot,
                clear_ion_lift: false,
                advance_turret_anim: false,
                facing_write: None,
                jumpjet_facing: None,
                gattling: Some(UnitFireOutcome::Code(FireError::Rearm)),
                disguiser: false,
            })
            .collect();
        let dummy = crate::sim::world::effective_shared_cell_dummy(
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
        );
        let mut original = sim.substrate.entities.clone();
        let mut changed = sim.substrate.entities.clone();
        let batch = Batch::build(&actors, &dummy, |_, i| (motions[i], turns[i].clone()));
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
        batch.apply_turns(&mut changed, &actors, 70, true, &mut answers);
        assert_eq!(batch.tails().collect::<Vec<_>>(), tails);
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
                    tail.outcome,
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
