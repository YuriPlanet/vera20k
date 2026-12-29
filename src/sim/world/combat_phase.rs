// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Publish local movement counters, sounds and combat changes before
//! the ordered shots. Only a deferred visit can alter another actor.

use super::{Simulation, techno_ai};
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::parallel_fire::Batch;
use crate::sim::movement::parallel_pass::MoveCandidate;

impl Simulation {
    pub(super) fn prepare_combat_phase(
        &mut self,
        candidates: &[MoveCandidate],
        changes: &mut Batch,
        dummy: &SharedCellDummy,
        rules: &RuleSet,
        object_ctx: &mut techno_ai::ObjectAiCtx<'_>,
    ) {
        {
            let _area = crate::sim::frame_profile::area(crate::sim::frame_profile::phase::FIRING);
            let post_view = self.actor_view(rules, dummy, object_ctx.overlay_registry, false);
            if let Some(config) = self.spatial_compute_config() {
                let report = crate::sim::combat::parallel_fire::compute_post_move_and_turn_spatial_into(
                    &post_view, candidates, changes, config,
                );
                crate::sim::world::spatial_compute::record(config, self.session.binary_frame(),
                    crate::sim::world::spatial_compute::Phase::Combat, report);
            } else {
                crate::sim::combat::parallel_fire::compute_post_move_and_turn_batch_into(
                    &post_view, candidates, changes,
                );
            }
        }
        {
            let _area = crate::sim::frame_profile::area(crate::sim::frame_profile::phase::MOVEMENT);
            changes.apply_motion(&mut self.substrate.entities, candidates);
            for (idx, sound) in changes.sounds() {
                let candidate = candidates[idx];
                let stable_id = candidate.id;
                self.substrate
                    .entities
                    .focus_slot(candidate.slot, stable_id);
                sound.apply(
                    &self.interner,
                    &mut self.main_rng,
                    &mut self.substrate,
                    &mut self.sound_events,
                    stable_id,
                    rules,
                );
            }
        }
        {
            let _area = crate::sim::frame_profile::area(crate::sim::frame_profile::phase::FIRING);
            changes.apply_turns(
                &mut self.substrate.entities,
                candidates,
                self.session.binary_frame(),
                self.idle_sleep.is_on(),
                &mut self.fire_answers,
            );
            // A pure infantryman in the playfield sets his team's
            // leaving-map byte again, as his serial turn would, in candidate
            // order and, like the pure plans' other writes, ahead of the
            // deferred visits. Nothing in this phase clears the byte, so the
            // first member's write latches the team and the rest find it
            // set; the team pass reads it at the team's next update.
            for id in changes.team_latches(candidates) {
                self.team_script_vm.mark_member_team_leaving_map(id);
            }
            // Every stage update owns its sound, RNG draws and turret count.
            for tail in changes.tails() {
                crate::sim::combat::gattling::unit_fire_update_tail(
                    &mut self.substrate.entities,
                    &self.interner,
                    &self.session,
                    &mut self.main_rng,
                    &self.fog,
                    &self.house_alliances,
                    &mut self.sound_events,
                    &self.houses,
                    self.map.resolved_terrain.as_ref(),
                    &self.super_weapons,
                    tail.id,
                    tail.outcome,
                    rules,
                    &mut object_ctx.effects,
                );
            }
        }
        // From here every write of an entity stamps it, so a deferred
        // shooter's fire visit can tell whether the decision made for
        // it above still holds (`parallel_fire::FireAnswers`). The
        // pure plans just applied write nothing a fire decision
        // reads. A Gattling tail writes its own Gattling state, which
        // only its own decision reads, and a pure Gattling has none
        // this pass.
        self.substrate.entities.begin_pass();
        if object_ctx.effects.has_sound_boundary() {
            let world = self.client_world();
            for index in changes.looping_sounds() {
                let MoveCandidate {
                    slot,
                    id: stable_id,
                    ..
                } = candidates[index];
                if let Some((_, entity)) = self.substrate.entities.get_at_slot(slot, stable_id) {
                    object_ctx.effects.update_looping_sound(
                        || world,
                        rules,
                        stable_id,
                        Self::movement_sound_world(entity),
                    );
                }
            }
        }
        changes.collect_deferred();
    }
}
