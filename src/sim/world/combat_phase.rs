// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Publish local movement counters, sounds and combat changes before
//! the ordered shots. Only a deferred visit can alter another actor.

use super::{Simulation, client_world, techno_ai};
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::parallel_fire::{Batch, TurnCommit};
use crate::sim::movement::parallel_pass::MoveCandidate;

impl Simulation {
    pub(super) fn prepare_combat_phase(
        &mut self,
        candidates: &[MoveCandidate],
        admitted: &[bool],
        ended: &[bool],
        changes: &mut Batch,
        dummy: &SharedCellDummy,
        rules: &RuleSet,
        object_ctx: &mut techno_ai::ObjectAiCtx<'_>,
    ) {
        // The plans ask each infantryman's team for its leaving-map byte
        // through the teams' derived tables; bring them up to the teams'
        // writes in the movement phases first.
        self.team_script_vm
            .sync_unlatched_infantry(&self.substrate.entities);
        {
            let _area = crate::sim::frame_profile::area(crate::sim::frame_profile::phase::FIRING);
            let post_view = crate::sim::combat::parallel_fire::PostTurnView {
                playfield_bounds: self.playfield_bounds(),
                playfield_size_height: self.playfield_size_height(),
                object_placement_scope_depth: self.object_placement_scope_depth(),
                occupancy: &self.substrate.occupancy,
                hidden_occupation: &self.substrate.hidden_occupation,
                raw_occupation: &self.substrate.raw_cell_occupation,
                entities: &self.substrate.entities,
                spawn_managers: &self.substrate.spawn_managers,
                slave_managers: &self.substrate.slave_managers,
                miners: &self.substrate.miners,
                bombs: &self.bombs,
                voxel_anims: &self.substrate.voxel_anims,
                interner: &self.interner,
                terrain_objects: &self.terrain_objects,
                session: &self.session,
                debug_tools: &self.debug_tools,
                fog: &self.fog,
                alliances: &self.house_alliances,
                active_wave_links: &self.active_wave_links,
                object_custom_sounds: &self.object_custom_sounds,
                teams: &*self.team_script_vm,
                any_unlatched_team: self.team_script_vm.has_any_unlatched_infantry_team(),
                houses: &self.houses,
                zone_grid: self.map.zone_grid.as_ref(),
                resolved_terrain: self.map.resolved_terrain.as_ref(),
                overlay_grid: self.map.overlay_grid.as_ref(),
                ares_firestorm: &self.ares_firestorm,
                power_states: &self.power_states,
                planning: &self.planning,
                triggers: &self.trigger_runtime,
                ext_modules: &self.ext_modules,
                receiver_fixture: &self.receiver_fixture,
                idle_sleep_on: self.idle_sleep.is_on(),
                rules,
                dummy,
            };
            crate::sim::combat::parallel_fire::compute_post_move_and_turn_batch_into(
                &post_view, candidates, admitted, ended, changes,
            );
        }
        {
            let _area = crate::sim::frame_profile::area(crate::sim::frame_profile::phase::MOVEMENT);
            changes.apply_motion(&mut self.substrate.entities, candidates);
            for (idx, before_counter) in changes.sounds() {
                let candidate = candidates[idx];
                let stable_id = candidate.id;
                self.substrate
                    .entities
                    .focus_slot(candidate.slot, stable_id);
                Self::tick_move_sound_after_process(
                    &self.interner,
                    &self.session,
                    &mut self.main_rng,
                    &mut self.substrate,
                    &mut self.sound_events,
                    &self.houses,
                    stable_id,
                    before_counter,
                    rules,
                );
            }
        }
        let commit = {
            let _area = crate::sim::frame_profile::area(crate::sim::frame_profile::phase::FIRING);
            let commit = changes.apply_turns(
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
            commit
        };
        // The pure Gattlings' tails, in candidate order: each stage call's
        // loop events and any report's draw on Main. A bucketed commit has
        // written each tail's stage, value, latch and turret count already,
        // and these replay only the sound calls it planned; nothing the
        // sound boundary reads is among those writes. After an in-order
        // commit each tail runs whole.
        {
            let _area = crate::sim::frame_profile::area(crate::sim::frame_profile::phase::FIRING);
            match commit {
                TurnCommit::Bucketed => {
                    let boundary = object_ctx.effects.has_sound_boundary();
                    for tail in changes.tails() {
                        crate::sim::combat::gattling::play_planned_tail_sound(
                            &mut self.main_rng,
                            &mut self.sound_events,
                            rules,
                            tail.id,
                            tail.plan.sound,
                            |sounds| {
                                if boundary {
                                    object_ctx.effects.flush_sound(
                                        || {
                                            client_world(
                                                &self.session,
                                                &self.interner,
                                                &self.houses,
                                                &self.house_alliances,
                                                &self.fog,
                                                self.map.resolved_terrain.as_ref(),
                                                &self.substrate.entities,
                                                sounds,
                                                &self.super_weapons,
                                            )
                                        },
                                        rules,
                                    );
                                }
                            },
                        );
                    }
                }
                TurnCommit::InOrder => {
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
                            tail.plan.outcome,
                            rules,
                            &mut object_ctx.effects,
                        );
                    }
                }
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
        self.fire_answers
            .begin_phase3(self.substrate.entities.slot_len());
        if object_ctx.effects.has_sound_boundary() {
            for index in changes.looping_sounds() {
                let MoveCandidate {
                    slot,
                    id: stable_id,
                    ..
                } = candidates[index];
                if let Some((_, entity)) = self.substrate.entities.get_at_slot(slot, stable_id) {
                    let at = Self::movement_sound_world(entity);
                    object_ctx.effects.update_looping_sound(
                        || {
                            client_world(
                                &self.session,
                                &self.interner,
                                &self.houses,
                                &self.house_alliances,
                                &self.fog,
                                self.map.resolved_terrain.as_ref(),
                                &self.substrate.entities,
                                &self.sound_events,
                                &self.super_weapons,
                            )
                        },
                        rules,
                        stable_id,
                        at,
                    );
                }
            }
        }
        changes.collect_deferred();
    }
}
