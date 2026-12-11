//! Team-script tests moved from `sim/trigger_runtime_movement_event_tests.rs`.

use crate::rules::ruleset::RuleSet;
use crate::sim::intern::InternedId;
use crate::sim::team_script_vm::passes::SimTeamMembership;
use crate::sim::team_script_vm::passes::TeamRosterVm;
use crate::sim::team_script_vm::{
    TeamScriptAction, TeamScriptDefinition, TeamScriptMember, TeamTaskForceDefinition,
    TeamTaskForceEntry, TeamTypeDefinition,
};
use crate::sim::trigger_runtime::ingress_fixture::{
    event_ingress_fixture, install_event_ingress_map, spawn_event_ingress_unit,
};
use crate::sim::world::FrameEffects;
use crate::sim::world::Simulation;

fn rng(sim: &Simulation) -> [String; 3] {
    [
        sim.main_rng().native_state_hex(),
        sim.scenario_rng().native_state_hex(),
        sim.mapgen_rng().native_state_hex(),
    ]
}

fn tag(sim: &mut Simulation, name: &str) -> (usize, usize) {
    let typ = sim
        .trigger_runtime_mut_for_test()
        .tag_type_for_test(name)
        .unwrap();
    let tag = sim.shared_trigger_tag_for_test(typ);
    (
        tag,
        sim.trigger_runtime().tag(tag).unwrap().triggers_for_test()[0],
    )
}

fn install(sim: &mut Simulation, rules: &RuleSet, event: &str) -> (usize, usize) {
    // These native predicate controls supply existing TeamTypes before
    // TEvent::Read71F595 binds them; that reader must not construct them.
    install_event_ingress_map(
        sim,
        rules,
        &format!(
            "[TeamTypes]\n0=MATCH\n1=OTHER\n[MATCH]\nName=MATCH\n[OTHER]\nName=OTHER\n\
             [Triggers]\nMOVE=Country0,<none>,Move,0,1,1,1,0\n[Tags]\nMOVETAG=0,Move,MOVE\n[Events]\nMOVE=1,{event}\n[Actions]\nMOVE=1,28,0,7,0,0,0,0,A\n"
        ),
    );
    tag(sim, "MOVETAG")
}

fn team(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    name: Option<&str>,
    head: bool,
    leaving: bool,
) -> u64 {
    let cell = (
        15 + sim.team_script_vm().vm().teams_in_order().count() as u16,
        15,
    );
    let actor = spawn_event_ingress_unit(sim, rules, owner, cell);
    let member_type =
        crate::sim::team_script_vm::member_type_identity(sim.entities().get(actor).unwrap());
    let script = sim.interner_mut_for_test().intern("CONTROL_SCRIPT");
    sim.team_script_vm_mut()
        .vm_mut()
        .register_script(TeamScriptDefinition {
            id: script,
            source: crate::rules::team_ai_ini::TeamAiDefinitionSource::FixedAimd,
            actions: vec![TeamScriptAction {
                action_id: 5,
                argument: 999,
            }],
        });
    let id = if let Some(name) = name {
        let typ = sim.interner_mut_for_test().intern(name);
        let task = sim.interner_mut_for_test().intern("CONTROL_TASK_FORCE");
        sim.team_script_vm_mut()
            .vm_mut()
            .register_task_force(TeamTaskForceDefinition {
                id: task,
                source: crate::rules::team_ai_ini::TeamAiDefinitionSource::FixedAimd,
                group: -1,
                entries: vec![TeamTaskForceEntry {
                    member_type,
                    count: 1,
                }],
            });
        sim.team_script_vm_mut()
            .vm_mut()
            .register_team_type(TeamTypeDefinition {
                id: typ,
                script_id: script,
                task_force_id: task,
                priority: 0,
                is_base_defense: false,
                suicide: false,
                aggressive: false,
                combined_movement_zone: crate::rules::locomotor_type::MovementZone::Normal,
                base_zone_relation_enforced: true,
                transport_crossing_required: false,
            });
        sim.team_script_vm_mut().vm_mut().create_team_from_type(
            owner,
            typ,
            &[TeamScriptMember {
                entity_id: actor,
                member_type,
            }],
            0,
        )
    } else {
        sim.team_script_vm_mut()
            .vm_mut()
            .create_team(owner, script, vec![actor], 0)
    };
    if leaving {
        sim.team_script_vm_mut().mark_member_team_leaving_map(actor);
    }
    if !head {
        sim.team_remove_member_for_test(id, actor, true, rules);
    }
    id
}

#[test]
fn twelve_original_team_predicates_keep_type_head_leaving_house_and_persistence_semantics() {
    // Tuple: prior Teams(type,head,leaving), retained Event type, House,
    // raised kind, bypass, initial persistence, original result/persistence.
    let cases: &[(
        &[(Option<&str>, bool, bool)],
        Option<&str>,
        bool,
        i32,
        bool,
        bool,
        bool,
        bool,
    )] = &[
        (&[], Some("MATCH"), true, 23, false, false, false, false),
        (
            &[(Some("MATCH"), false, true)],
            Some("MATCH"),
            true,
            23,
            false,
            false,
            true,
            true,
        ),
        (
            &[(Some("MATCH"), true, true)],
            Some("MATCH"),
            true,
            23,
            false,
            false,
            false,
            false,
        ),
        (
            &[(Some("MATCH"), false, false)],
            Some("MATCH"),
            true,
            23,
            false,
            false,
            false,
            false,
        ),
        (
            &[(Some("OTHER"), false, true)],
            Some("MATCH"),
            true,
            23,
            false,
            false,
            false,
            false,
        ),
        (
            &[(Some("OTHER"), false, true), (Some("MATCH"), false, true)],
            Some("MATCH"),
            true,
            23,
            false,
            false,
            true,
            true,
        ),
        (
            &[(None, false, true)],
            None,
            true,
            23,
            false,
            false,
            true,
            true,
        ),
        (&[], Some("MATCH"), false, 23, false, false, true, false),
        (
            &[(Some("MATCH"), false, true)],
            Some("MATCH"),
            false,
            23,
            false,
            false,
            true,
            false,
        ),
        (
            &[(Some("MATCH"), false, true)],
            Some("MATCH"),
            true,
            8,
            false,
            false,
            false,
            false,
        ),
        (
            &[(Some("MATCH"), false, true)],
            Some("MATCH"),
            true,
            23,
            true,
            false,
            false,
            false,
        ),
        (&[], Some("MATCH"), true, 23, false, true, false, true),
    ];
    for &(teams, wanted, house, raised, bypass, mut persistence, result, after) in cases {
        let (mut sim, rules, _, houses) = event_ingress_fixture();
        crate::sim::team_script_vm::attach(&mut sim);
        let raw = wanted.map_or_else(|| "23,0,999".to_owned(), |name| format!("23,1,{name}"));
        let (_, live) = install(&mut sim, &rules, &raw);
        for &(name, head, leaving) in teams {
            team(&mut sim, &rules, houses[0], name, head, leaving);
        }
        let typ = sim
            .trigger_runtime()
            .trigger(live)
            .unwrap()
            .type_index_for_test();
        sim.trigger_runtime_mut_for_test()
            .set_event_retained_house_for_test(typ, 0, Some(houses[2]));
        let before = rng(&sim);
        let timer = sim
            .trigger_runtime()
            .trigger(live)
            .unwrap()
            .timer_for_test();
        let mut call = |sim: &mut Simulation| {
            sim.trigger_event_occurred_for_test(
                0,
                raised,
                house.then_some(houses[0]),
                &mut persistence,
                &rules,
                live,
            )
        };
        let actual = if bypass {
            sim.with_buildup_bypass(call)
        } else {
            call(&mut sim)
        };
        assert_eq!(actual, result, "{teams:?} house{house} kind{raised}");
        assert_eq!(persistence, after);
        assert_eq!(
            sim.trigger_runtime()
                .trigger(live)
                .unwrap()
                .timer_for_test(),
            timer
        );
        assert_eq!(
            sim.trigger_runtime().trigger_types_for_test()[typ].events_for_test()[0]
                .retained_house_for_test(),
            Some(houses[2])
        );
        assert_eq!(rng(&sim), before);
    }
}

#[test]
fn empty_leaving_team_recalc_raises_before_destruction_and_cleans_one_shot_tags() {
    let (mut sim, rules, registry, houses) = event_ingress_fixture();
    crate::sim::team_script_vm::attach(&mut sim);
    let (tag, _) = install(&mut sim, &rules, "23,1,MATCH");
    let id = team(&mut sim, &rules, houses[0], Some("MATCH"), false, true);
    assert!(sim.team_script_vm().vm().team(id).is_some());
    let before = rng(&sim);
    sim.run_team_ai_pass(&rules, Some(&registry), &mut FrameEffects::default());
    assert!(sim.team_script_vm().vm().team(id).is_none());
    sim.flush_pending_delete();
    assert!(sim.trigger_runtime().tag(tag).is_none());
    assert!(sim.trigger_runtime().global_variable_is_set(7));
    assert_eq!(rng(&sim), before);
}
