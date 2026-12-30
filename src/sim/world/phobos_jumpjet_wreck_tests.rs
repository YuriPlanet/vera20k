//! Phobos `JumpjetLocomotionClass_MovementAI_CrashSpeedFix`: how long a
//! balloon shot down over a building takes to hit it, with the Phobos switch
//! off and on. A live vehicle that a Magnetron drops falls the same way.

use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::movement::ground_pose::position_world_coord;
use crate::sim::movement::jumpjet_movement::jumpjet_flight::{STATE_CRASH, STATE_HOLD};
use crate::sim::world::command_schedule::take_due_commands;

/// The leptons per frame, on average, that a wreck with the retail Kirov's
/// rates falls from its cruise height, over a building or over open ground.
fn fall_rate(phobos: bool, building: bool) -> i32 {
    let phobos = if phobos { "yes" } else { "no" };
    let rules = RuleSet::from_ini_with_fixed_art_for_test(&clear_ground_ini(&format!(
        "[General]\nPhobos={phobos}\n[Countries]\n0=Americans\n1=Russians\n[Americans]\n[Russians]\n\
         [InfantryTypes]\n[VehicleTypes]\n0=BALL\n[AircraftTypes]\n[BuildingTypes]\n0=HALL\n\
         [HALL]\nStrength=5000\nArmor=concrete\n\
         TechLevel=1\nOwner=Americans,Russians\n\
         [BALL]\nStrength=2000\nArmor=heavy\nSpeed=5\nJumpJet=yes\nJumpjetSpeed=15\n\
         JumpjetClimb=6\nJumpjetCrash=12\nJumpjetHeight=750\nJumpjetNoWobbles=yes\n\
         BalloonHover=yes\nCrashable=yes\nROT=10\nSpeedType=Hover\nMovementZone=Fly\n\
         TechLevel=1\nOwner=Americans,Russians\n\
         Locomotor={{92612C46-F71F-11d1-AC9F-006008055BB5}}\n"
    )), &IniFile::from_str("[HALL]\nFoundation=3x3\n[BALL]\n"))
    .unwrap();
    let mut sim = rival_arena(&rules, 1);
    if building {
        sim.spawn_object("HALL", "Russians", 14, 17, 0, &rules)
            .unwrap();
    }
    let owner = sim.interner.get("Americans").unwrap();
    let id = sim
        .spawn_object("BALL", "Americans", 20, 18, 0xC0, &rules)
        .unwrap();
    sim.queue_command(CommandEnvelope::new(
        owner,
        sim.session.tick(),
        Command::Move {
            entity_id: id,
            target_rx: 15,
            target_ry: 18,
        },
    ));
    let mut falling = None;
    for _ in 0..2_000 {
        let due = take_due_commands(&sim.session, &mut sim.pending_commands);
        let result = sim.advance_tick(&due, Some(&rules), None, None, 67);
        assert!(result.frame_committed, "{result:?}");
        if let Some((height, frames)) = falling.as_mut() {
            *frames += 1;
            if !sim.substrate.entities.is_active(id) {
                return *height / *frames;
            }
            continue;
        }
        let entity = sim.substrate.entities.get(id).unwrap();
        let hovers = entity
            .locomotor
            .as_ref()
            .and_then(|locomotor| locomotor.jumpjet_runtime())
            .is_some_and(|runtime| runtime.phase() == STATE_HOLD);
        if hovers && entity.position.rx() == 15 {
            falling = Some((position_world_coord(&entity.position).z, 0));
            assert!(sim.foot_crash(
                id,
                None,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            ));
        }
    }
    panic!("the balloon did not come down");
}

#[test]
fn a_wreck_falls_through_a_building_as_fast_as_in_the_open_only_with_phobos_on() {
    let open = fall_rate(false, false);
    let original = fall_rate(false, true);
    assert!(
        original < open - 2,
        "the original slows down inside the building: {original} against {open}"
    );
    assert_eq!(fall_rate(true, false), open, "open ground");
    assert_eq!(fall_rate(true, true), open, "Phobos");
}

/// The leptons per frame, on average, that a live tank falls once a Magnetron
/// that held it over (15, 18) lets go, until it hits the building or the
/// ground there.
fn dropped_tank_fall_rate(phobos: bool, building: bool) -> i32 {
    let phobos = if phobos { "yes" } else { "no" };
    let rules = RuleSet::from_ini_with_fixed_art_for_test(&clear_ground_ini(&format!(
        "[General]\nPhobos={phobos}\n[Countries]\n0=Americans\n1=Russians\n[Americans]\n[Russians]\n\
         [InfantryTypes]\n[VehicleTypes]\n0=LIFTER\n1=TANK\n[AircraftTypes]\n[BuildingTypes]\n0=HALL\n\
         [HALL]\nStrength=5000\nArmor=concrete\nTechLevel=1\nOwner=Americans,Russians\n\
         [TANK]\nStrength=2000\nArmor=heavy\nSpeed=5\nROT=5\nSize=3\n\
         JumpjetSpeed=15\nJumpjetClimb=6\nJumpjetCrash=12\nJumpjetHeight=750\nJumpjetNoWobbles=yes\n\
         TechLevel=1\nOwner=Americans,Russians\n\
         Locomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\nMovementZone=Destroyer\n\
         [LIFTER]\nStrength=150\nArmor=light\nSpeed=5\nROT=5\nSight=10\n\
         Primary=Beam\nCanPassiveAquire=no\nTechLevel=1\nOwner=Americans,Russians\n\
         Locomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\nMovementZone=Destroyer\n\
         [Projectiles]\n0=Ray\n[Ray]\nInviso=yes\nImage=none\n\
         [Beam]\nDamage=5000\nROF=20\nRange=14\nMinimumRange=3\nSpeed=100\nProjectile=Ray\n\
         Warhead=Lift\n[Warheads]\n0=Lift\n[Lift]\nIsLocomotor=yes\n\
         Locomotor={{92612C46-F71F-11d1-AC9F-006008055BB5}}\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
    )), &IniFile::from_str("[HALL]\nFoundation=3x3\n"))
    .unwrap();
    let mut sim = rival_arena(&rules, 1);
    if building {
        sim.spawn_object("HALL", "Americans", 14, 17, 0, &rules)
            .unwrap();
    }
    let owner = sim.interner.get("Americans").unwrap();
    let lifter = sim
        .spawn_object("LIFTER", "Americans", 10, 18, 0, &rules)
        .unwrap();
    let tank = sim
        .spawn_object("TANK", "Russians", 20, 18, 0, &rules)
        .unwrap();
    sim.queue_command(CommandEnvelope::new(
        owner,
        sim.session.tick(),
        Command::Attack {
            attacker_id: lifter,
            target_id: tank,
        },
    ));
    let z = |sim: &crate::sim::world::Simulation| {
        position_world_coord(&sim.substrate.entities.get(tank).unwrap().position).z
    };
    let mut falling: Option<(i32, i32)> = None;
    let mut last = 0;
    for _ in 0..2_000 {
        let due = take_due_commands(&sim.session, &mut sim.pending_commands);
        let result = sim.advance_tick(&due, Some(&rules), None, None, 67);
        assert!(result.frame_committed, "{result:?}");
        let alive = sim.substrate.entities.is_active(tank);
        if let Some((height, frames)) = falling {
            let phase = sim.substrate.entities.get(tank).and_then(|entity| {
                let runtime = entity.locomotor.as_ref()?.jumpjet_runtime()?;
                Some(runtime.phase())
            });
            if alive && phase == Some(STATE_CRASH) {
                last = z(&sim);
                falling = Some((height, frames + 1));
                continue;
            }
            if frames == 0 {
                // The state changes on the frame after the release.
                continue;
            }
            return (height - last) / frames;
        }
        let entity = sim.substrate.entities.get(tank).unwrap();
        if sim.substrate.entities.lift(tank).swap_active() && entity.position.rx() == 15 {
            sim.release_locomotor(
                lifter,
                true,
                &rules,
                None,
                &mut crate::sim::world::FrameEffects::default(),
            );
            assert!(sim.substrate.entities.is_active(tank), "it is alive");
            falling = Some((z(&sim), 0));
        }
    }
    panic!("the tank did not come down");
}

#[test]
fn a_dropped_tank_falls_onto_a_building_as_fast_as_in_the_open_only_with_phobos_on() {
    let open = dropped_tank_fall_rate(false, false);
    let original = dropped_tank_fall_rate(false, true);
    let phobos = dropped_tank_fall_rate(true, true);
    assert_eq!(dropped_tank_fall_rate(true, false), open, "open ground");
    assert!(
        original < phobos,
        "the original falls slower over the building: {original} against {phobos}"
    );
    assert!(
        (phobos - open).abs() <= 1,
        "Phobos: {phobos} against {open}"
    );
}
