use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::ammo::TechnoAmmo;
use crate::sim::pathfinding::PathGrid;
use crate::sim::world::Simulation;

fn installed_timers(rules: &RuleSet) -> (Simulation, u64) {
    let grid = PathGrid::new(32, 32);
    let mut sim = Simulation::with_seed(0);
    crate::sim::world::install_fixture_path_grid(&mut sim.map.path_grid, Some(&grid));
    let id = sim
        .spawn_object("TANK", "Americans", 4, 4, 64, rules)
        .unwrap();
    let object = rules.object("TANK").unwrap();
    {
        let entity = sim.substrate.entities.get_mut(id).unwrap();
        let mut ammo = TechnoAmmo::new(2);
        ammo.set_current_for_test(0);
        entity.install_ammo_for_test(Some(ammo));
        entity.start_reloading_ammo_with_rules(object, rules, 0);
    }
    sim.substrate
        .entities
        .rearm_timer_mut(id)
        .unwrap()
        .start(0, 50);
    (sim, id)
}

/// Phobos `NoRearm.*` / `NoReload.*` (`Ext/Techno/Body.Update.cpp:866-895`):
/// EMP/deactivation and Temporal holds bump the rearm and ammo-reload start
/// frames, type keys override the four `[General]` defaults, and an unset
/// type key falls back to the global.
#[test]
fn phobos_no_rearm_holds_timers_under_emp_deactivation_and_temporal() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=yes\n\
         [VehicleTypes]\n0=TANK\n1=GLOBAL\n\
         [TANK]\nStrength=200\nAmmo=2\nReload=40\nEmptyReload=40\n\
         NoRearm.UnderEMP=yes\nNoReload.UnderEMP=yes\n\
         NoRearm.Temporal=yes\nNoReload.Temporal=yes\n\
         [GLOBAL]\nStrength=200\nAmmo=2\nReload=40\nEmptyReload=40\n",
    ))
    .unwrap();
    let globals = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=yes\nNoRearm.UnderEMP=yes\nNoReload.UnderEMP=yes\n\
         NoRearm.Temporal=yes\nNoReload.Temporal=yes\n\
         [VehicleTypes]\n0=TANK\n1=GLOBAL\n\
         [TANK]\nStrength=200\nAmmo=2\nReload=40\nEmptyReload=40\n\
         [GLOBAL]\nStrength=200\nAmmo=2\nReload=40\nEmptyReload=40\n",
    ))
    .unwrap();
    let (mut sim, id) = installed_timers(&rules);
    // No EMP / deactivation yet: the timers keep counting down.
    sim.update_rearm_in_emp_state(id, &rules, 1);
    assert_eq!(
        sim.substrate
            .entities
            .rearm_timer_mut(id)
            .unwrap()
            .timer()
            .remaining(1),
        49
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .ammo_reload_timer()
            .remaining(1),
        39
    );

    // EMP holds both timers: their anchors move one frame later.
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .set_emp_remaining_for_test(10);
    sim.update_rearm_in_emp_state(id, &rules, 1);
    assert_eq!(
        sim.substrate
            .entities
            .rearm_timer_mut(id)
            .unwrap()
            .start_frame(),
        1
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .ammo_reload_timer()
            .remaining(1),
        40
    );

    // Deactivation alone takes the same branch.
    {
        let entity = sim.substrate.entities.get_mut(id).unwrap();
        entity.set_emp_remaining_for_test(0);
    }
    sim.entities_mut_for_test()
        .status_mut(id)
        .unwrap()
        .deactivated_mut_for_test()
        .set_for_test(true);
    sim.update_rearm_in_emp_state(id, &rules, 1);
    assert_eq!(
        sim.substrate
            .entities
            .rearm_timer_mut(id)
            .unwrap()
            .start_frame(),
        2
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .ammo_reload_timer()
            .remaining(1),
        41
    );

    // Temporal hold ignores EMP/deactivation and uses the Temporal keys.
    sim.entities_mut_for_test()
        .status_mut(id)
        .unwrap()
        .deactivated_mut_for_test()
        .set_for_test(false);
    sim.update_rearm_in_temporal(id, &rules, 1);
    assert_eq!(
        sim.substrate
            .entities
            .rearm_timer_mut(id)
            .unwrap()
            .start_frame(),
        3
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .ammo_reload_timer()
            .remaining(1),
        42
    );

    // An unset type key falls back to the global pair.
    let grid = PathGrid::new(32, 32);
    let mut global_sim = Simulation::with_seed(0);
    crate::sim::world::install_fixture_path_grid(&mut global_sim.map.path_grid, Some(&grid));
    let gid = global_sim
        .spawn_object("GLOBAL", "Americans", 4, 4, 64, &globals)
        .unwrap();
    let gobj = globals.object("GLOBAL").unwrap();
    {
        let entity = global_sim.substrate.entities.get_mut(gid).unwrap();
        let mut ammo = TechnoAmmo::new(2);
        ammo.set_current_for_test(0);
        entity.install_ammo_for_test(Some(ammo));
        entity.start_reloading_ammo_with_rules(gobj, &globals, 0);
        entity.set_emp_remaining_for_test(10);
    }
    global_sim
        .substrate
        .entities
        .rearm_timer_mut(gid)
        .unwrap()
        .start(0, 50);
    global_sim.update_rearm_in_emp_state(gid, &globals, 1);
    assert_eq!(
        global_sim
            .substrate
            .entities
            .rearm_timer_mut(gid)
            .unwrap()
            .start_frame(),
        1
    );
    assert_eq!(
        global_sim
            .substrate
            .entities
            .get(gid)
            .unwrap()
            .ammo_reload_timer()
            .remaining(1),
        40
    );
}

/// Phobos `IsUnderEMP` also returns true while a Unit's `DeathFrames` counter
/// runs; that state must hold both timers even with no EMP counter left.
#[test]
fn death_frame_unit_counts_as_under_emp_for_no_rearm() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=yes\n\
         [VehicleTypes]\n0=TANK\n\
         [TANK]\nStrength=200\nAmmo=2\nReload=40\nEmptyReload=40\n\
         NoRearm.UnderEMP=yes\nNoReload.UnderEMP=yes\n",
    ))
    .unwrap();
    let (mut sim, id) = installed_timers(&rules);
    {
        let entity = sim.substrate.entities.get(id).unwrap();
        assert_eq!(entity.emp_remaining(), 0);
    }
    sim.substrate
        .entities
        .unit_death_counter_mut_for_test(id)
        .unwrap()
        .set_for_test(0);
    sim.update_rearm_in_emp_state(id, &rules, 1);
    assert_eq!(
        sim.substrate
            .entities
            .rearm_timer_mut(id)
            .unwrap()
            .start_frame(),
        1
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .ammo_reload_timer()
            .remaining(1),
        40
    );
}

/// Phobos uses `TimerStruct::InProgress` (started and time left at the visit
/// frame): a ticking but expired timer is complete and must not be revived by
/// `StartTime++`.
#[test]
fn expired_ticking_timers_are_not_held() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=yes\n\
         [VehicleTypes]\n0=TANK\n\
         [TANK]\nStrength=200\nAmmo=2\nReload=5\nEmptyReload=5\n\
         NoRearm.UnderEMP=yes\nNoReload.UnderEMP=yes\n\
         NoRearm.Temporal=yes\nNoReload.Temporal=yes\n",
    ))
    .unwrap();
    let (mut sim, id) = installed_timers(&rules);
    {
        let entity = sim.substrate.entities.get_mut(id).unwrap();
        entity.set_emp_remaining_for_test(10);
    }
    sim.substrate
        .entities
        .rearm_timer_mut(id)
        .unwrap()
        .start(0, 5);
    {
        let entity = sim.substrate.entities.get_mut(id).unwrap();
        entity.start_reloading_ammo_with_rules(rules.object("TANK").unwrap(), &rules, 0);
    }
    let after_expiry = 10;
    sim.update_rearm_in_emp_state(id, &rules, after_expiry);
    assert_eq!(
        sim.substrate
            .entities
            .rearm_timer_mut(id)
            .unwrap()
            .start_frame(),
        0
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .ammo_reload_timer()
            .start_frame(),
        0
    );
    sim.update_rearm_in_temporal(id, &rules, after_expiry);
    assert_eq!(
        sim.substrate
            .entities
            .rearm_timer_mut(id)
            .unwrap()
            .start_frame(),
        0
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .ammo_reload_timer()
            .start_frame(),
        0
    );
}
