//! Fix Original Gameplay Bugs: a hovercraft's coast into a wall
//! ([`RuleSet::blocks_hover_slide_into_impassable`]), through the production
//! frame on retail rules (skipped without them). The scene is the one the
//! bug was measured in: the flat 32x32 arena with a `GAWALL` column at x = 16
//! from y = 4 to 27, open at both ends. No native execution backs these
//! trajectories; they check that the original's slide happens with the switch
//! off and that the switch changes nothing else.

use crate::rules::ini_parser::IniFile;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::components::DriveCoord;
use crate::sim::movement::foot_path::coord_cell;
use crate::sim::movement::ground_pose::position_world_coord;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::world::Simulation;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::path_grid_snapshot;

/// The wall's column and its first and last row.
const WALL_X: i16 = 16;
const WALL_ROWS: std::ops::RangeInclusive<i16> = 4..=27;

/// Retail rules (a Battle on Amazon) with `[General] FixOriginalBugs=` set
/// as the box sets it, and the overlay types they place.
fn retail(fix: bool) -> Option<(RuleSet, OverlayTypeRegistry)> {
    let patch = format!(
        "[General]\nFixOriginalBugs={}\n",
        if fix { "yes" } else { "no" }
    );
    let retail = crate::rules::retail_ini_fixture::retail_battle_rules_for_map_with_patch(
        "amazon.mmx",
        &IniFile::from_str(&patch),
    )?;
    let registry = OverlayTypeRegistry::from_ini(&retail.processed_rules, Some(&retail.fixed_art));
    assert_eq!(retail.rules.blocks_hover_slide_into_impassable(), fix);
    Some((retail.rules, registry))
}

struct Scene {
    sim: Simulation,
    grid: PathGrid,
    hover: u64,
}

/// The arena with `kind` (owned by the human `Americans`) at `start`, the
/// wall column when `wall`, and Water cells where `water` holds.
fn scene(
    rules: &RuleSet,
    registry: &OverlayTypeRegistry,
    kind: &str,
    start: (u16, u16),
    wall: bool,
    water: impl Fn(u16, u16) -> bool,
) -> Scene {
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 0x1269);
    let flooded: Vec<(u16, u16)> = (0..32u16)
        .flat_map(|y| (0..32u16).map(move |x| (x, y)))
        .filter(|&(x, y)| water(x, y))
        .collect();
    if !flooded.is_empty() {
        crate::sim::arena_fixture::flood(&mut sim, rules, 32, flooded);
    }
    sim.set_input_delay_ticks(0);
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    sim.map.overlay_grid = Some(OverlayGrid::new(32, 32));
    if wall {
        for y in WALL_ROWS {
            sim.spawn_object_with_overlay_registry(
                "GAWALL",
                "Americans",
                WALL_X as u16,
                y as u16,
                0,
                rules,
                registry,
            )
            .expect("wall");
        }
    }
    let hover = sim
        .spawn_object_with_overlay_registry(kind, "Americans", start.0, start.1, 0, rules, registry)
        .unwrap_or_else(|| panic!("{kind} spawns"));
    assert!(sim.rebuild_dynamic_navigation(rules));
    let grid = path_grid_snapshot(&sim.map.path_grid)
        .map(|grid| (*grid).clone())
        .expect("navigation grid");
    Scene { sim, grid, hover }
}

/// Runs `frames` frames, giving a Move to `order(frame)` when it names a
/// cell, and answers the hover's Location after each frame.
fn run(
    scene: &mut Scene,
    rules: &RuleSet,
    registry: &OverlayTypeRegistry,
    frames: u32,
    order: impl Fn(u32) -> Option<(u16, u16)>,
) -> Vec<DriveCoord> {
    let owner = scene.sim.interner.get("Americans").expect("player");
    let mut trace = Vec::new();
    for frame in 0..frames {
        if let Some((x, y)) = order(frame) {
            let tick = scene.sim.session.tick();
            scene.sim.queue_command(CommandEnvelope::new(
                owner,
                tick + 1,
                Command::Move {
                    entity_id: scene.hover,
                    target_rx: x,
                    target_ry: y,
                },
            ));
        }
        let commands = scene.sim.take_due_commands();
        scene.sim.advance_tick(
            &commands,
            Some(rules),
            Some(&scene.grid),
            Some(registry),
            33,
        );
        let entity = scene
            .sim
            .substrate
            .entities
            .get(scene.hover)
            .expect("hover lives");
        trace.push(position_world_coord(&entity.position));
    }
    trace
}

fn in_wall(coord: DriveCoord) -> bool {
    let (x, y) = coord_cell(coord);
    x == WALL_X && WALL_ROWS.contains(&y)
}

/// The measured exploit: Moves alternating every 2 frames between (17, 11)
/// and (17, 21), behind the wall, from (15, 16). Each reversal turns the
/// hovercraft past 45 degrees, so SpeedUpdate (0x00515ED0) asks for no speed
/// and it coasts on its old facing while braking by 1/27 a frame; the step
/// (0x00514746..0x00514973) Marks the cell it reaches without asking it.
/// Off, the hovercraft coasts into the wall (the original's slide, checked
/// only as this scene's precondition); on, it never enters the wall.
#[test]
fn fix_original_bugs_keeps_a_reversing_hovercraft_out_of_a_wall() {
    let alternate = |frame: u32| {
        (frame % 2 == 0).then_some(if (frame / 2) % 2 == 0 {
            (17, 11)
        } else {
            (17, 21)
        })
    };
    for kind in ["LCRF", "SAPC"] {
        for fix in [false, true] {
            let Some((rules, registry)) = retail(fix) else {
                return;
            };
            let mut scene = scene(&rules, &registry, kind, (15, 16), true, |_, _| false);
            let trace = run(&mut scene, &rules, &registry, 600, alternate);
            let first = trace.iter().position(|&coord| in_wall(coord));
            if fix {
                assert_eq!(
                    first,
                    None,
                    "{kind} on: enters the wall at frame {first:?} ({:?})",
                    first.map(|frame| trace[frame])
                );
                // Not stuck: one more Move takes it round the wall to (17, 21).
                let after = run(&mut scene, &rules, &registry, 900, |frame| {
                    (frame == 0).then_some((17, 21))
                });
                assert!(!after.iter().any(|&coord| in_wall(coord)), "{kind} on");
                assert_eq!(
                    coord_cell(*after.last().unwrap()),
                    (17, 21),
                    "{kind} on: arrives"
                );
            } else {
                let frame = first.unwrap_or_else(|| panic!("{kind} off: the original's slide"));
                eprintln!(
                    "{kind} off: first in the wall at frame {frame}: {:?} cell {:?}",
                    trace[frame],
                    coord_cell(trace[frame])
                );
            }
        }
    }
}

/// One Move round the wall's end and one along it, and a crossing from water
/// onto land and back, take the same frames with the switch on as off: no
/// step of an ordinary Move is changed.
#[test]
fn fix_original_bugs_leaves_ordinary_hover_moves_alone() {
    let traces = |fix: bool| {
        let (rules, registry) = retail(fix)?;
        let mut out = Vec::new();
        for kind in ["LCRF", "SAPC"] {
            // Round the wall's north end to the far side, then back.
            let mut walled = scene(&rules, &registry, kind, (14, 16), true, |_, _| false);
            let round = run(&mut walled, &rules, &registry, 900, |frame| match frame {
                0 => Some((18, 16)),
                450 => Some((13, 26)),
                _ => None,
            });
            assert!(
                round.iter().any(|&coord| coord_cell(coord).0 > WALL_X),
                "{kind} reaches the far side"
            );
            assert!(
                !round.iter().any(|&coord| in_wall(coord)),
                "{kind} round the end"
            );
            // Water west of x = 12: onto land and back into the water.
            let mut shore = scene(&rules, &registry, kind, (6, 16), false, |x, _| x < 12);
            let landing = run(&mut shore, &rules, &registry, 900, |frame| match frame {
                0 => Some((20, 16)),
                450 => Some((4, 10)),
                _ => None,
            });
            assert!(
                landing.iter().any(|&coord| coord_cell(coord).0 >= 18),
                "{kind} lands"
            );
            assert!(
                coord_cell(*landing.last().unwrap()).0 < 12,
                "{kind} is back on the water"
            );
            out.push((kind, round, landing));
        }
        Some(out)
    };
    let (Some(off), Some(on)) = (traces(false), traces(true)) else {
        return;
    };
    for ((kind, round_off, shore_off), (_, round_on, shore_on)) in off.iter().zip(&on) {
        assert_eq!(round_off, round_on, "{kind} round the wall");
        assert_eq!(shore_off, shore_on, "{kind} across the shore");
    }
}

/// The exploit's reversing orders on open ground (no wall) and along the
/// shore play the same frames on and off: with nothing refused in reach the
/// check never changes a step.
#[test]
fn fix_original_bugs_leaves_reversing_hovercraft_alone_without_a_wall() {
    let alternate = |a: (u16, u16), b: (u16, u16)| {
        move |frame: u32| (frame % 2 == 0).then_some(if (frame / 2) % 2 == 0 { a } else { b })
    };
    let traces = |fix: bool| {
        let (rules, registry) = retail(fix)?;
        let mut out = Vec::new();
        for kind in ["LCRF", "SAPC"] {
            let mut open = scene(&rules, &registry, kind, (14, 16), false, |_, _| false);
            out.push(run(
                &mut open,
                &rules,
                &registry,
                600,
                alternate((17, 11), (17, 21)),
            ));
            let mut shore = scene(&rules, &registry, kind, (11, 16), false, |x, _| x < 12);
            out.push(run(
                &mut shore,
                &rules,
                &registry,
                600,
                alternate((10, 11), (13, 21)),
            ));
        }
        Some(out)
    };
    let (Some(off), Some(on)) = (traces(false), traces(true)) else {
        return;
    };
    assert_eq!(off, on);
}

/// [`Simulation::hover_stop_at_refused_cell`] on the scene's owners.
fn stop(sim: &mut Simulation, id: u64, rules: &RuleSet) {
    Simulation::hover_stop_at_refused_cell(
        &sim.session,
        &mut sim.substrate,
        &sim.map.path_grid,
        &sim.map.resolved_terrain,
        id,
        rules,
    );
}

/// A Foot pinned against a refused cell keeps a head beside its cell and
/// only loses its speed; a head farther away (it coasted off its path) is
/// dropped. With a destination it plans a new route from where it is and
/// still arrives; without one it stops there, its cell's occupation resumed
/// and its Location marked as on an arrival.
#[test]
fn a_pinned_hovercraft_drops_a_head_it_coasted_away_from() {
    let Some((rules, registry)) = retail(true) else {
        return;
    };
    for destination in [true, false] {
        let mut scene = scene(&rules, &registry, "LCRF", (15, 16), true, |_, _| false);
        run(&mut scene, &rules, &registry, 13, |frame| {
            (frame == 0).then_some((13, 26))
        });
        let id = scene.hover;
        if !destination {
            let entity = scene.sim.substrate.entities.get_mut(id).unwrap();
            super::runtime_mut(entity).unwrap().assign_destination(None);
        }
        let z = position_world_coord(&scene.sim.substrate.entities.get(id).unwrap().position).z;
        let hover = |sim: &Simulation| {
            super::runtime(sim.substrate.entities.get(id).unwrap())
                .unwrap()
                .clone()
        };
        // A head beside the Foot's cell stays.
        let beside = DriveCoord::cell(14, 17, z);
        super::runtime_mut(scene.sim.substrate.entities.get_mut(id).unwrap())
            .unwrap()
            .set_head(Some(beside));
        stop(&mut scene.sim, id, &rules);
        let kept = hover(&scene.sim);
        assert_eq!(kept.head(), Some(beside));
        assert_eq!(kept.speed_current().bits(), 0);
        assert_eq!(kept.speed_request().bits(), 0);
        // The moving Foot holds no raw vehicle bit in its own cell (the first
        // moving frame released it, 0x00514775).
        let (cx, cy) = coord_cell(position_world_coord(
            &scene.sim.substrate.entities.get(id).unwrap().position,
        ));
        let vehicle_bit = |sim: &Simulation| {
            sim.substrate
                .raw_cell_occupation
                .ground_bits(cx as u16, cy as u16)
                & crate::sim::occupancy::VEHICLE_OCCUPATION_BIT
        };
        assert_eq!(vehicle_bit(&scene.sim), 0);
        // A head two cells away goes.
        super::runtime_mut(scene.sim.substrate.entities.get_mut(id).unwrap())
            .unwrap()
            .set_head(Some(DriveCoord::cell(13, 16, z)));
        stop(&mut scene.sim, id, &rules);
        assert_eq!(hover(&scene.sim).head(), None);
        if destination {
            let after = run(&mut scene, &rules, &registry, 900, |_| None);
            assert!(!after.iter().any(|&coord| in_wall(coord)));
            assert_eq!(coord_cell(*after.last().unwrap()), (13, 26), "arrives");
        } else {
            assert!(!hover(&scene.sim).is_moving());
            assert!(scene.sim.substrate.entities.foot_occupation_enabled(id));
            // Stopped there, it marks its Location as an arrival does.
            assert_ne!(vehicle_bit(&scene.sim), 0);
        }
    }
}

#[path = "hover_refinery_tests.rs"]
mod refinery;
