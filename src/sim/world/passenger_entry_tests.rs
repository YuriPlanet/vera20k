//! The passenger rows of `What_Action_OnObject` on retail rules
//! ([`Simulation::entry_click_action`]): the Foot target's team and
//! locomotor gates (`0x0051EDC5..0x0051EE18`, `0x00740324..0x00740357`).

use super::*;
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::{EntryBaseAction, EntryClickAction};

/// The player's IFV, GI and Grizzly on a flat skirmish arena.
fn scene(rules: &RuleSet) -> (Simulation, u64, u64, u64) {
    let mut sim = Simulation::new();
    for (name, side) in [("Americans", 0), ("Russians", 1)] {
        let owner = sim.intern(name);
        sim.houses_mut_for_test()
            .register(crate::sim::house_state::HouseState::new(
                owner, side, None, true, 0, 10,
            ));
    }
    let house = sim.interner().get("Americans");
    sim.session_mut_for_test().set_current_house_for_test(house);
    sim.session_mut_for_test()
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    crate::sim::arena_fixture::flat_arena(&mut sim, rules);
    intern_rule_type_ids(&mut sim.interner, rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, rules);
    // Each house keeps a building, so the skirmish has no loser.
    sim.spawn_object("NAPOWR", "Russians", 3, 3, 0, rules)
        .expect("russian power plant");
    sim.spawn_object("GAPOWR", "Americans", 22, 22, 0, rules)
        .expect("american power plant");
    let ifv = sim
        .spawn_object("FV", "Americans", 17, 16, 0, rules)
        .expect("ifv");
    let gi = sim
        .spawn_object("E1", "Americans", 13, 19, 0, rules)
        .expect("gi");
    let tank = sim
        .spawn_object("MTNK", "Americans", 13, 16, 0, rules)
        .expect("tank");
    (sim, ifv, gi, tank)
}

/// A carrier in a team whose TeamType is not `Loadable=` (the constructor's
/// 0, which no retail TeamType changes) turns the player's infantry away
/// (`0x0051EDD8..0x0051EDED`). A Unit's rung has no team test.
#[test]
fn a_carrier_in_a_team_turns_infantry_away() {
    let Some(rules) = crate::rules::retail_ini_fixture::retail_rulesmd_rules() else {
        return;
    };
    let (mut sim, ifv, gi, tank) = scene(&rules);
    let action = |sim: &Simulation, actor| {
        entry_click_action(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.house_alliances,
            &sim.team_script_vm,
            &sim.houses,
            &sim.ares_tunnels,
            actor,
            ifv,
            EntryBaseAction::Select,
            &rules,
        )
    };
    assert_eq!(action(&sim, gi), Some(EntryClickAction::Enter));
    assert_eq!(action(&sim, tank), Some(EntryClickAction::NoEnter));
    crate::sim::team_script_vm::join_team_for_test(
        &sim.substrate.entities,
        &mut sim.interner,
        &mut sim.team_script_vm,
        &[ifv],
        false,
        false,
    );
    assert_eq!(action(&sim, gi), Some(EntryClickAction::NoEnter));
    assert_eq!(action(&sim, tank), Some(EntryClickAction::NoEnter));
}

/// A moving carrier (its locomotor's Is_Moving) turns every passenger away,
/// before CAN_LOAD is asked (`0x0051EDEF..0x0051EE11`,
/// `0x0074032E..0x00740350`); stopped, it takes the GI again.
#[test]
fn a_moving_carrier_turns_passengers_away() {
    let Some(rules) = crate::rules::retail_ini_fixture::retail_rulesmd_rules() else {
        return;
    };
    let (mut sim, ifv, gi, _) = scene(&rules);
    assert!(sim.apply_command(
        "Americans",
        &crate::sim::command::Command::Move {
            entity_id: ifv,
            target_rx: 27,
            target_ry: 16,
        },
        Some(&rules),
    ));
    let moving = |sim: &Simulation| {
        crate::sim::movement::motion_query::is_moving(sim.entities().get(ifv).unwrap())
            == Some(true)
    };
    for _ in 0..30 {
        if moving(&sim) {
            break;
        }
        sim.advance_tick(&[], Some(&rules), None, None, 67);
    }
    assert!(moving(&sim));
    assert_eq!(
        entry_click_action(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.house_alliances,
            &sim.team_script_vm,
            &sim.houses,
            &sim.ares_tunnels,
            gi,
            ifv,
            EntryBaseAction::Select,
            &rules
        ),
        Some(EntryClickAction::NoEnter)
    );
    for _ in 0..300 {
        if !moving(&sim) {
            break;
        }
        sim.advance_tick(&[], Some(&rules), None, None, 67);
    }
    assert_eq!(
        entry_click_action(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.house_alliances,
            &sim.team_script_vm,
            &sim.houses,
            &sim.ares_tunnels,
            gi,
            ifv,
            EntryBaseAction::Select,
            &rules
        ),
        Some(EntryClickAction::Enter)
    );
}

/// Ares 3.0 Infantry 100176E0 (hook 0x51ED8E) and Unit 1004BEA0 (hook
/// 0x74031A): a `NoManualEnter` carrier offers no passenger row, so the
/// base action stands.
#[test]
#[ignore = "slow; CI runs it"]
fn ares_no_manual_enter_carrier_offers_no_entry() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let patch = crate::rules::ini_parser::IniFile::from_str("[FV]\nNoManualEnter=yes\n");
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch(&patch)
    else {
        return;
    };
    let rules = retail.rules;
    let (sim, ifv, gi, tank) = scene(&rules);
    for actor in [gi, tank] {
        assert_eq!(
            entry_click_action(
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                &sim.interner,
                &sim.session,
                &sim.house_alliances,
                &sim.team_script_vm,
                &sim.houses,
                &sim.ares_tunnels,
                actor,
                ifv,
                EntryBaseAction::Select,
                &rules
            ),
            None
        );
    }
}

/// Ares AircraftClass_GetActionOnObject_Dock (1004C8B0, hook 0x417E16): the
/// player's Harrier over the player's Airforce Command, which its `Dock=`
/// lists and whose Helipad CAN_LOAD takes an aircraft, answers Enter; over a
/// Service Depot its `Dock=` does not list it keeps Select (stock NoEnter).
#[test]
fn ares_a_harrier_enters_its_listed_dock_and_keeps_select_elsewhere() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let Some(rules) = crate::rules::retail_ini_fixture::retail_rulesmd_rules() else {
        return;
    };
    let (mut sim, ..) = scene(&rules);
    let pad = sim
        .spawn_object("GAAIRC", "Americans", 6, 12, 0, &rules)
        .expect("airforce command");
    let depot = sim
        .spawn_object("GADEPT", "Americans", 17, 5, 0, &rules)
        .expect("service depot");
    let jet = sim
        .spawn_object("ORCA", "Americans", 10, 8, 0, &rules)
        .expect("harrier");
    let action = |target| {
        entry_click_action(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.house_alliances,
            &sim.team_script_vm,
            &sim.houses,
            &sim.ares_tunnels,
            jet,
            target,
            EntryBaseAction::Select,
            &rules,
        )
    };
    assert_eq!(action(pad), Some(EntryClickAction::Enter));
    assert_eq!(action(depot), None);
}
