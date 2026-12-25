// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The movement phase owns map synchronization, parallel decision making,
//! pose publication and ordered world callbacks. A mover receives at most
//! one movement budget per visit, including a driver entering a new track.

use super::{
    LiveObjectPassOutcome, PHASE_MOVEMENT_RNG_SALT, Simulation, WARM_AHEAD,
    enter_turn_stream_phase, has_world_follow_ups, leave_turn_stream, module_motion_active,
    movement, techno_ai, tube_active,
};
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::GroundPoseMut;
use crate::sim::movement::parallel_pass::{Arrival, MoveCandidate, MovementScratch};
use crate::sim::world::FrameAdvanceError;

#[cfg(all(test, tests_sim_world_t_z))]
thread_local! {
    static ARRIVALS: std::cell::Cell<(bool, usize, usize)> =
        const { std::cell::Cell::new((false, 0, 0)) };
}

#[cfg(all(test, tests_sim_world_t_z))]
pub(in crate::sim::world) fn serial_arrivals_for_test(serial: bool) -> (usize, usize) {
    let (_, walks, tracks) = ARRIVALS.replace((serial, 0, 0));
    (walks, tracks)
}

#[inline]
fn take_arrival(_arrival: &Arrival) -> bool {
    #[cfg(all(test, tests_sim_world_t_z))]
    {
        let (serial, walks, tracks) = ARRIVALS.get();
        if serial {
            return false;
        }
        let walk = matches!(_arrival, Arrival::Walk(_));
        ARRIVALS.set((
            false,
            walks + usize::from(walk),
            tracks + usize::from(!walk),
        ));
    }
    true
}

impl crate::sim::world::WorldMap {
    /// The terrain is shared across vehicle arrivals. Actor writes and
    /// house speed bonuses are checked separately for each mover.
    fn arrival_inputs(&self) -> (Option<(u64, u64)>, Option<(u64, u64)>) {
        (
            self.resolved_terrain
                .as_ref()
                .map(|t| (t.mutation_epoch(), t.cells_writes())),
            self.zone_grid.as_ref().map(|z| z.hierarchy_generation()),
        )
    }
}

impl Simulation {
    pub(super) fn run_movement_phase(
        &mut self,
        candidates: &mut [MoveCandidate],
        scratch: &mut MovementScratch,
        dummy: &SharedCellDummy,
        rules: &RuleSet,
        object_ctx: &mut techno_ai::ObjectAiCtx<'_>,
        outcome: &mut LiveObjectPassOutcome,
    ) -> Result<(), FrameAdvanceError> {
        let _area = crate::sim::frame_profile::area(crate::sim::frame_profile::phase::MOVEMENT);
        let playfield_bounds = self.playfield_bounds();
        movement::path_batch::sync_entry_facts(
            &mut self.substrate.entities,
            &mut self.substrate.occupancy,
            &mut self.substrate.raw_cell_occupation,
            &self.terrain_objects,
            &mut self.path_batch,
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            playfield_bounds,
            self.session.binary_frame(),
            rules,
            false,
        );

        let view = movement::parallel_pass::ParallelMoveView {
            spawn_managers: &self.substrate.spawn_managers,
            miners: &self.substrate.miners,
            entry: self
                .entry_reads(rules)
                .prepared(movement::path_batch::entry_facts(&self.path_batch)),
            path_grid: self.map.path_grid.as_deref(),
            zone_grid: self.map.zone_grid.as_ref(),
            path_batch: self.path_batch.as_ref(),
            terrain_speed_config: *self.terrain_speed_config(),
            playfield_size_height: self.playfield_size_height(),
            module_motion_active: module_motion_active(&self.trigger_runtime, &self.ext_modules),
            module_path_found_active: self
                .trigger_runtime
                .module_decides(vera20k_wasm_ext_abi::decide::EVENT_PATH_FOUND),
            structure_navigation_cells: &self.map.structure_navigation_cells,
            particle_systems: &self.substrate.particle_systems,
            air_slots: &self.substrate.air_slots,
            dummy,
        };
        scratch.plan(&view, candidates);
        let arrival_inputs = self.map.arrival_inputs();
        let follow_ups_clear = self.substrate.call_follow_ups.is_empty();
        self.substrate.entities.begin_pass();
        scratch.commit(
            &mut self.substrate.entities,
            &mut self.substrate.occupancy,
            &self.substrate.hidden_occupation,
            &mut self.substrate.raw_cell_occupation,
            &mut self.path_batch,
            &mut self.idle_sleep.locomotor,
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            rules.ares_form(),
            follow_ups_clear,
            self.session.binary_frame(),
            &mut self.substrate.next_air_tracker_order,
            candidates,
        );
        let deferred = scratch.deferred();
        for (turn, &idx) in deferred.iter().enumerate() {
            // VERA-only (sim-scale, results unchanged): ask for the
            // record of the mover a few on.
            if let Some(&ahead) = deferred.get(turn + WARM_AHEAD) {
                self.substrate.entities.warm_at_slot(candidates[ahead].slot);
            }
            let candidate = candidates[idx];
            let stable_id = candidate.id;
            let live_slot = self
                .substrate
                .entities
                .get_at_slot(candidate.slot, stable_id)
                .and_then(|(actual_slot, e)| {
                    let quiet =
                        candidate.entered_quiet && self.substrate.entities.is_quiet_at(actual_slot);
                    let status = self.substrate.entities.status_at(actual_slot);
                    (status.is_object_alive()
                        && !status.is_dying()
                        && (quiet || (!e.ai_frozen(status) && !tube_active(e, status))))
                    .then_some(actual_slot)
                });
            let Some(actual_slot) = live_slot else {
                candidates[idx].finish(false, true);
                continue;
            };
            // An idle special mover whose classification stayed pure needs the
            // wrapper only to apply follow-ups left by earlier serial movers.
            // If none are pending and nobody wrote this actor, skip Process.
            if scratch.deferred_process_rest(stable_id)
                && self.substrate.call_follow_ups.is_empty()
                && !self.substrate.entities.written_this_pass_at(actual_slot)
                && !module_motion_active(&self.trigger_runtime, &self.ext_modules)
                && !has_world_follow_ups(
                    &self.substrate.anims,
                    &self.substrate.discovery_follow_ups,
                )
            {
                candidates[idx].finish(true, false);
                continue;
            }
            #[cfg(any(test, feature = "test-support"))]
            let _draw_context = crate::sim::rng::observe_logic_object(stable_id);
            self.substrate.entities.focus_slot(actual_slot, stable_id);
            enter_turn_stream_phase(
                &mut self.scenario_rng,
                self.turn_streams,
                stable_id,
                PHASE_MOVEMENT_RNG_SALT,
            );

            let planned_hover_idle = scratch.planned_hover_idle(idx);
            let planned_hover = scratch.planned_hover(idx);
            let planned_tunnel = scratch.planned_tunnel(idx);
            let planned_rocket = scratch.planned_rocket(idx);
            let planned_jumpjet = scratch.planned_jumpjet(idx);
            let planned_teleport = scratch.planned_teleport(idx);
            let result = if planned_hover_idle.is_some_and(|plan| {
                crate::sim::movement::hover::apply_planned_hover_idle_step(
                    self,
                    stable_id,
                    actual_slot,
                    plan,
                    rules,
                    &mut object_ctx.effects,
                )
            }) {
                Ok(super::LocomotorProcess::admitted())
            } else if planned_hover.is_some_and(|plan| {
                crate::sim::movement::hover::apply_planned_hover_step(
                    self,
                    stable_id,
                    actual_slot,
                    plan,
                    rules,
                    &mut object_ctx.effects,
                )
            }) {
                Ok(super::LocomotorProcess::admitted())
            } else if planned_tunnel.is_some_and(|step| {
                crate::sim::movement::apply_planned_tunnel_step(
                    self,
                    stable_id,
                    actual_slot,
                    step,
                    rules,
                    object_ctx.overlay_registry,
                    &mut outcome.bridge_state_changed,
                    &mut object_ctx.effects,
                )
            }) {
                Ok(super::LocomotorProcess::admitted())
            } else if let Some(ended) = planned_rocket.and_then(|plan| {
                crate::sim::world::apply_planned_rocket_step(
                    self,
                    stable_id,
                    actual_slot,
                    plan,
                    rules,
                    &mut outcome.bridge_state_changed,
                    &mut object_ctx.effects,
                )
            }) {
                Ok(super::LocomotorProcess {
                    admitted: true,
                    bridge_state_changed: outcome.bridge_state_changed,
                    ended,
                    ..super::LocomotorProcess::default()
                })
            } else if planned_jumpjet.is_some_and(|step| {
                crate::sim::world::apply_planned_jumpjet_step(
                    self,
                    stable_id,
                    actual_slot,
                    step,
                    rules,
                    &mut object_ctx.effects,
                )
            }) {
                Ok(super::LocomotorProcess::admitted())
            } else if let Some(plan) = planned_teleport {
                self.process_planned_teleport_locomotor(stable_id, rules, object_ctx, plan)
            } else if let Some(arrival) = scratch.arrival(idx)
                && !self.substrate.entities.written_this_pass_at(actual_slot)
                && self.substrate.call_follow_ups.is_empty()
                && !module_motion_active(&self.trigger_runtime, &self.ext_modules)
                && match arrival {
                    Arrival::Walk(_) => true,
                    Arrival::Track(last) => {
                        self.map.arrival_inputs() == arrival_inputs
                            && self
                                .substrate
                                .entities
                                .get_at_slot(actual_slot, stable_id)
                                .is_some_and(|(_, actor)| {
                                    last.speed_current(actor, &self.houses, &self.interner, rules)
                                })
                    }
                }
                && take_arrival(arrival)
            {
                match self.substrate.entities.hot_slot_mut(stable_id) {
                    None => Ok(super::LocomotorProcess::default()),
                    Some((actor, mut hot)) => match arrival {
                        Arrival::Walk(head) => {
                            if let Some(loco) = actor.locomotor.as_mut() {
                                loco.begin_walk_motion();
                            }
                            self.run_completed_walk_step(
                                stable_id,
                                *head,
                                rules,
                                object_ctx.overlay_registry,
                                &mut object_ctx.effects,
                            )
                            .map(|changed| {
                                let mut ground = super::GroundLocomotorOutcome::default();
                                ground.movement.movers_total = 1;
                                ground.bridge_state_changed = changed;
                                super::LocomotorProcess::from_ground(ground)
                            })
                        }
                        Arrival::Track(last) => {
                            let (family, budget, moved) =
                                last.apply(GroundPoseMut::borrow(actor, hot.body_facing_mut()));
                            self.process_ground_movement(
                                stable_id,
                                super::GroundStart::PaidTrack {
                                    family,
                                    budget,
                                    moved,
                                },
                                rules,
                                object_ctx.overlay_registry,
                                &mut object_ctx.effects,
                            )
                            .map(super::LocomotorProcess::from_ground)
                        }
                    },
                }
            } else {
                self.process_active_locomotor(stable_id, rules, object_ctx)
            };
            leave_turn_stream(&mut self.scenario_rng, self.turn_streams, stable_id);
            let process = result?;
            candidates[idx].finish(process.admitted, process.ended);
            outcome.bridge_state_changed |= process.bridge_state_changed;
            if has_world_follow_ups(&self.substrate.anims, &self.substrate.discovery_follow_ups) {
                self.apply_world_follow_ups(rules, &mut object_ctx.effects);
            }
        }

        Ok(())
    }
}
