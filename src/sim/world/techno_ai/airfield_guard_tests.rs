//! `BuildingClass::Mission_Guard`'s contact scan (`0x00449839..0x0044994A`)
//! for an airfield, with and without Phobos.

use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::world::Simulation;

/// Whether an airfield's Guard visit queues Repair for an undamaged, fully
/// loaded aircraft in its second contact slot. The first slot stays empty, so
/// the reload query (`0x00449970`) finds nobody to ask.
fn guard_queues_repair(phobos: bool, plane_mission: MissionType, height: i32) -> bool {
    let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[General]\nPhobos={phobos}\n\
         [AircraftTypes]\n0=ORCA\n[BuildingTypes]\n0=GAAIRC\n\
         [ORCA]\nStrength=150\nSpeed=14\nAmmo=1\nLandable=yes\nAirportBound=yes\n\
         Fighter=yes\nDock=GAAIRC\nLocomotor={{4A582746-9839-11D1-B709-00A024DDAFD1}}\n\
         [GAAIRC]\nStrength=1000\nFoundation=2x2\nHelipad=yes\nUnitReload=yes\n\
         NumberOfDocks=4\nHasStupidGuardMode=no\n",
    )))
    .unwrap();
    assert_eq!(rules.phobos(), phobos);
    let mut sim = Simulation::new();
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            owner, 0, None, true, 0, 10,
        ));
    let field = sim
        .spawn_object("GAAIRC", "Americans", 10, 10, 0, &rules)
        .unwrap();
    // More than 64 leptons from the airfield's centre.
    let plane = sim
        .spawn_object("ORCA", "Americans", 13, 10, 0, &rules)
        .unwrap();
    // The scan needs status 1, on a frame the Guard visit is due.
    let due = (0..300).any(|_| {
        let guard = sim.substrate.entities.mission(field).unwrap();
        let timer = guard.dispatch_timer();
        let due = guard.handler_state() == 1
            && timer.start_frame() + timer.delay() <= sim.session.binary_frame() as i32;
        if !due {
            sim.advance_tick(&[], Some(&rules), None, None, 33);
        }
        due
    });
    assert!(due, "the airfield reaches its contact scan");
    let entities = &mut sim.substrate.entities;
    for (id, capacity, slot, contact) in [(field, 4, 1, plane), (plane, 1, 0, field)] {
        let contacts = &mut entities.get_mut(id).unwrap().seldom.radio_contacts;
        contacts.set_capacity(capacity);
        contacts.set_slot(slot, contact);
    }
    entities
        .mission_mut_for_test(plane)
        .unwrap()
        .set_current_for_test(MissionId::from_known(plane_mission), 7);
    if height > 0 {
        entities
            .get_mut(plane)
            .unwrap()
            .position
            .set_exact_z_leptons_for_test(Some(height));
    }
    sim.advance_tick(&[], Some(&rules), None, None, 33);
    sim.substrate.entities.mission(field).unwrap().effective()
        == MissionId::from_known(MissionType::Repair)
}

/// Phobos `BuildingClass_Mission_Guard_UnitReload` (hook `0x44985B`): the
/// Enter and distance checks are for aircraft in the air alone.
#[test]
fn an_airfield_guard_takes_a_grounded_contact_in_any_slot_with_phobos() {
    for phobos in [false, true] {
        assert_eq!(
            guard_queues_repair(phobos, MissionType::Guard, 0),
            phobos,
            "on the ground on Guard, Phobos={phobos}"
        );
        assert_eq!(
            guard_queues_repair(phobos, MissionType::Enter, 0),
            phobos,
            "on the ground on Enter but beyond 64 leptons, Phobos={phobos}"
        );
        for mission in [MissionType::Guard, MissionType::Enter] {
            assert!(
                !guard_queues_repair(phobos, mission, 800),
                "in the air on {mission:?}, Phobos={phobos}"
            );
        }
    }
}
