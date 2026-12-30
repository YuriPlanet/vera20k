//! Ares' hover stop (hook 0x516305): an order that ends in a visit drops
//! the speed the same visit had just asked for.

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::movement::ground_pose::position_world_coord;
use crate::sim::world::path_grid_snapshot;

fn rules(ares: bool) -> RuleSet {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nCloseEnough=2.25\nHoverHeight=120\nHoverDampen=40%\nHoverBob=.04\n\
         HoverBoost=150%\nHoverAcceleration=.02\nHoverBrake=.03\n\
         [VehicleTypes]\n0=ROBO\n\
         [ROBO]\nStrength=180\nArmor=light\nSpeed=10\nROT=5\nSpeedType=Hover\nTurret=yes\n\
         MovementZone=AmphibiousDestroyer\nPrimary=Gun\nSight=6\n\
         Locomotor={4A582742-9839-11d1-B709-00A024DDAFD1}\n\
         [Gun]\nDamage=1\nROF=60\nRange=5\nProjectile=Shell\nWarhead=WH\n\
         [Shell]\nInviso=yes\nAG=yes\n\
         [WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .unwrap();
    rules.set_ares_for_test(ares);
    rules
}

/// Where a Robot Tank from (10, 10), ordered as `order` says on each frame,
/// stands after every frame, in leptons. A friend is parked at (11, 16).
fn run(ares: bool, frames: u32, order: impl Fn(u32) -> Option<(u16, u16)>) -> Vec<(i32, i32)> {
    run_with(ares, frames, order, |_, _| {})
}

/// [`run`] with `edit` applied to the Robot Tank before each frame.
fn run_with(
    ares: bool,
    frames: u32,
    order: impl Fn(u32) -> Option<(u16, u16)>,
    mut edit: impl FnMut(u32, &mut crate::sim::game_entity::GameEntity),
) -> Vec<(i32, i32)> {
    let rules = rules(ares);
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
    sim.set_input_delay_ticks(0);
    crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let id = sim
        .spawn_object("ROBO", "Americans", 10, 10, 0, &rules)
        .unwrap();
    sim.spawn_object("ROBO", "Americans", 11, 16, 0, &rules)
        .unwrap();
    assert!(sim.rebuild_dynamic_navigation(&rules));
    let grid = path_grid_snapshot(&sim.map.path_grid)
        .map(|grid| (*grid).clone())
        .unwrap();
    let owner = sim.interner.get("Americans").unwrap();
    let mut path = Vec::new();
    for frame in 0..frames {
        if let Some((target_rx, target_ry)) = order(frame) {
            let tick = sim.session.tick();
            sim.queue_command(CommandEnvelope::new(
                owner,
                tick + 1,
                Command::Move {
                    entity_id: id,
                    target_rx,
                    target_ry,
                },
            ));
        }
        edit(frame, sim.substrate.entities.get_mut(id).unwrap());
        let commands = sim.take_due_commands();
        sim.advance_tick(&commands, Some(&rules), Some(&grid), None, 33);
        let entity = sim.substrate.entities.get(id).unwrap();
        let at = position_world_coord(&entity.position);
        path.push((at.x, at.y));
    }
    path
}

/// Ordering a parked hover unit onto the cell of the friend beside it: the
/// order ends at once, and in the stock game each one still pushes the unit a
/// step along its last heading, so repeated clicks make it creep away.
#[test]
fn ares_a_hover_unit_told_to_a_friends_cell_does_not_creep() {
    let clicks = |frame| match frame {
        0 => Some((10, 16)),
        100..=300 if frame % 10 == 0 => Some((11, 16)),
        _ => None,
    };
    for ares in [false, true] {
        let path = run(ares, 330, clicks);
        let (parked, last) = (path[99], path[329]);
        assert_eq!(parked.1 / 256, 16, "it reached its cell");
        if ares {
            assert_eq!(last, parked);
        } else {
            assert!(last.1 - parked.1 > 200, "{parked:?} -> {last:?}");
        }
    }
}

/// The stop is the only change: a plain trip takes the same path, and the
/// unit still answers its next order.
#[test]
fn ares_a_hover_unit_travels_as_before() {
    let trip = |frame| match frame {
        0 => Some((10, 16)),
        120 => Some((14, 12)),
        _ => None,
    };
    let [stock, ares] = [false, true].map(|ares| run(ares, 300, trip));
    assert_eq!(stock, ares);
    let last = *ares.last().unwrap();
    assert_eq!((last.0 / 256, last.1 / 256), (14, 12));
}

/// A Foot whose order is gone but which has just been given its next head
/// keeps that head. It stands still while it turns, and once it faces the head
/// exactly Hover_Move starts it again (`0x005143DE..0x005144B9`), so the stop
/// cannot leave it stuck between cells.
#[test]
fn ares_a_hover_unit_with_a_head_and_no_order_still_reaches_it() {
    let starts = [false, true].map(|ares| {
        let mut kept_head = 0;
        let path = run_with(
            ares,
            200,
            |frame| (frame == 0).then_some((10, 12)),
            |frame, tank| {
                if frame == 1 {
                    assert!(tank.navigation.nav_com().is_some());
                    assert!(runtime(tank).is_some_and(|hover| hover.head().is_none()));
                    tank.navigation.set_nav_com_for_test(None);
                }
                kept_head += u32::from(
                    runtime(tank).is_some_and(|hover| hover.head().is_some())
                        && tank.navigation.nav_com().is_none(),
                );
            },
        );
        assert!(kept_head > 10, "it turns toward a head without an order");
        let last = path[199];
        assert_eq!((last.0 / 256, last.1 / 256), (10, 12), "Ares {ares}");
        assert!((last.1 - (12 * 256 + 128)).abs() < 16, "{last:?}");
        assert_eq!(path[150], last, "it has stopped there");
        path.iter().position(|&at| at != path[0]).unwrap()
    });
    // Without Ares it creeps off before it has finished turning.
    assert!(starts[0] < starts[1], "{starts:?}");
}
