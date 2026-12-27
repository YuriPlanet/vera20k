// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Searches, target acquisition and actor admission share the same
//! read-only world. Each worker goes from a long search to small ranges
//! of actors. A scanner can use its own answer immediately. The world
//! publishes the results only once all readers have finished.

use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::{overlay_types::OverlayTypeRegistry, ruleset::RuleSet};
use crate::sim::movement::path_batch::{
    PathAnswers, PathBatch, PathTurn, ROUTES_PER_TURN, SearchInputs, WaitingRequest, entry_facts,
};
use crate::sim::world::{
    Simulation,
    parallel_ai::{self, ActorView, Batch, WorkPage},
    techno_ai::install_scan_answers,
};

fn with_routes_in_place<T: Send>(
    paths: Option<(&PathTurn, SearchInputs<'_>)>,
    batch: Option<&PathBatch>,
    pages: &mut [T],
    actor: impl Fn(&mut T) + Sync,
) -> Option<PathAnswers> {
    if let Some((work, reads)) = paths {
        Some(reads.run_path_turn(batch, work, pages, actor))
    } else {
        crate::sim::parallel::for_each_mut(pages, actor);
        None
    }
}

/// Only spread repeated polls for a route in a congested ground battle.
/// Stagger by saved ID. A blocked mover can notice an opening or a new
/// passive target up to 23 ticks later. A search turn always wakes it.
/// Never depend on a sleep mark, a cached collision or a local setting.
fn traffic_wait(
    view: &ActorView<'_>,
    request: WaitingRequest,
    slot: crate::sim::entity_store::EntitySlot,
    id: u64,
) -> Option<WaitingRequest> {
    let world = &view.world;
    let entities = world.entities;
    if world.bombs.has_bomb(id) || view.irradiated(id) {
        return None;
    }
    let blocked = matches!(request, WaitingRequest::Code2Ladder { .. });
    // A held mover passed `stationary_move`; a healing pulse is the one later
    // check that can refuse an already parked mover, including one parked
    // while damaged once repairs start. Recheck the shared health/strength
    // gate; the remaining checks stay behind the held invariant.
    if entities.held_move_at(slot, blocked) {
        if view.healing.due() && !held_stationary_on_heal(view, slot) {
            return None;
        }
        debug_assert!(stationary_move(view, request, slot).is_some());
    } else {
        stationary_move(view, request, slot)?;
    }
    Some(request)
}

/// Whether `stationary_move` refuses this mover on its health/strength gate.
/// Shared by the full check and the held-mover healing pulse fast path so
/// their rules stay in one place.
fn stationary_refuses_strength(
    view: &ActorView<'_>,
    slot: crate::sim::entity_store::EntitySlot,
    health: crate::sim::combat::Health,
    entity: &crate::sim::game_entity::GameEntity,
    object: &crate::rules::object_type::ObjectType,
) -> bool {
    let entities = view.world.entities;
    let hp = health.current();
    if hp < object.strength
        && (view.healing.due()
            || entities.estimated_health_at(slot).get() != hp
            || entity.behind_anim().is_some()
            || view.rules.ares()
            || entity
                .seldom
                .crate_multipliers
                .level(crate::sim::crates::UpgradeKind::Healing)
                != 0
            || crate::sim::particles::spawn::damage_sparks_admit(health, object, view.rules))
    {
        return true;
    }
    object.is_train
        || object.harvester
        || hp > object.strength
        // A stopped firing loop needs its last release. A negative
        // RateDown can even wind up a stationary vehicle with no target.
        || (object.is_gattling
            && (object.gattling_stages.rate_down() < 0
                || *entity.gattling() != Default::default()))
}

/// A held mover passed `stationary_move` when it was parked. On a healing
/// pulse that check can refuse a mover below full strength without a write
/// clearing its held mark, so evaluate the shared health/strength gate. The
/// rest of `stationary_move` remains behind the held invariant and its debug
/// assertion.
fn held_stationary_on_heal(
    view: &ActorView<'_>,
    slot: crate::sim::entity_store::EntitySlot,
) -> bool {
    let entities = view.world.entities;
    let health = entities.core_at(slot).health();
    let Some(entity) = entities.get_slot(slot) else {
        return false;
    };
    let Some(object) = view
        .world
        .interner
        .object_type(entity.type_ref(), view.rules)
    else {
        return false;
    };
    !stationary_refuses_strength(view, slot, health, entity, object)
}

fn stationary_move(
    view: &ActorView<'_>,
    request: WaitingRequest,
    slot: crate::sim::entity_store::EntitySlot,
) -> Option<()> {
    use crate::map::entities::EntityCategory;
    use crate::rules::locomotor_type::LocomotorKind;
    use crate::sim::mission::{MissionId, MissionType};
    use crate::sim::movement::track_process::TrackFamily;
    let world = &view.world;

    let frame = world.session.binary_frame();
    let entities = world.entities;
    let core = entities.core_at(slot);
    let status = core.status();
    let mission = entities.mission_at(slot);
    if core.attack_target().target().is_some()
        || !status.is_active()
        || !status.is_live_on_map(core.health().current() > 0)
        || status.on_bridge()
        || !status.in_playfield()
        || mission.known_current() != MissionType::Move
        || mission.queued() != MissionId::NONE
        || mission.mission_start_frame() >= frame
        || entities.unit_firing_counter_at(slot).counting()
        || entities.flashing_at(slot).counting()
        || entities.move_sound_at(slot).is_active()
    {
        return None;
    }
    let in_tube = entities.active_tube_at(slot).is_some();
    let entity = entities.get_slot(slot)?;
    let nav = &entity.navigation;
    if nav.destination_setter_owed()
        || nav.nav_com().is_none()
        || entity.ai_frozen(status)
        || in_tube
        || entity.is_tethered()
        || entity.pending_entry().is_some()
        || entity.is_falling_down()
        || entity.sinking().is_active()
        || entity.is_unit_follower()
        || entity.unit_follower().is_some()
        || entity.cloak().is_some()
        || entity.capture_manager().is_some()
        || world.spawn_managers.get(entity.stable_id()).is_some()
        || entity.invulnerability().is_some()
        || entities.berserk_is_active_at(slot)
        || entity.veterancy.rank_changed()
        || entity.parasite().is_infested()
        || entities.voxel_recoil_moves_at(slot)
        || entities.rocking_updates_at(slot)
    {
        return None;
    }
    match request {
        WaitingRequest::Code2Ladder { .. } if nav.path_runtime().path_blocked() => {}
        WaitingRequest::NoQueue
        | WaitingRequest::RetryRecursion
        | WaitingRequest::StraightReentry { .. }
            if nav.path_replay().first_direction().is_none() => {}
        _ => return None,
    }
    let loco = entity.locomotor.as_ref()?;
    match (entity.category(), loco.active_kind()) {
        (EntityCategory::Unit, LocomotorKind::Drive)
            if loco.track_progress(TrackFamily::Drive)?.turn_index() < 0
                && !core.body_facing().is_rotating(frame) => {}
        (EntityCategory::Infantry, LocomotorKind::Walk)
            if loco.step_head().is_none()
                && entity.infantry.as_ref()?.fear_level() == 0
                && entity.mission_leaf.as_infantry()?.firing_sequence_latch() == 0 => {}
        _ => return None,
    }
    let object = world.interner.object_type(entity.type_ref(), view.rules)?;
    if stationary_refuses_strength(view, slot, core.health(), entity, object) {
        return None;
    }
    Some(())
}

impl Simulation {
    /// Serial mission checks and worker pages read the same components
    /// and sample the same healing clocks.
    pub(in crate::sim) fn actor_view<'a>(
        &'a self,
        rules: &'a RuleSet,
        dummy: &'a SharedCellDummy,
        overlay_registry: Option<&'a OverlayTypeRegistry>,
        check_gattling_sound: bool,
    ) -> ActorView<'a> {
        ActorView {
            world: crate::sim::combat::greatest_threat::ScanWorld {
                playfield_bounds: self.playfield_bounds(),
                playfield_size_height: self.playfield_size_height(),
                occupancy: &self.substrate.occupancy,
                entities: &self.substrate.entities,
                spawn_managers: &self.substrate.spawn_managers,
                bombs: &self.bombs,
                voxel_anims: &self.substrate.voxel_anims,
                interner: &self.interner,
                type_tech_levels: &self.type_tech_levels,
                terrain_objects: &self.terrain_objects,
                session: &self.session,
                alliances: &self.house_alliances,
                active_wave_links: &self.active_wave_links,
                teams: &*self.team_script_vm,
                houses: &self.houses,
                zone_grid: self.map.zone_grid.as_ref(),
                terrain: self.map.resolved_terrain.as_ref(),
                overlays: self.map.overlay_grid.as_ref(),
                power_states: &self.power_states,
                display: &self.substrate.display,
                raw_occupation: &self.substrate.raw_cell_occupation,
                rng: &self.scenario_rng,
                path_grid: self.map.path_grid.as_deref(),
                bridge_state: None,
            },
            healing: crate::sim::world::techno_ai::Healing::at(self.session.binary_frame(), rules),
            check_foot_radiation:
                crate::sim::combat::world_receiver::foot_radiation_globally_possible(
                    &self.receiver_fixture,
                    &self.radiation,
                    self.session.binary_frame(),
                    rules,
                ),
            hidden_occupation: &self.substrate.hidden_occupation,
            slave_managers: &self.substrate.slave_managers,
            miners: &self.substrate.miners,
            fog: &self.fog,
            object_custom_sounds: &self.object_custom_sounds,
            planning: &self.planning,
            receiver_fixture: &self.receiver_fixture,
            radiation: &self.radiation,
            ares_firestorm: &self.ares_firestorm,
            ext_modules: &self.ext_modules,
            module_mission_step_active: self
                .trigger_runtime
                .module_decides(vera20k_wasm_ext_abi::decide::EVENT_MISSION_STEP),
            overlay_registry,
            idle_sleep_on: self.idle_sleep.is_on(),
            check_sleep: self.idle_sleep.check,
            placement_depth: self.object_placement_scope_depth(),
            debug_tools: &self.debug_tools,
            triggers: &self.trigger_runtime,
            #[cfg(test)]
            scan_batch: self.scan_batch.as_ref(),
            check_gattling_sound,
            rules,
            dummy,
        }
    }

    /// The single-object execution mode and direct callers only need
    /// search and scan answers. They keep their usual visit order.
    #[cfg(test)]
    pub(crate) fn answer_batched_work(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
    ) {
        let mut plans = Batch::default();
        self.prepare_actor_pass(rules, overlay_registry, None, &mut plans);
    }

    pub(super) fn prepare_actor_pass(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        admission: Option<(&SharedCellDummy, bool)>,
        plans: &mut Batch,
    ) {
        let entities = &self.substrate.entities;
        self.substrate
            .logic
            .sync_entity_slots(entities.slot_layout_version(), |id| entities.slot_of(id));
        let scan_enabled = self.scan_batch.is_some() && self.map.resolved_terrain.is_some();
        let path_area =
            crate::sim::frame_profile::area(crate::sim::frame_profile::phase::PATHFINDING);
        let work = self.prepare_path_turn(rules, ROUTES_PER_TURN);
        if scan_enabled {
            self.substrate
                .occupancy
                .prepare_target_grid(&self.substrate.entities, self.map.resolved_terrain.as_ref());
        }

        let paths = work.as_ref().map(|work| {
            (
                work,
                SearchInputs::new(
                    self.entry_reads(rules)
                        .prepared(entry_facts(&self.path_batch)),
                    &self.map,
                    &self.movement_pass_cache,
                    &self.approach_threat_memos,
                    self.playfield_size_height(),
                ),
            )
        });
        #[cfg(any(test, feature = "test-support"))]
        let rng =
            crate::sim::world::rng_state(&self.scenario_rng, &self.main_rng, &self.mapgen_rng);
        let logic = &self.substrate.logic;
        let ids = logic.as_slice();
        let slots = logic.entity_slots();
        let actor = |index: usize| {
            let id = ids[index];
            (id, self.substrate.entities.resolve_slot(slots[index], id))
        };
        let coordinated = self
            .path_batch
            .as_ref()
            .map(|batch| batch.coordinated_slots(&self.substrate.entities));
        let frame = self.session.binary_frame();
        let answers = {
            let fallback;
            let (dummy, sound) = match admission {
                Some(args) => args,
                None => {
                    fallback = self.effective_shared_cell_dummy();
                    (&fallback, false)
                }
            };
            let view = self.actor_view(rules, dummy, overlay_registry, sound);
            let plan = admission.map(|_| (dummy, parallel_ai::planner(&view)));
            let scan = |slot| {
                if scan_enabled {
                    view.scan_answer(slot)
                } else {
                    None
                }
            };
            let wait = |slot, id| {
                admission?;
                let batch = self.path_batch.as_ref()?;
                let request = match coordinated.as_ref() {
                    Some(coordinated) => batch.waiting_with(slot, id, frame, coordinated)?,
                    None => batch.waiting(slot, id, frame)?,
                };
                traffic_wait(&view, request, slot, id)
            };
            let objects = if plan.is_some() || scan_enabled {
                ids.len()
            } else {
                0
            };
            let pages = plans.prepare_pages(WorkPage::count(objects));
            with_routes_in_place(paths, self.path_batch.as_ref(), pages, |page| {
                page.compute_in_place(objects, actor, wait, scan, plan.as_ref());
            })
        };
        #[cfg(any(test, feature = "test-support"))]
        assert_eq!(
            rng,
            crate::sim::world::rng_state(&self.scenario_rng, &self.main_rng, &self.mapgen_rng),
            "batched searches draw no RNG"
        );
        if let (Some(work), Some(answers)) = (work, answers) {
            if admission.is_some() {
                // A restart changes the actor's blockage clock. Give that
                // actor its live visit with the published scan, in order.
                for id in answers.restarting(&work) {
                    logic.visit_positions(id, |index| plans.defer(index));
                }
            }
            self.commit_path_turn(rules, work, answers);
        }
        drop(path_area);
        if scan_enabled {
            self.substrate.occupancy.finish_target_grid();
            self.substrate.entities.begin_pass();
            install_scan_answers(
                &mut self.scan_batch,
                |payloads| plans.drain_scan_answers_into(payloads),
                self.substrate.entities.current_pass(),
                self.houses.writes(),
                self.session.binary_frame(),
                self.map.resolved_terrain.as_ref(),
                self.map.overlay_grid.as_ref(),
            );
        }
        if let Some(paths) = self.path_batch.as_mut() {
            let voice_interest = !self.unit_voice_visit_interest.is_empty();
            plans.continue_waits(
                self.substrate.logic.as_slice(),
                &mut self.substrate.entities,
                paths,
                self.session.binary_frame(),
                voice_interest,
                |id| {
                    crate::sim::world::sim_frame_upkeep::record_unit_voice_visit(
                        &self.unit_voice_visit_interest,
                        &mut self.sound_events,
                        id,
                    )
                },
            );
        }
    }
}

#[cfg(all(test, tests_sim_world_a_b))]
mod tests {
    use super::*;
    use crate::sim::arena_fixture::rival_arena;
    use crate::sim::mission::{MissionId, MissionType};
    #[test]
    fn entity_slots_stay_in_lockstep_across_push_remove_load_and_compaction() {
        use crate::sim::world::{LogicVector, ObjectKind};
        let mut store = crate::sim::entity_store::EntityStore::new();
        let mut v = LogicVector::new();
        for id in 1..=100u64 {
            let entity =
                crate::sim::game_entity::GameEntity::test_default(id, "MTNK", "Americans", 10, 10);
            store.insert(entity);
            let slot = store.slot_of(id);
            v.try_register(id, ObjectKind::Entity, slot).unwrap();
        }
        v.try_register(999, ObjectKind::Projectile, None).unwrap();
        v.sync_entity_slots(store.slot_layout_version(), |id| store.slot_of(id));
        assert_eq!(v.entity_slots().len(), v.len());
        assert_eq!(v.entity_slots()[0], store.slot_of(1));
        assert_eq!(v.entity_slots()[100], None);

        // Remove 65 entities to trigger EntityStore compaction and verify
        // sync_entity_slots refreshes shifted generational slots.
        let version_before = store.slot_layout_version();
        for id in 1..=65u64 {
            assert!(v.remove_first(id));
            assert!(store.remove(id).is_some());
        }
        assert_ne!(store.slot_layout_version(), version_before);
        v.sync_entity_slots(store.slot_layout_version(), |id| store.slot_of(id));
        for (&id, &slot) in v.as_slice().iter().zip(v.entity_slots().iter()) {
            assert_eq!(slot, store.slot_of(id), "slot mismatch for id {id}");
        }

        // Loaded vector resolves slots on first sync.
        let mut loaded: LogicVector = serde_json::from_str("[66, 999, 100]").unwrap();
        loaded.sync_entity_slots(store.slot_layout_version(), |id| store.slot_of(id));
        assert_eq!(loaded.entity_slots()[0], store.slot_of(66));
        assert_eq!(loaded.entity_slots()[1], None);
        assert_eq!(loaded.entity_slots()[2], store.slot_of(100));
    }

    #[test]
    fn only_a_stationary_mover_waits_and_a_hit_target_or_order_wakes_it() {
        for extra in ["", "IsGattling=yes\nRateDown=1\n"] {
            check_blocked_mover(extra);
        }
    }

    fn check_blocked_mover(extra: &str) {
        use crate::sim::arena_fixture::clear_ground_ini;
        use crate::sim::combat::TargetKind;
        use crate::sim::components::NavTargetRef;
        let rules = RuleSet::from_ini(&clear_ground_ini(
            &format!("[VehicleTypes]\n0=TEST\n[TEST]\nStrength=300\nSpeed=6\nLocomotor={{4A582741-9839-11D1-B709-00A024DDAFD1}}\n{extra}"),
        )).unwrap();
        let mut sim = rival_arena(&rules, 31);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let id = sim
            .spawn_object("TEST", "Americans", 10, 10, 0, &rules)
            .unwrap();
        sim.assign_destination_represented(
            id,
            Some(NavTargetRef::cell(14, 10)),
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
        sim.session.set_binary_frame_for_test(73);
        let store = &mut sim.substrate.entities;
        let slot = store.slot_of(id).unwrap();
        store
            .status_mut_for_test(id)
            .unwrap()
            .set_in_playfield_for_test(true);
        store
            .mission_mut_for_test(id)
            .unwrap()
            .assign_transition(MissionId::from_known(MissionType::Move), 0);
        let nav = &mut store.get_mut(id).unwrap().navigation;
        nav.settle_destination_setter();
        nav.path_runtime_mut().set_path_blocked_for_test(true);
        assert!(nav.nav_com().is_some());
        assert!(store.status_at(slot).is_live_on_map(true));
        assert_eq!(store.mission_at(slot).queued(), MissionId::NONE);
        let jam = WaitingRequest::Code2Ladder { urgency: 2 };
        let parked = |sim: &Simulation, request| {
            let dummy = sim.effective_shared_cell_dummy();
            let view = parallel_ai::make_view(sim, &rules, &dummy);
            traffic_wait(&view, request, slot, id)
        };
        let waits = |sim: &Simulation| parked(sim, jam).is_some();
        // A newly spawned unit still owes its first rank check. It cannot
        // park until an ordinary turn has sampled that rank.
        assert!(!waits(&sim));
        let actor = sim.substrate.entities.get_mut(id).unwrap();
        assert!(actor.veterancy.rank_changed());
        assert_eq!(
            actor
                .veterancy
                .sample_promotion(&mut Default::default(), rules.general.elite_flash_timer),
            None,
        );
        assert!(waits(&sim));
        if !extra.is_empty() {
            use crate::sim::combat::gattling::GattlingState;
            assert!(rules.object("TEST").unwrap().is_gattling);
            for (stage, value, sound) in [(1, 0, false), (0, 3, false), (0, 0, true)] {
                sim.substrate
                    .entities
                    .get_mut(id)
                    .unwrap()
                    .set_gattling(GattlingState::from_fields(stage, value, sound));
                assert!(!waits(&sim));
            }
            sim.substrate
                .entities
                .get_mut(id)
                .unwrap()
                .set_gattling(Default::default());
            assert!(waits(&sim));
        }
        for request in [
            WaitingRequest::NoQueue,
            WaitingRequest::RetryRecursion,
            WaitingRequest::StraightReentry { allow_retry: true },
            WaitingRequest::StraightReentry { allow_retry: false },
        ] {
            assert_eq!(parked(&sim, request), Some(request));
        }
        sim.substrate
            .entities
            .attack_target_mut_for_test(id)
            .unwrap()
            .set_for_test(Some(TargetKind::Cell(15, 10)));
        assert!(!waits(&sim));
        sim.substrate
            .entities
            .attack_target_mut_for_test(id)
            .unwrap()
            .set_for_test(None);
        assert!(waits(&sim));
        sim.substrate.entities.count_held_move(slot, id, 73, true);
        assert!(sim.substrate.entities.held_move_at(slot, true));
        assert!(!sim.substrate.entities.held_move_at(slot, false));
        assert!(waits(&sim));

        // A reserved shot and a restarted animation both make the
        // local clocks live again, even if the driver stays blocked.
        let store = &mut sim.substrate.entities;
        store.debit_estimated_health(id, 12);
        store.stage_mut_for_test(id).unwrap().restart(4, 73, 2);
        let mut stage = store.stage_at(slot);
        let mut estimate = store.estimated_health_at(slot);
        for frame in 74..110 {
            store.count_held_move(slot, id, frame, true);
            stage.advance(frame as i32);
            estimate.recover(300, frame);
            assert_eq!(store.estimated_health_at(slot), estimate);
            assert_eq!(store.stage_at(slot), stage);
        }
        assert_eq!(estimate.get(), 300);
        assert!(waits(&sim));
        sim.substrate
            .entities
            .health_mut_for_test(id)
            .unwrap()
            .set_for_test(250);
        assert!(!sim.substrate.entities.held_move_at(slot, true));
        assert!(!waits(&sim));
        sim.substrate.entities.debit_estimated_health(id, 50);
        assert!(waits(&sim));
        sim.substrate.entities.count_held_move(slot, id, 73, true);
        {
            let dummy = sim.effective_shared_cell_dummy();
            let mut view = parallel_ai::make_view(&sim, &rules, &dummy);
            assert!(traffic_wait(&view, jam, slot, id).is_some());
            view.healing.house = true;
            assert!(traffic_wait(&view, jam, slot, id).is_none());
            view.healing.house = false;
            view.healing.personal = true;
            assert!(traffic_wait(&view, jam, slot, id).is_none());
        }
        sim.substrate.entities.debit_estimated_health(id, 10);
        assert!(!sim.substrate.entities.held_move_at(slot, true));
        assert!(!waits(&sim));
        sim.substrate
            .entities
            .health_mut_for_test(id)
            .unwrap()
            .set_for_test(300);
        assert!(waits(&sim));
        sim.substrate.entities.count_held_move(slot, id, 73, true);
        {
            let dummy = sim.effective_shared_cell_dummy();
            let mut view = parallel_ai::make_view(&sim, &rules, &dummy);
            view.healing.house = true;
            assert!(traffic_wait(&view, jam, slot, id).is_some());
            view.healing.house = false;
            view.healing.personal = true;
            assert!(traffic_wait(&view, jam, slot, id).is_some());
        }
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .navigation
            .path_runtime_mut()
            .set_path_blocked_for_test(false);
        assert!(!waits(&sim));
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .navigation
            .path_runtime_mut()
            .set_path_blocked_for_test(true);
        crate::sim::mission::authority::queue_mission(
            &mut sim.substrate.entities,
            id,
            MissionType::Guard,
        );
        assert!(!waits(&sim));
    }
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
        let mut plans = Batch::default();
        sim.prepare_actor_pass(rules, None, Some((&dummy, true)), &mut plans);
        let expected = parallel_ai::compute_pre_move_batch(
            &parallel_ai::make_view(&sim, rules, &dummy),
            sim.substrate.logic.as_slice(),
        );
        assert_eq!(plans.ordered().collect::<Vec<_>>(), expected);
        assert!(expected.len() > 256);
    }
}
