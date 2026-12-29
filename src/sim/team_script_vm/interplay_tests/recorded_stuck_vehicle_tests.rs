//! A vehicle stuck in a War Factory that is in a team, in a match played from a
//! CnCNet recording and in another (`production::recorded_stuck_units`).

use crate::rules::cncnet_client::CncnetClient;
use crate::rules::ini_parser::IniFile;
use crate::rules::recording_rules::RecordingRules;
use crate::rules::ruleset::RuleSet;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::world::Simulation;

fn rules(client: Option<CncnetClient>) -> RuleSet {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n[AircraftTypes]\n[VehicleTypes]\n0=TANK\n\
         [BuildingTypes]\n0=WEAP\n\
         [WEAP]\nStrength=1000\nFactory=UnitType\nWeaponsFactory=yes\nExitCoord=512,0,0\n\
         [TANK]\nStrength=300\nSpeed=5\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
         [Clear]\nBuildable=yes\n",
    ))
    .unwrap();
    rules.set_phobos_for_test(true);
    rules.set_recording_for_test(client.map(RecordingRules::new));
    rules
}

/// A War Factory in Guard with an own tank on its exit cell and one east of
/// it, both in one team; the second is its first radio contact if `contact`.
fn scene(rules: &RuleSet, contact: bool) -> (Simulation, u64, [u64; 2], u64) {
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 7);
    sim.spawn_object("WEAP", "Americans", 24, 24, 0, rules)
        .unwrap();
    let factory = sim
        .spawn_object("WEAP", "Russians", 8, 12, 0, rules)
        .unwrap();
    let tanks = [10, 11].map(|x| {
        sim.spawn_object("TANK", "Russians", x, 12, 0, rules)
            .unwrap()
    });
    let entities = sim.entities_mut_for_test();
    for id in [factory, tanks[0], tanks[1]] {
        let contacts = &mut entities.get_mut(id).unwrap().seldom.radio_contacts;
        contacts.set_capacity(3);
        if contact && id == factory {
            contacts.set_slot(0, tanks[1]);
        } else if contact && id == tanks[1] {
            contacts.set_slot(0, factory);
        }
    }
    entities
        .mission_mut_for_test(factory)
        .unwrap()
        .set_current_for_test(MissionId::from_known(MissionType::Guard), 0);
    let team = crate::sim::team_script_vm::join_team_for_test(&mut sim, &tanks, false, false);
    (sim, factory, tanks, team)
}

/// The vehicle the factory takes leaves its team, so the team does not order
/// it about on its way out. The other one stays in it.
#[test]
fn a_stuck_vehicle_leaves_its_team_when_the_factory_takes_it() {
    let recorded = Some(CncnetClient::V9_5_3);
    for (client, contact) in [
        (recorded, false),
        (recorded, true),
        (None, false),
        (None, true),
    ] {
        let context = format!("{client:?}, first contact {contact}");
        let rules = rules(client);
        let (mut sim, factory, tanks, team) = scene(&rules, contact);
        sim.session_mut_for_test().set_binary_frame_for_test(14);
        // Frames 14 and 15: the timer fires on the second.
        for _ in 0..2 {
            sim.advance_tick(&[], Some(&rules), None, None, 67);
        }
        let taken = tanks[usize::from(contact)];
        for tank in tanks {
            let left = client.is_some() && tank == taken;
            assert_eq!(
                sim.team_script_vm().team_of(tank),
                (!left).then_some(team),
                "{context}, tank {tank}"
            );
        }
        let linked = sim
            .entities()
            .get(factory)
            .unwrap()
            .seldom
            .radio_contacts
            .contains(taken);
        assert_eq!(linked, client.is_some() != contact, "{context}");
    }
}
