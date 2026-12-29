//! Observe selection through the local command queue, including group priority,
//! callbacks, replayable pending input and the network suppression policy.

use super::SelectionMutation;
use super::item83_selection_order_tests::{
    plan_to_shared_node, tank_and_gi_rules, two_house_fixture,
};
use crate::app::input::state::MatchInputState;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::Command;
use crate::sim::runtime::SimRuntime;
use crate::sim::scenario_session::ScenarioGameMode;
use crate::sim::world::Simulation;

// Both tags mark their own flag. The first sets the shared flag and the
// second clears it, so a reversed or omitted callback is observable.
fn install_selection_tags(sim: &mut Simulation, rules: &RuleSet, first: u64, second: u64) {
    install_pair_tags(sim, rules, first, second, 33, false);
}

fn install_pair_tags(
    sim: &mut Simulation,
    rules: &RuleSet,
    first: u64,
    second: u64,
    event: i32,
    transfer: bool,
) {
    let actions = if transfer {
        let country = rules.country_index("Russians").unwrap().0;
        format!("3,14,0,{country},0,0,0,0,A,")
    } else {
        "2,".to_owned()
    };
    let scenario = format!(
        "[Map]\nTheater=TEMPERATE\nSize=0,0,32,32\nLocalSize=2,4,28,22\n\
          [IsoMapPack5]\n1=CAAEABUAAAAAEQAA\n[Basic]\nNewINIFormat=4\n\
          [VariableNames]\n20=First,0\n21=Second,0\n25=Shared,0\n\
          [Triggers]\nFIRST=<none>,<none>,First selected,0,1,1,1,0\nSECOND=<none>,<none>,Second selected,0,1,1,1,0\n\
          [Tags]\nONE=2,First selection,FIRST\nTWO=2,Second selection,SECOND\n\
          [Events]\nFIRST=1,{event},0,0\nSECOND=1,{event},0,0\n\
          [Actions]\nFIRST={actions}56,0,20,0,0,0,0,A,56,0,25,0,0,0,0,A\nSECOND=2,56,0,21,0,0,0,0,A,57,0,25,0,0,0,0,A\n",
    );
    let map = crate::map::map_file::MapFile::from_bytes(scenario.as_bytes()).unwrap();
    sim.initialize_trigger_definitions(&map, &Default::default(), None, None, None);
    sim.classify_map_triggers(rules);
    sim.attach_object_trigger_tag_for_test(first, Some("ONE"));
    sim.attach_object_trigger_tag_for_test(second, Some("TWO"));
}

fn queue_gesture(
    sim: Simulation,
    rules: &RuleSet,
    mutation: SelectionMutation,
    planning: bool,
) -> (SimRuntime, MatchInputState) {
    queue_gestures(sim, rules, [mutation], planning)
}

fn queue_gestures(
    sim: Simulation,
    rules: &RuleSet,
    mutations: impl IntoIterator<Item = SelectionMutation>,
    planning: bool,
) -> (SimRuntime, MatchInputState) {
    queue_with(sim, rules, planning, |ctx| {
        for mutation in mutations {
            assert!(super::apply_selection_mutation(
                ctx,
                &mut Default::default(),
                mutation,
                super::SelectionVoicePolicy::Suppressed,
            ));
        }
    })
}

fn queue_with(
    sim: Simulation,
    rules: &RuleSet,
    planning: bool,
    submit: impl FnOnce(&mut super::SelectionCtx<'_>),
) -> (SimRuntime, MatchInputState) {
    use crate::app::input::commands::CommandBus;
    use crate::app::input::dispatch::SelectionCtx;
    use crate::app::input::messages::MessageEnv;
    use crate::app::match_runtime::sim_host::SimHost;
    use crate::app::presentation::sidebar_surface::MessageLaneView;
    use crate::app::shell_rules::{RulesSource, ShellRules};

    let mut rt = SimRuntime::from_simulation(sim);
    rt.resources_mut().rules = rules.clone();
    let mut host = SimHost::without_drivers_for_test();
    host.install(Some(rt));
    let mut input = MatchInputState::new(Default::default());
    input.planning_mut().restore_active(planning);
    let mut ctx = SelectionCtx {
        input: &mut input,
        bus: CommandBus {
            sim_runtime: &mut host,
            match_diagnostics: &Default::default(),
            live_network: None,
            messages: &mut Default::default(),
            message_env: MessageEnv {
                bit_font: &crate::render::bit_font::tests::make_test_font(&[], 4),
                rules_source: RulesSource::MatchThenShell,
                shell_rules: &ShellRules::new(None),
                house_colors: &Default::default(),
                now_ms: 0,
                replay_playback: false,
                lane: MessageLaneView {
                    x: 0,
                    y: 0,
                    width: 640,
                    typing: false,
                },
                detailed_eva_text: false,
                campaign_faction_colors: false,
                chat_box: None,
                chat_box_top_left: Default::default(),
            },
        },
        match_audio: &mut Default::default(),
        beacons: &mut Default::default(),
        show_flash_on_selecting: false,
    };
    submit(&mut ctx);
    (host.take_runtime().unwrap(), input)
}

fn visible_selection_pair(rules: &RuleSet, mode: ScenarioGameMode) -> (Simulation, u64, u64) {
    use crate::sim::vision_fixtures::FogStateFixtures;

    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 42);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    sim.set_input_delay_ticks(0);
    let owner = sim.interner().get("Americans").unwrap();
    sim.session_mut_for_test().set_game_mode(mode);
    sim.session_mut_for_test()
        .game_options_mut_for_test()
        .short_game = false;
    if mode.is_network() {
        let other = sim.interner().get("Russians").unwrap();
        sim.houses_mut_for_test()
            .insert_for_test(crate::sim::house_state::HouseState::new(
                other, 0, None, true, 0, 10,
            ));
        sim.install_network_timing(10);
        sim.network_command_queues()
            .install_timing(1, std::num::NonZeroU8::MIN, [0, 1]);
        sim.network_command_queues().configure_sequenced_clock(30);
    }
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(owner));
    sim.houses_mut_for_test()
        .get_mut(&owner)
        .unwrap()
        .set_player_control_for_test(true);
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(32, 32);
    sim.fog_mut_for_test().reveal_all_for_owner(owner);
    let a = sim
        .spawn_object("MTNK", "Americans", 12, 14, 64, rules)
        .unwrap();
    let b = sim
        .spawn_object("MTNK", "Americans", 15, 14, 64, rules)
        .unwrap();
    for id in [a, b] {
        crate::sim::arena_fixture::discover(&mut sim, id);
    }
    sim.spawn_object("MTNK", "Russians", 28, 28, 0, rules)
        .unwrap();
    install_selection_tags(&mut sim, rules, a, b);
    (sim, a, b)
}

fn band_selection(sim: &Simulation, rules: &RuleSet, ids: &[u64]) -> SelectionMutation {
    crate::app::input::entity_pick::compute_box_selection_snapshot_for_source(
        sim,
        ids,
        ids,
        &[],
        None,
        Some("Americans"),
        -4000.0,
        -4000.0,
        4000.0,
        4000.0,
        false,
        Some(rules),
        Some(sim.houses()),
        Some(sim.interner()),
    )
    .unwrap()
}

fn selection_flags(sim: &Simulation) -> [bool; 3] {
    [20, 21, 25].map(|i| sim.trigger_runtime().local_variable_is_set(i))
}

fn run_selection_frame(rt: &mut SimRuntime, input: &mut MatchInputState, count: usize) {
    let due = rt.simulation.take_due_commands();
    assert_eq!(due.len(), count);
    let output = rt
        .advance_frame(
            &due,
            33,
            crate::sim::world::TickLane::Ordinary,
            &mut crate::sim::world::FrameEffects::empty(),
        )
        .unwrap();
    assert!(output.tick.frame_committed);
    super::reconcile_selection_order_for_sim(
        input,
        &rt.simulation,
        Some(&rt.resources.rules),
        &super::frame_selects(&output.lifecycle_outputs),
    );
}

#[test]
fn a_box_fires_selected_in_encounter_order_and_keeps_priority_for_orders() {
    crate::test_fixture::on_game_stack(|| {
        use ScenarioGameMode::{Campaign, Lan, Skirmish, Wol};
        let rules = tank_and_gi_rules();
        assert!(rules.object("MTNK").unwrap().select_at_front);
        for mode in [Campaign, Skirmish, Lan, Wol] {
            let (scene, a, b) = visible_selection_pair(&rules, mode);
            for ids in [[a, b], [b, a]] {
                let mutation = band_selection(&scene, &rules, &ids);
                assert_eq!(mutation.select, ids);
                let (mut rt, mut input) = queue_gesture(scene.clone(), &rules, mutation, false);
                assert!(rt.simulation.has_pending_selection_commands());
                assert_eq!(input.selection_order(), [ids[1], ids[0]]);
                if mode.is_network() {
                    assert!(input.predicted_selection_contacts().is_empty());
                    assert!(matches!(
                        rt.simulation.pending_command_snapshot()[0].payload,
                        Command::Select { .. }
                    ));
                } else {
                    assert_eq!(input.predicted_selection_contacts(), ids);
                }
                run_selection_frame(&mut rt, &mut input, 1);
                assert_eq!(input.selection_order(), [ids[1], ids[0]]);
                assert!(input.predicted_selection_contacts().is_empty());
                assert!(!input.selection_order_pending());
                let local = !mode.is_network();
                let expected = [local, local, local && ids[1] == a];
                assert_eq!(selection_flags(&rt.simulation), expected);

                // Repeated contacts are inert until a real deselection.
                let repeat = SelectionMutation {
                    select: vec![ids[0], ids[0]],
                    ..Default::default()
                };
                let (mut rt, mut input) = queue_gesture(rt.simulation, &rules, repeat, false);
                run_selection_frame(&mut rt, &mut input, 1);
                assert_eq!(selection_flags(&rt.simulation), expected);
                let reselect = SelectionMutation {
                    deselect: vec![ids[0]],
                    select: vec![ids[0]],
                    ..Default::default()
                };
                let (mut rt, mut input) = queue_gesture(rt.simulation, &rules, reselect, false);
                run_selection_frame(&mut rt, &mut input, 1);
                assert_eq!(
                    selection_flags(&rt.simulation),
                    [local, local, local && ids[0] == a]
                );
            }
        }
    });
}

fn restore_pending_selection(sim: &Simulation, rules: &RuleSet) -> Simulation {
    use crate::sim::snapshot::GameSnapshot;
    let bytes = GameSnapshot::save(sim, 0, 0, "Selection", 0);
    let mut resumed = GameSnapshot::load(&bytes)
        .unwrap()
        .restore_references_for_test()
        .unwrap();
    resumed.resolve_type_handles(rules);
    *resumed.resolved_terrain_mut_for_test() = sim.resolved_terrain().cloned();
    crate::sim::arena_fixture::supply_native_map(&mut resumed);
    assert!(resumed.rebuild_dynamic_navigation(rules));
    assert_eq!(
        resumed.pending_command_snapshot(),
        sim.pending_command_snapshot()
    );
    resumed
}

#[test]
fn a_saved_pending_band_clears_live_selection_and_reselects_in_order() {
    crate::test_fixture::on_game_stack(|| {
        let rules = tank_and_gi_rules();
        let (scene, a, b) = visible_selection_pair(&rules, ScenarioGameMode::Campaign);
        let mutation = band_selection(&scene, &rules, &[a, b]);
        let (rt, _) = queue_gesture(scene, &rules, mutation, false);
        let mut resumed = restore_pending_selection(&rt.simulation, &rules);
        // The queued clear must still precede the first contact when the
        // game itself transfers selection before input commits.
        resumed
            .entities_mut_for_test()
            .set_selected_for_test(a, true);
        let due = resumed.take_due_commands();
        assert_eq!(due.len(), 1);
        assert!(resumed.apply_command("Americans", &due[0].payload, Some(&rules)));
        assert_eq!(selection_flags(&resumed), [true, true, false]);
        assert_eq!(
            resumed.entities().selected_ids().collect::<Vec<_>>(),
            [a, b]
        );
    });
}

#[test]
fn selection_without_listeners_keeps_the_group_snapshot() {
    crate::test_fixture::on_game_stack(|| {
        let (mut sim, rules) = two_house_fixture(&[]);
        assert!(!sim.trigger_runtime().observes_selection(&[42, 44]));
        let mutation = SelectionMutation {
            clear: true,
            select: vec![42, 44],
            ..Default::default()
        };
        let (rt, _) = queue_gesture(sim.clone(), &rules, mutation, false);
        assert!(matches!(
            &rt.simulation.pending_command_snapshot()[0].payload,
            Command::Select { entity_ids, additive: false } if *entity_ids == [42, 44]
        ));
        install_selection_tags(&mut sim, &rules, 42, 44);
        assert!(sim.trigger_runtime().observes_selection(&[42, 44]));
    });
}

#[test]
fn a_planning_partner_fires_before_another_member_drains_the_selection() {
    crate::test_fixture::on_game_stack(|| {
        let (mut sim, rules) = two_house_fixture(&[50]);
        plan_to_shared_node(&mut sim, &rules, &[42, 50]);
        install_selection_tags(&mut sim, &rules, 42, 50);
        let mutation = SelectionMutation {
            clear: true,
            select: vec![42, 44],
            ..Default::default()
        };
        let (mut rt, input) = queue_gesture(sim, &rules, mutation, true);
        assert_eq!(input.selection_order(), [44]);
        let due = rt.simulation.take_due_commands();
        assert_eq!(due.len(), 1);
        assert!(
            rt.simulation
                .apply_command("Local", &due[0].payload, Some(&rules))
        );
        assert_eq!(selection_flags(&rt.simulation), [true, true, false]);
        assert_eq!(
            rt.simulation.entities().selected_ids().collect::<Vec<_>>(),
            [44]
        );
    });
}

#[test]
fn any_event_can_observe_the_same_contacts_as_selected() {
    crate::test_fixture::on_game_stack(|| {
        let rules = tank_and_gi_rules();
        let (mut scene, a, b) = visible_selection_pair(&rules, ScenarioGameMode::Campaign);
        install_pair_tags(&mut scene, &rules, a, b, 8, false);
        let mutation = band_selection(&scene, &rules, &[a, b]);
        let (mut rt, input) = queue_gesture(scene, &rules, mutation, false);
        assert_eq!(input.selection_order(), [b, a]);
        let due = rt.simulation.take_due_commands();
        assert_eq!(due.len(), 1);
        assert!(
            rt.simulation
                .apply_command("Americans", &due[0].payload, Some(&rules))
        );
        assert_eq!(selection_flags(&rt.simulation), [true, true, false]);
    });
}

fn shared_tanks(rules: &RuleSet, transfer: bool) -> (Simulation, u64, u64) {
    let (mut scene, a, b) = visible_selection_pair(rules, ScenarioGameMode::Campaign);
    let rival = scene.interner().get("Russians").unwrap();
    scene
        .houses_mut_for_test()
        .get_mut(&rival)
        .unwrap()
        .set_country_for_test(Some(rival));
    install_pair_tags(&mut scene, rules, a, b, 33, transfer);
    assert!(scene.entities().status(a).unwrap().cell_marked());
    plan_to_shared_node(&mut scene, rules, &[a, b]);
    assert_eq!(scene.planning_select_partners(a, true), [a, b]);
    (scene, a, b)
}

#[test]
fn changing_house_in_a_callback_removes_only_the_implicit_partner() {
    crate::test_fixture::on_game_stack(|| {
        let rules = tank_and_gi_rules();
        let (scene, a, b) = shared_tanks(&rules, true);
        let rival = scene.interner().get("Russians").unwrap();
        for explicit in [false, true] {
            let ids = if explicit { vec![a, b] } else { vec![a] };
            let mutation = band_selection(&scene, &rules, &ids);
            let (mut rt, mut input) = queue_gesture(scene.clone(), &rules, mutation, true);
            // The provisional group cannot predict a transfer in A's tag.
            assert_eq!(input.selection_order(), [b, a]);
            run_selection_frame(&mut rt, &mut input, 1);
            assert_eq!(rt.simulation.entities().get(a).unwrap().owner(), rival);
            assert!(rt.simulation.planning_select_partners(a, true).is_empty());
            assert_eq!(selection_flags(&rt.simulation), [true, explicit, !explicit]);
            assert_eq!(input.selection_order(), explicit.then_some(b).as_slice());
        }
        // An explicit removal behind the transfer must not recreate either
        // predicted member from the first selection.
        let first = band_selection(&scene, &rules, &[a]);
        let remove = SelectionMutation {
            deselect: vec![a],
            ..Default::default()
        };
        let (mut rt, mut input) = queue_gestures(scene, &rules, [first, remove], true);
        assert_eq!(input.selection_order(), [b]);
        assert!(rt.simulation.has_pending_selection_gesture());
        assert!(input.predicted_selection_contacts().is_empty());
        run_selection_frame(&mut rt, &mut input, 2);
        assert!(!rt.simulation.has_pending_selection_gesture());
        assert!(input.selection_order().is_empty());
        assert_eq!(selection_flags(&rt.simulation), [true, false, true]);
    });
}

#[test]
fn a_refused_partner_cannot_drain_the_primary_selection() {
    crate::test_fixture::on_game_stack(|| {
        let (mut sim, rules) = two_house_fixture(&[50]);
        plan_to_shared_node(&mut sim, &rules, &[42, 50]);
        install_selection_tags(&mut sim, &rules, 42, 50);
        let mutation = SelectionMutation {
            clear: true,
            select: vec![42],
            ..Default::default()
        };
        let (mut rt, input) = queue_gesture(sim, &rules, mutation, true);
        assert_eq!(input.selection_order(), [50]);
        rt.simulation
            .entities_mut_for_test()
            .status_mut_for_test(50)
            .unwrap()
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(true);
        assert_eq!(rt.simulation.planning_select_partners(42, true), [42, 50]);
        let due = rt.simulation.take_due_commands();
        assert_eq!(due.len(), 1);
        assert!(
            rt.simulation
                .apply_command("Local", &due[0].payload, Some(&rules))
        );
        assert_eq!(selection_flags(&rt.simulation), [true, false, true]);
        assert_eq!(
            rt.simulation.entities().selected_ids().collect::<Vec<_>>(),
            [42]
        );
    });
}

#[test]
fn a_planning_transfer_rechecks_band_ownership_and_keeps_the_live_leader() {
    crate::test_fixture::on_game_stack(|| {
        let rules = tank_and_gi_rules();
        let (mut scene, a, b) = shared_tanks(&rules, true);
        let c = scene
            .spawn_object("MTNK", "Americans", 19, 14, 64, &rules)
            .unwrap();
        crate::sim::arena_fixture::discover(&mut scene, c);
        for ids in [
            [a, c, b],
            [a, b, c],
            [c, a, b],
            [b, a, c],
            [c, b, a],
            [b, c, a],
        ] {
            let mutation = band_selection(&scene, &rules, &ids);
            let (mut rt, mut input) = queue_gesture(scene.clone(), &rules, mutation, true);
            run_selection_frame(&mut rt, &mut input, 1);
            // The transfer removes A from the group. If A was already a
            // partner, its later direct box contact is no longer eligible.
            let expected: Vec<_> = ids.into_iter().rev().filter(|&id| id != a).collect();
            assert_eq!(input.selection_order(), expected, "band {ids:?}");
        }
    });
}

#[test]
fn pending_shift_click_toggles_and_shift_band_adds_against_live_membership() {
    crate::test_fixture::on_game_stack(|| {
        use crate::app::input::entity_pick::{
            compute_box_selection_snapshot_for_source, compute_click_selection_snapshot_for_source,
            compute_type_select_box_mutation,
        };
        let rules = tank_and_gi_rules();
        for transfer in [true, false] {
            let (scene, a, b) = shared_tanks(&rules, transfer);
            let first = band_selection(&scene, &rules, &[a]);
            let (pending, prior) = queue_gesture(scene.clone(), &rules, first.clone(), true);
            let sim = &pending.simulation;
            assert_eq!(prior.selection_order(), [b, a]);
            let (x, y) = crate::render::locomotor_visual::screen_position(
                sim.entities().get(b).unwrap(),
                crate::render::locomotor_visual::HighTerrainLift::Native,
            );
            let click = compute_click_selection_snapshot_for_source(
                sim,
                &[a, b],
                prior.selection_order(),
                None,
                Some("Americans"),
                x,
                y,
                true,
                Some(&rules),
                Some(sim.interner()),
                sim.resolved_terrain(),
            )
            .unwrap();
            let band = compute_box_selection_snapshot_for_source(
                sim,
                &[a, b],
                &[a, b],
                prior.selection_order(),
                None,
                Some("Americans"),
                x - 2.0,
                y - 2.0,
                x + 2.0,
                y + 2.0,
                true,
                Some(&rules),
                Some(sim.houses()),
                Some(sim.interner()),
            )
            .unwrap();
            let type_band = compute_type_select_box_mutation(
                sim,
                &[a, b],
                &[a, b],
                prior.selection_order(),
                None,
                Some("Americans"),
                x - 2.0,
                y - 2.0,
                x + 2.0,
                y + 2.0,
                true,
                Some(&rules),
                Some(sim.interner()),
                false,
            );
            for (second, stable) in [
                (click, vec![a]),
                (band, vec![b, a]),
                (type_band, vec![b, a]),
            ] {
                let (mut rt, mut input) =
                    queue_gestures(scene.clone(), &rules, [first.clone(), second], true);
                run_selection_frame(&mut rt, &mut input, 2);
                let expected = if transfer { vec![b] } else { stable };
                assert_eq!(input.selection_order(), expected);
                assert_eq!(selection_flags(&rt.simulation), [true, true, false]);
            }
        }
    });
}

#[test]
fn releasing_outside_the_map_frees_the_next_planning_hover() {
    use crate::app::input::planning_mode;
    use crate::app::strings::Strings;

    crate::test_fixture::on_game_stack(|| {
        let (mut sim, rules) = two_house_fixture(&[42]);
        let owner = sim.session().current_house().unwrap();
        plan_to_shared_node(&mut sim, &rules, &[42]);
        let target = Command::Move {
            entity_id: 42,
            target_rx: 10,
            target_ry: 7,
        };
        let record = sim
            .encode_planning_order_record(owner, &target, None)
            .unwrap();
        let command = sim.decode_native_command_record(&record, 0).unwrap();
        assert!(sim.apply_command("Local", &command.payload, Some(&rules)));
        let graph = sim.planning_draw_graph(owner, None, None);
        let [a, b] = [0, 1].map(|i| {
            let coord = graph.nodes[i].coord;
            let (x, y) = crate::util::lepton::absolute_leptons_to_screen(coord.x, coord.y, coord.z);
            [x as i32, y as i32]
        });
        queue_with(sim, &rules, true, |ctx| {
            let hover = |ctx: &mut super::SelectionCtx<'_>, point| {
                planning_mode::frame_pass(
                    ctx,
                    &Strings::new(None),
                    &mut Default::default(),
                    Some(point),
                );
                let sim = &ctx.bus.sim_runtime.runtime().unwrap().simulation;
                ctx.input.planning().hover_hit(sim, None, point)
            };
            let pressed = hover(ctx, a);
            assert_eq!(pressed, Some(graph.nodes[0].id));
            planning_mode::note_left_press(ctx.input, pressed);
            assert!(ctx.input.tactical_mouse_mut().begin_left_press());
            assert_eq!(hover(ctx, b), None, "the press still owns A");
            // Black-border release ends capture without calling connect_at_cursor.
            assert!(ctx.input.tactical_mouse_mut().end_left_press());
            assert_eq!(hover(ctx, b), Some(graph.nodes[1].id));

            // Focus loss can also drop a right release before PlanMgr sees it.
            let right = winit::event::MouseButton::Right;
            ctx.input
                .tactical_mouse_mut()
                .record_physical_button(right, true);
            planning_mode::right_press(ctx.input, ctx.bus.sim_runtime, Some(&rules));
            assert_eq!(hover(ctx, a), None);
            ctx.input
                .tactical_mouse_mut()
                .record_physical_button(right, false);
            assert_eq!(hover(ctx, a), Some(graph.nodes[0].id));
        });
    });
}

#[test]
fn ifv_entry_notifies_then_empty_hover_survives_engineer_recall() {
    use crate::app::input::planning_mode;
    use crate::app::strings::Strings;
    use crate::sim::combat::TargetKind;
    use crate::sim::mission::MissionType;
    use crate::sim::world::LifecycleOutput;

    crate::test_fixture::on_game_stack(|| {
        let Some(retail) =
            crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
        else {
            return;
        };
        let rules = &retail.rules;
        let mut sim = crate::sim::arena_fixture::rival_arena(rules, 42);
        sim.intern_rule_type_ids(rules);
        sim.resolve_type_handles(rules);
        sim.set_input_delay_ticks(0);
        let owner = sim.interner().get("Americans").unwrap();
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(owner));
        sim.houses_mut_for_test()
            .get_mut(&owner)
            .unwrap()
            .set_player_control_for_test(true);
        let engineer = sim
            .spawn_object("ENGINEER", "Americans", 12, 14, 0, rules)
            .unwrap();
        let ifv = sim
            .spawn_object("FV", "Americans", 16, 14, 0, rules)
            .unwrap();
        crate::sim::arena_fixture::discover(&mut sim, engineer);
        super::schedule_control_group_assignment(&mut sim, "Americans", 0, vec![engineer]).unwrap();
        let assigned = sim.take_due_commands();
        assert!(sim.apply_command("Americans", &assigned[0].payload, Some(rules)));

        let enter = Command::clicked_mission(engineer, MissionType::Enter, TargetKind::Entity(ifv));
        let record = sim
            .encode_planning_order_record(owner, &enter, None)
            .unwrap();
        let command = sim.decode_native_command_record(&record, 0).unwrap();
        assert!(sim.apply_command("Americans", &command.payload, Some(rules)));
        let outputs = sim.take_lifecycle_outputs_for_test();
        let graph = sim.planning_draw_graph(owner, None, None);
        let coord = graph.nodes[0].coord;
        let (x, y) = crate::util::lepton::absolute_leptons_to_screen(coord.x, coord.y, coord.z);
        let point = [x as i32, y as i32];
        let (mut rt, input) = queue_with(sim, rules, true, |ctx| {
            let strings = Strings::new(None);
            ctx.input.replace_selection_order(vec![engineer], true);
            for output in outputs {
                if let LifecycleOutput::PlanningFramePassQueued {
                    owner: house,
                    message,
                } = output
                {
                    planning_mode::append_output(
                        ctx.input,
                        &mut ctx.bus.message_ctx(),
                        ctx.match_audio,
                        &strings,
                        owner == house,
                        message,
                        true,
                    );
                }
            }
            planning_mode::frame_pass(ctx, &strings, &mut Default::default(), Some(point));
            assert!(ctx.input.selection_order().is_empty());
            assert_eq!(ctx.bus.messages.messages().len(), 1);
            assert_eq!(
                ctx.bus.messages.messages()[0].text,
                "MSG:PostTerminatingCommand"
            );
            assert_eq!(ctx.input.planning().highlighted_node(), None);
            let hit = |ctx: &super::SelectionCtx<'_>| {
                let sim = &ctx.bus.sim_runtime.runtime().unwrap().simulation;
                ctx.input.planning().hover_hit(sim, None, point)
            };
            // Planning_Update tests hover before applying the forced deselection.
            assert_eq!(hit(ctx), None);
            planning_mode::frame_pass(ctx, &strings, &mut Default::default(), Some(point));
            assert_eq!(hit(ctx), Some(graph.nodes[0].id));
            super::handle_control_group_command(
                ctx,
                &mut crate::ui::sidebar::gadget_flash::SidebarGadgetState::new(),
                &mut Default::default(),
                &mut Default::default(),
                0,
                super::GroupPress::Key,
            );
            planning_mode::frame_pass(ctx, &strings, &mut Default::default(), Some(point));
            assert_eq!(ctx.bus.messages.messages().len(), 1);
        });
        assert_eq!(input.selection_order(), [engineer]);
        let sim = &mut rt.simulation;
        assert_eq!(
            input.planning().hover_hit(sim, Some(engineer), point),
            Some(graph.nodes[0].id)
        );
        let close = sim
            .encode_plan_connect_record_at_screen(owner, engineer, point)
            .unwrap();
        let command = sim.decode_native_command_record(&close, 0).unwrap();
        assert!(sim.apply_command("Americans", &command.payload, Some(rules)));
        assert_eq!(sim.planning_paths(owner)[0].loop_start, Some(0));
    });
}

fn team_key_after_band(
    mut scene: Simulation,
    rules: &RuleSet,
    member: u64,
    band: &[u64],
    predicted: &[u64],
    action: super::GroupPressAction,
) -> (SimRuntime, MatchInputState) {
    super::schedule_control_group_assignment(&mut scene, "Americans", 1, vec![member]).unwrap();
    let assigned = scene.take_due_commands();
    assert_eq!(assigned.len(), 1);
    assert!(scene.apply_command("Americans", &assigned[0].payload, Some(rules)));
    let first = band_selection(&scene, rules, band);
    let (mut rt, mut input) = queue_with(scene, rules, true, |ctx| {
        assert!(super::apply_selection_mutation(
            ctx,
            &mut Default::default(),
            first,
            super::SelectionVoicePolicy::Suppressed,
        ));
        assert_eq!(ctx.input.selection_order(), predicted);
        let mut gadgets = crate::ui::sidebar::gadget_flash::SidebarGadgetState::new();
        super::handle_control_group_command(
            ctx,
            &mut gadgets,
            &mut Default::default(),
            &mut Default::default(),
            1,
            super::GroupPress::Fixed(action),
        );
    });
    if action == super::GroupPressAction::Center {
        rt.simulation = restore_pending_selection(&rt.simulation, rules);
    }
    run_selection_frame(&mut rt, &mut input, 2);
    (rt, input)
}

#[test]
fn team_keys_revisit_a_predicted_member_after_a_queued_transfer() {
    crate::test_fixture::on_game_stack(|| {
        use super::GroupPressAction;
        let rules = tank_and_gi_rules();
        for transfer in [true, false] {
            let (scene, a, b) = shared_tanks(&rules, transfer);
            for action in [GroupPressAction::AddToSelection, GroupPressAction::Center] {
                let (rt, input) =
                    team_key_after_band(scene.clone(), &rules, b, &[a], &[b, a], action);
                assert_eq!(
                    selection_flags(&rt.simulation),
                    [true, true, false],
                    "{action:?}"
                );
                let expected = if transfer { vec![b] } else { vec![b, a] };
                assert_eq!(input.selection_order(), expected, "{action:?}");
            }
        }
    });
}

#[test]
fn centering_a_team_uses_the_surviving_leader_after_a_queued_transfer() {
    crate::test_fixture::on_game_stack(|| {
        use super::GroupPressAction::{AddToSelection, Center};
        let rules = tank_and_gi_rules();
        for transfer in [false, true] {
            let (mut scene, a, b) = shared_tanks(&rules, transfer);
            let c = scene
                .spawn_object("MTNK", "Americans", 19, 14, 64, &rules)
                .unwrap();
            crate::sim::arena_fixture::discover(&mut scene, c);
            let press = |scene, member, action| {
                team_key_after_band(scene, &rules, member, &[c, a], &[b, a, c], action)
            };
            for action in [AddToSelection, Center] {
                let (rt, input) = press(scene.clone(), b, action);
                let expected = match (transfer, action) {
                    (false, _) => vec![b, a, c],
                    (true, Center) => vec![b],
                    (true, _) => vec![b, c],
                };
                assert_eq!(input.selection_order(), expected, "{action:?}");
                assert_eq!(selection_flags(&rt.simulation), [true, true, false]);
            }
            if transfer {
                // C now leads its own team. Selecting it again would fire
                // its tag twice and clear the shared flag set by A.
                install_pair_tags(&mut scene, &rules, a, c, 33, true);
                let (rt, input) = press(scene, c, Center);
                assert_eq!(input.selection_order(), [c]);
                assert_eq!(selection_flags(&rt.simulation), [true, true, true]);
            }
        }
    });
}

#[test]
fn centering_a_team_follows_the_live_order_when_two_members_survive() {
    crate::test_fixture::on_game_stack(|| {
        use super::GroupPressAction::Center;
        let rules = tank_and_gi_rules();
        let (mut scene, a, b) = shared_tanks(&rules, true);
        let c = scene
            .spawn_object("MTNK", "Americans", 19, 14, 64, &rules)
            .unwrap();
        crate::sim::arena_fixture::discover(&mut scene, c);
        // B was predicted as A's partner before C. It actually joins
        // through the last box contact, giving it priority over C.
        for (member, expected) in [(b, vec![b, c]), (c, vec![c])] {
            let (_, input) = team_key_after_band(
                scene.clone(),
                &rules,
                member,
                &[a, c, b],
                &[c, b, a],
                Center,
            );
            assert_eq!(input.selection_order(), expected, "team member {member}");
        }

        // These infantry join at the back. Once A and its predicted
        // partner are gone, the first infantry contact leads.
        let [last, first] = [20, 21].map(|x| {
            let id = scene
                .spawn_object("E1", "Americans", x, 14, 0, &rules)
                .unwrap();
            crate::sim::arena_fixture::discover(&mut scene, id);
            id
        });
        for (member, expected) in [(first, vec![first, last]), (last, vec![last])] {
            let (_, input) = team_key_after_band(
                scene.clone(),
                &rules,
                member,
                &[first, a, last],
                &[b, a, first, last],
                Center,
            );
            assert_eq!(input.selection_order(), expected, "team member {member}");
        }
    });
}

#[test]
fn team_keys_recheck_control_after_a_planning_partner_changes_house() {
    crate::test_fixture::on_game_stack(|| {
        use super::{
            GroupPress, GroupPressAction, handle_control_group_command,
            schedule_control_group_assignment,
        };
        let rules = tank_and_gi_rules();
        let (mut scene, first, second) = shared_tanks(&rules, false);
        // The lower ID pulls the second tank into the selection. Its tag
        // transfers it before the team walk reaches the second ID.
        install_pair_tags(&mut scene, &rules, second, first, 33, true);
        schedule_control_group_assignment(&mut scene, "Americans", 1, vec![second, first]).unwrap();
        let assigned = scene.take_due_commands();
        assert_eq!(assigned.len(), 1);
        assert!(scene.apply_command("Americans", &assigned[0].payload, Some(&rules)));
        for action in [
            GroupPressAction::Recall,
            GroupPressAction::Center,
            GroupPressAction::AddToSelection,
        ] {
            let (mut rt, mut input) = queue_with(scene.clone(), &rules, true, |ctx| {
                let mut gadgets = crate::ui::sidebar::gadget_flash::SidebarGadgetState::new();
                handle_control_group_command(
                    ctx,
                    &mut gadgets,
                    &mut Default::default(),
                    &mut Default::default(),
                    1,
                    GroupPress::Fixed(action),
                );
            });
            run_selection_frame(&mut rt, &mut input, 1);
            assert_eq!(selection_flags(&rt.simulation), [true, true, true]);
            assert_eq!(input.selection_order(), [first], "{action:?}");
        }
    });
}

#[test]
fn each_type_collects_its_own_members_before_selection() {
    crate::test_fixture::on_game_stack(|| {
        let rules = tank_and_gi_rules();
        for same_type in [true, false] {
            let (mut scene, first, tank) =
                visible_selection_pair(&rules, ScenarioGameMode::Campaign);
            let second = if same_type {
                tank
            } else {
                let gi = scene
                    .spawn_object("E1", "Americans", 20, 14, 0, &rules)
                    .unwrap();
                crate::sim::arena_fixture::discover(&mut scene, gi);
                gi
            };
            let rival = scene.interner().get("Russians").unwrap();
            scene
                .houses_mut_for_test()
                .get_mut(&rival)
                .unwrap()
                .set_country_for_test(Some(rival));
            install_pair_tags(&mut scene, &rules, second, first, 33, true);
            plan_to_shared_node(&mut scene, &rules, &[first, second]);
            let ids = [first, second];
            let mutation = crate::app::input::entity_pick::compute_type_select_box_mutation(
                &scene,
                &ids,
                &ids,
                &[],
                None,
                Some("Americans"),
                -4000.,
                -4000.,
                4000.,
                4000.,
                false,
                Some(&rules),
                Some(scene.interner()),
                false,
            );
            assert_eq!(mutation.select, ids);
            let (mut rt, mut input) = queue_gesture(scene, &rules, mutation, true);
            run_selection_frame(&mut rt, &mut input, 1);
            assert_eq!(rt.simulation.entities().get(second).unwrap().owner(), rival);
            // A same-type list has already admitted both actors when the
            // partner transfers. A later type will find it no longer eligible.
            assert_eq!(
                input.selection_order(),
                [if same_type { second } else { first }]
            );
        }
    });
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
fn f1d_spatial_selection_host() -> (
    crate::app::match_runtime::sim_host::SimHost,
    std::sync::mpsc::Sender<crate::app::match_runtime::spatial_io::Completion>,
    std::sync::mpsc::Receiver<crate::app::match_runtime::spatial_io::Operation>,
) {
    use crate::app::match_runtime::sim_host::SimHost;
    use crate::app::match_runtime::spatial_io::{Completion, Operation, SpatialIo};
    use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
    use crate::sim::house_state::HouseState;
    use std::sync::Arc;
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=AMCV\n[BuildingTypes]\n0=GACNST\n\
         [AMCV]\nStrength=1000\nDeploysInto=GACNST\nSpeed=4\nSight=0\n\
         [GACNST]\nStrength=1000\nUndeploysInto=AMCV\nConstructionYard=yes\n"
    )).unwrap();
    let mut sim = Simulation::new();
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.intern("Americans");
    sim.register_house(HouseState::new(owner, 0, None, true, 0, 10));
    sim.session_mut_for_test().set_game_mode(ScenarioGameMode::from_legacy_nonzero(true));
    sim.session_mut_for_test().set_current_house_for_test(Some(owner));
    let mut runtime = SimRuntime::from_simulation(sim);
    runtime.resources_mut().rules = rules;

    let (operation_sender, operation_receiver) = std::sync::mpsc::channel();
    let (completion_sender, completion_receiver) = std::sync::mpsc::channel();
    let io = SpatialIo::spawn_for_test(move |operation: Operation| {
        if operation_sender.send(operation).is_err() {
            return Completion::Failed { message: "test operation receiver gone".into(), uncertain_order: false };
        }
        completion_receiver.recv().unwrap_or(Completion::Failed {
            message: "test completion sender gone".into(), uncertain_order: false,
        })
    }, Arc::new(|| {})).unwrap();
    let mut host = SimHost::without_drivers_for_test();
    host.install(Some(runtime));
    host.begin_spatial_preview_for_test(Ok(io)).unwrap();
    (host, completion_sender, operation_receiver)
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
fn f1d_spatial_actor_picture(revision: u64) -> std::sync::Arc<crate::app::match_runtime::spatial_replica::Replica> {
    use crate::app::match_runtime::spatial_replica::{ExpectedWorld, Rect, Replica};
    let expected = ExpectedWorld {
        map_source_sha256: "a".repeat(64), rules_hash: "b".repeat(16), width: 490, height: 490,
    };
    let rect = Rect { x: 265, y: 131, width: 64, height: 64 };
    let value = serde_json::json!({
        "schema": "vera20k.spatial.view.v1",
        "map_source_sha256": expected.map_source_sha256,
        "rules_hash": expected.rules_hash,
        "map_width": 490, "map_height": 490,
        "rect": rect,
        "revision": revision, "baseline": null,
        "tick": revision * 10, "binary_frame": revision * 10,
        "house": {"name": "Americans", "credits": 10000, "spent_credits": 0,
            "power_output": 0, "power_drain": 0},
        "factories": [], "build_options": [],
        "actors": {"upsert": [{
            "id": "42", "owner_key": "Americans", "owner": "Americans", "owned": true,
            "type_name": "AMCV", "category": "Unit", "x": 294, "y": 162,
            "world": [75392, 41600, 104], "level": 1, "facing": 0, "health": 1000
        }], "remove": []},
        "cells": {"upsert": [], "remove": []}
    });
    let mut replica = Replica::default();
    replica.apply(&expected, rect, serde_json::from_value(value).unwrap()).unwrap();
    std::sync::Arc::new(replica)
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
fn accept_f1d_spatial_actor_view(
    host: &mut crate::app::match_runtime::sim_host::SimHost,
    completions: &std::sync::mpsc::Sender<crate::app::match_runtime::spatial_io::Completion>,
    operations: &std::sync::mpsc::Receiver<crate::app::match_runtime::spatial_io::Operation>,
) -> crate::app::match_runtime::spatial_replica::Rect {
    use crate::app::match_runtime::spatial_io::{Completion, Operation};
    use crate::app::match_runtime::spatial_replica::Rect;
    use std::time::Duration;
    let rect = Rect { x: 265, y: 131, width: 64, height: 64 };
    assert_eq!(host.service_spatial_preview(rect), Ok(false));
    let Operation::View(requested) = operations.recv_timeout(Duration::from_secs(5)).unwrap() else {
        panic!("the first operation must be a view request");
    };
    assert_eq!(requested, rect);
    host.pause_spatial_preview_polling_for_test();
    completions.send(Completion::View(f1d_spatial_actor_picture(1))).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        if host.service_spatial_preview(rect).unwrap() { break; }
        assert!(std::time::Instant::now() < deadline, "verified view was not published");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(host.runtime().unwrap().simulation.entities().get(42).is_some());
    rect
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
#[test]
fn spatial_selection_mutation_is_presentation_only() {
    use crate::app::input::commands::CommandBus;
    use crate::app::input::dispatch::{SelectionCtx, SelectionVoicePolicy, apply_selection_mutation};
    use crate::app::input::messages::MessageEnv;
    use crate::app::presentation::sidebar_surface::MessageLaneView;
    use crate::app::shell_rules::{RulesSource, ShellRules};
    use crate::app::ui_sound::UiSounds;
    use crate::sim::command::SelectionKind;
    use std::sync::mpsc::TryRecvError;
    let (mut host, completions, operations) = f1d_spatial_selection_host();
    let _rect = accept_f1d_spatial_actor_view(&mut host, &completions, &operations);
    let mut input = MatchInputState::new(Default::default());
    let mut match_audio = Default::default();
    let mut beacons = Default::default();
    let mut sounds: UiSounds = Default::default();
    let mut ctx = SelectionCtx {
        input: &mut input,
        bus: CommandBus {
            sim_runtime: &mut host,
            match_diagnostics: &Default::default(),
            live_network: None,
            messages: &mut Default::default(),
            message_env: MessageEnv {
                bit_font: &crate::render::bit_font::tests::make_test_font(&[], 4),
                rules_source: RulesSource::MatchThenShell,
                shell_rules: &ShellRules::new(None),
                house_colors: &Default::default(),
                now_ms: 0,
                replay_playback: false,
                lane: MessageLaneView { x: 0, y: 0, width: 640, typing: false },
                detailed_eva_text: false,
                campaign_faction_colors: false,
            },
        },
        match_audio: &mut match_audio,
        beacons: &mut beacons,
        show_flash_on_selecting: false,
    };
    assert!(apply_selection_mutation(
        &mut ctx, &mut sounds,
        SelectionMutation { clear: true, deselect: Vec::new(), select: vec![42], kind: SelectionKind::Direct },
        SelectionVoicePolicy::Suppressed,
    ));
    drop(ctx);
    assert_eq!(input.selection_order(), &[42]);
    assert!(!input.selection_order_pending());
    assert!(host.runtime().unwrap().simulation.entities().is_selected(42));
    assert_eq!(host.committed_tick(), 0);
    assert!(host.last_spatial_order().is_none());
    assert!(matches!(operations.try_recv(), Err(TryRecvError::Empty)));
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
#[test]
fn spatial_command_bus_schedule_routes_deploy_remotely() {
    use crate::app::input::commands::CommandBus;
    use crate::app::input::messages::MessageEnv;
    use crate::app::match_runtime::spatial_io::Operation;
    use crate::app::presentation::sidebar_surface::MessageLaneView;
    use crate::app::shell_rules::{RulesSource, ShellRules};
    use crate::app::ui_sound::UiSounds;
    use std::time::Duration;
    let (mut host, completions, operations) = f1d_spatial_selection_host();
    let _rect = accept_f1d_spatial_actor_view(&mut host, &completions, &operations);
    let mut sounds: UiSounds = Default::default();
    let mut bus = CommandBus {
        sim_runtime: &mut host,
        match_diagnostics: &Default::default(),
        live_network: None,
        messages: &mut Default::default(),
        message_env: MessageEnv {
            bit_font: &crate::render::bit_font::tests::make_test_font(&[], 4),
            rules_source: RulesSource::MatchThenShell,
            shell_rules: &ShellRules::new(None),
            house_colors: &Default::default(),
            now_ms: 0,
            replay_playback: false,
            lane: MessageLaneView { x: 0, y: 0, width: 640, typing: false },
            detailed_eva_text: false,
            campaign_faction_colors: false,
        },
    };
    bus.schedule(&mut sounds, "Americans", Command::DeployMcv { entity_id: 42 });
    drop(bus);
    let Operation::Order(order) = operations.recv_timeout(Duration::from_secs(5)).unwrap() else {
        panic!("CommandBus.schedule must send a remote Deploy order");
    };
    assert_eq!(serde_json::to_value(order).unwrap(), serde_json::json!({"action": "deploy", "unit": "42"}));
    assert_eq!(host.last_spatial_order().unwrap().client_order_id, 1);
    assert_eq!(host.last_spatial_order().unwrap().state, crate::app::match_runtime::sim_host::SpatialOrderState::Submitted);
    assert_eq!(host.committed_tick(), 0);
}
