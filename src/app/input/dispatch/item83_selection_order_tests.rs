//! Tests for the selection ledger, selection mutations and their voice and
//! action-line policies.

use super::{
    ORDINARY_SELECTION_ACTION_LINE_POLICY, TYPE_SELECT_TAP_ACTION_LINE_POLICY,
    apply_selection_action_line_policy_at_frame, insert_selected_id_by_role,
    selected_stable_ids_in_order, selection_voice_recipients,
};
use crate::app::match_runtime::tactical_queries::TargetLineState;
use crate::map::entities::EntityCategory;
use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::Health;
use crate::sim::game_entity::GameEntity;
use crate::sim::world::Simulation;
use std::collections::VecDeque;

#[test]
fn item83_only_actors_with_selection_priority_prepend() {
    let mut order = VecDeque::from([10]);
    insert_selected_id_by_role(&mut order, 20, true);
    insert_selected_id_by_role(&mut order, 30, true);
    insert_selected_id_by_role(&mut order, 40, false);
    assert_eq!(order, [30, 20, 10, 40]);
}

fn mixed_selection_fixture() -> (Simulation, RuleSet) {
    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[VehicleTypes]\n0=ARMED\n1=PLAIN\n[ARMED]\nPrimary=GUN\n[GUN]\nDamage=10\n[PLAIN]\n",
    ));
    // The second actor read sees the gun's damage from the first pass.
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[ARMED]\nStrength=100\n"),
    );
    let rules = RuleSet::from_rules_layers(&layers).unwrap();
    let mut sim = Simulation::new();
    for (id, type_name, selected) in [
        (10, "ARMED", true),
        (20, "PLAIN", true),
        (30, "ARMED", true),
        (40, "ARMED", false),
        (50, "PLAIN", true),
    ] {
        let mut entity = GameEntity::test_default(id, type_name, "Americans", 10, 20);
        entity.set_type_ref_for_test(sim.intern(type_name));
        entity.set_owner_for_test(sim.intern("Americans"));
        sim.entities_mut_for_test().insert(entity);
        sim.entities_mut_for_test()
            .set_selected_for_test(id, selected);
    }
    (sim, rules)
}

#[test]
fn selection_read_keeps_pending_authority_and_native_recovery_order() {
    let (sim, rules) = mixed_selection_fixture();
    let read = |prior: &[u64], pending| {
        selected_stable_ids_in_order(Some(&sim), Some(&rules), prior, pending)
    };
    // Missing armed entries prepend in original scan order; missing plain
    // entries append. Removed IDs disappear, as do committed deselections.
    assert_eq!(read(&[20, 999, 40], false), [30, 10, 20, 50]);
    assert_eq!(read(&[], false), [30, 10, 20, 50]);
    // A complete ledger keeps its existing order regardless of role.
    assert_eq!(read(&[50, 10, 30, 20], false), [50, 10, 30, 20]);
    // Before the command commits, old selected bits cannot revive actors
    // omitted by input, or remove the newly selected actor40.
    assert_eq!(read(&[20, 999, 40], true), [20, 40]);
    assert!(read(&[], true).is_empty());
    assert!(selected_stable_ids_in_order(None, Some(&rules), &[10], false).is_empty());
}

pub(super) fn tank_and_gi_rules() -> RuleSet {
    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[Countries]\n0=Americans\n1=Russians\n[VehicleTypes]\n0=MTNK\n[InfantryTypes]\n0=E1\n\
         [MTNK]\nPrimary=Cannon\nStrength=300\n[E1]\nPrimary=Gun\nStrength=100\n\
         [Cannon]\nDamage=65\n[Gun]\nDamage=15\n",
    ));
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[MTNK]\nCost=700\n"),
    );
    RuleSet::from_rules_layers(&layers).unwrap()
}

#[test]
fn center_team_keeps_an_added_unit_that_lacks_selection_priority() {
    check_tank_and_gi_selection(tank_and_gi_rules());
}

#[test]
#[ignore = "requires retail archives with the Allied 6 campaign map"]
fn centering_the_allied_tank_keeps_the_added_gi_for_the_next_order() {
    use crate::rules::process_owner::NativeScenarioRulesPrefix;
    use crate::rules::retail_ini_fixture::{retail_assets, retail_rules_owner};
    use crate::rules::retail_sources::select_ini;

    let Some((_, assets)) = retail_assets() else {
        return;
    };
    let map = select_ini(&assets, "ALL06UMD.MAP").unwrap();
    let named = assets
        .resolve_ref("ALL06UMD.INI")
        .map(|_| select_ini(&assets, "ALL06UMD.INI").unwrap().ini);
    let (rules, _, _, _) = retail_rules_owner(&assets)
        .load_scenario(
            NativeScenarioRulesPrefix::Campaign(named.as_ref()),
            &map.ini,
        )
        .unwrap()
        .into_parts();
    check_tank_and_gi_selection(rules);
}

fn check_tank_and_gi_selection(rules: RuleSet) {
    use super::{
        GroupPressAction, queue_stop_orders, resolve_selection_mutation,
        schedule_control_group_assignment, team_selection,
    };
    use crate::sim::command::Command;

    let tank_type = rules.object("MTNK").unwrap();
    let gi_type = rules.object("E1").unwrap();
    for object in [tank_type, gi_type] {
        assert!(rules.weapon(object.primary().unwrap()).unwrap().damage > 0);
    }
    assert!(tank_type.select_at_front);
    assert!(!gi_type.select_at_front);

    // Spawn the GI first so rebuilding from selected bits also needs
    // the tank's front insertion.
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 6);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    sim.set_input_delay_ticks(0);
    let owner = sim.interner().get("Americans").unwrap();
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(owner));
    sim.houses_mut_for_test()
        .get_mut(&owner)
        .unwrap()
        .set_player_control_for_test(true);
    let gi = sim
        .spawn_object("E1", "Americans", 10, 10, 0, &rules)
        .unwrap();
    let tank = sim
        .spawn_object("MTNK", "Americans", 14, 10, 0, &rules)
        .unwrap();
    let mut ordered = vec![];
    for id in [tank, gi] {
        crate::sim::arena_fixture::discover(&mut sim, id);
        let (x, y) = crate::render::locomotor_visual::screen_position(
            sim.entities().get(id).unwrap(),
            crate::render::locomotor_visual::HighTerrainLift::Native,
        );
        let mutation = crate::app::input::entity_pick::compute_click_selection_snapshot(
            sim.entities(),
            &[gi, tank],
            &ordered,
            None,
            Some("Americans"),
            x,
            y,
            id == gi,
            Some(&rules),
            Some(sim.interner()),
        )
        .expect("click a unit at its screen position");
        assert_eq!(mutation.clear, id == tank);
        let effects =
            resolve_selection_mutation(&sim, Some(&rules), ordered, None, false, false, &mutation);
        ordered = effects.ordered;
        assert_eq!(effects.successful_adds, [id]);
        assert!(sim.apply_command(
            "Americans",
            &Command::Select {
                entity_ids: ordered.clone(),
                additive: !mutation.clear,
            },
            Some(&rules)
        ));
        if id == tank {
            schedule_control_group_assignment(&mut sim, "Americans", 0, ordered.clone()).unwrap();
            let commands = sim.take_due_commands();
            assert_eq!(commands.len(), 1);
            assert!(sim.apply_command("Americans", &commands[0].payload, Some(&rules)));
        }
    }
    assert_eq!(ordered, [tank, gi]);
    assert_eq!(
        selected_stable_ids_in_order(Some(&sim), Some(&rules), &[], false),
        ordered
    );
    let group = &sim.projected_control_groups()[0];
    assert_eq!(*group, [tank]);
    assert_eq!(
        team_selection(Some(&sim), GroupPressAction::Center, group, &ordered),
        None
    );
    let recall = team_selection(Some(&sim), GroupPressAction::Recall, group, &ordered).unwrap();
    assert!(recall.clear);
    assert_eq!(recall.select, [tank]);

    queue_stop_orders(&mut sim, &rules, ordered);
    // Stop is transferred with the frame's orders after selection commits.
    let commands = sim.take_frame_commands_for_test();
    assert_eq!(commands.len(), 2);
    for (order, entity_id) in commands.iter().zip([tank, gi]) {
        assert_eq!(order.payload, Command::Stop { entity_id });
        assert!(sim.apply_command("Americans", &order.payload, Some(&rules)));
    }
}

#[test]
fn replacing_or_clearing_an_order_invalidates_its_world_stamp() {
    use crate::app::input::state::MatchInputState;
    let (sim, rules) = mixed_selection_fixture();
    let mut input = MatchInputState::new(Default::default());
    let revision = sim.revision();
    let serial = Some(rules.serial());
    super::reconcile_selection_order_for_sim(
        &mut input,
        &sim,
        Some(&rules),
        &[10, 30, 10, 50, 20, 50],
    );
    assert_eq!(input.selection_order(), [10, 30, 20, 50]);
    assert!(input.selection_order_is_current(revision, serial));
    assert!(!input.selection_order_is_current(revision.wrapping_add(1), serial));
    assert!(!input.selection_order_is_current(revision, None));
    input.replace_selection_order(input.selection_order().to_vec(), false);
    assert!(!input.selection_order_is_current(revision, serial));
    input.replace_selection_order(vec![20], true);
    assert!(input.selection_order_pending());
    assert!(!input.selection_order_is_current(revision, serial));
    super::reconcile_selection_order_for_sim(&mut input, &sim, Some(&rules), &[]);
    assert!(input.selection_order_is_current(revision, serial));
    input.clear_selection_order();
    assert!(!input.selection_order_is_current(revision, serial));
}

#[test]
fn item83_type_select_tap_preserves_action_line_timer_while_mouse_selection_starts_it() {
    let mut target_lines = TargetLineState::default();

    apply_selection_action_line_policy_at_frame(
        &mut target_lines,
        10,
        TYPE_SELECT_TAP_ACTION_LINE_POLICY,
    );
    assert!(
        !target_lines.is_selected_action_active(10),
        "a short TypeSelect tap leaves a zero timer untouched"
    );

    apply_selection_action_line_policy_at_frame(
        &mut target_lines,
        10,
        ORDINARY_SELECTION_ACTION_LINE_POLICY,
    );
    assert!(
        target_lines.is_selected_action_active(10),
        "ordinary click/bandbox selection still opens the action-line window"
    );

    apply_selection_action_line_policy_at_frame(
        &mut target_lines,
        20,
        TYPE_SELECT_TAP_ACTION_LINE_POLICY,
    );
    assert!(
        !target_lines.is_selected_action_active(35),
        "a later TypeSelect tap preserves rather than restarts the existing timer"
    );
}

#[test]
fn a_planning_select_adds_the_tail_node_members_who_speak_with_it() {
    use super::{SelectionMutation, SelectionVoicePolicy, resolve_selection_mutation};
    use crate::sim::command::Command;
    let rules = crate::rules::ruleset::RuleSet::from_ini(
        &crate::rules::ini_parser::IniFile::from_str("[VehicleTypes]\n0=TESTUNIT\n[TESTUNIT]\n"),
    )
    .expect("selection fixture rules");
    let mut sim = Simulation::new();
    let local = sim.intern("Local");
    let kind = sim.intern("TESTUNIT");
    sim.houses_mut_for_test()
        .register(crate::sim::house_state::HouseState::new(
            local, 0, None, true, 0, 10,
        ));
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(local));
    for id in [42, 43, 44] {
        let (entity, mut hot) = GameEntity::new_at_frame_zero_for_test(
            id,
            1,
            1,
            0,
            0,
            local,
            Health::new(100),
            kind,
            EntityCategory::Unit,
            0,
            5,
            false,
        );
        hot.status_mut_for_test()
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(false);
        sim.entities_mut_for_test().insert_pair((entity, hot));
    }
    // Same-frame planned moves to one cell share the tail node.
    for id in [42, 43] {
        let record = sim
            .encode_planning_order_record(
                local,
                &Command::Move {
                    entity_id: id,
                    target_rx: 5,
                    target_ry: 7,
                },
                None,
            )
            .unwrap();
        let command = sim.decode_native_command_record(&record, 0).unwrap();
        assert!(sim.apply_command("Local", &command.payload, Some(&rules)));
    }
    assert_eq!(sim.planning_select_partners(42, true), vec![42, 43]);
    assert!(sim.planning_select_partners(42, false).is_empty());
    let resolve = |current: Vec<u64>, select: Vec<u64>, planning| {
        resolve_selection_mutation(
            &sim,
            Some(&rules),
            current,
            None,
            false,
            planning,
            &SelectionMutation {
                clear: true,
                select,
                ..Default::default()
            },
        )
    };
    let effects = resolve(vec![], vec![42], true);
    assert_eq!(effects.successful_adds, vec![42, 43]);
    assert_eq!(effects.first_select_adds, 2);
    assert_eq!(
        selection_voice_recipients(
            SelectionVoicePolicy::FirstAdded,
            true,
            &effects.successful_adds,
            effects.first_select_adds,
            effects.first_attempt_added,
        ),
        [42, 43]
    );
    // A later band-box pick's expansion runs after the latch clear.
    let effects = resolve(vec![], vec![44, 42], true);
    assert_eq!(effects.successful_adds, vec![44, 42, 43]);
    assert_eq!(effects.first_select_adds, 1);
    assert_eq!(resolve(vec![], vec![42], false).successful_adds, vec![42]);
    // An already-selected pick makes no Select call, so no expansion.
    let effects = resolve_selection_mutation(
        &sim,
        None,
        vec![42],
        None,
        false,
        true,
        &SelectionMutation {
            select: vec![42],
            ..Default::default()
        },
    );
    assert!(effects.successful_adds.is_empty());
}

/// The current human house `Local` with units 42, 43 and 44 and a
/// computer house `Enemy` with units 50 and 51, out of Limbo; the
/// `discovered` enemy units have `+0x41B` set.
pub(super) fn two_house_fixture(discovered: &[u64]) -> (Simulation, RuleSet) {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=TESTUNIT\n[TESTUNIT]\n",
    ))
    .expect("selection fixture rules");
    let mut sim = Simulation::new();
    let local = sim.intern("Local");
    let enemy = sim.intern("Enemy");
    let kind = sim.intern("TESTUNIT");
    for (house, index, human) in [(local, 0, true), (enemy, 1, false)] {
        sim.houses_mut_for_test()
            .register(crate::sim::house_state::HouseState::new(
                house, index, None, human, 0, 10,
            ));
    }
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(local));
    for (id, owner) in [
        (42, local),
        (43, local),
        (44, local),
        (50, enemy),
        (51, enemy),
    ] {
        let (mut entity, mut hot) = GameEntity::new_at_frame_zero_for_test(
            id,
            1,
            1,
            0,
            0,
            owner,
            Health::new(100),
            kind,
            EntityCategory::Unit,
            0,
            5,
            false,
        );
        entity
            .seldom
            .discovery
            .set_discovered_by_current_house_for_test(discovered.contains(&id));
        hot.status_mut_for_test()
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(false);
        sim.entities_mut_for_test().insert_pair((entity, hot));
    }
    (sim, rules)
}

/// Put each actor on the player's node at (5, 7) in turn: the player's
/// by a planned move, another house's by a connect (`0x0063AD50`).
pub(super) fn plan_to_shared_node(sim: &mut Simulation, rules: &RuleSet, actors: &[u64]) {
    use crate::sim::command::Command;
    let local = sim.session().current_house().unwrap();
    let owner = sim.interner().resolve(local).to_owned();
    for &actor in actors {
        let record = if sim.house_is_human_player(sim.entities().get(actor).unwrap().owner()) {
            sim.encode_planning_order_record(
                local,
                &Command::Move {
                    entity_id: actor,
                    target_rx: 5,
                    target_ry: 7,
                },
                None,
            )
        } else {
            sim.encode_plan_connect_record(local, actor, (5, 7))
        }
        .unwrap();
        let command = sim.decode_native_command_record(&record, 0).unwrap();
        assert!(sim.apply_command(&owner, &command.payload, Some(rules)));
    }
}

/// Recall (`0x007311C0`) clears, then Selects each member through
/// vt+0x14C (`0x00731344`). When the first member's tail node ends on
/// another house's discovered object, that partner is left alone in the
/// selection, and the next member's own Select drains it
/// (`0x005F45AF..0x005F45F8`).
#[test]
fn a_later_member_select_drains_another_houses_planning_partner() {
    use super::{SelectionMutation, resolve_selection_mutation};
    let (mut sim, rules) = two_house_fixture(&[50]);
    plan_to_shared_node(&mut sim, &rules, &[42, 50]);
    assert_eq!(sim.planning_select_partners(42, true), [42, 50]);
    let effects = resolve_selection_mutation(
        &sim,
        Some(&rules),
        vec![],
        None,
        false,
        true,
        &SelectionMutation {
            clear: true,
            select: vec![42, 44],
            ..Default::default()
        },
    );
    assert_eq!(effects.ordered, [44]);
    assert_eq!(effects.successful_adds, [42, 50, 44]);
}

#[test]
fn a_shift_band_over_own_units_drains_a_selected_enemy() {
    use super::{SelectionMutation, resolve_selection_mutation};
    let (sim, rules) = two_house_fixture(&[50]);
    let order: Vec<u64> = sim
        .entities()
        .values()
        .map(|entity| entity.stable_id())
        .collect();
    let mutation = crate::app::input::entity_pick::compute_box_selection_snapshot(
        sim.entities(),
        &order,
        &order,
        &[50],
        None,
        Some("Local"),
        -1.0e6,
        -1.0e6,
        1.0e6,
        1.0e6,
        true,
        Some(&rules),
        None,
        Some(sim.interner()),
    )
    .expect("the band caught objects");
    assert_eq!(
        mutation,
        SelectionMutation {
            select: vec![42, 43, 44],
            kind: crate::sim::command::SelectionKind::Band,
            ..Default::default()
        }
    );
    let effects = resolve_selection_mutation(
        &sim,
        Some(&rules),
        vec![50],
        Some(50),
        false,
        false,
        &mutation,
    );
    assert_eq!(effects.ordered, [42, 43, 44]);
    assert_eq!(effects.successful_adds, [42, 43, 44]);
    assert_eq!(effects.follow_target, None);
}

/// A Shift click while the player's units are selected is the toggle
/// arm's Select (`0x004ABDBA`), which clears nothing itself. For an enemy
/// its ObjectClass::Select drains the units (`0x005F45AF..0x005F45F8`);
/// TechnoClass::Select's gate (`0x006FBFA3..0x006FBFC3`) refuses an
/// undiscovered one first, which leaves them selected.
#[test]
fn a_shift_click_on_an_enemy_selects_it_through_select() {
    use super::{SelectionMutation, resolve_selection_mutation};
    let (sim, rules) = two_house_fixture(&[50]);
    for (enemy, ordered) in [(50, vec![50]), (51, vec![42, 43])] {
        let (x, y) = crate::render::locomotor_visual::screen_position(
            sim.entities().get(enemy).unwrap(),
            crate::render::locomotor_visual::HighTerrainLift::Native,
        );
        let mutation = crate::app::input::entity_pick::compute_click_selection_snapshot(
            sim.entities(),
            &[enemy],
            &[42, 43],
            None,
            Some("Local"),
            x,
            y,
            true,
            Some(&rules),
            Some(sim.interner()),
        )
        .expect("the click picked the enemy");
        assert_eq!(
            mutation,
            SelectionMutation {
                select: vec![enemy],
                ..Default::default()
            }
        );
        let effects = resolve_selection_mutation(
            &sim,
            Some(&rules),
            vec![42, 43],
            Some(42),
            false,
            false,
            &mutation,
        );
        assert_eq!(effects.ordered, ordered, "enemy {enemy}");
        assert_eq!(effects.follow_target, (enemy == 51).then_some(42));
    }
}

#[test]
fn accepted_planning_connections_change_the_next_stop_order() {
    use super::queue_stop_orders;
    use crate::app::input::state::MatchInputState;
    use crate::sim::command::Command;
    let mut cases = Vec::new();
    for (close, join) in [(true, false), (false, true), (true, true)] {
        let (mut sim, rules) = two_house_fixture(&[]);
        let local = sim.session().current_house().unwrap();
        // Member order differs from stable ID order. A scan of selection
        // bits alone would send Stop to 42 before 44 after the open join.
        plan_to_shared_node(&mut sim, &rules, &[44, 42]);
        for target_rx in [9, 13] {
            let record = sim
                .encode_planning_order_record(
                    local,
                    &Command::Move {
                        entity_id: 44,
                        target_rx,
                        target_ry: 7,
                    },
                    None,
                )
                .unwrap();
            let command = sim.decode_native_command_record(&record, 0).unwrap();
            assert!(sim.apply_command("Local", &command.payload, Some(&rules)));
        }
        let coord = sim.planning_draw_graph(local, None, None).nodes[0].coord;
        let (x, y) = crate::util::lepton::absolute_leptons_to_screen(coord.x, coord.y, coord.z);
        let point = [x as i32, y as i32];
        let connect = |sim: &mut Simulation, actor| {
            assert!(sim.planning_hover_node(local, &[actor], point).is_some());
            let record = sim
                .encode_plan_connect_record_at_screen(local, actor, point)
                .unwrap();
            let command = sim.decode_native_command_record(&record, 0).unwrap();
            assert!(sim.apply_command("Local", &command.payload, Some(&rules)));
        };
        if close {
            sim.entities_mut_for_test().set_selected_for_test(44, true);
            sim.entities_mut_for_test().set_selected_for_test(42, true);
            // Each member has its own path. A join copies the first member.
            connect(&mut sim, 44);
            connect(&mut sim, 42);
        }
        if join {
            sim.entities_mut_for_test().set_selected_for_test(43, true);
            connect(&mut sim, 43);
        }
        let prior = if join { vec![43] } else { vec![44, 42] };
        let mut input = MatchInputState::new(Default::default());
        input.replace_selection_order(prior, false);
        let selects = super::frame_selects(&sim.take_lifecycle_outputs_for_test());
        super::reconcile_selection_order_for_sim(&mut input, &sim, Some(&rules), &selects);
        let selected = input.selection_order().to_vec();
        queue_stop_orders(&mut sim, &rules, selected.clone());
        let sent: Vec<_> = sim
            .take_frame_commands_for_test()
            .into_iter()
            .map(|order| order.payload)
            .collect();
        cases.push((selected, sent));
    }
    assert_eq!(
        cases,
        [
            (vec![], vec![]),
            (
                vec![43, 44, 42],
                vec![
                    Command::Stop { entity_id: 43 },
                    Command::Stop { entity_id: 44 },
                    Command::Stop { entity_id: 42 }
                ]
            ),
            (vec![], vec![])
        ]
    );
}
