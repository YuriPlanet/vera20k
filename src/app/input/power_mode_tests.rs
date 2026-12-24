//! Power mode's target test: DetermineAction's power arm (`0x00692815`) and
//! Ares 3.0's replacement (`1005C790`, hook `0x0069281E`).

use super::admits;
use crate::app::match_runtime::session::SessionMode;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::Command;
use crate::sim::world::Simulation;

fn scene(ares: bool) -> (Simulation, RuleSet) {
    let _way = crate::rules::ares_switch::read_ares_way(ares);
    let permission = if ares { "TogglePowerAllowed=yes" } else { "" };
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&format!(
        "[General]\n{permission}\n\
         [BuildingTypes]\n0=DRAIN\n1=POWERED\n2=PLANT\n3=FIXED\n\
         [DRAIN]\nStrength=750\nPower=-50\n\
         [POWERED]\nStrength=750\nPowered=yes\n\
         [PLANT]\nStrength=750\nPower=100\n\
         [FIXED]\nStrength=750\nPower=-50\nTogglePower=no\n"
    )))
    .unwrap();
    assert_eq!(rules.ares(), ares);
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
    let player = sim.interner().get("Americans").unwrap();
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(player));
    (sim, rules)
}

/// `CanTogglePower` (`0x0069286F..0x00692893`) and the owner test: a drain
/// or `Powered=`, with `TogglePower=`, on the player's own building.
#[test]
fn power_mode_takes_the_players_consumers_and_powered_buildings() {
    let (mut sim, rules) = scene(true);
    let mut admitted = |type_id: &str, owner: &str, x: u16| {
        let id = sim.spawn_object(type_id, owner, x, 8, 0, &rules).unwrap();
        admits(&sim, &rules, id)
    };
    assert!(admitted("DRAIN", "Americans", 4));
    assert!(admitted("POWERED", "Americans", 8));
    assert!(!admitted("PLANT", "Americans", 12), "no drain, not Powered");
    assert!(!admitted("FIXED", "Americans", 16), "TogglePower=no");
    assert!(!admitted("DRAIN", "Russians", 20), "another House's");
}

/// Ares' arm alone refuses a building under EMP (vt+0x37C).
#[test]
fn only_ares_refuses_a_building_under_emp() {
    for ares in [false, true] {
        let (mut sim, rules) = scene(ares);
        let id = sim
            .spawn_object("DRAIN", "Americans", 8, 8, 0, &rules)
            .unwrap();
        sim.entity_mut_for_test(id)
            .unwrap()
            .set_emp_remaining_for_test(30);
        assert_eq!(admits(&sim, &rules, id), !ares, "ares {ares}");
    }
}

#[test]
fn offline_power_shortcut_keeps_ares_and_network_rules() {
    let rules_for = |ares, allow| {
        let _way = crate::rules::ares_switch::read_ares_way(ares);
        let text = format!("[General]\n{allow}\n[BuildingTypes]\n0=GRID\n[GRID]\nPower=-50\n");
        RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&text)).unwrap()
    };
    let stock = rules_for(false, "");
    let allowed = rules_for(true, "TogglePowerAllowed=yes");
    let disabled = rules_for(true, "TogglePowerAllowed=no");
    assert!(!stock.ares());
    assert!(allowed.ares() && disabled.ares());
    for mode in [
        SessionMode::Campaign,
        SessionMode::Skirmish,
        SessionMode::Lan,
        SessionMode::Wol,
        SessionMode::Other,
    ] {
        let offline = matches!(mode, SessionMode::Campaign | SessionMode::Skirmish);
        assert_eq!(super::command_allowed(&stock, mode, false, false), offline);
        assert!(!super::command_allowed(&stock, mode, true, false));
        assert!(!super::command_allowed(&stock, mode, false, true));
        assert!(super::command_allowed(&allowed, mode, !offline, false));
        assert!(!super::command_allowed(&disabled, mode, !offline, false));
        assert!(!super::command_allowed(&allowed, mode, false, true));
    }
}

#[test]
fn offline_power_shortcut_switches_a_consumer_without_enabling_ares() {
    let (mut sim, rules) = scene(false);
    let consumer = sim
        .spawn_object("DRAIN", "Americans", 4, 8, 0, &rules)
        .unwrap();
    let plant = sim
        .spawn_object("PLANT", "Americans", 8, 8, 0, &rules)
        .unwrap();
    let enemy = sim
        .spawn_object("DRAIN", "Russians", 12, 8, 0, &rules)
        .unwrap();
    let fixed = sim
        .spawn_object("FIXED", "Americans", 16, 8, 0, &rules)
        .unwrap();
    for id in [plant, enemy, fixed] {
        assert!(!admits(&sim, &rules, id));
    }
    for on in [false, true] {
        assert!(admits(&sim, &rules, consumer));
        assert_ne!(sim.entities().get(consumer).unwrap().building_online(), on);
        let command = Command::SetBuildingOnLine {
            entity_id: consumer,
            on,
        };
        assert!(sim.apply_command("Americans", &command, Some(&rules)));
        assert_eq!(sim.entities().get(consumer).unwrap().building_online(), on);
    }
}

#[test]
fn campaign_player_control_ally_admits_power_mode_while_skirmish_rejects() {
    use crate::sim::house_state::HouseState;
    use crate::sim::scenario_session::ScenarioGameMode;

    for (mode, expected) in [
        (ScenarioGameMode::Campaign, true),
        (ScenarioGameMode::Skirmish, false),
    ] {
        let (mut sim, rules) = scene(false);
        sim.session_mut_for_test().set_game_mode(mode);
        let ally = sim.intern("British");
        let mut ally_house = HouseState::new(ally, 2, None, false, 1000, 10);
        ally_house.set_player_control_for_test(true);
        sim.houses_mut_for_test().register(ally_house);

        let ally_building = sim
            .spawn_object("DRAIN", "British", 20, 8, 0, &rules)
            .unwrap();
        assert_eq!(
            admits(&sim, &rules, ally_building),
            expected,
            "mode={mode:?}"
        );
        assert_eq!(
            crate::app::match_runtime::tactical_queries::local_has_manageable_building(&sim),
            expected,
            "manageable building presence for mode={mode:?}"
        );
        if expected {
            assert!(sim.apply_command(
                "Americans",
                &Command::SetBuildingOnLine {
                    entity_id: ally_building,
                    on: false,
                },
                Some(&rules),
            ));
            assert!(
                !sim.entities()
                    .get(ally_building)
                    .unwrap()
                    .building_online()
            );
        }
    }
}
