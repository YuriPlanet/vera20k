//! Team-script tests moved from `sim/trigger_runtime_talk_tests.rs`.

use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
use crate::sim::team_script_vm::passes::TeamRosterVm;
use crate::sim::trigger_runtime::*;
use crate::sim::world::FrameEffects;
use crate::sim::world::Simulation;

fn dispatch(
    sim: &mut Simulation,
    rules: &RuleSet,
    reference: Option<DefinitionReference>,
    value: i32,
) -> (bool, Vec<TriggerEffect>) {
    let operand = match reference {
        Some(DefinitionReference::Team(i)) => i as i32,
        None => -1,
        _ => unreachable!(),
    };
    let ini = IniFile::from_str(&format!(
        "[Actions]\nSPEECH=1,105,5,{operand},0,0,0,0,{value}\n"
    ));
    let entry = crate::map::actions::parse_actions(&ini)
        .remove("SPEECH")
        .unwrap()
        .entries()[0]
        .clone();
    let action = sim
        .trigger_runtime_mut_for_test()
        .resolve_action_for_test(entry);
    assert_eq!(action.reference_for_test(), reference);
    assert_eq!(action.value_for_test(), Some(value));
    let mut effects = Vec::new();
    let result = sim.apply_trigger_type_action_for_test(
        &action,
        0,
        None,
        &mut effects,
        rules,
        None,
        &mut FrameEffects::default(),
    );
    // The production frame output is the authoritative receipt queue. What
    // the action's sight walk left for the world (a discovery's Tag) runs
    // after it, as at the trigger step's end.
    sim.publish_trigger_effects(effects);
    sim.apply_world_follow_ups(rules, &mut FrameEffects::default());
    (result, sim.drain_trigger_effects())
}

#[test]
fn talk_dispatch_uses_first_team_head_and_current_player_reveal_without_rng() {
    let (mut sim, rules, _, houses) =
        crate::sim::trigger_runtime::ingress_fixture::event_ingress_fixture_with_rules("");
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(33, 33);
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(houses[0]));
    let first = crate::sim::trigger_runtime::ingress_fixture::spawn_event_ingress_unit(
        &mut sim,
        &rules,
        houses[1],
        (15, 15),
    );
    let second = crate::sim::trigger_runtime::ingress_fixture::spawn_event_ingress_unit(
        &mut sim,
        &rules,
        houses[1],
        (16, 15),
    );
    let third = crate::sim::trigger_runtime::ingress_fixture::spawn_event_ingress_unit(
        &mut sim,
        &rules,
        houses[2],
        (17, 15),
    );
    let team =
        crate::sim::team_script_vm::join_team_for_test(&mut sim, &[first, second], false, false);
    crate::sim::team_script_vm::join_team_for_test(&mut sim, &[third], false, false);
    assert_eq!(
        sim.team_script_vm()
            .vm()
            .team(team)
            .unwrap()
            .members()
            .next(),
        Some(first)
    );
    sim.entities_mut_for_test()
        .get_mut(first)
        .unwrap()
        .health
        .set_for_test(0);
    let defs = sim.trigger_runtime_mut_for_test();
    defs.clear_definitions_for_test();
    defs.trigger_type_for_test("TALK").unwrap();
    let index = defs.team_type_for_test("TEST_TEAM").unwrap();
    let missing = defs.team_type_for_test("MISSING").unwrap();
    sim.interner_mut_for_test().intern("MISSING");
    let streams = (
        sim.scenario_rng().native_state_hex(),
        sim.main_rng().native_state_hex(),
        sim.mapgen_rng().native_state_hex(),
    );
    let (ok, effects) = dispatch(&mut sim, &rules, Some(DefinitionReference::Team(index)), 2);
    assert!(ok);
    assert_eq!(
        effects,
        vec![TriggerEffect::TalkBubble {
            actor: Some(first),
            value: 2,
            duration: 300
        }]
    );
    assert!(sim.fog().is_cell_revealed(houses[0], 15, 15));
    // Missing live Team is false and leaves the app's previous cue untouched.
    assert_eq!(
        dispatch(
            &mut sim,
            &rules,
            Some(DefinitionReference::Team(missing)),
            9
        ),
        (false, vec![])
    );
    let (_, negative) = dispatch(&mut sim, &rules, Some(DefinitionReference::Team(index)), -2);
    assert_eq!(
        negative,
        vec![TriggerEffect::TalkBubble {
            actor: Some(first),
            value: -2,
            duration: 300
        }]
    );
    assert_eq!(
        dispatch(&mut sim, &rules, None, 9),
        (
            true,
            vec![TriggerEffect::TalkBubble {
                actor: None,
                value: 0,
                duration: 0
            }]
        )
    );
    assert_eq!(
        dispatch(&mut sim, &rules, Some(DefinitionReference::Team(index)), 0),
        (
            true,
            vec![TriggerEffect::TalkBubble {
                actor: None,
                value: 0,
                duration: 0
            }]
        )
    );
    assert_eq!(
        (
            sim.scenario_rng().native_state_hex(),
            sim.main_rng().native_state_hex(),
            sim.mapgen_rng().native_state_hex()
        ),
        streams
    );
}

#[test]
fn talk_reveal_passes_native_s28_height_gate_to_the_shared_visibility_owner() {
    // Original70F15B S28=1,56772E..5677AF. Existing reveal_area_row
    //executed full5673A0 for center15,15/size16,16/radius2/z0/S28=1/S32=1
    //and obstruction17,17=4: target16,15 is omitted only with Rules17EE=1.
    //This pins the native mirror/+2 sample, not a fitted height fixture.
    for (by_height, expected) in [(true, false), (false, true)] {
        let (mut sim, rules, _, houses) =
            crate::sim::trigger_runtime::ingress_fixture::event_ingress_fixture_with_rules(
                &format!(
                    "[General]\nRevealByHeight={}\n",
                    if by_height { "yes" } else { "no" }
                ),
            );
        *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(33, 33);
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(houses[0]));
        let actor = crate::sim::trigger_runtime::ingress_fixture::spawn_event_ingress_unit(
            &mut sim,
            &rules,
            houses[1],
            (15, 15),
        );
        assert_eq!(
            crate::sim::movement::ground_pose::object_get_coords(
                sim.entities().get(actor).unwrap(),
                sim.entities().on_bridge(actor),
                sim.resolved_terrain()
            )
            .z,
            0
        );
        let terrain = sim.resolved_terrain_mut_for_test().as_mut().unwrap();
        let raised = terrain.native_cell_identity((17, 17));
        terrain.write_native_cell_level(raised, 4);
        // SightHeights reads the navigation owner's derived level plane.
        // Publish the declared terrain input through that existing owner.
        assert!(sim.rebuild_dynamic_navigation(&rules));
        crate::sim::team_script_vm::join_team_for_test(&mut sim, &[actor], false, false);
        let defs = sim.trigger_runtime_mut_for_test();
        defs.clear_definitions_for_test();
        defs.trigger_type_for_test("SPEECH").unwrap();
        let ty = defs.team_type_for_test("TEST_TEAM").unwrap();
        assert!(!sim.fog().is_cell_revealed(houses[0], 16, 15));
        assert!(dispatch(&mut sim, &rules, Some(DefinitionReference::Team(ty)), 1).0);
        assert_eq!(
            sim.fog().is_cell_revealed(houses[0], 16, 15),
            expected,
            "RevealByHeight={by_height}"
        );
    }
}

#[test]
fn nested_discovery_speech_overrides_outer_request_in_native_write_order() {
    let (mut sim, rules, _, houses) =
        crate::sim::trigger_runtime::ingress_fixture::event_ingress_fixture_with_rules("");
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(33, 33);
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(houses[0]));
    let actor = crate::sim::trigger_runtime::ingress_fixture::spawn_event_ingress_unit(
        &mut sim,
        &rules,
        houses[1],
        (15, 15),
    );
    crate::sim::team_script_vm::join_team_for_test(&mut sim, &[actor], false, false);
    crate::sim::trigger_runtime::ingress_fixture::install_event_ingress_map(
        &mut sim,
        &rules,
        "[Triggers]\nINNER=Country7,<none>,Discovered speech,0,1,1,1,0\n\
         [Tags]\nTAG=0,Discovered speech,INNER\n\
         [Events]\nINNER=1,4,0,0\n\
         [Actions]\nINNER=1,105,5,TEST_TEAM,0,0,0,0,2\n",
    );
    sim.attach_object_trigger_tag_for_test(actor, Some("TAG"));
    let ty = sim
        .trigger_runtime()
        .team_types_for_test()
        .iter()
        .position(|id| id == "TEST_TEAM")
        .unwrap();
    let (ok, effects) = dispatch(&mut sim, &rules, Some(DefinitionReference::Team(ty)), 1);
    assert!(ok);
    let values = effects
        .iter()
        .filter_map(|effect| match effect {
            TriggerEffect::TalkBubble { value, .. } => Some(*value),
            _ => None,
        })
        .collect::<Vec<_>>();
    //70F134/13A precedes70F189; Map->6F4A03..4A18 raises Event4, which
    //runs after the outer action here (sim-scale deviation: inside it in
    //gamemd). The inner assignment still lands after the outer one.
    assert_eq!(values, [1, 2]);
}
