//! An infantryman refused at the door of a transport or a `Tunnel=` building
//! (`0x0051A488`), with the Phobos switch off and on (hook `0x0051D45B`).

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::mission::MissionDispatchTimer;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::movement::answered_process;
use crate::sim::radio::{self, RadioPayload, RadioResponse};

const DOOR: (u16, u16) = (16, 16);

fn rules(phobos: bool) -> RuleSet {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(
            "[Countries]\n0=Americans\n1=Russians\n[Americans]\n[Russians]\n\
             [TunnelTypes]\n0=Net\n[Net]\nPassengers=0\n\
             [BuildingTypes]\n0=TUNA\n\
             [TUNA]\nStrength=500\nTunnel=Net\nSizeLimit=15\n\
             [InfantryTypes]\n0=WALKER\n1=FLYER\n2=WARPER\n\
             [WALKER]\nStrength=125\nSpeed=4\nSize=1\nOwner=Americans\n\
             Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
             [FLYER]\nStrength=125\nSpeed=9\nSize=1\nOwner=Americans\nJumpJet=yes\n\
             Locomotor={92612C46-F71F-11d1-AC9F-006008055BB5}\n\
             [WARPER]\nStrength=125\nSpeed=4\nSize=1\nOwner=Americans\nTeleporter=yes\n\
             Locomotor={4A582747-9839-11d1-B709-00A024DDAFD1}\n\
             [VehicleTypes]\n0=APC\n1=TANK\n\
             [APC]\nStrength=300\nSpeed=6\nPassengers=1\nSizeLimit=2\nOwner=Americans\n\
             Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
             [TANK]\nStrength=300\nSpeed=6\nOwner=Americans\n\
             Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
        ),
        &IniFile::from_str("[TUNA]\nFoundation=1x1\n"),
    )
    .unwrap();
    rules.set_phobos_for_test(phobos);
    rules
}

fn arena(rules: &RuleSet) -> Simulation {
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 3);
    crate::sim::world::intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    sim
}

/// The refused man's Process calls in his arrival, his new destination and the
/// random numbers after it.
fn refusal(phobos: bool, kind: &str, door: &str) -> (Vec<u64>, u64, NavTargetRef, String) {
    let rules = rules(phobos);
    let mut sim = arena(&rules);
    let mut spawn = |kind, x| {
        sim.spawn_object(kind, "Americans", x, DOOR.1, 0, &rules)
            .unwrap()
    };
    let carrier = spawn(door, DOOR.0);
    let man = spawn(kind, DOOR.0 + 1);
    let there = sim
        .substrate
        .entities
        .get(carrier)
        .unwrap()
        .position
        .clone();
    sim.substrate.occupancy.remove(DOOR.0 + 1, DOOR.1, man);
    let soldier = sim.substrate.entities.get_mut(man).unwrap();
    soldier.position = there;
    soldier
        .navigation
        .set_nav_com_for_test(Some(NavTargetRef::object(carrier)));
    if door == "TUNA" {
        // The building took his call; its network has no room.
        let hello = radio::transmit(
            &mut sim,
            man,
            carrier,
            RadioMessage::Hello,
            RadioPayload::default(),
            &rules,
            &mut FrameEffects::default(),
        );
        assert_eq!(hello, RadioResponse::Roger);
    }
    sim.substrate
        .entities
        .mission_mut_for_test(man)
        .unwrap()
        .apply_test_fixture(MissionTestFixture {
            current: MissionId::from_known(MissionType::Enter),
            suspended: MissionId::NONE,
            queued: MissionId::NONE,
            movement_bypass_latch: 0,
            handler_state: 0,
            mission_start_frame: 0,
            ai_counter: 0,
            dispatch_timer: MissionDispatchTimer::at_frame(0),
        });

    answered_process::install();
    sim.per_cell_process(
        man,
        PerCellReason::Arrival,
        &rules,
        None,
        &mut FrameEffects::default(),
    )
    .unwrap();
    let processed = answered_process::finish();

    let (soldier, hot) = sim.substrate.entities.get_with_hot(man).unwrap();
    let mission = hot.mission();
    let guard = MissionId::from_known(MissionType::Guard);
    assert!([mission.current(), mission.queued()].contains(&guard));
    let to = soldier.navigation.nav_com().expect("he is sent aside");
    assert!(matches!(to, NavTargetRef::Cell { .. }), "{to:?}");
    let random = format!("{:?}", sim.scenario_rng.logical_state());
    (processed, man, to, random)
}

/// The original runs his locomotor at once (`0x0051D478`), whichever he has;
/// Phobos skips that call, and nothing else changes.
#[test]
fn a_refused_man_is_not_moved_at_once_with_phobos() {
    for door in ["TANK", "TUNA"] {
        for kind in ["WALKER", "FLYER", "WARPER"] {
            let (processed, man, to, random) = refusal(false, kind, door);
            assert_eq!(processed, [man], "{kind} at {door}, original");
            let (processed, _, phobos_to, phobos_random) = refusal(true, kind, door);
            assert!(processed.is_empty(), "{kind} at {door}, Phobos");
            assert_eq!((phobos_to, phobos_random), (to, random), "{kind} at {door}");
        }
    }
}

/// A man walks up to a transport whose last seat is taken while he makes his
/// last step.
struct Refused {
    /// His place and facing in the frame before he arrives and in each later one.
    frames: Vec<((i32, i32), Option<u16>)>,
    /// The cells marked as occupied in the end though no one is in them.
    ghosts: Vec<(u16, u16)>,
}

fn walk_up(phobos: bool) -> Refused {
    let rules = rules(phobos);
    let mut sim = arena(&rules);
    let mut spawn = |kind, x| {
        sim.spawn_object(kind, "Americans", x, DOOR.1, 0, &rules)
            .unwrap()
    };
    let transport = spawn("APC", DOOR.0);
    let man = spawn("WALKER", DOOR.0 - 3);
    let other = spawn("WALKER", DOOR.0 + 3);
    let owner = sim.interner.get("Americans").unwrap();
    let order = Command::clicked_mission(
        man,
        MissionType::Enter,
        crate::sim::combat::TargetKind::Entity(transport),
    );
    sim.queue_command(CommandEnvelope::new(owner, sim.session.tick(), order));
    let mut frames = Vec::new();
    for _ in 0..200 {
        let due = sim.take_due_commands();
        let result = sim.advance_tick(&due, Some(&rules), None, None, 67);
        assert!(result.frame_committed, "{result:?}");
        let entities = &sim.substrate.entities;
        let at = position_world_coord(&entities.get(man).unwrap().position);
        let facing = entities.body_facing_current(man, sim.session.binary_frame());
        if frames.is_empty() {
            // The door is the middle of the cell, and he walks 10 leptons a frame.
            let left = i32::from(DOOR.0) * 256 + 192 - at.x;
            if left > 16 {
                continue;
            }
            assert!(left > 0, "his last step is still to come");
            assert!(crate::sim::passenger::board_passenger(
                &mut sim,
                &rules,
                other,
                transport,
                crate::sim::passenger::BoardingArm::InfantryTransport,
                None,
                &mut FrameEffects::default(),
            ));
        }
        frames.push(((at.x, at.y), facing));
    }
    assert!(!sim.substrate.entities.in_limbo(man), "he is not let in");
    let ghosts = (0..32)
        .flat_map(|y| (0..32).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            sim.substrate.raw_cell_occupation.ground_bits(x, y) != 0
                && sim
                    .substrate
                    .occupancy
                    .get(x, y)
                    .is_none_or(|cell| cell.as_slice().is_empty())
        })
        .collect();
    Refused { frames, ghosts }
}

/// The original turns him in the frame he arrives, but the arrival then ends
/// that new walk: he stays in the transport's cell, and the cell he was sent to
/// keeps his mark. With Phobos he turns a frame later and walks there.
#[test]
fn a_soldier_who_finds_the_transport_full_walks_away_with_phobos() {
    for (phobos, turns_after, leaves) in [(false, 0, false), (true, 1, true)] {
        let Refused { frames, ghosts } = walk_up(phobos);
        // How many steps he still makes to the door is another rule's business.
        let arrival = frames.windows(2).position(|pair| pair[0].0 == pair[1].0);
        let since = &frames[arrival.expect("he reaches the door")..];
        let (door, facing) = (since[0].0, frames[0].1);
        let turned = since.iter().position(|frame| frame.1 != facing);
        assert_eq!(turned, Some(turns_after), "Phobos {phobos}");
        let left = since.iter().position(|frame| frame.0 != door);
        assert_eq!(left, leaves.then_some(2), "Phobos {phobos}");
        assert_eq!(
            ghosts.len(),
            usize::from(!leaves),
            "Phobos {phobos}: {ghosts:?}"
        );
        let ((x, _), _) = *frames.last().unwrap();
        assert_eq!(x / 256 != i32::from(DOOR.0), leaves, "Phobos {phobos}");
    }
}
