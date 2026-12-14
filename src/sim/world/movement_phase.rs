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
        candidates: &[MoveCandidate],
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

        let height = self.playfield_size_height();
        let frame = self.session.binary_frame();
        if let Some(paths) = self.path_batch.as_mut() {
            paths.traffic_waits_mut().prepare(
                &self.substrate.entities,
                self.map.resolved_terrain.as_ref(),
                self.map.zone_grid.as_ref(),
                playfield_bounds,
                height,
                frame,
                rules,
            );
        }
        let view = movement::parallel_pass::ParallelMoveView {
            entities: &self.substrate.entities,
            spawn_managers: &self.substrate.spawn_managers,
            slave_managers: &self.substrate.slave_managers,
            occupancy: &self.substrate.occupancy,
            raw_cell_occupation: &self.substrate.raw_cell_occupation,
            terrain_objects: &self.terrain_objects,
            interner: &self.interner,
            session: &self.session,
            debug_tools: &self.debug_tools,
            fog: &self.fog,
            alliances: &self.house_alliances,
            teams: &*self.team_script_vm,
            houses: &self.houses,
            resolved_terrain: self.map.resolved_terrain.as_ref(),
            path_grid: self.map.path_grid.as_deref(),
            zone_grid: self.map.zone_grid.as_ref(),
            overlay_grid: self.map.overlay_grid.as_ref(),
            ares_firestorm: &self.ares_firestorm,
            path_batch: self.path_batch.as_ref(),
            entry_facts: movement::path_batch::entry_facts(&self.path_batch),
            terrain_speed_config: *self.terrain_speed_config(),
            playfield_bounds: self.playfield_bounds(),
            playfield_size_height: self.playfield_size_height(),
            object_placement_scope_depth: self.object_placement_scope_depth(),
            module_motion_active: module_motion_active(&self.trigger_runtime, &self.ext_modules),
            module_path_found_active: self
                .trigger_runtime
                .module_decides(vera20k_wasm_ext_abi::decide::EVENT_PATH_FOUND),
            structure_navigation_cells: &self.map.structure_navigation_cells,
            rules,
            dummy,
        };
        movement::parallel_pass::compute_movement_batch_into(&view, candidates, &mut scratch.batch);
        let arrival_inputs = self.map.arrival_inputs();
        self.substrate.entities.begin_pass();
        movement::parallel_pass::apply_pure_movement_batch_into(
            &mut self.substrate.entities,
            &mut self.substrate.occupancy,
            &self.substrate.hidden_occupation,
            &mut self.substrate.raw_cell_occupation,
            &mut self.path_batch,
            &mut self.idle_sleep.locomotor,
            &mut movement::MovementTickStats::default(),
            self.map.path_grid.as_deref(),
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            rules.ares_form(),
            self.session.binary_frame(),
            candidates,
            scratch,
        );
        if let Some(batch) = &self.path_batch {
            batch.order_files(&mut scratch.deferred, |idx| candidates[idx].id);
        }
        let plans = &scratch.batch;
        let deferred = &scratch.deferred;
        let admitted = &mut scratch.admitted;
        let ended = &mut scratch.ended;
        ended.clear();
        ended.resize(candidates.len(), false);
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
                admitted[idx] = false;
                ended[idx] = true;
                continue;
            };
            #[cfg(any(test, feature = "test-support"))]
            let _draw_context = crate::sim::rng::observe_logic_object(stable_id);
            self.substrate.entities.focus_slot(actual_slot, stable_id);
            enter_turn_stream_phase(
                &mut self.scenario_rng,
                self.turn_streams,
                stable_id,
                PHASE_MOVEMENT_RNG_SALT,
            );

            let result = if let Some(arrival) = plans.arrival(idx)
                && self.substrate.entities.unchanged_in_pass(stable_id)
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
            admitted[idx] = process.admitted;
            ended[idx] = process.ended;
            outcome.bridge_state_changed |= process.bridge_state_changed;
            if has_world_follow_ups(&self.substrate.anims, &self.substrate.discovery_follow_ups) {
                self.apply_world_follow_ups(rules, &mut object_ctx.effects);
            }
        }

        Ok(())
    }
}
