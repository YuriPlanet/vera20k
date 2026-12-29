//! The hidden-unit marker (`[General] Behind=`) of passengers who shoot out of
//! an open-topped vehicle, in recordings and in other matches.

use super::{BoardingArm, board_passenger};
use crate::rules::art_data::ArtRegistry;
use crate::rules::cncnet_client::CncnetClient::{self, V9_5_3, V9_5_4};
use crate::rules::ini_parser::IniFile;
use crate::rules::recording_rules::RecordingRules;
use crate::rules::ruleset::RuleSet;
use crate::sim::world::FrameEffects;

fn rules() -> RuleSet {
    let art = IniFile::from_str(
        "[BEHIND]\nNormalized=yes\n\
         [GACNST]\nFoundation=4x4\nHeight=4\nOccupyHeight=4\nCanHideThings=yes\n",
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(
            "[General]\nBehind=BEHIND\n[Animations]\n0=BEHIND\n[AircraftTypes]\n\
             [InfantryTypes]\n0=E1\n[VehicleTypes]\n0=OPEN\n1=SHUT\n[BuildingTypes]\n0=GACNST\n\
             [E1]\nStrength=125\nSpeed=4\nSize=1\nSpeedType=Foot\n\
             Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
             [OPEN]\nStrength=600\nSpeed=4\nPassengers=5\nSizeLimit=6\nOpenTopped=yes\n\
             SpeedType=Track\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
             [SHUT]\nStrength=600\nSpeed=4\nPassengers=5\nSizeLimit=6\n\
             SpeedType=Track\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
             [GACNST]\nStrength=1000\nSight=8\n",
        ),
        &art,
    )
    .unwrap();
    let mut registry = ArtRegistry::from_ini(&art);
    registry.bind_anim_frame_count_for_test("BEHIND", 1);
    rules.install_art_data(registry);
    rules
}

/// Whether a vehicle hidden behind a yard and its passenger each have a marker
/// at some time in ten frames; one plays only once and is then made again.
fn markers(client: Option<CncnetClient>, ares: bool, vehicle: &str) -> [bool; 2] {
    let mut rules = rules();
    rules.set_ares_for_test(ares);
    rules.set_recording_for_test(client.map(RecordingRules::new));
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 7, 32);
    let mut spawn = |name, x, y| {
        sim.spawn_object(name, "Americans", x, y, 0, &rules)
            .unwrap()
    };
    spawn("GACNST", 12, 16);
    let carrier = spawn(vehicle, 11, 15);
    let rider = spawn("E1", 11, 16);
    assert!(board_passenger(
        &mut sim,
        &rules,
        rider,
        carrier,
        BoardingArm::InfantryTransport,
        None,
        &mut FrameEffects::default(),
    ));
    let mut marked = [false; 2];
    for _ in 0..10 {
        let grid = crate::sim::world::path_grid_snapshot(&sim.map.path_grid).unwrap();
        let _ = sim.advance_tick(&[], Some(&rules), Some(&grid), None, 33);
        for (marked, id) in marked.iter_mut().zip([carrier, rider]) {
            let entity = sim.substrate.entities.get(id).unwrap();
            *marked |= entity.behind_anim().is_some();
        }
    }
    marked
}

#[test]
fn a_recordings_open_topped_riders_have_no_marker_of_their_own() {
    for client in [None, Some(V9_5_3), Some(V9_5_4)] {
        for ares in [false, true] {
            assert_eq!(
                markers(client, ares, "OPEN"),
                [true, client.is_none() || !ares],
                "{client:?}, Ares {ares}"
            );
            assert_eq!(markers(client, ares, "SHUT"), [true, false]);
        }
    }
}
