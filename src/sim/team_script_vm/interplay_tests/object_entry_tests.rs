//! Team-script tests moved from `sim/world/object_entry.rs` (its `mod tests`).

use crate::map::cell_index::NativeCellIdentity as Cell;
use crate::rules::locomotor_type::LocomotorKind;
use crate::sim::team_script_vm::passes::TeamRosterVm;
use crate::sim::world::Simulation;

#[test]
fn aircraft_entry_answers_as_the_owner_after_the_team_arm() {
    for kind in [
        LocomotorKind::Fly,
        LocomotorKind::Jumpjet,
        LocomotorKind::Rocket,
        LocomotorKind::Teleport,
    ] {
        let (mut sim, rules, _) = crate::sim::world::entry_test_fixture::fixture();
        crate::sim::team_script_vm::attach(&mut sim);
        let id = sim
            .spawn_object("HORNET", "Americans", 17, 15, 0, &rules)
            .unwrap();
        let mut entity = sim.entities().get(id).unwrap().clone();
        let mut object = rules.object("HORNET").unwrap().clone();
        object.locomotor = kind;
        entity.locomotor =
            Some(crate::sim::movement::locomotor::LocomotorState::from_object_type(&object, 0));
        // The answer is the one Aircraft owner's; canonical lookups
        // reproduce the shared-dummy stamps, so both real and dummy cells
        // use the production retained-cell path.
        let probe = |sim: &Simulation, cell| sim.aircraft_entry_for_test(&entity, cell, &rules);
        sim.session_mut_for_test().set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(false),
        );
        assert_eq!(
            probe(&sim, Cell::Dummy),
            Ok(sim.aircraft_can_enter_cell_for_test(id, Cell::Dummy))
        );
        sim.session_mut_for_test().set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
        );
        assert_eq!(probe(&sim, Cell::Dummy), Ok(0));
        let script_id = sim.intern("REPAIR_WAYPOINT_EFFECT");
        sim.team_script_vm_mut().vm_mut().register_script(
            crate::sim::team_script_vm::TeamScriptDefinition {
                id: script_id,
                actions: vec![crate::sim::team_script_vm::TeamScriptAction {
                    action_id: 3,
                    argument: 0,
                }],
                source: crate::rules::team_ai_ini::TeamAiDefinitionSource::FixedAimd,
            },
        );
        let now = sim.session().binary_frame();
        sim.team_script_vm_mut().vm_mut().create_team(
            entity.owner(),
            script_id,
            vec![id],
            now as i32,
        );
        assert!(
            crate::sim::team_script_vm::member_team_is_moving_outside_playfield(
                sim.playfield_bounds(),
                sim.session(),
                sim.team_script_vm().vm(),
                sim.resolved_terrain(),
                id
            )
        );
        sim.entities_mut_for_test()
            .get_mut(id)
            .unwrap()
            .seldom
            .discovery
            .set_owned_by_current_house_for_test(true);
        sim.session_mut_for_test().set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(false),
        );

        let terrain = sim.resolved_terrain().unwrap();
        let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
        let valid = cells.lookup((15, 15));
        assert!(crate::sim::cell_rect::retained_cell_is_in_playfield(
            valid,
            sim.playfield_bounds(),
            &cells,
        ));
        assert!(crate::sim::vision::cell_is_shrouded(
            sim.fog(),
            &cells,
            entity.owner(),
            (15, 15),
        ));
        assert_eq!(
            probe(&sim, valid),
            Ok(7),
            "mode 0 refuses a valid shrouded cell after the Team outside-playfield test"
        );
        use crate::sim::scenario_session::ScenarioGameMode;
        sim.session_mut_for_test()
            .set_game_mode(ScenarioGameMode::from_game_mode(5));
        assert_eq!(
            probe(&sim, valid),
            Ok(0),
            "mode 5 also executes locally and admits the shrouded cell"
        );
        sim.session_mut_for_test()
            .set_game_mode(ScenarioGameMode::Lan);
        assert_eq!(
            probe(&sim, valid),
            Ok(0),
            "lockstep ignores the local shroud"
        );
        sim.session_mut_for_test()
            .set_game_mode(ScenarioGameMode::from_game_mode(0));
        let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(
            sim.resolved_terrain().unwrap(),
        );

        let outside = cells.lookup((0, 0));
        assert!(!crate::sim::cell_rect::retained_cell_is_in_playfield(
            outside,
            sim.playfield_bounds(),
            &cells,
        ));
        assert_eq!(
            probe(&sim, outside),
            Ok(0),
            "only a cell outside the playfield is rejected by the Team branch"
        );
    }
}
