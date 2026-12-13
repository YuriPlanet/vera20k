// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Searches, target acquisition and actor admission share the same
//! read-only world. Each worker goes from a long search to small ranges
//! of actors. A scanner can use its own answer immediately. The world
//! publishes the results only once all readers have finished.

use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::{overlay_types::OverlayTypeRegistry, ruleset::RuleSet};
use crate::sim::movement::path_batch::{PathAnswers, PathTurn, RepathBounds};
use crate::sim::world::{
    Simulation,
    parallel_ai::{self, Batch, PreMoveView, WorkPage},
    techno_ai::{AdmissionScan, batched_scan_objects, batched_scans, install_scan_answers},
};

impl Simulation {
    fn admission_view<'a>(
        &'a self,
        rules: &'a RuleSet,
        overlay_registry: Option<&'a OverlayTypeRegistry>,
        dummy: &'a SharedCellDummy,
        check_gattling_sound: bool,
    ) -> PreMoveView<'a> {
        PreMoveView {
            playfield_bounds: self.playfield_bounds(),
            playfield_size_height: self.playfield_size_height(),
            occupancy: &self.substrate.occupancy,
            hidden_occupation: &self.substrate.hidden_occupation,
            entities: &self.substrate.entities,
            slave_managers: &self.substrate.slave_managers,
            miners: &self.substrate.miners,
            bombs: &self.bombs,
            voxel_anims: &self.substrate.voxel_anims,
            interner: &self.interner,
            type_tech_levels: &self.type_tech_levels,
            terrain_objects: &self.terrain_objects,
            session: &self.session,
            fog: &self.fog,
            alliances: &self.house_alliances,
            object_custom_sounds: &self.object_custom_sounds,
            active_wave_links: &self.active_wave_links,
            teams: &*self.team_script_vm,
            houses: &self.houses,
            zone_grid: self.map.zone_grid.as_ref(),
            resolved_terrain: self.map.resolved_terrain.as_ref(),
            overlay_grid: self.map.overlay_grid.as_ref(),
            power_states: &self.power_states,
            planning: &self.planning,
            receiver_fixture: &self.receiver_fixture,
            radiation: &self.radiation,
            ares_firestorm: &self.ares_firestorm,
            ext_modules: &self.ext_modules,
            module_mission_step_active: self
                .trigger_runtime
                .module_decides(vera20k_wasm_ext_abi::decide::EVENT_MISSION_STEP),
            overlay_registry,
            idle_sleep: &self.idle_sleep,
            scan_batch: self.scan_batch.as_ref(),
            check_gattling_sound,
            rules,
            dummy,
        }
    }

    fn with_routes<T: Send>(
        &self,
        work: Option<&PathTurn>,
        rules: &RuleSet,
        count: usize,
        actor: impl Fn(usize) -> Option<T> + Sync,
    ) -> (Option<PathAnswers>, Vec<T>) {
        if let Some(work) = work {
            let (routes, actors) =
                self.run_path_turn(work, rules, RepathBounds::PASS, (count, actor));
            (Some(routes), actors)
        } else {
            (None, crate::sim::parallel::filter_map_indices(count, actor))
        }
    }

    /// The single-object execution mode and direct callers only need
    /// search and scan answers. They keep their usual visit order.
    pub(crate) fn answer_batched_work(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
    ) {
        self.prepare_actor_pass(rules, overlay_registry, None);
    }

    pub(super) fn prepare_actor_pass(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        admission: Option<(&SharedCellDummy, bool)>,
    ) -> Option<Batch> {
        self.substrate
            .logic
            .sync_entity_slots(&self.substrate.entities);
        let scans = batched_scans(
            self.scan_batch.as_ref(),
            self.map.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            rules,
            overlay_registry,
        );
        let objects = if scans.is_some() {
            batched_scan_objects(&self.substrate.logic)
        } else {
            0
        };
        let path_area =
            crate::sim::frame_profile::area(crate::sim::frame_profile::phase::PATHFINDING);
        let work = self.prepare_path_turn(rules);
        if scans.is_some() {
            self.substrate
                .occupancy
                .prepare_target_grid(&self.substrate.entities, self.map.resolved_terrain.as_ref());
        }

        let reads = self.turn_scan_inputs();
        let scan = |index| scans.as_ref()?.answer(&reads, index);
        let logic = &self.substrate.logic;
        let (answers, scanned, mut plans) = if let Some((dummy, sound)) = admission {
            let view = self.admission_view(rules, overlay_registry, dummy, sound);
            let plan = parallel_ai::planner(&view);
            let ids = logic.as_slice();
            let slots = logic.entity_slots();
            let (answers, pages) =
                self.with_routes(work.as_ref(), rules, WorkPage::count(ids.len()), |page| {
                    Some(WorkPage::compute(page, ids, slots, view.dummy, scan, &plan))
                });
            let (plans, scanned) = Batch::collect(pages);
            (answers, scanned, Some(plans))
        } else {
            let (answers, scanned) = self.with_routes(work.as_ref(), rules, objects, scan);
            (answers, scanned, None)
        };
        let mut restart = Vec::new();
        if let (Some(work), Some(answers)) = (work, answers) {
            if plans.is_some() {
                for id in answers.restarting(&work) {
                    logic.collect_positions(id, &mut restart);
                }
            }
            self.commit_path_turn(rules, work, answers);
        }
        drop(path_area);
        if scans.is_some() {
            self.substrate.occupancy.finish_target_grid();
            self.substrate.entities.begin_pass();
            install_scan_answers(
                &mut self.scan_batch,
                scanned,
                self.substrate.entities.current_pass(),
                self.houses.writes(),
                self.session.binary_frame(),
                self.map.resolved_terrain.as_ref(),
                self.map.overlay_grid.as_ref(),
            );
        }
        if !restart.is_empty()
            && let (Some((dummy, sound)), Some(plans)) = (admission, &mut plans)
        {
            // A capped re-path has just woken its mover. Reconsider
            // that admission with the published scan, without drawing RNG
            // or doing another search.
            let view = self.admission_view(rules, overlay_registry, dummy, sound);
            let decide = parallel_ai::planner(&view);
            let logic = &self.substrate.logic;
            let mut detached = dummy.detach();
            for index in restart {
                let (plan, stamped) = detached.scope_stamps(|| {
                    decide(
                        logic.as_slice()[index],
                        logic.entity_slots()[index],
                        AdmissionScan::Installed(view.scan_batch),
                    )
                });
                plans.replace(
                    index,
                    if stamped {
                        parallel_ai::PreMovePlan::Deferred
                    } else {
                        plan
                    },
                );
            }
        }
        plans
    }
}

#[cfg(all(test, tests_sim_world_p_s))]
mod tests {
    use super::*;
    use crate::sim::arena_fixture::rival_arena;
    use crate::sim::mission::{MissionId, MissionType};
    use crate::sim::world::parallel_ai::Visit;
    #[test]
    fn actor_pages_match_separate_admission_using_published_answers() {
        let Some(fixture) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let rules = &fixture.rules;
        let mut sim = rival_arena(rules, 488);
        sim.sleep_idle_objects(true);
        sim.batch_target_scans();
        sim.batch_path_searches();
        for n in 0..270 {
            let id = sim
                .spawn_object(
                    "MTNK",
                    if n < 243 { "Americans" } else { "Russians" },
                    3 + n % 26,
                    4 + n / 26,
                    0,
                    rules,
                )
                .unwrap();
            sim.substrate
                .entities
                .mission_mut_for_test(id)
                .unwrap()
                .set_current_for_test(MissionId::from_known(MissionType::Guard), 0);
            sim.substrate
                .entities
                .passive_scan_mut_for_test(id)
                .unwrap()
                .timer_mut_for_test()
                .arm(5, if n % 4 == 0 { 150 } else { 15 });
        }
        sim.session.set_binary_frame_for_test(100);
        sim.interner.cover_types(rules);
        let dummy = crate::sim::world::sim_state_access::effective_shared_cell_dummy(
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
        );
        let plans = sim
            .prepare_actor_pass(rules, None, Some((&dummy, true)))
            .unwrap();
        let expected = parallel_ai::compute_pre_move_batch(
            &sim.admission_view(rules, None, &dummy, true),
            sim.substrate.logic.as_slice(),
        );
        assert_eq!(
            plans.ordered().map(Visit::expand).collect::<Vec<_>>(),
            expected
        );
        assert!(expected.len() > 256);
    }
}
