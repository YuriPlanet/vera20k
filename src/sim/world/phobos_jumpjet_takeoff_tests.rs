//! Phobos `JumpjetLocomotionClass_Unlimbo`: the heading a Jumpjet has on its
//! first take-off, with the Phobos switch off (the original's snap to the
//! locomotor's link-time east) and on.

use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::arena_fixture::rival_arena;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::movement::jumpjet_movement::jumpjet_flight::STATE_GROUND;
use crate::sim::world::Simulation;
use crate::sim::world::command_schedule::take_due_commands;

const WEST: u8 = 0xC0;
const EAST: u16 = 0x4000;

/// A flying infantryman and a flying vehicle with the retail Rocketeer's and
/// Nighthawk's locomotor keys.
fn rules(phobos: bool) -> RuleSet {
    let jumpjet = "Strength=125\nArmor=none\nSpeed=9\nJumpJet=yes\nJumpjetSpeed=30\n\
         JumpjetClimb=20\nJumpjetHeight=500\nJumpjetNoWobbles=yes\nROT=5\n\
         SpeedType=Hover\nMovementZone=Fly\nTechLevel=1\nOwner=Americans,Russians\n\
         Locomotor={92612C46-F71F-11d1-AC9F-006008055BB5}\n";
    let phobos = if phobos { "yes" } else { "no" };
    RuleSet::from_ini(&IniFile::from_str(&format!(
        "[General]\nPhobos={phobos}\n[Countries]\n0=Americans\n1=Russians\n[Americans]\n[Russians]\n\
         [InfantryTypes]\n0=ROCK\n[VehicleTypes]\n0=HAWK\n[AircraftTypes]\n[BuildingTypes]\n\
         [ROCK]\n{jumpjet}BalloonHover=yes\n[HAWK]\n{jumpjet}"
    )))
    .unwrap()
}

fn heading(sim: &Simulation, id: u64) -> u16 {
    let frame = sim.session.binary_frame();
    sim.substrate
        .entities
        .body_facing_current(id, frame)
        .unwrap()
}

/// `name` stands facing west and is ordered to fly west. Its body heading on
/// every frame up to the first one off the ground, then for ten more.
fn headings_through_takeoff(name: &str, phobos: bool) -> Vec<u16> {
    let rules = rules(phobos);
    let mut sim = rival_arena(&rules, 1);
    let owner = sim.interner.get("Americans").unwrap();
    let id = sim
        .spawn_object(name, "Americans", 20, 18, WEST, &rules)
        .unwrap();
    assert_eq!(heading(&sim, id), u16::from(WEST) << 8);
    sim.queue_command(CommandEnvelope::new(
        owner,
        sim.session.tick(),
        Command::Move {
            entity_id: id,
            target_rx: 8,
            target_ry: 18,
        },
    ));
    let mut headings = Vec::new();
    let mut airborne = 0;
    for _ in 0..60 {
        let due = take_due_commands(&sim.session, &mut sim.pending_commands);
        let result = sim.advance_tick(&due, Some(&rules), None, None, 67);
        assert!(result.frame_committed, "{result:?}");
        headings.push(heading(&sim, id));
        let phase = sim
            .substrate
            .entities
            .get(id)
            .and_then(|entity| entity.locomotor.as_ref())
            .and_then(|locomotor| locomotor.jumpjet_runtime())
            .unwrap()
            .phase();
        airborne += u32::from(phase != STATE_GROUND);
        if airborne == 10 {
            return headings;
        }
    }
    panic!("{name} did not take off");
}

#[test]
fn a_first_takeoff_keeps_the_heading_only_with_phobos_on() {
    for name in ["ROCK", "HAWK"] {
        let original = headings_through_takeoff(name, false);
        assert!(
            original.contains(&EAST),
            "{name}: the original snaps east first: {original:04X?}"
        );
        let phobos = headings_through_takeoff(name, true);
        assert!(
            phobos
                .iter()
                .all(|&heading| heading.abs_diff(u16::from(WEST) << 8) < 0x100),
            "{name}: Phobos starts from the body's heading: {phobos:04X?}"
        );
    }
}
