//! Team-script tests moved from `sim/movement/per_cell_exit_tests.rs`.

use crate::rules::ruleset::RuleSet;
use crate::rules::team_ai_ini::TeamAiDefinitionSource;
use crate::sim::mission::MissionId;
use crate::sim::mission::MissionType;
use crate::sim::movement::PerCellReason;
use crate::sim::team_script_vm::passes::TeamRosterVm;
use crate::sim::team_script_vm::{TeamScriptAction, TeamScriptDefinition};
use crate::sim::world::FrameEffects;
use crate::sim::world::Simulation;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::rng_state;

const PLAYFIELD: crate::sim::cell_rect::PlayfieldBounds =
    crate::sim::cell_rect::PlayfieldBounds::from_normalized_local_size(20, 0, 0, 20, 8);

fn retail_rules() -> Option<RuleSet> {
    crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
        .map(|retail| retail.rules)
}

fn arena(rules: &RuleSet) -> Simulation {
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 0x4DC790);
    intern_rule_type_ids(sim.interner_mut_for_test(), rules);
    sim.resolve_type_handles(rules);
    sim.session_mut_for_test()
        .game_options_mut_for_test()
        .short_game = false;
    sim
}

fn grizzly(sim: &mut Simulation, rules: &RuleSet, cell: (u16, u16)) -> u64 {
    let id = sim
        .spawn_object_at_height("MTNK", "Russians", cell.0, cell.1, 0, 0, rules)
        .unwrap();
    assert!(sim.entities().get(id).unwrap().in_playfield());
    id
}

/// Retreat lets IsAllowedToLeaveMap (`0x004DA1D0`) admit an off-playfield
/// Cell. Without it, a promoted Unit's Can_Enter_Cell refuses its own Cell
/// (`0x0073F364..0x0073F388`) and the Unit's own-cell arm (`0x0073AE1B`)
/// blows it up before the Foot exit runs.
fn retreat(sim: &mut Simulation, id: u64) {
    sim.entities_mut_for_test()
        .get_mut(id)
        .unwrap()
        .mission
        .set_current_for_test(MissionId::from_known(MissionType::Retreat), 0);
}

fn team(sim: &mut Simulation, id: u64, action: TeamScriptAction) -> u64 {
    let owner = sim.entities().get(id).unwrap().owner();
    let script = sim.interner_mut_for_test().intern("EXIT-CONTROL");
    sim.team_script_vm_mut()
        .vm_mut()
        .register_script(TeamScriptDefinition {
            id: script,
            source: TeamAiDefinitionSource::FixedAimd,
            actions: vec![action],
        });
    let now = sim.session().binary_frame();
    sim.team_script_vm_mut()
        .vm_mut()
        .create_team(owner, script, vec![id], now as i32)
}

#[test]
fn inside_ingress_guard_team_and_turn_completion_do_not_remove_the_grizzly() {
    let Some(rules) = retail_rules() else {
        return;
    };
    for (name, cell, promoted, guard_team, reason) in [
        ("inside", (12, 12), true, false, PerCellReason::Arrival),
        ("ingress", (20, 20), false, false, PerCellReason::Arrival),
        ("guard team", (20, 20), true, true, PerCellReason::Arrival),
        ("turn", (20, 20), true, false, PerCellReason::TurnComplete),
    ] {
        let mut sim = arena(&rules);
        crate::sim::team_script_vm::attach(&mut sim);
        let id = grizzly(&mut sim, &rules, cell);
        sim.set_playfield_bounds_for_test(Some(PLAYFIELD));
        sim.entities_mut_for_test()
            .get_mut(id)
            .unwrap()
            .set_in_playfield(promoted);
        if guard_team {
            team(
                &mut sim,
                id,
                TeamScriptAction {
                    action_id: 11,
                    argument: MissionType::Guard as i32,
                },
            );
            retreat(&mut sim, id);
        }
        let rng = rng_state(sim.scenario_rng(), sim.main_rng(), sim.mapgen_rng());
        sim.per_cell_process(id, reason, &rules, None, &mut FrameEffects::default())
            .unwrap();
        let actor = sim.entities().get(id).unwrap();
        assert!(actor.lifecycle.object_alive(), "{name}");
        assert!(sim.pending_delete().object_ids().is_empty(), "{name}");
        assert_eq!(
            rng_state(sim.scenario_rng(), sim.main_rng(), sim.mapgen_rng()),
            rng,
            "{name}"
        );
    }
}

/// Start on the playfield; script3 supplies an off-playfield waypoint and
/// the existing Team/path/Drive owners carry the tank through normal ticks.
/// No test write supplies the exit position, membership or removal.
#[test]
fn a_retail_grizzly_team_walks_out_and_retires_through_the_production_tick() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let mut sim = arena(&rules);
    crate::sim::team_script_vm::attach(&mut sim);
    sim.set_playfield_bounds_for_test(Some(PLAYFIELD));
    let id = grizzly(&mut sim, &rules, (12, 12));
    sim.spawn_object_at_height("E1", "Americans", 8, 16, 0, 0, &rules)
        .unwrap();
    sim.session_mut_for_test()
        .install_waypoints(&std::collections::HashMap::from([(
            0,
            crate::map::waypoints::Waypoint {
                index: 0,
                rx: 22,
                ry: 22,
            },
        )]));
    let team = team(
        &mut sim,
        id,
        TeamScriptAction {
            action_id: 3,
            argument: 0,
        },
    );
    sim.team_script_vm_mut()
        .vm_mut()
        .seek_line_for_test(team, 0);
    let grid = sim.path_grid_snapshot().unwrap();
    let mut moved = false;
    let mut last = None;
    for _ in 0..600 {
        if !sim.entities().contains(id) {
            break;
        }
        let actor = sim.entities().get(id).unwrap();
        let cell = (actor.position.rx(), actor.position.ry());
        moved |= cell != (12, 12);
        last = Some((cell, actor.mission.current(), actor.navigation.nav_com()));
        let commands = sim.take_due_commands();
        sim.advance_tick(&commands, Some(&rules), Some(&grid), None, 33);
    }
    assert!(moved, "the Team's Move must run: {last:?}");
    assert!(
        !sim.entities().contains(id),
        "the exiting tank must retire: {last:?}",
    );
    assert!(sim.team_script_vm().team_for_member(id).is_none());
    assert!(
        sim.occupancy()
            .validate_memberships_for_test(sim.entities())
            .is_ok(),
    );
}
