//! Turrets of vehicles without power in a match played from a CnCNet
//! recording, next to matches that are no recording.

use super::*;
use crate::rules::cncnet_client::CncnetClient::{self, V9_5_3, V9_5_4};
use crate::rules::ini_parser::IniFile;
use crate::rules::recording_rules::RecordingRules;
use crate::sim::movement::FacingClass;
use crate::sim::world::Simulation;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Loss {
    Power,
    Emp,
}

/// The turret of an idle tank whose hull faces north, aimed east when `loss`
/// strikes: 120 frames later, and again that long after it recovered.
fn turret_after(client: Option<CncnetClient>, phobos: bool, loss: Loss) -> [u16; 2] {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nGuardAreaTargetingDelay=36\n[VehicleTypes]\n0=ROBO\n\
         [ROBO]\nStrength=180\nArmor=light\nSpeed=10\nROT=5\nTurret=yes\n\
         Locomotor={4A582742-9839-11d1-B709-00A024DDAFD1}\n",
    ))
    .unwrap();
    rules.set_phobos_for_test(phobos);
    rules.set_recording_for_test(client.map(RecordingRules::new));
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
    let id = sim
        .spawn_object("ROBO", "Americans", 10, 10, 0, &rules)
        .unwrap();
    let entities = &mut sim.substrate.entities;
    entities.get_mut(id).unwrap().barrel_facing = Some(FacingClass::new(0x4000, 5));
    let strike = |sim: &mut Simulation, struck: bool| {
        let entities = &mut sim.substrate.entities;
        match loss {
            Loss::Power => entities
                .status_mut_for_test(id)
                .unwrap()
                .deactivated_mut_for_test()
                .set_for_test(struck),
            Loss::Emp => entities
                .get_mut(id)
                .unwrap()
                .set_emp_remaining_for_test(if struck { 10_000 } else { 0 }),
        }
    };
    let turret = |sim: &mut Simulation| {
        for _ in 0..120 {
            let grid = crate::sim::world::path_grid_snapshot(&sim.map.path_grid).unwrap();
            let _ = sim.advance_tick(&[], Some(&rules), Some(&grid), None, 33);
        }
        let tank = sim.substrate.entities.get(id).unwrap();
        tank.barrel_facing
            .unwrap()
            .current(sim.session.binary_frame())
    };
    strike(&mut sim, true);
    let struck = turret(&mut sim);
    strike(&mut sim, false);
    [struck, turret(&mut sim)]
}

#[test]
fn a_powerless_tanks_turret_stays_where_it_points_in_recordings() {
    for (client, phobos, loss, held) in [
        (Some(V9_5_3), true, Loss::Power, true),
        (Some(V9_5_4), true, Loss::Power, true),
        (Some(V9_5_3), true, Loss::Emp, true),
        (Some(V9_5_4), true, Loss::Emp, true),
        (Some(V9_5_3), false, Loss::Power, false),
        (Some(V9_5_3), false, Loss::Emp, false),
        (None, true, Loss::Power, false),
        (None, false, Loss::Power, false),
        (None, false, Loss::Emp, false),
    ] {
        assert_eq!(
            turret_after(client, phobos, loss),
            [if held { 0x4000 } else { 0 }, 0],
            "{client:?}, Phobos {phobos}, {loss:?}"
        );
    }
}

/// A turn that had begun runs on, and the latch that keeps the turret from
/// aiming stays set until the next update that runs.
#[test]
fn a_skipped_update_keeps_the_turn_and_its_latch() {
    let mut turret = FacingClass::new(0, 5);
    turret.set(0x4000, 100);
    let mut tank = GameEntity::test_default(1, "ROBO", "Americans", 5, 5);
    tank.barrel_facing = Some(turret);
    let latch = crate::sim::world::unit_post::TurretRotationLatch::default();
    for (halted, writes) in [(true, false), (false, true)] {
        let write = crate::sim::world::unit_post::compute_pure_unit_facing(
            &tank,
            FacingClass::new(0, 5),
            latch,
            None,
            &UnitFacingUpdate {
                halted,
                ..UnitFacingUpdate::default()
            },
            5,
            101,
            false,
            false,
        );
        assert_eq!(write.is_some(), writes, "halted {halted}");
    }
}
