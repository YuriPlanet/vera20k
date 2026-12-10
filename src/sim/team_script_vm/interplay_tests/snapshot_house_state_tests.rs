//! Team-script tests moved from `sim/snapshot/tests/house_state_tests.rs`.

use crate::sim::snapshot::GameSnapshot;
use crate::sim::snapshot::SnapshotRestoreError;
use crate::sim::team_script_vm::passes::TeamRosterVm;
use crate::sim::world::Simulation;

#[test]
fn gsi_04_05_house_and_techno_base_defense_state_roundtrip_with_hash() {
    let mut sim = Simulation::new();
    crate::sim::team_script_vm::attach(&mut sim);
    let owner = sim.interner_mut_for_test().intern("Computer1");
    let mut house = crate::sim::house_state::HouseState::new(owner, 0, None, false, 10_000, 10);
    house.strategy_emergency_mut_for_test().set_state_four();
    house
        .strategy_emergency_mut_for_test()
        .set_all_to_hunt_bias_for_test();
    house
        .strategy_emergency_mut_for_test()
        .note_building_attack_for_test(-17);
    house
        .strategy_emergency_mut_for_test()
        .note_building_attacker_for_test(3);
    house.restart_strategy_timer_for_test(12, 106);
    sim.houses_mut_for_test().register(house);
    let mut responder =
        crate::sim::game_entity::GameEntity::test_default(1, "E1", "Computer1", 4, 5);
    responder.set_base_defense_recruitable_for_test(false, true);
    responder.set_archive_target(Some(crate::sim::combat::TargetKind::Entity(9)));
    responder.set_base_defense_cooldown_for_test(crate::sim::timer::CdTimer::started(-11, 225));
    sim.entities_mut_for_test().insert(responder);
    let script_id = sim.interner_mut_for_test().intern("BaseDefenseScript");
    let task_force_id = sim.interner_mut_for_test().intern("BaseDefenseTaskForce");
    let team_type_id = sim.interner_mut_for_test().intern("BaseDefenseTeamType");
    let ai_trigger_id = sim.interner_mut_for_test().intern("BaseDefenseAITrigger");
    let member_type = sim.interner_mut_for_test().intern("E1");
    let member_identity = crate::sim::team_script_vm::TeamMemberTypeIdentity {
        category: crate::rules::object_type::ObjectCategory::Infantry,
        id: member_type,
    };
    sim.team_script_vm_mut().vm_mut().register_script(
        crate::sim::team_script_vm::TeamScriptDefinition {
            id: script_id,
            source: crate::rules::team_ai_ini::TeamAiDefinitionSource::FixedAimd,
            actions: vec![crate::sim::team_script_vm::TeamScriptAction {
                action_id: 2,
                argument: 0,
            }],
        },
    );
    sim.team_script_vm_mut().vm_mut().register_task_force(
        crate::sim::team_script_vm::TeamTaskForceDefinition {
            id: task_force_id,
            source: crate::rules::team_ai_ini::TeamAiDefinitionSource::FixedAimd,
            group: 7,
            entries: vec![crate::sim::team_script_vm::TeamTaskForceEntry {
                member_type: member_identity,
                count: 1,
            }],
        },
    );
    sim.team_script_vm_mut().vm_mut().register_team_type(
        crate::sim::team_script_vm::TeamTypeDefinition {
            id: team_type_id,
            script_id,
            task_force_id,
            priority: 0,
            is_base_defense: true,
            suicide: false,
            aggressive: false,
            combined_movement_zone: crate::rules::locomotor_type::MovementZone::Amphibious,
            base_zone_relation_enforced: false,
            transport_crossing_required: true,
        },
    );
    sim.team_script_vm_mut().vm_mut().register_ai_trigger(
        crate::sim::team_script_vm::TeamAiTriggerDefinition {
            id: ai_trigger_id,
            tokens: std::array::from_fn(|index| format!("raw-token-{index}")),
            display_name: "Base defense trigger".to_string(),
            enabled: true,
            primary_team_type: Some(team_type_id),
            owner: Some(crate::sim::team_script_vm::TeamAiTriggerOwner::Country(
                crate::rules::ruleset::CountryIdx(4),
            )),
            threshold: 7,
            condition: 6,
            object_type: Some(member_identity),
            comparison_mask: std::array::from_fn(|index| index as u8),
            weights: [
                crate::util::native_x87::NativeF64Bits::from_bits(1.5_f64.to_bits()),
                crate::util::native_x87::NativeF64Bits::from_bits(2.5_f64.to_bits()),
                crate::util::native_x87::NativeF64Bits::from_bits(3.5_f64.to_bits()),
            ],
            multiplayer: true,
            side: -9,
            storage_flag_d1: false,
            secondary_team_type: None,
            difficulty_enabled: [true, false, true],
            source: crate::rules::team_ai_ini::TeamAiDefinitionSource::FixedAimd,
        },
    );
    let now = sim.session().binary_frame();
    let team_id = sim.team_script_vm_mut().vm_mut().create_team_from_type(
        owner,
        team_type_id,
        &[crate::sim::team_script_vm::TeamScriptMember {
            entity_id: 1,
            member_type: member_identity,
        }],
        now as i32,
    );
    let resources = crate::sim::runtime::SimResources::empty();
    sim.suspend_teams_for_base_defense_for_test(owner, 1, 1800);
    sim.apply_call_follow_ups_for_test(&resources.rules);
    assert!(sim.team_script_vm().team_for_member(1).is_none());
    *sim.scenario_rng_mut_for_test() = crate::sim::rng::SimRng::new(0);
    let expected_hash = sim.state_hash();

    let bytes = GameSnapshot::save(&sim, 0, 0, "gsi_04_05_strategy", 0);
    let mut restored = GameSnapshot::load(&bytes).expect("v102 snapshot").sim;
    crate::sim::team_script_vm::attach(&mut restored);
    let emergency = restored.houses()[&owner].strategy_emergency();
    assert_eq!(emergency.mode(), 4);
    assert!(emergency.all_to_hunt_bias());
    assert_eq!(emergency.last_building_attack_frame(), -17);
    assert_eq!(emergency.last_attacker_house_index_for_test(), 3);
    assert_eq!(
        *restored.houses()[&owner].strategy_timer(),
        crate::sim::timer::CdTimer::started(12, 106)
    );
    let restored_responder = restored.entities().get(1).unwrap();
    assert!(!restored_responder.recruitable_a());
    assert!(restored_responder.recruitable_b());
    assert_eq!(
        restored_responder.archive_target(),
        Some(crate::sim::combat::TargetKind::Entity(9))
    );
    assert_eq!(
        restored_responder.base_defense_cooldown_for_test(),
        crate::sim::timer::CdTimer::started(-11, 225)
    );
    let team = restored.team_script_vm().vm().team(team_id).unwrap();
    assert_eq!(team.member_count(), 0);
    assert_eq!(
        restored
            .team_script_vm()
            .vm()
            .definitions()
            .registry_counts(),
        (1, 1, 1, 1)
    );
    let restored_team_type = restored
        .team_script_vm()
        .vm()
        .definitions()
        .team_type(team_type_id)
        .expect("persisted TeamType");
    assert_eq!(
        restored_team_type.combined_movement_zone,
        crate::rules::locomotor_type::MovementZone::Amphibious
    );
    assert!(!restored_team_type.base_zone_relation_enforced);
    assert!(restored_team_type.transport_crossing_required);
    assert_eq!(
        restored.team_script_vm().vm().definitions().script_order(),
        &[script_id]
    );
    assert_eq!(
        restored
            .team_script_vm()
            .vm()
            .definitions()
            .task_force_order(),
        &[task_force_id]
    );
    assert_eq!(
        restored
            .team_script_vm()
            .vm()
            .definitions()
            .ai_trigger_order(),
        &[ai_trigger_id]
    );
    let restored_script = restored
        .team_script_vm()
        .vm()
        .definitions()
        .script(script_id)
        .expect("persisted ScriptType");
    assert_eq!(
        restored_script.source,
        crate::rules::team_ai_ini::TeamAiDefinitionSource::FixedAimd
    );
    assert_eq!(restored_script.actions.len(), 1);
    assert_eq!(restored_script.actions[0].action_id, 2);
    assert_eq!(restored_script.actions[0].argument, 0);
    let restored_task_force = restored
        .team_script_vm()
        .vm()
        .definitions()
        .task_force(task_force_id)
        .expect("persisted TaskForce");
    assert_eq!(
        restored_task_force.source,
        crate::rules::team_ai_ini::TeamAiDefinitionSource::FixedAimd
    );
    assert_eq!(restored_task_force.entries.len(), 1);
    assert_eq!(restored_task_force.entries[0].member_type, member_identity);
    assert_eq!(restored_task_force.entries[0].count, 1);
    assert_eq!(restored_task_force.group, 7);
    let restored_trigger = restored
        .team_script_vm()
        .vm()
        .definitions()
        .ai_trigger(ai_trigger_id)
        .expect("persisted typed AITriggerType");
    assert_eq!(restored_trigger.tokens[11], "raw-token-11");
    assert_eq!(restored_trigger.display_name, "Base defense trigger");
    assert!(restored_trigger.enabled);
    assert_eq!(restored_trigger.primary_team_type, Some(team_type_id));
    assert_eq!(
        restored_trigger.owner,
        Some(crate::sim::team_script_vm::TeamAiTriggerOwner::Country(
            crate::rules::ruleset::CountryIdx(4)
        ))
    );
    assert_eq!(restored_trigger.threshold, 7);
    assert_eq!(restored_trigger.condition, 6);
    assert_eq!(restored_trigger.object_type, Some(member_identity));
    assert_eq!(restored_trigger.comparison_mask[31], 31);
    assert_eq!(
        restored_trigger.weights,
        [
            crate::util::native_x87::NativeF64Bits::from_bits(1.5_f64.to_bits()),
            crate::util::native_x87::NativeF64Bits::from_bits(2.5_f64.to_bits()),
            crate::util::native_x87::NativeF64Bits::from_bits(3.5_f64.to_bits()),
        ]
    );
    assert!(restored_trigger.multiplayer);
    assert_eq!(restored_trigger.side, -9);
    assert!(!restored_trigger.storage_flag_d1);
    assert_eq!(restored_trigger.secondary_team_type, None);
    assert_eq!(restored_trigger.difficulty_enabled, [true, false, true]);
    assert_eq!(
        restored_trigger.source,
        crate::rules::team_ai_ini::TeamAiDefinitionSource::FixedAimd
    );
    assert_eq!(
        team.response_suspension_state(),
        (true, true, true, 0, 1800)
    );
    assert_eq!(restored.state_hash(), expected_hash);
}

/// A team counts its members in six TaskForce slots by entry position, so a
/// saved TaskForce with a seventh entry is refused as a damaged save before
/// recruitment can index past the slots.
#[test]
fn a_saved_task_force_past_the_team_slots_is_refused() {
    use crate::sim::team_script_vm::{
        TASK_FORCE_SLOTS, TeamMemberTypeIdentity, TeamTaskForceDefinition, TeamTaskForceEntry,
    };
    let mut sim = Simulation::new();
    crate::sim::team_script_vm::attach(&mut sim);
    let entry = TeamTaskForceEntry {
        member_type: TeamMemberTypeIdentity {
            category: crate::rules::object_type::ObjectCategory::Infantry,
            id: sim.interner_mut_for_test().intern("E1"),
        },
        count: 1,
    };
    let hoisted_0 = sim.interner_mut_for_test().intern("WIDE");
    sim.team_script_vm_mut()
        .vm_mut()
        .register_task_force(TeamTaskForceDefinition {
            id: hoisted_0,
            source: crate::rules::team_ai_ini::TeamAiDefinitionSource::FixedAimd,
            group: -1,
            entries: vec![entry; TASK_FORCE_SLOTS + 1],
        });
    let refusal = sim.restore_after_snapshot_load().unwrap_err();
    assert!(matches!(
        refusal,
        SnapshotRestoreError::InvalidTeamState { .. }
    ));
    assert!(refusal.to_string().starts_with("this save is damaged"));
}
