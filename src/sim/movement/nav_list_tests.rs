//! The Foot navigation list through its production callers, on retail
//! rules: Queue_Navigation_List's idle tail, Handle_Navigation_List from
//! both Enter_Idle receivers, Mission_Area_Guard's computer head, and the
//! list's clears and pointer expiry.

use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::components::NavTargetRef;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};
use crate::sim::movement::nav_list::queue_navigation_list;
use crate::sim::world::{FrameEffects, Simulation};

const A: NavTargetRef = NavTargetRef::Cell { rx: 14, ry: 10 };
const B: NavTargetRef = NavTargetRef::Cell { rx: 16, ry: 12 };

/// Retail rules on flat ground, with an Americans House that a human
/// controls or not.
fn retail_world(human: bool) -> Option<(Simulation, RuleSet)> {
    let rules = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art()?;
    let mut sim = Simulation::new();
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let owner = sim.intern("Americans");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            owner, 0, None, human, 0, 10,
        ));
    Some((sim, rules))
}

fn set_mission(sim: &mut Simulation, id: u64, current: MissionType) {
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .mission
        .apply_test_fixture(MissionTestFixture {
            current: MissionId::from_known(current),
            suspended: MissionId::NONE,
            queued: MissionId::NONE,
            movement_bypass_latch: 0,
            handler_state: 0,
            mission_start_frame: 0,
            ai_counter: 0,
            dispatch_timer: MissionDispatchTimer::at_frame(0),
        });
}

fn list(sim: &Simulation, id: u64) -> (Vec<NavTargetRef>, bool) {
    let navigation = &sim.substrate.entities.get(id).unwrap().navigation;
    (navigation.nav_list().to_vec(), navigation.nav_list_loops())
}

fn nav_com(sim: &Simulation, id: u64) -> Option<NavTargetRef> {
    sim.substrate.entities.get(id).unwrap().navigation.nav_com()
}

/// `0x004DA0F1..0x004DA157`: a Foot queueing itself on a list with entries
/// makes the list loop without joining it; any entry joining an empty list,
/// itself included, clears the loop first.
#[test]
fn queueing_itself_makes_the_list_loop() {
    let Some((mut sim, rules)) = retail_world(true) else {
        return;
    };
    let e1 = sim
        .spawn_object("E1", "Americans", 10, 10, 0, &rules)
        .unwrap();
    set_mission(&mut sim, e1, MissionType::Move);
    queue_navigation_list(
        &mut sim.substrate.entities,
        &mut sim.substrate.call_follow_ups,
        &sim.interner,
        e1,
        A,
        &rules,
    );
    sim.apply_call_follow_ups(&rules, &mut FrameEffects::default());
    let itself = NavTargetRef::object(e1);
    queue_navigation_list(
        &mut sim.substrate.entities,
        &mut sim.substrate.call_follow_ups,
        &sim.interner,
        e1,
        itself,
        &rules,
    );
    sim.apply_call_follow_ups(&rules, &mut FrameEffects::default());
    assert_eq!(list(&sim, e1), (vec![A], true));
    queue_navigation_list(
        &mut sim.substrate.entities,
        &mut sim.substrate.call_follow_ups,
        &sim.interner,
        e1,
        B,
        &rules,
    );
    sim.apply_call_follow_ups(&rules, &mut FrameEffects::default());
    assert_eq!(list(&sim, e1), (vec![A, B], true));
    sim.substrate
        .entities
        .get_mut(e1)
        .unwrap()
        .navigation
        .set_nav_list_for_test(vec![], true);
    queue_navigation_list(
        &mut sim.substrate.entities,
        &mut sim.substrate.call_follow_ups,
        &sim.interner,
        e1,
        B,
        &rules,
    );
    sim.apply_call_follow_ups(&rules, &mut FrameEffects::default());
    assert_eq!(list(&sim, e1), (vec![B], false));
    sim.substrate
        .entities
        .get_mut(e1)
        .unwrap()
        .navigation
        .set_nav_list_for_test(vec![], true);
    queue_navigation_list(
        &mut sim.substrate.entities,
        &mut sim.substrate.call_follow_ups,
        &sim.interner,
        e1,
        itself,
        &rules,
    );
    sim.apply_call_follow_ups(&rules, &mut FrameEffects::default());
    assert_eq!(list(&sim, e1), (vec![itself], false));
}

/// A tank listing another tank twice around a Cell, with the list looping.
fn listing_tank() -> Option<(Simulation, RuleSet, u64, u64)> {
    let (mut sim, rules) = retail_world(true)?;
    let id = sim
        .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
        .unwrap();
    let victim = sim
        .spawn_object("MTNK", "Americans", 20, 20, 0, &rules)
        .unwrap();
    let named = NavTargetRef::Object { id: victim };
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .navigation
        .set_nav_list_for_test(vec![named, A, named], true);
    Some((sim, rules, id, victim))
}

/// The MEGAMISSION event empties a Foot's list after its archive clear
/// (`0x004C7453`) and leaves the loop flag.
#[test]
fn a_move_order_empties_the_list() {
    let Some((mut sim, rules, id, _)) = listing_tank() else {
        return;
    };
    let order = crate::sim::command::Command::Move {
        entity_id: id,
        target_rx: 12,
        target_ry: 12,
    };
    assert!(sim.apply_command("Americans", &order, Some(&rules)));
    assert_eq!(list(&sim, id), (vec![], true));
}

/// A miner's Harvest order takes the same Foot clears.
#[test]
fn a_harvest_order_empties_the_list() {
    let Some((mut sim, rules)) = retail_world(true) else {
        return;
    };
    let id = sim
        .spawn_object("HARV", "Americans", 10, 10, 0, &rules)
        .unwrap();
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .navigation
        .set_nav_list_for_test(vec![A, B], true);
    let order = crate::sim::command::Command::clicked_mission(
        id,
        MissionType::Harvest,
        TargetKind::Cell(12, 12),
    );
    assert!(sim.apply_command("Americans", &order, Some(&rules)));
    assert_eq!(list(&sim, id), (vec![], true));
}

/// The MEGAMISSION event's raw Area Guard arm (`0x004C7403..0x004C743F`)
/// keeps the list.
#[test]
fn an_area_guard_order_keeps_the_list() {
    let Some((mut sim, rules, id, victim)) = listing_tank() else {
        return;
    };
    let order = crate::sim::command::Command::Guard {
        entity_id: id,
        target: None,
    };
    assert!(sim.apply_command("Americans", &order, Some(&rules)));
    let named = NavTargetRef::Object { id: victim };
    assert_eq!(list(&sim, id), (vec![named, A, named], true));
}

/// The IDLE event empties a Foot's list (`0x004C758B`, `0x004C759C`) and
/// leaves the loop flag.
#[test]
fn a_stop_order_empties_the_list() {
    let Some((mut sim, rules, id, _)) = listing_tank() else {
        return;
    };
    let order = crate::sim::command::Command::Stop { entity_id: id };
    assert!(sim.apply_command("Americans", &order, Some(&rules)));
    assert_eq!(list(&sim, id), (vec![], true));
}

/// An order given while the factory door opens, with the tank inside on
/// Guard and no NavCom, is listed. Readiness then commences its queued Move
/// and Mission_Move's idle entry runs Unit Enter_Idle_Mode. At its Cell's
/// centre at height 0 the tank breaks the factory link (OVER_OUT,
/// `0x007389C4`) and Handle_Navigation_List sends it at once. Off the
/// centre, Handle's send re-enters the WeaponsFactory arm, which lists the
/// order again, and Handle's RemoveIndex (`0x004DA068`) drops it.
#[test]
fn an_order_before_the_factory_door_opens_goes_at_once_or_is_dropped() {
    for at_centre in [true, false] {
        let Some((mut sim, rules)) = retail_world(true) else {
            return;
        };
        let factory = sim
            .spawn_object("GAWEAP", "Americans", 20, 20, 0, &rules)
            .unwrap();
        let tank = sim
            .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
            .unwrap();
        set_mission(&mut sim, tank, MissionType::Guard);
        let unit = sim.substrate.entities.get_mut(tank).unwrap();
        unit.seldom.radio_contacts.insert(factory);
        if !at_centre {
            unit.position
                .put_location(crate::sim::components::DriveCoord {
                    x: 10 * 256 + 129,
                    y: 10 * 256 + 128,
                    z: 0,
                });
        }
        sim.assign_destination_represented(tank, Some(A), &rules, &mut FrameEffects::default())
            .unwrap();
        assert_eq!(list(&sim, tank), (vec![A], false), "listed");
        assert_eq!(nav_com(&sim, tank), None, "listed");
        set_mission(&mut sim, tank, MissionType::Move);
        sim.unit_enter_idle_mode(tank, &rules, false, &mut FrameEffects::default());
        assert_eq!(list(&sim, tank), (vec![], false), "at centre {at_centre}");
        let linked = sim
            .substrate
            .entities
            .get(tank)
            .unwrap()
            .seldom
            .radio_contacts
            .contains(factory);
        if at_centre {
            assert_eq!(nav_com(&sim, tank), Some(A));
            assert!(!linked);
        } else {
            assert_eq!(nav_com(&sim, tank), None);
            assert!(linked);
        }
    }
}

/// game.exe's WeaponsFactory arm (`0x00706601..0x007066E4`, executed in
/// `tools/ra2_ai_oracle/war_factory_exit.json`) lets an order to the
/// factory's Location Cell + (5, 1) through and lists one to + (4, 1);
/// gamemd's (`0x00742D98..0x00742DFD`) the reverse.
#[test]
fn ra2_the_factory_arm_lets_the_order_to_its_exit_cell_through() {
    let fixture: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/ra2_ai_oracle/war_factory_exit.json",
    ))
    .unwrap();
    let arm = fixture["cases"][0]["arm"].as_array().unwrap();
    assert_eq!(arm.len(), 2);
    for ra2 in [true, false] {
        for row in arm {
            let offset = (
                row[0][0].as_i64().unwrap() as i32,
                row[0][1].as_i64().unwrap() as i32,
            );
            let passes = (row[1] == "passes") == ra2;
            let Some((mut sim, mut rules)) = retail_world(true) else {
                return;
            };
            rules.set_ra2_for_test(ra2);
            let factory = sim
                .spawn_object("GAWEAP", "Americans", 20, 20, 0, &rules)
                .unwrap();
            let location = crate::sim::movement::ground_pose::position_world_coord(
                &sim.substrate.entities.get(factory).unwrap().position,
            );
            let exit = NavTargetRef::Cell {
                rx: (location.x / 256 + offset.0) as u16,
                ry: (location.y / 256 + offset.1) as u16,
            };
            let tank = sim
                .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
                .unwrap();
            set_mission(&mut sim, tank, MissionType::Guard);
            let unit = sim.substrate.entities.get_mut(tank).unwrap();
            unit.seldom.radio_contacts.insert(factory);
            sim.assign_destination_represented(
                tank,
                Some(exit),
                &rules,
                &mut FrameEffects::default(),
            )
            .unwrap();
            let expected = if passes {
                (vec![], Some(exit))
            } else {
                (vec![exit], None)
            };
            assert_eq!(
                (list(&sim, tank).0, nav_com(&sim, tank)),
                expected,
                "ra2 {ra2}, offset {offset:?}"
            );
        }
    }
}

/// PointerExpired removes each entry naming the expiring object
/// (`0x004D9B43..0x004D9B95`), and the expiry broadcast reaches a Foot that
/// names it only there.
#[test]
fn pointer_expiry_prunes_the_list() {
    let Some((mut sim, rules, id, victim)) = listing_tank() else {
        return;
    };
    sim.detach_all_pointer_expired(victim, &rules, &mut FrameEffects::default());
    assert_eq!(list(&sim, id), (vec![A], true));
}
