//! Team-script tests moved from `sim/scenario_tests/locomotor_lift_tests.rs`.

use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::ruleset::RuleSet;
use crate::sim::game_entity::GameEntity;
use crate::sim::locomotor_lift::LocomotorShotTarget;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::pathfinding::PathGrid;
use crate::sim::team_script_vm::passes::TeamRosterVm;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::{FrameEffects, Simulation};

fn retail_rules() -> Option<RuleSet> {
    Some(crate::rules::retail_ini_fixture::retail_battle_rules()?.rules)
}

/// The flat arena: `Americans` (human) field the Magnetron, `Russians`
/// (computer) the tanks.
fn arena(rules: &RuleSet) -> (Simulation, PathGrid) {
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 0x1269);
    sim.set_input_delay_ticks(0);
    intern_rule_type_ids(sim.interner_mut_for_test(), rules);
    sim.resolve_type_handles(rules);
    let grid = sim
        .path_grid_snapshot()
        .map(|grid| (*grid).clone())
        .unwrap();
    (sim, grid)
}

fn spawn(sim: &mut Simulation, rules: &RuleSet, kind: &str, owner: &str, rx: u16, ry: u16) -> u64 {
    sim.spawn_object(kind, owner, rx, ry, 0, rules)
        .unwrap_or_else(|| panic!("{kind} spawns"))
}

fn entity(sim: &Simulation, id: u64) -> &GameEntity {
    sim.entities().get(id).expect("live object")
}

/// The lift queues Guard to commence (`0x00710386`) after leaving the team,
/// whose `Enter_Idle_Mode` queued a Move toward the firer (`0x00738970`). So
/// the Queue writes Guard and asks the Unit's `Is_Ready_To_Commence`
/// (`0x00744270`): a human's tank clear of any factory commences it at once
/// (#2318: a readiness without rules answered not ready and left Guard queued
/// for the next frame). A computer house's tank queues Hunt over either
/// answer.
#[test]
fn retail_lifted_team_member_commences_guard_at_once() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let (mut sim, _) = arena(&rules);
    crate::sim::team_script_vm::attach(&mut sim);
    let magnetron = spawn(&mut sim, &rules, "TELE", "Russians", 10, 16);
    let tank = spawn(&mut sim, &rules, "MTNK", "Americans", 16, 16);
    let owner = sim.interner_mut_for_test().intern("Americans");
    let script = sim.interner_mut_for_test().intern("LIFTED TEAM");
    sim.team_script_vm_mut()
        .vm_mut()
        .create_team(owner, script, vec![tank], 0);
    sim.locomotor_detonation(
        magnetron,
        LocomotorShotTarget::Object(tank),
        4,
        LocomotorKind::Jumpjet,
        &crate::rules::jumpjet_params::JumpjetOverride::default(),
        &rules,
        None,
        &mut FrameEffects::default(),
    );
    let lifted = entity(&sim, tank);
    let lifted_mission = sim.entities().mission(tank).unwrap();
    assert!(sim.entities().lift(tank).swap_active());
    assert_eq!(sim.team_script_vm().team_for_member(tank), None);
    assert_eq!(
        lifted_mission.current(),
        MissionId::from_known(MissionType::Guard)
    );
    assert_eq!(lifted_mission.queued(), MissionId::NONE);
}
