//! Which of its house's objects `Recruit` weighs in VERA (a cost; the search
//! itself replays the original in `recruit_oracle_tests`).

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::rules::object_type::ObjectCategory;
use crate::rules::rule_policy::RulePolicy;
use crate::rules::ruleset::RuleSet;
use crate::rules::team_ai_ini::TeamAiIniRegistry;
use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
use crate::sim::team_script_vm::passes::SimTeamAi;
use crate::sim::team_script_vm::passes::SimTeamMembership;
use crate::sim::team_script_vm::passes::TeamRosterVm;
use crate::sim::world::{FrameEffects, Simulation};

/// A forming team of `Russians` whose TaskForce asks for `entries` (type,
/// count), beside sixty `E2` of the house, two `E1` and two `E3`:
/// `(sim, rules, team, the E1s, the E3s)`, the far one of each first.
fn forming_team(entries: &[(&str, i32)]) -> (Simulation, RuleSet, u64, [u64; 2], [u64; 2]) {
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[InfantryTypes]\n0=E1\n1=E2\n2=E3\n[E1]\nStrength=100\nSpeed=4\n\
         [E2]\nStrength=100\nSpeed=4\n[E3]\nStrength=100\nSpeed=4\n",
    ))
    .unwrap();
    let mut sim = rival_arena(&rules, 0x6E_AA90);
    crate::sim::team_script_vm::attach(&mut sim);
    let mut spawn = |kind: &str, x: u16, y: u16| {
        sim.spawn_object(kind, "Russians", x, y, 0, &rules)
            .unwrap_or_else(|| panic!("{kind} spawns"))
    };
    for index in 0..60 {
        spawn("E2", 4 + index % 10, 4 + index / 10);
    }
    let e1 = [spawn("E1", 20, 20), spawn("E1", 12, 12)];
    let e3 = [spawn("E3", 24, 24), spawn("E3", 14, 14)];
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Russians").unwrap();
    let script = sim.interner_mut_for_test().intern("SCRIPT");
    let task_force = sim.interner_mut_for_test().intern("TASKFORCE");
    let team_type = sim.interner_mut_for_test().intern("TEAMTYPE");
    let entries = entries
        .iter()
        .map(|&(kind, count)| TeamTaskForceEntry {
            member_type: TeamMemberTypeIdentity {
                category: ObjectCategory::Infantry,
                id: sim.interner_mut_for_test().intern(kind),
            },
            count,
        })
        .collect();
    let vm = sim.team_script_vm_mut().vm_mut();
    vm.register_script(TeamScriptDefinition {
        id: script,
        source: TeamAiDefinitionSource::FixedAimd,
        actions: Vec::new(),
    });
    vm.register_task_force(TeamTaskForceDefinition {
        id: task_force,
        source: TeamAiDefinitionSource::FixedAimd,
        group: -1,
        entries,
    });
    vm.register_team_type(TeamTypeDefinition {
        id: team_type,
        script_id: script,
        task_force_id: task_force,
        priority: 0,
        is_base_defense: false,
        suicide: false,
        aggressive: false,
        combined_movement_zone: MovementZone::Normal,
        base_zone_relation_enforced: true,
        transport_crossing_required: false,
    });
    let team = vm
        .construct_team(team_type, owner, TeamLimitScope::PerHouse, 0, false, None)
        .unwrap();
    (sim, rules, team, e1, e3)
}

/// A short entry weighs only its house's objects of a TaskForce type: each
/// other one is read once and never reaches `Can_Add`, and the nearest object
/// of the type joins as before.
#[test]
fn a_short_entry_weighs_only_objects_of_a_task_force_type() {
    let (mut sim, rules, team, [far, near], _) = forming_team(&[("E1", 2)]);
    let owned = 64;
    let before = sim.entities().lookups_for_test().0;

    let mut walks = membership::RecruitWalks::default();
    assert!(
        sim.team_recruit(team, 0, &mut walks, None, &rules)
            .is_some()
    );

    let lookups = sim.entities().lookups_for_test().0 - before;
    assert!(
        lookups < 2 * owned,
        "{lookups} lookups for {owned} owned infantry"
    );
    let members: Vec<u64> = sim
        .team_script_vm()
        .vm()
        .team(team)
        .unwrap()
        .members()
        .collect();
    assert_eq!(
        members,
        [near],
        "the centreless team takes the E1 nearest the origin"
    );
    assert_eq!(sim.team_script_vm().vm().team_for_member(far), None);
}

/// Two short entries of one class walk the house's infantry once: the second
/// weighs only the objects of a TaskForce type the walk found, and each entry
/// still takes the nearest object of its type.
#[test]
fn short_entries_of_one_class_walk_the_house_once() {
    let (mut sim, rules, team, [_, near_e1], [_, near_e3]) = forming_team(&[("E1", 1), ("E3", 1)]);
    let owned = 64;
    let before = sim.entities().lookups_for_test().0;

    let mut prep = super::parallel_team::TeamPassPrep::default();
    sim.team_recruit_short_entries(team, &rules, &mut FrameEffects::default(), &mut prep);

    let lookups = sim.entities().lookups_for_test().0 - before;
    assert!(
        lookups < 2 * owned,
        "{lookups} lookups for {owned} owned infantry"
    );
    let members: Vec<u64> = sim
        .team_script_vm()
        .vm()
        .team(team)
        .unwrap()
        .members()
        .collect();
    assert_eq!(
        members,
        [near_e3, near_e1],
        "the later joiner heads the list"
    );
}

/// A team whose TaskForce asks for `target` and whose only object is
/// `actual`, with Phobos' `TeamMember.ConsideredAs=actual=target` installed.
fn considered_team(actual: &str, target: &str) -> (Simulation, RuleSet, u64, u64) {
    let rules = RuleSet::from_ini(&clear_ground_ini(&format!(
        "[InfantryTypes]\n0={actual}\n1={target}\n[{actual}]\nStrength=100\nSpeed=4\n\
         [{target}]\nStrength=100\nSpeed=4\n"
    )))
    .unwrap();
    let mut sim = rival_arena(&rules, 0x6E_AA90);
    crate::sim::team_script_vm::attach(&mut sim);
    let member = sim
        .spawn_object(actual, "Russians", 10, 10, 0, &rules)
        .unwrap_or_else(|| panic!("{actual} spawns"));
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Russians").unwrap();
    let script = sim.interner_mut_for_test().intern("SCRIPT");
    let task_force = sim.interner_mut_for_test().intern("TASKFORCE");
    let team_type = sim.interner_mut_for_test().intern("TEAMTYPE");
    let actual_type = TeamMemberTypeIdentity {
        category: ObjectCategory::Infantry,
        id: sim.interner_mut_for_test().intern(actual),
    };
    let target_type = TeamMemberTypeIdentity {
        category: ObjectCategory::Infantry,
        id: sim.interner_mut_for_test().intern(target),
    };
    let vm = sim.team_script_vm_mut().vm_mut();
    vm.register_script(TeamScriptDefinition {
        id: script,
        source: TeamAiDefinitionSource::FixedAimd,
        actions: Vec::new(),
    });
    vm.register_task_force(TeamTaskForceDefinition {
        id: task_force,
        source: TeamAiDefinitionSource::FixedAimd,
        group: -1,
        entries: vec![TeamTaskForceEntry {
            member_type: target_type,
            count: 1,
        }],
    });
    vm.register_team_type(TeamTypeDefinition {
        id: team_type,
        script_id: script,
        task_force_id: task_force,
        priority: 0,
        is_base_defense: false,
        suicide: false,
        aggressive: false,
        combined_movement_zone: MovementZone::Normal,
        base_zone_relation_enforced: true,
        transport_crossing_required: false,
    });
    vm.definitions_mut_for_test()
        .set_considered_as_for_test(actual_type, vec![target_type]);
    let team = vm
        .construct_team(team_type, owner, TeamLimitScope::PerHouse, 0, false, None)
        .unwrap();
    (sim, rules, team, member)
}

/// Phobos `TeamMember.ConsideredAs=`: an existing type may fill a TaskForce
/// entry of a listed type, and its removal counts against that entry.
#[test]
fn a_considered_type_fills_the_task_force_slot() {
    let (mut sim, rules, team, member) = considered_team("E3", "E1");

    let mut walks = membership::RecruitWalks::default();
    assert_eq!(
        sim.team_recruit(team, 0, &mut walks, None, &rules),
        Some(member)
    );
    assert_eq!(
        sim.team_script_vm()
            .vm()
            .team(team)
            .unwrap()
            .taskforce_counts_for_test()[0],
        1
    );
    let needed = {
        let vm = sim.team_script_vm().vm();
        let state = vm.team(team).unwrap();
        vm.needed_types(state, |id| sim.entities().get(id).map(member_type_identity))
    };
    assert!(needed.is_empty(), "the considered member covers the need");

    sim.team_remove_member(team, member, false);
    assert_eq!(
        sim.team_script_vm()
            .vm()
            .team(team)
            .unwrap()
            .taskforce_counts_for_test()[0],
        0,
        "leaving decrements the entry the member was considered as"
    );
}

/// The parallel recruit index files the same object under its own type and
/// every listed type, and the preindexed walk agrees with the live walk.
#[test]
fn the_recruit_index_includes_considered_types() {
    let (mut sim, rules, team, member) = considered_team("E3", "E1");

    let mut prep = super::parallel_team::TeamPassPrep::default();
    sim.team_recruit_short_entries(team, &rules, &mut FrameEffects::default(), &mut prep);

    assert_eq!(
        sim.team_script_vm()
            .vm()
            .team(team)
            .unwrap()
            .members()
            .collect::<Vec<_>>(),
        [member]
    );
}

/// The map is built from the live Phobos switch, not merely from a key that
/// happens to be present.
#[test]
fn phobos_team_member_considered_as_builds_the_recruit_map() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=yes\n[InfantryTypes]\n0=E1\n1=E3\n\
         [E1]\nStrength=100\nSpeed=4\n\
         [E3]\nStrength=100\nSpeed=4\nTeamMember.ConsideredAs=E1\n",
    ))
    .unwrap();
    assert!(rules.phobos());
    let registry = TeamAiIniRegistry::from_sources(
        &IniFile::from_str(""),
        &IniFile::from_str(""),
        RulePolicy::stock_campaign(),
    );
    let mut interner = crate::sim::intern::StringInterner::new();
    let (vm, diagnostics) = TeamScriptVm::from_ini_registry(&registry, &mut interner, &rules);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let e1 = TeamMemberTypeIdentity {
        category: ObjectCategory::Infantry,
        id: interner.get("E1").unwrap(),
    };
    let e3 = TeamMemberTypeIdentity {
        category: ObjectCategory::Infantry,
        id: interner.get("E3").unwrap(),
    };
    assert!(vm.definitions().accepts(e3, e1));
    assert_eq!(vm.definitions().considered_as(e3), [e1]);
}

/// The master switch's `no` keeps the key dormant even though the rules
/// retain the list.
#[test]
fn phobos_off_keeps_stock_recruitment() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=no\n[InfantryTypes]\n0=E1\n1=E3\n\
         [E1]\nStrength=100\nSpeed=4\n\
         [E3]\nStrength=100\nSpeed=4\nTeamMember.ConsideredAs=E1\n",
    ))
    .unwrap();
    assert!(!rules.phobos());
    let registry = TeamAiIniRegistry::from_sources(
        &IniFile::from_str(""),
        &IniFile::from_str(""),
        RulePolicy::stock_campaign(),
    );
    let mut interner = crate::sim::intern::StringInterner::new();
    let (vm, diagnostics) = TeamScriptVm::from_ini_registry(&registry, &mut interner, &rules);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let e1 = TeamMemberTypeIdentity {
        category: ObjectCategory::Infantry,
        id: interner.intern("E1"),
    };
    let e3 = TeamMemberTypeIdentity {
        category: ObjectCategory::Infantry,
        id: interner.intern("E3"),
    };
    assert!(!vm.definitions().accepts(e3, e1));
}
