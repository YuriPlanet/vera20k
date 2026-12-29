//! A match played from a CnCNet recording, with either release of the client
//! and without a recording: what the client's hooks in `EventClass::Execute`
//! change, whose bib a vehicle crosses and when an Engineer captures.

use super::*;
use crate::rules::cncnet_client::CncnetClient::{self, V9_5_3, V9_5_4};
use crate::rules::recording_rules::RecordingRules;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::BerserkState;
use crate::sim::game_entity::GameEntityFixtures;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};

const CLIENTS: [Option<CncnetClient>; 3] = [None, Some(V9_5_3), Some(V9_5_4)];

/// A Techno's kind byte in an order's object token.
const TECHNO: u8 = crate::sim::command::ABSTRACT_OBJECT_TARGET_KIND;

fn rules(client: Option<CncnetClient>) -> RuleSet {
    let mut rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
        "[VehicleTypes]\n0=TANK\n1=DRONE\n[AircraftTypes]\n0=JET\n\
         [TANK]\nStrength=300\nSpeed=6\n[DRONE]\nStrength=300\nSpeed=6\nSpawned=yes\n\
         [JET]\nStrength=200\nSpeed=10\n",
    ))
    .unwrap();
    rules.set_recording_for_test(client.map(RecordingRules::new));
    rules
}

fn arena(rules: &RuleSet) -> Simulation {
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 1);
    crate::sim::world::intern_rule_type_ids(&mut sim.interner, rules);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Lan);
    sim
}

/// The Americans' recorded MEGAMISSION (0x04) for `actor`: `mission`, its
/// target and destination, and the planning byte.
fn order(actor: u64, mission: u8, objects: [Option<u64>; 2], planning: u8) -> CommandRecord {
    let mut record = CommandRecord::encode(4, 1, 1, &[0; 17]).unwrap();
    let payload = record.payload_mut();
    payload[..4].copy_from_slice(&(actor as i32).to_le_bytes());
    payload[4] = TECHNO;
    payload[5] = mission;
    for (at, object) in [7, 12].into_iter().zip(objects) {
        if let Some(object) = object {
            payload[at..at + 4].copy_from_slice(&(object as i32).to_le_bytes());
            payload[at + 4] = TECHNO;
        }
    }
    payload[crate::sim::command::MEGAMISSION_PLANNING_OFFSET] = planning;
    record
}

/// The 9.5.4 client refuses an order to a berserk object, a slave or a
/// `Spawned=yes` type before it touches the plan. Repair is not checked.
#[test]
fn the_new_client_refuses_orders_to_objects_out_of_control() {
    enum Kind {
        Own,
        Berserk,
        Slave,
        Spawned,
    }
    type Order = fn(u64) -> Command;
    let orders: [(&str, bool, Order); 8] = [
        ("stop", true, |entity_id| Command::Stop { entity_id }),
        ("scatter", true, |entity_id| Command::Scatter { entity_id }),
        ("deploy", true, |entity_id| Command::DeployMcv { entity_id }),
        ("sell", true, |entity_id| Command::SellBuilding {
            entity_id,
        }),
        ("power", true, |entity_id| Command::SetBuildingOnLine {
            entity_id,
            on: false,
        }),
        ("move", true, |entity_id| Command::Move {
            entity_id,
            target_rx: 14,
            target_ry: 12,
        }),
        ("move record", true, |id| Command::SynchronizedRecord {
            record: order(id, 2, [None, Some(id)], 0),
        }),
        ("repair", false, |entity_id| Command::ToggleRepair {
            entity_id,
        }),
    ];
    for client in CLIENTS {
        let rules = rules(client);
        for kind in [Kind::Own, Kind::Berserk, Kind::Slave, Kind::Spawned] {
            for &(name, checked, order) in &orders {
                let mut sim = arena(&rules);
                let ty = match kind {
                    Kind::Spawned => "DRONE",
                    _ => "TANK",
                };
                let id = sim
                    .spawn_object(ty, "Americans", 10, 10, 0, &rules)
                    .unwrap();
                match kind {
                    Kind::Berserk => {
                        let berserk = BerserkState::for_test(true, 100);
                        assert!(sim.substrate.entities.set_berserk_for_test(id, berserk));
                    }
                    Kind::Slave => {
                        let entity = sim.substrate.entities.get_mut(id).unwrap();
                        entity.seldom.slave.enslave_to(Some(id));
                    }
                    Kind::Own | Kind::Spawned => {}
                }
                start_empty_planning_path_for_test(&mut sim.planning, id);
                sim.apply_command("Americans", &order(id), Some(&rules));
                let refused = match kind {
                    Kind::Own => false,
                    // A match of VERA's own refuses every order to a slave.
                    Kind::Slave if client.is_none() => true,
                    _ => client == Some(V9_5_4) && checked,
                };
                let kept = has_planning_path_for_test(&sim.planning, id);
                assert_eq!(kept, refused, "{client:?} {name}");
            }
        }
    }
}

/// An order that adds to such an object's plan or that carries out a leg of it
/// is refused by the 9.5.4 client too. The leg then stays under way.
#[test]
fn the_new_client_refuses_planned_orders_to_objects_out_of_control() {
    for client in CLIENTS {
        let rules = rules(client);
        for (berserk, slave) in [(false, false), (true, false), (false, true)] {
            let refused = (berserk || slave) && client == Some(V9_5_4);
            let refused_slave = slave && client.is_none();
            let mut sim = arena(&rules);
            let tank = sim
                .spawn_object("TANK", "Americans", 10, 10, 0, &rules)
                .unwrap();
            let state = BerserkState::for_test(berserk, 100);
            sim.substrate.entities.set_berserk_for_test(tank, state);
            if slave {
                let entity = sim.substrate.entities.get_mut(tank).unwrap();
                entity.seldom.slave.enslave_to(Some(tank));
            }
            let give = |sim: &mut Simulation, record| {
                let order = Command::PlanningRecord { record };
                sim.apply_command("Americans", &order, Some(&rules));
            };
            let owner = sim.interner.intern("Americans");
            let to = Command::Move {
                entity_id: tank,
                target_rx: 14,
                target_ry: 12,
            };
            let add = sim.encode_planning_order_record(owner, &to, None).unwrap();
            give(&mut sim, add);
            assert_eq!(
                has_planning_path_for_test(&sim.planning, tank),
                !refused && !refused_slave,
                "{client:?} {berserk} {slave}"
            );
            start_empty_planning_path_for_test(&mut sim.planning, tank);
            give(&mut sim, order(tank, 2, [None, Some(tank)], 2));
            assert_eq!(
                sim.planning.paths[&tank].executing, refused,
                "{client:?} {berserk} {slave}"
            );
        }
    }
}

/// How the object that a planned order names has gone.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Gone {
    /// It is still there.
    No,
    Dead,
    NoHealth,
    Limbo,
    /// A tree that has burnt down.
    Tree,
    /// No such object, which the original takes for no object.
    Unknown,
}

/// The unit that waits.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Waiter {
    Ready,
    WarpingIn,
    Limbo,
}

/// A unit put in Wait for a planned order that is refused, because its target
/// or destination is gone, waits for ever in the original. In a recorded match
/// it starts its next planned order, or goes idle.
#[test]
fn a_refused_planned_order_ends_the_wait_in_a_recording() {
    use MissionType::{Deliberate, Guard, Move};
    let states = [
        Gone::No,
        Gone::Dead,
        Gone::NoHealth,
        Gone::Limbo,
        Gone::Tree,
        Gone::Unknown,
    ];
    for client in CLIENTS {
        let rules = rules(client);
        for (gone, as_target) in states
            .into_iter()
            .flat_map(|gone| [(gone, true), (gone, false)])
        {
            for (ty, next, waiter, mission) in [
                ("TANK", false, Waiter::Ready, Deliberate),
                ("TANK", true, Waiter::Ready, Deliberate),
                ("JET", true, Waiter::Ready, Deliberate),
                ("TANK", true, Waiter::WarpingIn, Deliberate),
                ("TANK", false, Waiter::Limbo, Deliberate),
                ("TANK", false, Waiter::Ready, Move),
            ] {
                let case = format!("{client:?} {gone:?} {as_target} {ty} {next} {waiter:?}");
                let mut sim = arena(&rules);
                let owner = sim.interner.intern("Americans");
                let actor = sim
                    .spawn_object(ty, "Americans", 10, 10, 0, &rules)
                    .unwrap();
                let mut named = sim
                    .spawn_object("TANK", "Russians", 12, 12, 0, &rules)
                    .unwrap();
                start_empty_planning_path_for_test(&mut sim.planning, actor);
                if next {
                    let to = Command::Move {
                        entity_id: actor,
                        target_rx: 14,
                        target_ry: 12,
                    };
                    let add = sim.encode_planning_order_record(owner, &to, None).unwrap();
                    let commit = sim.encode_plan_commit_record(owner).unwrap();
                    for record in [add, commit] {
                        let order = Command::PlanningRecord { record };
                        assert!(sim.apply_command("Americans", &order, Some(&rules)));
                    }
                }
                assert!(sim.planning.paths[&actor].executing, "{case}");
                let status = sim.substrate.entities.status_mut_for_test(named).unwrap();
                let life = status.lifecycle_mut_for_test();
                match gone {
                    Gone::No => {}
                    Gone::Dead => life.set_object_alive_for_test(false),
                    Gone::Limbo => life.set_in_limbo_for_test(true),
                    Gone::NoHealth => sim
                        .substrate
                        .entities
                        .health_mut_for_test(named)
                        .unwrap()
                        .set_for_test(0),
                    Gone::Tree => {
                        named = 9_998;
                        let ty = sim.interner.intern("TREE01");
                        let mut tree = crate::sim::terrain_object::TerrainObjectState::for_test(
                            named, ty, 12, 14,
                        );
                        tree.set_health_for_test(0);
                        let trees = sim.terrain_objects.objects_mut_for_test();
                        trees.insert(named, tree);
                    }
                    Gone::Unknown => named = 9_999,
                }
                sim.substrate
                    .entities
                    .mission_mut_for_test(actor)
                    .unwrap()
                    .apply_test_fixture(MissionTestFixture {
                        current: MissionId::from_known(mission),
                        queued: MissionId::NONE,
                        suspended: MissionId::NONE,
                        movement_bypass_latch: 0,
                        handler_state: 0,
                        mission_start_frame: 0,
                        ai_counter: 0,
                        dispatch_timer: MissionDispatchTimer::at_frame(0),
                    });
                if waiter == Waiter::Limbo {
                    let status = sim.substrate.entities.status_mut_for_test(actor).unwrap();
                    status.lifecycle_mut_for_test().set_in_limbo_for_test(true);
                }
                if waiter == Waiter::WarpingIn {
                    use crate::sim::movement::teleport_movement::{TeleportPhase, TeleportState};
                    let warp = TeleportState::for_test(TeleportPhase::ChronoDelay, 10, 10, 5);
                    let entity = sim.substrate.entities.get_mut(actor).unwrap();
                    entity.install_teleport_state_for_test(Some(warp));
                    assert!(entity.is_warping_in());
                }
                let objects = if as_target {
                    [Some(named), None]
                } else {
                    [None, Some(named)]
                };
                let action = if as_target { 1 } else { 2 };
                let record = order(actor, action, objects, 2);
                let leg = Command::PlanningRecord { record };
                let applied = sim.apply_command("Americans", &leg, Some(&rules));
                if matches!(gone, Gone::No | Gone::Unknown) {
                    let refused = gone == Gone::Unknown || waiter == Waiter::Limbo;
                    assert!(applied || refused, "{case}");
                    assert!(!sim.planning.paths[&actor].executing, "{case}");
                    // The order itself is carried out, so the wait is over.
                    if gone == Gone::Unknown && waiter != Waiter::Limbo {
                        let now = sim.substrate.entities.mission(actor).unwrap();
                        let next = now.queued().known().or(now.current().known());
                        assert_ne!(next, Some(Deliberate), "{case}");
                    }
                    continue;
                }
                assert!(!applied, "{case}");
                let ends = client.is_some() && mission == Deliberate && waiter != Waiter::Limbo;
                let starts_next = ends && next && waiter == Waiter::Ready;
                let executing = sim
                    .planning
                    .paths
                    .get(&actor)
                    .is_some_and(|path| path.executing);
                assert_eq!(executing, starts_next, "{case}");
                let now = sim.substrate.entities.mission(actor).unwrap();
                if ends && !starts_next {
                    assert_ne!(now.current().known(), Some(Deliberate), "{case}");
                    let idle = now.queued().known().or(now.current().known());
                    assert_eq!(idle, Some(Guard), "{case}");
                } else {
                    assert_eq!(now.current().known(), Some(mission), "{case}");
                }
            }
        }
    }
}

/// Ares closes the open edge of a `Bib=yes` building to all but its owner's
/// allies. Both clients open it to an enemy again, as the original has it.
#[test]
fn a_recorded_vehicle_crosses_an_enemy_bib() {
    use crate::sim::movement::infantry_entry::InfantryEntryArgs;
    for (ares, client) in [
        (false, None),
        (true, None),
        (true, Some(V9_5_3)),
        (true, Some(V9_5_4)),
    ] {
        let _ares = crate::rules::ares_switch::read_ares_way(ares);
        let rules = RuleSet::from_ini_with_fixed_art_for_test(
            &crate::sim::arena_fixture::clear_ground_ini(
                "[VehicleTypes]\n0=TANK\n[BuildingTypes]\n0=YARD\n\
                 [TANK]\nStrength=300\nSpeed=6\nSpeedType=Track\nMovementZone=Normal\n\
                 Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
                 [YARD]\nStrength=500\nBib=yes\n",
            ),
            &crate::rules::ini_parser::IniFile::from_str("[YARD]\nFoundation=2x2\n"),
        )
        .unwrap();
        for owner in ["Americans", "Russians"] {
            let mut rules = rules.clone();
            rules.set_recording_for_test(client.map(RecordingRules::new));
            let mut sim = arena(&rules);
            sim.resolve_type_handles(&rules);
            sim.spawn_object("YARD", owner, 14, 14, 0, &rules).unwrap();
            let tank = sim
                .spawn_object("TANK", "Americans", 17, 14, 0, &rules)
                .unwrap();
            let enters = |cell: (i16, i16)| {
                let terrain = sim.map.resolved_terrain.as_ref().unwrap();
                let args = InfantryEntryArgs {
                    direction: 6,
                    height: 0,
                    previous_cell: None,
                };
                let tank = crate::sim::occupancy::CellObjectMember::Entity(tank);
                let cell = terrain.native_cell_identity(cell);
                sim.classify_entry_for_test(tank, cell, args, &rules, false) == Ok(0)
            };
            let open = owner == "Americans" || !ares || client.is_some();
            assert_eq!(enters((15, 14)), open, "{ares} {client:?} {owner}");
            assert!(!enters((14, 14)), "{ares} {client:?} {owner}");
        }
    }
}

/// With Multi Engineer off, both clients let one Engineer capture a building
/// above `EngineerCaptureLevel=`, which Ares has them damage first.
#[test]
fn one_recorded_engineer_captures_without_multi_engineer() {
    use crate::sim::world::EngineerBuildingAction::{Capture, Damage};
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    for client in CLIENTS {
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
            &crate::sim::arena_fixture::clear_ground_ini(
                "[InfantryTypes]\n0=ENGI\n[BuildingTypes]\n0=YARD\n\
                 [ENGI]\nStrength=75\nEngineer=yes\n\
                 [YARD]\nStrength=500\nRepairable=yes\nCapturable=yes\n\
                 [General]\nEngineerCaptureLevel=0.5\nEngineerDamage=0.3\n",
            ),
            &crate::rules::ini_parser::IniFile::from_str("[YARD]\nFoundation=2x2\n"),
        )
        .unwrap();
        rules.set_recording_for_test(client.map(RecordingRules::new));
        for multi_engineer in [false, true] {
            for health in [500, 200] {
                let mut sim = arena(&rules);
                sim.resolve_type_handles(&rules);
                let options = sim.session.game_options_mut_for_test();
                options.multi_engineer = multi_engineer;
                let owner = sim.interner.intern("Americans");
                sim.session.set_current_house_for_test(Some(owner));
                let yard = sim
                    .spawn_object("YARD", "Russians", 14, 14, 0, &rules)
                    .unwrap();
                let entities = &mut sim.substrate.entities;
                entities
                    .health_mut_for_test(yard)
                    .unwrap()
                    .set_for_test(health);
                let engineer = sim
                    .spawn_object("ENGI", "Americans", 10, 10, 0, &rules)
                    .unwrap();
                let captures = health == 200 || (client.is_some() && !multi_engineer);
                assert_eq!(
                    sim.engineer_building_action(engineer, yard, &rules),
                    Some(if captures { Capture } else { Damage }),
                    "{client:?} {multi_engineer} {health}"
                );
            }
        }
    }
}
