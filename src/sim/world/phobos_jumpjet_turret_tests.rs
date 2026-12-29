//! Phobos `UnitClass_UpdateRotation_TurretFacing_Jumpjet`: where the turret of
//! a hovering Jumpjet comes to rest after its flight, with the Phobos switch
//! off and on.

use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::arena_fixture::rival_arena;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::movement::jumpjet_movement::jumpjet_flight::STATE_HOLD;
use crate::sim::world::command_schedule::take_due_commands;

/// The hull and turret headings, in 1/256 turns, of a turreted flying vehicle
/// that flew west and has hovered over its destination for 100 frames.
fn headings_after_a_flight_west(phobos: bool) -> (u8, u8) {
    let phobos = if phobos { "yes" } else { "no" };
    let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[General]\nPhobos={phobos}\n[Countries]\n0=Americans\n1=Russians\n[Americans]\n[Russians]\n\
         [InfantryTypes]\n[VehicleTypes]\n0=CHOP\n[AircraftTypes]\n[BuildingTypes]\n\
         [CHOP]\nStrength=300\nArmor=none\nSpeed=12\nJumpJet=yes\nJumpjetSpeed=30\n\
         JumpjetClimb=20\nJumpjetHeight=500\nJumpjetNoWobbles=yes\nROT=5\nTurret=yes\n\
         BalloonHover=yes\nSpeedType=Hover\nMovementZone=Fly\n\
         TechLevel=1\nOwner=Americans,Russians\n\
         Locomotor={{92612C46-F71F-11d1-AC9F-006008055BB5}}\n"
    )))
    .unwrap();
    let mut sim = rival_arena(&rules, 1);
    let owner = sim.interner.get("Americans").unwrap();
    let id = sim
        .spawn_object("CHOP", "Americans", 20, 18, 0xC0, &rules)
        .unwrap();
    sim.queue_command(CommandEnvelope::new(
        owner,
        sim.session.tick(),
        Command::Move {
            entity_id: id,
            target_rx: 8,
            target_ry: 18,
        },
    ));
    let mut hovering = 0;
    for _ in 0..1_000 {
        let due = take_due_commands(&sim.session, &mut sim.pending_commands);
        let result = sim.advance_tick(&due, Some(&rules), None, None, 67);
        assert!(result.frame_committed, "{result:?}");
        let entity = sim.substrate.entities.get(id).unwrap();
        let holds = entity
            .locomotor
            .as_ref()
            .and_then(|locomotor| locomotor.jumpjet_runtime())
            .is_some_and(|runtime| runtime.phase() == STATE_HOLD);
        hovering += u32::from(holds && entity.position.rx() == 8);
        if hovering == 100 {
            let frame = sim.session.binary_frame();
            let hull = sim
                .substrate
                .entities
                .body_facing_current(id, frame)
                .unwrap();
            let turret = entity.barrel_facing.as_ref().unwrap().current(frame);
            return ((hull >> 8) as u8, (turret >> 8) as u8);
        }
    }
    panic!("the flight did not end in a hover");
}

#[test]
fn a_hovering_jumpjets_turret_rests_on_the_hull_only_with_phobos_on() {
    let (hull, turret) = headings_after_a_flight_west(false);
    assert!((0xA0..=0xE0).contains(&hull), "it flew west: {hull:02X}");
    assert!(
        turret.abs_diff(0x40) <= 1,
        "the original's turret turns east: {turret:02X}"
    );
    let (hull, turret) = headings_after_a_flight_west(true);
    assert!((0xA0..=0xE0).contains(&hull), "it flew west: {hull:02X}");
    assert_eq!(turret, hull, "Phobos rests the turret on the hull");
}
