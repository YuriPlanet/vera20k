//! Original automatic Guard-family producer and class caller comparisons.
//! Supplied prior state is shared with the existing Stop/action fixture;
//! native outputs establish expected behavior, timers and complete RNG state.

use crate::sim::team_script_vm::passes::TeamRosterVm;
use serde_json::Value;

use super::{dispatch_foot_mission, infantry_automatic_guard_delay};
use crate::sim::deploy_tests::{assert_native_deploy_state, native_deploy_fixture};
use crate::sim::mission::{MissionDispatchTimer, MissionId};
use crate::sim::movement::finish_walk_navigation;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_navigation_rebuild::rebuild_dynamic_navigation;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;

pub(super) fn corpus() -> Value {
    serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/infantry_auto_deploy.json",
    ))
    .unwrap()
}

#[test]
fn native_automatic_guard_admission_stop_order_and_signed_caller_returns() {
    let data = corpus();
    let rows = data["automatic_rows"].as_array().unwrap();
    assert_eq!(rows.len(), 90);
    for row in rows {
        let (mut sim, rules, id) = native_deploy_fixture(row);
        let now = sim.session.binary_frame();
        // The original receipt starts at the class handler, after MissionAI's
        // due gate. Supply that admission through the timer's owning fixture.
        let actor = sim.substrate.entities.get_mut(id).unwrap();
        actor.mission.write_dispatch_epilogue(now as i32, 0);
        let expected = row["return_signed"].as_i64().unwrap() as i32;
        if row["input"]["caller"] == false {
            let mission = MissionId::from_raw(row["input"]["mission"].as_i64().unwrap() as i32)
                .known()
                .unwrap();
            assert_eq!(
                infantry_automatic_guard_delay(
                    sim.playfield_bounds(),
                    sim.playfield_size_height(),
                    &mut sim.substrate,
                    &mut sim.interner,
                    &sim.terrain_objects,
                    &sim.session,
                    &sim.debug_tools,
                    &sim.object_placement_scope,
                    &mut sim.scenario_rng,
                    &sim.fog,
                    &sim.house_alliances,
                    &mut sim.lifecycle_test_events,
                    &mut sim.sound_events,
                    &*sim.team_script_vm,
                    &sim.houses,
                    &sim.map,
                    &sim.ares_firestorm,
                    &sim.trigger_runtime,
                    &sim.ext_modules,
                    id,
                    &rules,
                    mission
                ),
                expected
            );
        } else {
            dispatch_foot_mission(&mut sim, id, &rules, &mut Default::default()).unwrap();
            assert_eq!(
                sim.substrate
                    .entities
                    .get(id)
                    .unwrap()
                    .mission
                    .dispatch_timer(),
                MissionDispatchTimer::from_raw(now as i32, expected),
                "{}: class caller's single timer epilogue",
                row["input"]["name"]
            );
        }
        assert_native_deploy_state(&sim, id, row);
        assert_eq!(row["original_text_and_vtables_unchanged"], true);
    }
}

#[test]
fn pending_deploy_survives_snapshot_and_paid_head_completion() {
    use crate::sim::snapshot::GameSnapshot;

    let data = corpus();
    let row = data["automatic_rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["input"]["name"] == "Guard_moving_paid_head")
        .unwrap();
    let (mut sim, rules, id) = native_deploy_fixture(row);
    dispatch_foot_mission(&mut sim, id, &rules, &mut Default::default()).unwrap();
    assert_native_deploy_state(&sim, id, row);
    let pending_hash = sim.state_hash();
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .mission_leaf
        .set_infantry_pending_deploy(0);
    assert_ne!(sim.state_hash(), pending_hash);
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .mission_leaf
        .set_infantry_pending_deploy(1);
    let bytes = GameSnapshot::save(&sim, 0, 0, "automatic-deploy", 0);
    let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
    restored.restore_after_snapshot_load().unwrap();
    let actor = restored.substrate.entities.get(id).unwrap();
    assert_eq!(
        actor.mission_leaf.as_infantry().unwrap().pending_deploy(),
        1
    );
    assert!(actor.locomotor.as_ref().unwrap().step_head().is_some());
    assert!(
        actor
            .locomotor
            .as_ref()
            .unwrap()
            .walk_destination()
            .is_none()
    );
    // The existing paid-head completion owner releases Head_To and invokes
    // the original-compared Stop callback. Orders/restore add no latch reset.
    finish_walk_navigation(
        restored.playfield_bounds(),
        restored.playfield_size_height(),
        restored.object_placement_scope_depth(),
        &mut restored.substrate,
        &mut restored.interner,
        &restored.terrain_objects,
        &restored.session,
        &restored.debug_tools,
        &mut restored.scenario_rng,
        &restored.fog,
        &restored.house_alliances,
        &mut restored.lifecycle_test_events,
        &mut restored.sound_events,
        &*restored.team_script_vm,
        &restored.houses,
        restored.map.zone_grid.as_ref(),
        &restored.map.path_grid,
        &restored.map.resolved_terrain,
        &restored.map.shared_cell_dummy,
        restored.map.overlay_grid.as_ref(),
        &restored.ares_firestorm,
        &restored.ares_tunnels,
        &restored.trigger_runtime,
        id,
        &rules,
    )
    .unwrap();
    let actor = restored.substrate.entities.get(id).unwrap();
    assert_eq!(
        actor.mission_leaf.as_infantry().unwrap().pending_deploy(),
        0
    );
    assert_eq!(actor.mission_leaf.as_infantry().unwrap().doing(), 27);
    assert!(actor.locomotor.as_ref().unwrap().step_head().is_none());
    assert!(actor.mission_leaf.as_unit().is_none());
}

#[test]
#[ignore = "slow; CI runs it"]
fn retail_gi_and_guardian_gi_deploy_then_team_move_in_bound_runtime() {
    use crate::map::resolved_terrain::test_flat_ground_grid;
    use crate::rules::art_data::ArtRegistry;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;
    use crate::rules::team_ai_ini::TeamAiDefinitionSource;
    use crate::sim::house_state::{HouseDifficulty, HouseState};
    use crate::sim::mission::MissionType;
    use crate::sim::runtime::{SimResources, SimRuntime};
    use crate::sim::team_script_vm::{TeamScriptAction, TeamScriptDefinition};
    use crate::sim::world::{
        ClientWorld, FrameEffects, SimSoundEvent, Simulation, SoundBoundary, TickLane,
    };
    use std::cell::{Cell, RefCell};

    struct Playback<'a> {
        actors: [u64; 2],
        cues: &'a RefCell<Vec<String>>,
        delivered: Cell<usize>,
    }
    impl SoundBoundary for Playback<'_> {
        fn consume(&mut self, sim: ClientWorld<'_>, _: &RuleSet, events: &[SimSoundEvent]) {
            for event in &events[self.delivered.get()..] {
                let (sound_id, position, undeploy) = match event {
                    SimSoundEvent::EntityDeployed {
                        deploy_sound_id,
                        world,
                    } => (*deploy_sound_id, [world.x, world.y, world.z], false),
                    SimSoundEvent::EntityUndeployed {
                        undeploy_sound_id,
                        world,
                    } => (*undeploy_sound_id, [world.x, world.y, world.z], true),
                    _ => continue,
                };
                let sound_id = sim.interner().resolve(sound_id);
                if !matches!(sound_id, "GIDeploy" | "GuardianGIDeploy" | "GIUndeploy") {
                    continue;
                }
                // Both stock types use GIUndeploy. Identify the actor from the
                // submitted physical location, rather than the shared cue name.
                let actors: Vec<_> = self
                    .actors
                    .iter()
                    .filter_map(|id| sim.entities().get(*id))
                    .filter(|actor| {
                        let location = crate::sim::movement::ground_pose::object_location(
                            actor,
                            sim.resolved_terrain(),
                        );
                        position == [location.x, location.y, location.z]
                    })
                    .collect();
                assert_eq!(actors.len(), 1, "one stock actor owns this cue location");
                let actor = actors[0];
                // Do_Action's cue waits for the frame's next synchronous
                // delivery or its tail (a sim-scale deviation from PlayAt
                // before the Doing store), so playback follows the store.
                assert_eq!(
                    actor.infantry_deploy_doing(),
                    !undeploy,
                    "the stock cue reaches playback after the Doing it announces"
                );
                self.cues.borrow_mut().push(sound_id.to_owned());
            }
            self.delivered.set(events.len());
        }
        fn delivered(&self) -> usize {
            self.delivered.get()
        }
    }

    let Some(rules_bytes) = crate::rules::retail_ini_fixture::retail_ini_bytes("rulesmd.ini")
    else {
        return;
    };
    let Some(art_bytes) = crate::rules::retail_ini_fixture::retail_ini_bytes("artmd.ini") else {
        return;
    };
    let ini = IniFile::from_bytes(&rules_bytes).unwrap();
    let art = IniFile::from_bytes(&art_bytes).unwrap();
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    rules.install_art_data(ArtRegistry::from_ini(&art));
    assert_eq!(rules.general.ai_auto_deploy_frame_delay, [15, 25, 100]);
    for name in ["E1", "GGI"] {
        let object = rules.object(name).unwrap();
        assert!(object.deployer && object.deploy_fire && !object.immune_to_radiation);
        assert_eq!(object.undeploy_delay, -1);
        assert_eq!(object.deploy_fire_weapon, 1);
        assert!(!object.jumpjet);
        assert_eq!(object.undeploy_sound.as_deref(), Some("GIUndeploy"));
    }
    assert!(!rules.object("E2").unwrap().deployer);
    assert_eq!(
        rules
            .animation_sequence("E1")
            .unwrap()
            .infantry_action(27)
            .unwrap()
            .frames_per_facing,
        15
    );
    let mut sim = Simulation::with_seed(31);
    crate::sim::team_script_vm::attach(&mut sim);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    // A normal game: its unit totals keep the buildingless Houses undefeated.
    sim.session.game_options_mut_for_test().short_game = false;
    // Supply the Clear/Foot row that ordinary Infantry Unlimbo reads before
    // these retail automatic-deploy frames begin.
    let terrain = test_flat_ground_grid(64);
    sim.session.set_map_width_for_test(64);
    sim.session.set_map_height_for_test(64);
    install_resolved_terrain_for_new_map(
        &mut sim.terrain_objects,
        &mut sim.houses,
        &mut sim.movement_pass_cache,
        &mut sim.map.resolved_terrain,
        &mut sim.map.shared_cell_dummy,
        &mut sim.map.real_cell_bridge_flags_0x1180,
        &mut sim.map.dynamic_terrain_cells,
        &mut sim.map.ice_cracks,
        terrain.clone(),
    );
    sim.playfield_bounds = Some(crate::sim::arena_fixture::OPEN_PLAYFIELD);
    sim.playfield_size_height = Some(20);
    assert!(rebuild_dynamic_navigation(
        sim.playfield_bounds(),
        &sim.substrate.entities,
        &sim.interner,
        &mut sim.map.zone_grid,
        &mut sim.map.path_grid,
        &mut sim.map.structure_navigation_cells,
        sim.map.resolved_terrain.as_ref(),
        sim.map.bridge_state.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &rules
    ));
    // Funds and a factory keep the computer's Building strategy from selling
    // off and sending every unit to Hunt.
    for (name, human) in [("Americans", false), ("French", true)] {
        let owner = sim.interner.intern(name);
        let mut house = HouseState::new(owner, 0, None, human, 10_000, 10);
        house.set_difficulty(
            HouseDifficulty::Normal,
            &rules.general,
            Default::default(),
            crate::rules::rule_policy::RulePolicy::stock_multiplayer(),
            0,
            0,
        );
        sim.houses.register(house);
    }
    let gi = sim
        .spawn_object("E1", "Americans", 10, 10, 0, &rules)
        .unwrap();
    let guardian = sim
        .spawn_object("GGI", "Americans", 12, 10, 0, &rules)
        .unwrap();
    let conscript = sim
        .spawn_object("E2", "Americans", 20, 20, 0, &rules)
        .unwrap();
    let human = sim.spawn_object("E1", "French", 40, 40, 0, &rules).unwrap();
    sim.spawn_object("GAPILE", "Americans", 50, 50, 0, &rules)
        .unwrap();
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
    let mut resources = SimResources::empty();
    resources.rules = rules;
    resources.terrain_template = Some(terrain);
    let mut runtime = SimRuntime {
        simulation: sim,
        resources: std::sync::Arc::new(resources),
    };
    let cues = RefCell::new(Vec::new());
    let advance = |runtime: &mut SimRuntime| {
        let mut playback = Playback {
            actors: [gi, guardian],
            cues: &cues,
            delivered: Cell::new(0),
        };
        let output = runtime.advance_frame(
            &[],
            22,
            TickLane::Ordinary,
            &mut FrameEffects::for_sound(&mut playback),
        )?;
        // The frame tail: the facts no synchronous delivery took.
        playback.consume(
            runtime.simulation.client_world(),
            &runtime.resources.rules,
            &output.sound_events,
        );
        Ok::<_, crate::sim::world::FrameAdvanceError>(output)
    };
    let mut entered = [false; 2];
    for _ in 0..250 {
        advance(&mut runtime).unwrap();
        for (index, id) in [gi, guardian].into_iter().enumerate() {
            let actor = runtime.simulation.substrate.entities.get(id).unwrap();
            entered[index] |= actor.mission_leaf.as_infantry().unwrap().doing() == 27;
            assert!(actor.mission_leaf.as_unit().is_none());
        }
    }
    assert_eq!(
        entered,
        [true, true],
        "both production AI visits reached Deploy27"
    );
    for id in [gi, guardian] {
        let actor = runtime.simulation.substrate.entities.get(id).unwrap();
        assert_eq!(actor.mission_leaf.as_infantry().unwrap().doing(), 28);
        assert_eq!(
            actor.mission_leaf.as_infantry().unwrap().pending_deploy(),
            0
        );
    }
    for id in [conscript, human] {
        assert!(
            !runtime
                .simulation
                .substrate
                .entities
                .get(id)
                .unwrap()
                .infantry_deploy_doing()
        );
    }
    for name in ["GIDeploy", "GuardianGIDeploy"] {
        assert_eq!(
            cues.borrow()
                .iter()
                .filter(|cue| cue.as_str() == name)
                .count(),
            1,
            "the initial automatic deploy submits one cue per actor"
        );
    }

    assert!(
        !runtime
            .resources
            .rules
            .object("GGI")
            .unwrap()
            .deployed_crushable
    );
    assert_eq!(
        runtime
            .simulation
            .substrate
            .entities
            .get(guardian)
            .unwrap()
            .native_crush_immunity(),
        1,
        "the real Deploy27 completion granted the Guardian GI's retained immunity"
    );
    // A formed team sends each already-deployed member through real script3
    // and CoordinateMove6EBAD0: QueueMove6EBE24, Ready6EBE2E,
    // Commence6EBE3C, then class destination6EBE56. This supplies only the
    // team membership and script cursor; Doing, Stage and deployment state
    // above and below are produced by ordinary bound-runtime frames.
    let waypoints = crate::map::waypoints::parse_waypoints(&IniFile::from_str(
        "[Waypoints]\n0=10020\n1=10022\n",
    ));
    runtime.simulation.session.install_waypoints(&waypoints);
    for (waypoint, id) in [gi, guardian].into_iter().enumerate() {
        let sim = &mut runtime.simulation;
        let script = sim.interner.intern(&format!("DEPLOYED_MOVE_{waypoint}"));
        sim.team_script_vm
            .vm_mut()
            .register_script(TeamScriptDefinition {
                id: script,
                source: TeamAiDefinitionSource::Scenario,
                actions: vec![TeamScriptAction {
                    action_id: 3,
                    argument: waypoint as i32,
                }],
            });
        let owner = sim.substrate.entities.get(id).unwrap().owner();
        let team = sim.team_script_vm.vm_mut().create_team(
            owner,
            script,
            vec![id],
            sim.session.binary_frame() as i32,
        );
        sim.team_script_vm.vm_mut().seek_line_for_test(team, 0);
    }
    let mut entered_undeploy = [false; 2];
    let mut completed_undeploy = [false; 2];
    let mut arrived = [false; 2];
    for _ in 0..600 {
        advance(&mut runtime).unwrap();
        for (index, id) in [gi, guardian].into_iter().enumerate() {
            if arrived[index] {
                continue;
            }
            let actor = runtime.simulation.substrate.entities.get(id).unwrap();
            let doing = actor.mission_leaf.as_infantry().unwrap().doing();
            if doing == 31 {
                entered_undeploy[index] = true;
                assert_eq!(
                    actor.native_crush_immunity(),
                    u8::from(id == guardian),
                    "Undeploy31 retains crush immunity until its own completion"
                );
            }
            if entered_undeploy[index] && !completed_undeploy[index] && matches!(doing, 0 | 3) {
                assert_eq!(
                    actor.native_crush_immunity(),
                    0,
                    "Undeploy31 completion revoked immunity before normal walking"
                );
                completed_undeploy[index] = true;
            }
            // Guard's idle action and automatic deployment can replace Doing
            // by the time navigation settles; their poses do not own arrival.
            if completed_undeploy[index] {
                let at_destination =
                    (actor.position.rx(), actor.position.ry()) == (20 + index as u16 * 2, 10);
                let stopped = crate::sim::movement::motion_query::is_moving(actor) == Some(false);
                arrived[index] = at_destination
                    && stopped
                    && actor.navigation.nav_com().is_none()
                    && matches!(
                        actor.mission.effective().known(),
                        Some(MissionType::Guard | MissionType::AreaGuard)
                    );
            }
        }
        if arrived == [true, true] {
            break;
        }
    }
    assert_eq!(
        entered_undeploy,
        [true, true],
        "both stock infantry took the AI Move wrapper's Undeploy31 request"
    );
    assert_eq!(
        cues.borrow()
            .iter()
            .filter(|cue| cue.as_str() == "GIUndeploy")
            .count(),
        2,
        "both stock types submit their shared undeploy cue for the team move"
    );
    assert_eq!(
        completed_undeploy,
        [true, true],
        "both completed Undeploy31 and restored ordinary crush admission"
    );
    assert_eq!(
        arrived,
        [true, true],
        "both walked to their team's waypoint, cleared NavCom and returned to Guard: {:?}",
        [gi, guardian].map(|id| {
            let sim = &runtime.simulation;
            let actor = sim.substrate.entities.get(id).unwrap();
            let loco = actor.locomotor.as_ref().unwrap();
            let team = sim
                .team_script_vm
                .team_for_member(id)
                .and_then(|(team, _)| sim.team_script_vm.vm().team(team))
                .map(|team| (team.id(), team.cursor(), team.advance_pending(), team.formed(), team.refusal()));
            format!(
                "id={id} frame={} position={:?} Doing={} current={:?} queued={:?} NavCom={:?} destination={:?} head={:?} moving={:?} immunity={} team={team:?}",
                sim.session.binary_frame(),
                crate::sim::movement::ground_pose::position_world_coord(&actor.position),
                actor.mission_leaf.as_infantry().unwrap().doing(),
                actor.mission.current(),
                actor.mission.queued(),
                actor.navigation.nav_com(),
                loco.walk_destination(),
                loco.step_head(),
                crate::sim::movement::motion_query::is_moving(actor),
                actor.native_crush_immunity(),
            )
        })
    );
}
