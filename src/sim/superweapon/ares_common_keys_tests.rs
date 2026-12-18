//! Ares SWTypeExt charge-drain keys, SW.AlwaysGranted and the Battery and
//! Protect types through the production rules reader, Grant, ClickFire,
//! SuperClass::AI and House power owners. Expected boundaries follow the
//! installed Ares bodies cited beside the code; no native execution corpus.

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::RulesLayerStack;
use crate::sim::world::intern_rule_type_ids;

fn rules(extra: &str) -> RuleSet {
    let ini = crate::sim::arena_fixture::clear_ground_ini(&format!(
        "[Countries]\n0=Americans\n1=Russians\n\
         [BuildingTypes]\n0=PLANT\n\
         [PLANT]\nStrength=1000\nTurret=no\nSight=0\nPower=-100\nPowered=yes\n\
         [VehicleTypes]\n0=TANK\n[TANK]\nStrength=100\nSight=0\n\
         [Warheads]\n0=Payload\n[Payload]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         {extra}"
    ));
    let art = IniFile::from_str("[PLANT]\nFoundation=1x1\n");
    let processed = RulesLayerStack::new(ini)
        .process_with_fixed_art(&art)
        .unwrap();
    RuleSet::from_processed_rules(&processed).unwrap()
}

fn scene(rules: &RuleSet, name: &str) -> (Simulation, InternedId, InternedId) {
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 29);
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    let owner = sim.interner.get("Americans").unwrap();
    for house in ["Americans", "Russians"] {
        let house = sim.interner.get(house).unwrap();
        construct_house_supers(
            &mut sim.interner,
            &mut sim.native_unique_ids,
            &mut sim.super_weapons,
            sim.session.binary_frame(),
            rules,
            house,
            false,
        );
    }
    let sw = sim.interner.get(name).unwrap();
    (sim, owner, sw)
}

/// `SW.TimerVisibility` (10033370) through IsTimerVisible (10032E80, hook
/// 0x6D49D1): the owner sees every timer, another player only those whose
/// mask has the enemies bit, and an observer those with the allies bit.
#[test]
fn ares_timer_visibility_hides_an_owner_only_timer_from_other_players() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = rules(
        "[SuperWeaponTypes]\n0=Mine\n1=Open\n2=Team\n\
         [Mine]\nRechargeTime=1\nSW.TimerVisibility=owner\n\
         [Open]\nRechargeTime=1\n\
         [Team]\nRechargeTime=1\nSW.TimerVisibility=team\n",
    );
    let (mut sim, owner, mine) = scene(&rules, "Mine");
    let open = sim.interner.get("Open").unwrap();
    let team = sim.interner.get("Team").unwrap();
    let enemy = sim.interner.get("Russians").unwrap();
    let seen = |sim: &Simulation| {
        [mine, open, team].map(|sw| {
            ares_timer_visible(
                &sim.interner,
                &sim.session,
                &sim.house_alliances,
                &rules,
                SuperTimerView::for_test(owner, sw, 0, false, 0, 0),
            )
        })
    };
    sim.session.set_current_house_for_test(Some(owner));
    assert_eq!(seen(&sim), [true, true, true]);
    sim.session.set_current_house_for_test(Some(enemy));
    assert_eq!(seen(&sim), [false, true, false]);
    sim.session.install_multiplayer_house_identity(
        crate::skirmish_modes::MpModeClass::Battle,
        vec![enemy],
    );
    assert_eq!(seen(&sim), [false, true, true]);
}

#[test]
fn ares_timer_visibility_treats_live_watch_and_replay_observers_as_observers() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = rules(
        "[SuperWeaponTypes]\n0=Mine\n1=Open\n2=Team\n\
         [Mine]\nRechargeTime=1\nSW.TimerVisibility=owner\n\
         [Open]\nRechargeTime=1\n\
         [Team]\nRechargeTime=1\nSW.TimerVisibility=team\n",
    );
    let (mut sim, owner, mine) = scene(&rules, "Mine");
    let open = sim.interner.get("Open").unwrap();
    let team = sim.interner.get("Team").unwrap();
    let enemy = sim.interner.get("Russians").unwrap();
    let seen = |sim: &Simulation| {
        [mine, open, team].map(|sw| {
            ares_timer_visible(
                &sim.interner,
                &sim.session,
                &sim.house_alliances,
                &rules,
                SuperTimerView::for_test(owner, sw, 0, false, 0, 0),
            )
        })
    };

    // Following an enemy player hides team-only timers.
    sim.houses
        .get_mut(&enemy)
        .unwrap()
        .set_is_human_for_test(true);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Wol);
    sim.session.set_current_house_for_test(Some(enemy));
    sim.install_watcher();
    assert_eq!(seen(&sim), [false, true, false]);

    // Live-watch Observer Mode sees team-visibility timers (allies mask).
    assert!(sim.observe());
    assert_eq!(seen(&sim), [false, true, true]);

    // Tabbing back to an enemy player restores that player's visibility.
    assert!(sim.follow_house(enemy));
    assert_eq!(seen(&sim), [false, true, false]);

    // Replay observer view uses the same observer visibility rule.
    sim.set_replay_observer(true);
    assert_eq!(seen(&sim), [false, true, true]);
    sim.set_replay_observer(false);
    assert_eq!(seen(&sim), [false, true, false]);
}
