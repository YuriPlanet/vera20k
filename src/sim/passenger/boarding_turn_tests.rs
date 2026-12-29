//! The rest of a vehicle's turn after it boards: `UnitClass::AI` checks only
//! IsAlive (`0x007365BB`) after its Foot AI, so the firing update
//! (`0x007365E1`) and the turret's (`0x007365E8`) still run on that frame. In
//! VERA they do in a match played from a CnCNet recording only.

use super::{BoardingArm, board_passenger};
use crate::rules::cncnet_client::CncnetClient::{self, V9_5_3, V9_5_4};
use crate::rules::recording_rules::RecordingRules;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::combat::world_fire::FireVisit;
use crate::sim::command::Command;
use crate::sim::components::NavTargetRef;
use crate::sim::mission::MissionType;
use crate::sim::movement::FacingClass;
use crate::sim::timer::CdTimer;
use crate::sim::world::{FrameEffects, Simulation};

fn rules(client: Option<CncnetClient>) -> RuleSet {
    let mut rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
        "[InfantryTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
         [VehicleTypes]\n0=TANK\n1=CARRIER\n2=WALL\n\
         [TANK]\nStrength=300\nArmor=heavy\nSpeed=6\nROT=5\nTurret=yes\nSize=3\nSight=9\n\
         OpportunityFire=yes\nPrimary=GUN\nSpeedType=Track\nMovementZone=Normal\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
         [CARRIER]\nStrength=600\nArmor=heavy\nSpeed=4\nPassengers=3\nSizeLimit=6\nSize=6\n\
         SpeedType=Track\nMovementZone=Normal\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
         [WALL]\nStrength=900\nArmor=heavy\nSpeed=0\nSpeedType=Track\n\
         [GUN]\nDamage=50\nROF=400\nRange=12\nSpeed=100\nProjectile=SHELL\nWarhead=AP\n\
         [SHELL]\nInviso=yes\nAG=yes\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("boarding rules");
    rules.set_recording_for_test(client.map(RecordingRules::new));
    rules
}

/// Drives a tank that holds an enemy in range as its target into a carrier,
/// its gun reloaded on frame `ready` (never, without one). Answers the frame
/// it boarded on, the frame it fired on and the enemy's health at the end.
fn drive_aboard(rules: &RuleSet, ready: Option<u32>) -> (u32, Option<u32>, i32) {
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 7);
    sim.set_input_delay_ticks(0);
    let carrier = sim
        .spawn_object("CARRIER", "Americans", 16, 10, 64, rules)
        .expect("carrier");
    let tank = sim
        .spawn_object("TANK", "Americans", 12, 10, 64, rules)
        .expect("tank");
    let enemy = sim
        .spawn_object("WALL", "Russians", 21, 10, 64, rules)
        .expect("enemy");
    crate::sim::arena_fixture::discover(&mut sim, enemy);
    let start = sim.session.binary_frame();
    let wait = ready.map_or(5000, |ready| ready - start);
    sim.substrate
        .entities
        .rearm_timer_mut_for_test(tank)
        .unwrap()
        .set_for_test(CdTimer::started(start as i32, wait as i32));
    let shot_before = sim.substrate.entities.last_fire_frame(tank);
    assert!(sim.apply_command(
        "Americans",
        &Command::clicked_mission(tank, MissionType::Enter, TargetKind::Entity(carrier)),
        Some(rules),
    ));
    // The order cleared the target, and Enter neither scans for one
    // (`0x006FA697..0x006FA6AA`) nor keeps a scanned one
    // (`0x006FA5E8..0x006FA640`). A target set by anything else stays, as a
    // retaliation's does under rules with `[Enter] Retaliate=yes`.
    sim.substrate
        .entities
        .attack_target_mut_for_test(tank)
        .unwrap()
        .set_for_test(Some(TargetKind::Entity(enemy)));
    let mut boarded = None;
    for _ in 0..400 {
        let frame = sim.session.binary_frame();
        sim.advance_tick(&[], Some(rules), None, None, 67);
        let rider = sim.substrate.entities.get(tank).unwrap();
        if rider.passenger_role().is_inside_transport() {
            boarded = Some(frame);
            break;
        }
    }
    let boarded = boarded.expect("the tank boards");
    assert_eq!(
        sim.substrate.entities.attack_target_of(tank),
        Some(TargetKind::Entity(enemy)),
        "the tank boards with its target"
    );
    let shot = sim.substrate.entities.last_fire_frame(tank);
    for _ in 0..40 {
        sim.advance_tick(&[], Some(rules), None, None, 67);
    }
    assert_eq!(
        sim.substrate.entities.last_fire_frame(tank),
        shot,
        "a tank shut inside has no further turn"
    );
    let shot = (shot != shot_before).then(|| shot.unwrap().frame() as u32);
    (
        boarded,
        shot,
        sim.substrate
            .entities
            .get_with_core(enemy)
            .unwrap()
            .1
            .health()
            .current(),
    )
}

/// A tank with a target whose gun is loaded on the very frame it drives into
/// a closed transport gets that shot off in a recording, and
/// none later.
#[test]
fn a_tank_fires_the_shot_that_comes_ready_as_it_boards() {
    for client in [None, Some(V9_5_3), Some(V9_5_4)] {
        let rules = rules(client);
        let (boarded, shot, health) = drive_aboard(&rules, None);
        assert_eq!((shot, health), (None, 900));
        let (again, shot, health) = drive_aboard(&rules, Some(boarded));
        assert_eq!(again, boarded);
        let expected = match client {
            None => (None, 900),
            Some(_) => (Some(boarded), 850),
        };
        assert_eq!((shot, health), expected, "{client:?}");
        let (again, shot, health) = drive_aboard(&rules, Some(boarded + 1));
        assert_eq!((again, shot, health), (boarded, None, 900));
    }
}

/// The turret's update on the boarding frame: an unfinished turn goes on and
/// sets the lock byte `+0x6AF` (`0x00736B16`); an idle turret starts toward
/// the carrier, which stays the NavCom (`0x00736BA3..0x00736BDD`), and leaves
/// the byte clear. A rider warped out before the update gets neither
/// (`0x007362FB`).
#[test]
fn a_boarded_tank_updates_its_turret_once_more() {
    for (client, turning, warped) in [
        (Some(V9_5_3), true, false),
        (Some(V9_5_4), true, false),
        (Some(V9_5_4), false, false),
        (Some(V9_5_4), false, true),
        (None, true, false),
        (None, false, false),
    ] {
        let rules = rules(client);
        let mut sim: Simulation = crate::sim::arena_fixture::rival_arena(&rules, 7);
        let carrier = sim
            .spawn_object("CARRIER", "Americans", 16, 10, 64, &rules)
            .expect("carrier");
        let tank = sim
            .spawn_object("TANK", "Americans", 16, 14, 64, &rules)
            .expect("tank");
        sim.session.set_binary_frame_for_test(200);
        let rider = sim.substrate.entities.get_mut(tank).unwrap();
        rider
            .navigation
            .set_nav_com_for_test(Some(NavTargetRef::object(carrier)));
        let mut barrel = FacingClass::new(0x4000, 5);
        if turning {
            barrel.set(0x6000, 199);
        }
        rider.barrel_facing = Some(barrel);
        assert!(board_passenger(
            &mut sim,
            &rules,
            tank,
            carrier,
            BoardingArm::UnitTransport,
            None,
            &mut FrameEffects::default(),
        ));
        if warped {
            sim.substrate
                .entities
                .status_mut(tank)
                .unwrap()
                .set_warped_out_for_test(true);
        }
        let _ = sim.commit_fire_visit(
            FireVisit::UnitTarget(tank),
            &rules,
            None,
            &mut FrameEffects::default(),
        );
        let after = sim
            .substrate
            .entities
            .get(tank)
            .unwrap()
            .barrel_facing
            .unwrap();
        // The carrier stands due north, facing 0.
        let updated = client.is_some() && !warped;
        let destination = match (turning, updated) {
            (true, _) => 0x6000,
            (false, true) => 0,
            (false, false) => 0x4000,
        };
        assert_eq!(
            (
                after.destination(),
                sim.substrate
                    .entities
                    .turret_rotation_latch(tank)
                    .unwrap()
                    .is_set()
            ),
            (destination, turning && updated),
            "{client:?} turning {turning}, warped {warped}"
        );
    }
}
