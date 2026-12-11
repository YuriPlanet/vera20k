//! The left support powers bar's click on a per-building superweapon
//! (`SuperWeaponPerBuilding=yes`): the stock SPECIAL_PLACE (0x12) with one
//! building, VERA's per-building record (0x35) naming the building with more.

use super::*;
use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
use crate::sim::command::SuperBuildingPlaceRecord;
use crate::sim::house_state::HouseState;
use crate::sim::superweapon::SuperWeaponInstance;
use crate::sim::world::Simulation;

fn fixture() -> (RuleSet, Simulation, InternedId, InternedId, u64, u64) {
    let ini = crate::sim::arena_fixture::clear_ground_ini(
        "[Countries]\n0=Americans\n[BuildingTypes]\n0=NUKES\n\
         [NUKES]\nStrength=1000\nNukeSilo=yes\nSuperWeapon=NukeSpecial\nSuperWeaponPerBuilding=yes\n\
         [SuperWeaponTypes]\n0=NukeSpecial\n\
         [NukeSpecial]\nType=MultiMissile\nRechargeTime=1\nIsPowered=no\n",
    );
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &ini,
        &IniFile::from_str("[NUKES]\nFoundation=1x1\n"),
    )
    .unwrap();
    let mut sim = Simulation::with_seed(42);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let owner = sim.intern("Americans");
    sim.houses_mut_for_test()
        .register(HouseState::new(owner, 0, None, true, 1000, 10));
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(owner));
    sim.session_mut_for_test()
        .game_options_mut_for_test()
        .super_weapons = true;
    let s1 = sim
        .spawn_object("NUKES", "Americans", 5, 5, 0, &rules)
        .unwrap();
    let s2 = sim
        .spawn_object("NUKES", "Americans", 9, 5, 0, &rules)
        .unwrap();
    let nuke = sim.interner().get("NukeSpecial").unwrap();
    let mut instance = SuperWeaponInstance::new(nuke, owner, 0);
    instance.set_is_active_for_test(true);
    instance.set_is_ready_for_test(true);
    sim.super_weapons_mut_for_test()
        .entry(owner)
        .or_default()
        .insert(nuke, instance);
    (rules, sim, owner, nuke, s1, s2)
}

fn providers(sim: &mut Simulation, owner: InternedId, nuke: InternedId, buildings: &[u64]) {
    sim.super_weapons_mut_for_test()
        .get_mut(&owner)
        .unwrap()
        .get_mut(&nuke)
        .unwrap()
        .set_providers_for_test(buildings, 900, 0);
}

/// The building a click's per-building record names, if it is one.
fn named_building(command: Option<Command>) -> Option<u64> {
    match command? {
        Command::SynchronizedRecord { record } => SuperBuildingPlaceRecord::decode(&record)
            .and_then(|event| u64::try_from(event.building_id).ok()),
        _ => None,
    }
}

#[test]
fn one_silo_launches_with_the_stock_event_and_two_name_the_silo_clicked() {
    let (rules, mut sim, owner, nuke, s1, s2) = fixture();
    providers(&mut sim, owner, nuke, &[s1]);
    assert!(matches!(
        super_weapon_click_command(&sim, &rules, owner, nuke, Some(s1), (10, 10)),
        Some(Command::LaunchSuperWeapon { .. })
    ));
    providers(&mut sim, owner, nuke, &[s1, s2]);
    // The charge owner (#1) too: it can change before the order runs.
    for silo in [s1, s2] {
        assert_eq!(
            named_building(super_weapon_click_command(
                &sim,
                &rules,
                owner,
                nuke,
                Some(silo),
                (10, 10)
            )),
            Some(silo)
        );
    }
}
