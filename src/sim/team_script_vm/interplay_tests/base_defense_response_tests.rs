//! Team-script tests moved from `sim/combat/base_defense_response_tests.rs`.

use crate::map::entities::EntityCategory;
use crate::rules::ini_parser::IniFile;
use crate::rules::object_type::ObjectCategory;
use crate::rules::ruleset::RuleSet;
use crate::rules::team_ai_ini::TeamAiDefinitionSource;
use crate::sim::combat::TargetKind;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::intern::{test_intern, test_interner};
use crate::sim::rng::SimRng;
use crate::sim::team_script_vm::passes::TeamRosterVm;
use crate::sim::team_script_vm::{
    TeamMemberTypeIdentity, TeamScriptAction, TeamScriptDefinition, TeamScriptMember,
    TeamTaskForceDefinition, TeamTaskForceEntry, TeamTypeDefinition,
};
use crate::sim::timer::CdTimer;
use crate::sim::world::Simulation;

/// A game-mode-nonzero world at `frame` whose Victim and Enemy houses are
/// computer players, with the victim building (1) and the attacking unit (2).
/// Fixture names go through the thread-local test interner; [`respond`]
/// hands the world a copy of it.
fn response_world(frame: u32, attacker_at: (u16, u16)) -> Simulation {
    let mut sim = Simulation::new();
    sim.session_mut_for_test().set_binary_frame_for_test(frame);
    sim.session_mut_for_test()
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    for (name, side) in [("Victim", 0), ("Enemy", 1)] {
        let id = test_intern(name);
        sim.houses_mut_for_test()
            .register(HouseState::new(id, side, None, false, 0, 10));
    }
    let victim = GameEntity::test_default_of_category(
        1,
        "VICTIM",
        "Victim",
        4,
        attacker_at.1,
        EntityCategory::Structure,
    );
    sim.entities_mut_for_test().insert(victim);
    let attacker =
        GameEntity::test_default(2, "ATTACKER", "Enemy", attacker_at.0, attacker_at.1);
    sim.entities_mut_for_test().insert(attacker);
    let status = sim.entities_mut_for_test().status_mut_for_test(2).unwrap();
    status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
    status.lifecycle_mut_for_test().set_cell_marked_for_test(true);
    sim
}

/// The victim building (1) calls for help against the attacker (2).
fn respond(sim: &mut Simulation, rules: &RuleSet) {
    *sim.interner_mut_for_test() = test_interner();
    sim.respond_to_base_attack_for_test(rules, 1, 2);
    sim.apply_call_follow_ups(rules, &mut crate::sim::world::FrameEffects::default());
}

#[test]
fn gsi_04_05_zero_budget_still_suspends_low_priority_teams_before_scan_exit() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nSuspendPriority=1\nSuspendDelay=2\n\
         [AI]\nComputerBaseDefenseResponse=0\n\
         [VehicleTypes]\n0=ATTACKER\n\
         [BuildingTypes]\n0=VICTIM\n\
         [ATTACKER]\nStrength=100\nArmor=heavy\nCost=100\n\
         [VICTIM]\nStrength=100\nArmor=wood\n",
    ))
    .expect("zero-budget response fixture");
    let mut sim = response_world(9, (6, 4));
    crate::sim::team_script_vm::attach(&mut sim);
    let victim_owner = test_intern("Victim");
    let member_type = test_intern("DEFENDER");
    let script_id = test_intern("LOW_SCRIPT");
    let task_force_id = test_intern("LOW_TASK_FORCE");
    let team_type_id = test_intern("LOW_TEAM");
    let teams = sim.team_script_vm_mut();
    let member_identity = TeamMemberTypeIdentity {
        category: ObjectCategory::Infantry,
        id: member_type,
    };
    teams.vm_mut().register_script(TeamScriptDefinition {
        id: script_id,
        source: TeamAiDefinitionSource::FixedAimd,
        actions: vec![TeamScriptAction {
            action_id: 2,
            argument: 0,
        }],
    });
    teams.vm_mut().register_task_force(TeamTaskForceDefinition {
        id: task_force_id,
        source: TeamAiDefinitionSource::FixedAimd,
        group: -1,
        entries: vec![TeamTaskForceEntry {
            member_type: member_identity,
            count: 1,
        }],
    });
    teams.vm_mut().register_team_type(TeamTypeDefinition {
        id: team_type_id,
        script_id,
        task_force_id,
        priority: 0,
        is_base_defense: false,
        suicide: false,
        aggressive: false,
        combined_movement_zone: crate::rules::locomotor_type::MovementZone::Fly,
        base_zone_relation_enforced: true,
        transport_crossing_required: false,
    });
    let team_id = teams.vm_mut().create_team_from_type(
        victim_owner,
        team_type_id,
        &[TeamScriptMember {
            entity_id: 99,
            member_type: member_identity,
        }],
        0,
    );
    *sim.scenario_rng_mut_for_test() = SimRng::new(0x0405);
    let rng_before = sim.scenario_rng().logical_state();

    respond(&mut sim, &rules);

    assert!(
        sim.team_script_vm()
            .vm()
            .team(team_id)
            .unwrap()
            .member_count()
            == 0
    );
    assert_eq!(
        sim.team_script_vm()
            .vm()
            .team(team_id)
            .unwrap()
            .response_suspension_state(),
        (true, true, true, 9, 1800)
    );
    assert_eq!(sim.scenario_rng().logical_state(), rng_before);
    assert_eq!(
        sim.entities()
            .get(2)
            .unwrap()
            .base_defense_cooldown_for_test(),
        CdTimer::from_raw(-1, 0)
    );
}

/// The suspension (`0x00708198`) frees a low-priority team's member, whose
/// idle entry (`Remove_Member`, `0x006EAA1E`) applies before the responder
/// scan (`0x007081A9`) reads its mission and orders it: the freed defender
/// keeps the response's Rescue and target.
#[test]
fn a_member_freed_by_the_suspension_answers_after_its_idle_entry() {
    use crate::sim::movement::bridge_layer_fixture as native;
    let corpus = native::corpus();
    let row = corpus["response_seams"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| {
            row["input"]["family"] == "drive"
                && row["movement_zone"] == 0
                && row["output"]["reachable"] == true
        })
        .unwrap();
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nBaseDefenseDelay=.25\nSuspendPriority=1\nSuspendDelay=2\n\
         [AI]\nComputerBaseDefenseResponse=3\n\
         [VehicleTypes]\n0=ATTACKER\n1=VICTIM\n2=DEFENDER\n\
         [ATTACKER]\nStrength=100\nCost=50\nThreatPosed=50\n\
         [VICTIM]\nStrength=100\n\
         [DEFENDER]\nStrength=100\nCost=100\nThreatPosed=100\nSpeed=4\nMovementZone=Normal\nPrimary=GUN\n\
         [GUN]\nDamage=10\nRange=5\nWarhead=WH\n\
         [WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .unwrap();
    let mut sim = response_world(41, (5, 5));
    crate::sim::team_script_vm::attach(&mut sim);
    let input = &row["input"];
    let terrain = native::terrain(input);
    *sim.zone_grid_mut_for_test() = Some(native::zones(&terrain, row).into());
    *sim.resolved_terrain_mut_for_test() = Some(terrain);
    sim.set_playfield_bounds_for_test(Some(
        crate::map::playfield::PlayfieldBounds::from_normalized_local_size(8, 0, 0, 8, 8),
    ));
    sim.set_playfield_size_height_for_test(Some(8));
    let (victim, victim_hot) = native::candidate(&row["victim"], 1, "VICTIM");
    sim.entities_mut_for_test()
        .insert_with_hot_for_test(victim, victim_hot);
    native::install_tube(sim.entities_mut_for_test(), &row["victim"], 1);
    let (defender, defender_hot) = native::candidate(input, 3, "DEFENDER");
    sim.entities_mut_for_test()
        .insert_with_hot_for_test(defender, defender_hot);
    native::install_tube(sim.entities_mut_for_test(), input, 3);
    sim.entities_mut_for_test()
        .status_mut_for_test(3)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(false);
    let member_identity = TeamMemberTypeIdentity {
        category: ObjectCategory::Vehicle,
        id: test_intern("DEFENDER"),
    };
    let (script_id, task_force_id, team_type_id) = (
        test_intern("LOW_SCRIPT"),
        test_intern("LOW_TASK_FORCE"),
        test_intern("LOW_TEAM"),
    );
    let teams = sim.team_script_vm_mut();
    teams.vm_mut().register_script(TeamScriptDefinition {
        id: script_id,
        source: TeamAiDefinitionSource::FixedAimd,
        actions: vec![TeamScriptAction {
            action_id: 2,
            argument: 0,
        }],
    });
    teams.vm_mut().register_task_force(TeamTaskForceDefinition {
        id: task_force_id,
        source: TeamAiDefinitionSource::FixedAimd,
        group: -1,
        entries: vec![TeamTaskForceEntry {
            member_type: member_identity,
            count: 1,
        }],
    });
    teams.vm_mut().register_team_type(TeamTypeDefinition {
        id: team_type_id,
        script_id,
        task_force_id,
        priority: 0,
        is_base_defense: false,
        suicide: false,
        aggressive: false,
        combined_movement_zone: crate::rules::locomotor_type::MovementZone::Normal,
        base_zone_relation_enforced: true,
        transport_crossing_required: false,
    });
    let team_id = teams.vm_mut().create_team_from_type(
        test_intern("Victim"),
        team_type_id,
        &[TeamScriptMember {
            entity_id: 3,
            member_type: member_identity,
        }],
        0,
    );
    *sim.scenario_rng_mut_for_test() = SimRng::new(0x708080);

    respond(&mut sim, &rules);

    assert_eq!(
        sim.team_script_vm()
            .vm()
            .team(team_id)
            .unwrap()
            .member_count(),
        0
    );
    assert_eq!(
        sim.entities().attack_target_of(3),
        Some(TargetKind::Entity(2))
    );
    assert_eq!(
        sim.entities().mission(3).unwrap().queued().known(),
        Some(crate::sim::mission::MissionType::Rescue)
    );
}
