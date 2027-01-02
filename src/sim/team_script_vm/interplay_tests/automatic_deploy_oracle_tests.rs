//! Team-script tests moved from `sim/world/techno_ai/automatic_deploy_oracle_tests.rs`.

use crate::sim::team_script_vm::passes::TeamRosterVm;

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
                    .filter_map(|id| sim.entities().get_with_status(*id))
                    .filter(|(actor, status)| {
                        let location = crate::sim::movement::ground_pose::object_location(
                            actor,
                            status.on_bridge(),
                            sim.resolved_terrain(),
                        );
                        position == [location.x, location.y, location.z]
                    })
                    .map(|(actor, _)| actor)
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
    sim.session_mut_for_test()
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    // A normal game: its unit totals keep the buildingless Houses undefeated.
    sim.session_mut_for_test()
        .game_options_mut_for_test()
        .short_game = false;
    // Supply the Clear/Foot row that ordinary Infantry Unlimbo reads before
    // these retail automatic-deploy frames begin.
    let terrain = test_flat_ground_grid(64);
    sim.session_mut_for_test().set_map_width_for_test(64);
    sim.session_mut_for_test().set_map_height_for_test(64);
    sim.install_resolved_terrain_for_new_map(terrain.clone());
    *sim.playfield_bounds_mut_for_test() = Some(crate::sim::arena_fixture::OPEN_PLAYFIELD);
    *sim.playfield_size_height_mut_for_test() = Some(20);
    assert!(sim.rebuild_dynamic_navigation(&rules));
    // Funds and a factory keep the computer's Building strategy from selling
    // off and sending every unit to Hunt.
    for (name, human) in [("Americans", false), ("French", true)] {
        let owner = sim.interner_mut_for_test().intern(name);
        let mut house = HouseState::new(owner, 0, None, human, 10_000, 10);
        house.set_difficulty_from_rules_for_test(
            HouseDifficulty::Normal,
            &rules.general,
            Default::default(),
            crate::rules::rule_policy::RulePolicy::stock_multiplayer(),
            0,
            0,
        );
        sim.houses_mut_for_test().register(house);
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
    sim.resolve_type_handles(&rules);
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
            let actor = runtime.simulation.entities().get(id).unwrap();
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
        let actor = runtime.simulation.entities().get(id).unwrap();
        assert_eq!(actor.mission_leaf.as_infantry().unwrap().doing(), 28);
        assert_eq!(
            actor
                .mission_leaf
                .as_infantry()
                .unwrap()
                .pending_deploy_for_test(),
            0
        );
    }
    for id in [conscript, human] {
        assert!(
            !runtime
                .simulation
                .entities()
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
            .entities()
            .get(guardian)
            .unwrap()
            .native_crush_immunity_for_test(),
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
    runtime
        .simulation
        .session_mut_for_test()
        .install_waypoints(&waypoints);
    for (waypoint, id) in [gi, guardian].into_iter().enumerate() {
        let sim = &mut runtime.simulation;
        let script = sim
            .interner_mut_for_test()
            .intern(&format!("DEPLOYED_MOVE_{waypoint}"));
        sim.team_script_vm_mut()
            .vm_mut()
            .register_script(TeamScriptDefinition {
                id: script,
                source: TeamAiDefinitionSource::Scenario,
                actions: vec![TeamScriptAction {
                    action_id: 3,
                    argument: waypoint as i32,
                }],
            });
        let owner = sim.entities().get(id).unwrap().owner();
        let now = sim.session().binary_frame();
        let team =
            sim.team_script_vm_mut()
                .vm_mut()
                .create_team(owner, script, vec![id], now as i32);
        sim.team_script_vm_mut()
            .vm_mut()
            .seek_line_for_test(team, 0);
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
            let blocks_landing =
                runtime.simulation.entities().flight_attitude(id).blocks_landing();
            let actor = runtime.simulation.entities().get(id).unwrap();
            let doing = actor.mission_leaf.as_infantry().unwrap().doing();
            if doing == 31 {
                entered_undeploy[index] = true;
                assert_eq!(
                    actor.native_crush_immunity_for_test(),
                    u8::from(id == guardian),
                    "Undeploy31 retains crush immunity until its own completion"
                );
            }
            if entered_undeploy[index] && !completed_undeploy[index] && matches!(doing, 0 | 3) {
                assert_eq!(
                    actor.native_crush_immunity_for_test(),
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
                let stopped =
                    crate::sim::movement::motion_query::is_moving(actor, blocks_landing)
                        == Some(false);
                arrived[index] = at_destination
                    && stopped
                    && actor.navigation.nav_com().is_none()
                    && matches!(
                        runtime.simulation.entities().mission(id).unwrap().effective().known(),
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
            let blocks_landing = sim.entities().flight_attitude(id).blocks_landing();
            let (actor, actor_hot) = sim.entities().get_with_hot(id).unwrap();
            let loco = actor.locomotor.as_ref().unwrap();
            let team = sim.team_script_vm().team_for_member(id).and_then(|(team, _)| sim.team_script_vm().vm().team(team)).map(|team| (team.id(), team.cursor(), team.advance_pending(), team.formed(), team.refusal()));
            format!(
                "id={id} frame={} position={:?} Doing={} current={:?} queued={:?} NavCom={:?} destination={:?} head={:?} moving={:?} immunity={} team={team:?}",
                sim.session().binary_frame(),
                crate::sim::movement::ground_pose::position_world_coord(&actor.position),
                actor.mission_leaf.as_infantry().unwrap().doing(),
                actor_hot.mission().current(),
                actor_hot.mission().queued(),
                actor.navigation.nav_com(),
                loco.walk_destination(),
                loco.step_head(),
                crate::sim::movement::motion_query::is_moving(actor, blocks_landing),
                actor.native_crush_immunity_for_test(),
            )
        })
    );
}
