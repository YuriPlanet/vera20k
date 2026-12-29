//! Phobos 0.4.0.2's timer for vehicles stuck in a War Factory
//! (`recorded_stuck_units`), next to matches that are no recording.

use super::*;
use crate::rules::cncnet_client::CncnetClient::{self, V9_5_3, V9_5_4};
use crate::rules::recording_rules::RecordingRules;
use crate::sim::world::{intern_rule_type_ids, path_grid_snapshot};

fn war_factory_rules() -> String {
    AI_LIMIT_RULES_TAIL
        .replace("{TAIL}", "")
        .replace("[WEAP]", "[WEAP]\nWeaponsFactory=yes\nExitCoord=512,0,0")
}

fn set_mission(f: &mut Fixture, id: u64, mission: crate::sim::mission::MissionType, state: u32) {
    f.sim
        .substrate
        .entities
        .mission_mut_for_test(id)
        .unwrap()
        .set_current_for_test(crate::sim::mission::MissionId::from_known(mission), state);
}

/// A War Factory at (8, 12) with idle own tanks on its exit cell and the cell
/// east of it, on a frame the timer fires.
fn stuck_fixture(client: Option<CncnetClient>) -> (Fixture, u64, u64, u64) {
    let (mut f, _, factory) = two_war_factories(fixture_with(&war_factory_rules()));
    f.rules.set_phobos_for_test(true);
    f.rules
        .set_recording_for_test(client.map(RecordingRules::new));
    let tanks = [10, 11].map(|x| {
        f.sim
            .spawn_object("TANK", "AIHouse", x, 12, 0, &f.rules)
            .unwrap()
    });
    for id in [tanks[0], tanks[1], factory] {
        f.sim
            .substrate
            .entities
            .get_mut(id)
            .unwrap()
            .seldom
            .radio_contacts
            .set_capacity(3);
    }
    set_mission(&mut f, factory, crate::sim::mission::MissionType::Guard, 0);
    f.sim.session.set_binary_frame_for_test(15);
    (f, factory, tanks[0], tanks[1])
}

/// The factory's first contact, and whether it queues Unload.
fn release_result(f: &Fixture, factory: u64) -> (Option<u64>, bool) {
    let entities = &f.sim.substrate.entities;
    (
        entities.get(factory).unwrap().seldom.radio_contacts.slot(0),
        entities.mission(factory).unwrap().queued().known()
            == Some(crate::sim::mission::MissionType::Unload),
    )
}

#[test]
fn a_stuck_vehicle_is_linked_for_another_unload_only_on_the_timer() {
    use crate::sim::mission::MissionType::{Construction, Guard, Unload};
    // Which tank is linked: 1 on the exit cell, 2 east of it, 0 neither.
    for (client, phobos, frame, mission, state, height, linked) in [
        (Some(V9_5_3), true, 15, Guard, 0, 0, 1),
        (Some(V9_5_4), true, 30, Guard, 0, 104, 1),
        (Some(V9_5_3), true, 15, Guard, 0, 105, 2),
        (Some(V9_5_4), true, 15, Guard, 0, -1, 2),
        (Some(V9_5_3), true, 15, Unload, 1, 0, 1),
        (Some(V9_5_3), true, 15, Unload, 0, 0, 0),
        (Some(V9_5_3), true, 15, Unload, 2, 0, 0),
        (Some(V9_5_3), true, 15, Construction, 0, 0, 0),
        (Some(V9_5_3), true, 14, Guard, 0, 0, 0),
        (Some(V9_5_3), false, 15, Guard, 0, 0, 0),
        (None, true, 15, Guard, 0, 0, 0),
        (None, true, 15, Unload, 1, 0, 0),
    ] {
        let (mut f, factory, exit, east) = stuck_fixture(client);
        f.rules.set_phobos_for_test(phobos);
        f.sim.session.set_binary_frame_for_test(frame);
        set_mission(&mut f, factory, mission, state);
        f.sim
            .substrate
            .entities
            .get_mut(exit)
            .unwrap()
            .position
            .set_exact_z_leptons_for_test(Some(height));
        ai_limit_visit(&mut f, factory);
        let expected = [None, Some(exit), Some(east)][linked];
        assert_eq!(
            release_result(&f, factory),
            (expected, linked != 0),
            "{client:?}, Phobos {phobos}, frame {frame}, {mission:?} {state}, height {height}"
        );
    }
}

#[test]
fn a_stuck_vehicle_scan_leaves_out_other_factories_and_vehicles() {
    use crate::sim::mission::{MissionId, MissionType};
    for case in [
        "queued unload",
        "limbo",
        "naval",
        "no war factory",
        "other owner",
        "tethered",
    ] {
        let (mut f, factory, exit, east) = stuck_fixture(Some(V9_5_3));
        let enemy = f.sim.interner.intern("Enemy");
        let entities = &mut f.sim.substrate.entities;
        let mut linked = None;
        match case {
            "queued unload" => entities
                .mission_mut_for_test(factory)
                .unwrap()
                .write_queue_and_clear_b8(MissionId::from_known(MissionType::Unload)),
            "limbo" => entities
                .status_mut_for_test(factory)
                .unwrap()
                .lifecycle_mut_for_test()
                .set_in_limbo_for_test(true),
            "naval" => f.rules.object_mut_for_test("WEAP").unwrap().naval = true,
            "no war factory" => {
                f.rules.object_mut_for_test("WEAP").unwrap().weapons_factory = false;
            }
            "other owner" => {
                entities.get_mut(exit).unwrap().set_owner_for_test(enemy);
                linked = Some(east);
            }
            _ => {
                entities.get_mut(exit).unwrap().attach_tether(factory);
                linked = Some(east);
            }
        }
        ai_limit_visit(&mut f, factory);
        assert_eq!(release_result(&f, factory).0, linked, "{case}");
    }
}

/// The factory's first contact goes first: standing still and untethered it
/// is let go to Guard. Any other contact stays, and the scan runs.
#[test]
fn a_stopped_contact_is_let_go_before_the_exit_cells_are_read() {
    use crate::sim::mission::MissionType;
    for case in ["stopped", "moving", "tethered"] {
        let (mut f, factory, exit, east) = stuck_fixture(Some(V9_5_3));
        set_mission(&mut f, east, MissionType::Move, 0);
        let entities = &mut f.sim.substrate.entities;
        for (from, to) in [(factory, east), (east, factory)] {
            entities
                .get_mut(from)
                .unwrap()
                .seldom
                .radio_contacts
                .set_slot(0, to);
        }
        let unit = entities.get_mut(east).unwrap();
        match case {
            "moving" => unit
                .foot_speed
                .set_speed_fraction(crate::util::fixed_math::SIM_ONE),
            "tethered" => unit.attach_tether(factory),
            _ => {}
        }
        ai_limit_visit(&mut f, factory);
        let entities = &f.sim.substrate.entities;
        let contacts = &entities.get(factory).unwrap().seldom.radio_contacts;
        let stopped = case == "stopped";
        assert_eq!(contacts.contains(east), !stopped, "{case}");
        assert_eq!(contacts.contains(exit), !stopped, "{case}");
        assert_eq!(
            entities.mission(east).unwrap().queued().known() == Some(MissionType::Guard),
            stopped,
            "{case}"
        );
    }
}
