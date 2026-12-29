//! Phobos `JumpjetLocomotionClass_MovementAI_EMPWobble`: whether a hovering
//! Jumpjet that is switched off still bobs, with the Phobos switch off and on.

use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::arena_fixture::rival_arena;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::movement::jumpjet_movement::jumpjet_flight::STATE_HOLD;
use crate::sim::world::command_schedule::take_due_commands;

#[derive(Clone, Copy, PartialEq)]
enum Power {
    On,
    Offline,
    Emp,
}

/// How many leptons a hovering balloon rises and falls.
fn bob_range(phobos: bool, power: Power) -> i32 {
    let phobos = if phobos { "yes" } else { "no" };
    let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[General]\nPhobos={phobos}\n[Countries]\n0=Americans\n1=Russians\n[Americans]\n[Russians]\n\
         [InfantryTypes]\n[VehicleTypes]\n0=BALL\n[AircraftTypes]\n[BuildingTypes]\n\
         [BALL]\nStrength=2000\nArmor=heavy\nSpeed=5\nJumpJet=yes\nJumpjetSpeed=15\n\
         JumpjetClimb=20\nJumpjetHeight=500\nJumpjetWobbles=0.15\nJumpjetDeviation=40\n\
         BalloonHover=yes\nROT=10\nSpeedType=Hover\nMovementZone=Fly\n\
         TechLevel=1\nOwner=Americans,Russians\n\
         Locomotor={{92612C46-F71F-11d1-AC9F-006008055BB5}}\n"
    )))
    .unwrap();
    let mut sim = rival_arena(&rules, 1);
    let owner = sim.interner.get("Americans").unwrap();
    let id = sim
        .spawn_object("BALL", "Americans", 20, 18, 0xC0, &rules)
        .unwrap();
    sim.queue_command(CommandEnvelope::new(
        owner,
        sim.session.tick(),
        Command::Move {
            entity_id: id,
            target_rx: 17,
            target_ry: 18,
        },
    ));
    let mut hovering = 0;
    let mut heights = Vec::new();
    for _ in 0..1_000 {
        let due = take_due_commands(&sim.session, &mut sim.pending_commands);
        let result = sim.advance_tick(&due, Some(&rules), None, None, 67);
        assert!(result.frame_committed, "{result:?}");
        let entity = sim.substrate.entities.get(id).unwrap();
        let hovers = entity
            .locomotor
            .as_ref()
            .and_then(|locomotor| locomotor.jumpjet_runtime())
            .is_some_and(|runtime| runtime.phase() == STATE_HOLD);
        if !hovers || entity.position.rx() != 17 {
            continue;
        }
        hovering += 1;
        if hovering > 100 {
            heights
                .push(crate::sim::movement::ground_pose::position_world_coord(&entity.position).z);
        }
        sim.substrate
            .entities
            .status_mut_for_test(id)
            .unwrap()
            .deactivated_mut_for_test()
            .latch(power == Power::Offline);
        if power == Power::Emp {
            sim.substrate
                .entities
                .get_mut(id)
                .unwrap()
                .set_emp_remaining_for_test(50);
        }
    }
    assert!(heights.len() > 200, "it hovers");
    heights.iter().max().unwrap() - heights.iter().min().unwrap()
}

#[test]
fn a_shut_down_jumpjet_hangs_still_only_with_phobos_on() {
    assert!(bob_range(false, Power::On) > 40);
    assert!(bob_range(true, Power::On) > 40);
    for (power, name) in [(Power::Offline, "offline"), (Power::Emp, "EMP")] {
        assert!(
            bob_range(false, power) > 40,
            "the original goes on bobbing, {name}"
        );
        assert_eq!(bob_range(true, power), 0, "Phobos, {name}");
    }
}
