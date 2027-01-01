use super::*;

/// One defense at `cell` whose fire carries `reach` cells, on an open map of
/// 80 by 80 cells.
fn one_defense(cell: (u16, u16), reach: i32) -> Dangers {
    let threat = Threat {
        cell,
        type_id: crate::sim::intern::StringInterner::new().intern("GAPILL"),
        hp: 400,
        defense: true,
        repulse: false,
        cargo: Vec::new(),
    };
    Dangers::cover(vec![threat], &[reach], (80, 80))
}

#[test]
fn each_tile_gets_the_same_threats_as_its_cells_in_encounter_order() {
    let mut grid = Dangers::default();
    let mut interner = crate::sim::intern::StringInterner::new();
    let type_id = interner.intern("GAPILL");
    for cells in [(21, 14), (3, 1), (0, 0), (12, 16)] {
        grid.reset(cells);
        let mut circles = Vec::new();
        for cell in [(0, 0), (3, 4), (12, 9), (20, 13), (23, 15), (u16::MAX, 0)] {
            for reach in [0, 1, 3, 4, 5, 8, 66, 100000] {
                grid.add(
                    Threat {
                        cell,
                        type_id,
                        hp: 100,
                        defense: true,
                        repulse: false,
                        cargo: Vec::new(),
                    },
                    reach,
                );
                circles.push((cell, reach));
            }
        }
        grid.finish();
        for ty in 0..grid.height {
            for tx in 0..grid.width {
                let expected: Vec<_> = circles
                    .iter()
                    .enumerate()
                    .filter_map(|(i, &((x, y), r))| {
                        (0..TILE)
                            .any(|dy| {
                                (0..TILE).any(|dx| {
                                    let a = i64::from(tx * TILE + dx) - i64::from(x);
                                    let b = i64::from(ty * TILE + dy) - i64::from(y);
                                    a * a + b * b <= i64::from(r).pow(2)
                                })
                            })
                            .then_some(i as u16)
                    })
                    .collect();
                assert_eq!(grid.covering((ty * grid.width + tx) as usize), expected);
            }
        }
        assert_eq!(grid.start.last().copied(), Some(grid.list.len() as u32));
    }
}

fn distance_sq(a: (u16, u16), b: (u16, u16)) -> i32 {
    super::super::model::distance_sq(a, b)
}

#[test]
fn a_weak_unit_goes_around_fire_it_knows_of() {
    let sim = Simulation::new();
    let dangers = one_defense((40, 40), 8);
    // A defense that kills the unit within a tile: the way keeps out of its
    // reach.
    let way = find(&sim, &dangers, &[2000], 100, None, (8, 40), (72, 40), &[]).unwrap();
    assert_eq!(way.lost, 0);
    assert!(way.passes.is_empty());
    assert_eq!(way.turns.last(), Some(&(72, 40)));
    assert!(
        way.path
            .iter()
            .all(|&middle| distance_sq(middle, (40, 40)) > 8 * 8)
    );
    assert!(
        way.turns
            .iter()
            .any(|&(_, y)| (i32::from(y) - 40).abs() > 8),
        "it turns aside"
    );
    // Fire that hurts it nothing: the straight way.
    let straight = find(&sim, &dangers, &[0], 100, None, (8, 40), (72, 40), &[]).unwrap();
    assert!(
        straight
            .turns
            .iter()
            .all(|&(_, y)| (i32::from(y) - 40).abs() <= TILE)
    );
    assert!(straight.turns.len() <= way.turns.len());
}

#[test]
fn a_way_through_fire_counts_the_health_it_costs() {
    let sim = Simulation::new();
    let dangers = one_defense((40, 40), 8);
    // From inside the fire, the unit loses health getting out.
    let way = find(&sim, &dangers, &[2000], 100, None, (40, 44), (72, 40), &[]).unwrap();
    assert!(way.lost > 0);
    assert_eq!(way.passes, vec![0]);
    // A sturdier unit loses less of its health on the same way.
    let sturdy = find(&sim, &dangers, &[2000], 1000, None, (40, 44), (72, 40), &[]).unwrap();
    assert!(sturdy.lost < way.lost);
}

#[test]
fn a_way_keeps_out_of_the_circles_it_shuns() {
    let sim = Simulation::new();
    let dangers = one_defense((0, 0), 0);
    let shun = [((40, 40), 10)];
    let way = find(&sim, &dangers, &[0], 100, None, (8, 40), (72, 40), &shun).unwrap();
    let inner = &way.path[1..way.path.len() - 1];
    assert!(
        inner
            .iter()
            .all(|&middle| distance_sq(middle, (40, 40)) > 10 * 10)
    );
    assert_eq!(way.turns.last(), Some(&(72, 40)));
    // Off the map there is no way.
    assert_eq!(
        find(&sim, &dangers, &[0], 100, None, (8, 40), (90, 40), &[]),
        None
    );
}

#[test]
fn a_unit_heads_for_the_first_turn_not_yet_reached() {
    let way = Way {
        turns: vec![(10, 10), (20, 10), (30, 10)],
        ..Way::default()
    };
    assert_eq!(way.next_from((9, 10), 4), Some((20, 10)));
    assert_eq!(way.next_from((0, 10), 4), Some((10, 10)));
    let last = Way {
        turns: vec![(10, 10)],
        ..Way::default()
    };
    assert_eq!(last.next_from((9, 10), 4), Some((10, 10)));
    assert_eq!(Way::default().next_from((9, 10), 4), None);
}

#[test]
fn an_army_way_weighs_the_enemy_that_beat_it_back() {
    let rules = crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
        "[VehicleTypes]\n0=HTNK\n[Warheads]\n0=AP\n[HTNK]\nStrength=400\nArmor=heavy\nCost=900\n\
         Primary=120mm\n[120mm]\nDamage=90\nROF=65\nRange=5.75\nProjectile=Cannon\nWarhead=AP\n\
         [Cannon]\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .unwrap();
    let mut interner = crate::sim::intern::StringInterner::new();
    let tank = interner.intern("HTNK");
    let profiles = Profiles::new(&interner, &rules);
    let threat = |repulse| Threat {
        cell: (40, 40),
        type_id: tank,
        hp: 400,
        defense: false,
        repulse,
        cargo: Vec::new(),
    };
    let dangers = Dangers::cover(vec![threat(false), threat(true)], &[8, 12], (80, 80));
    let mut army = Force::default();
    army.add(tank, profiles.get(tank).unwrap(), 400);
    // A tank it sees counts nothing for the army's way: the army fights it
    // wherever it meets it. The tanks that beat an attack back there count,
    // as a defense does.
    let fire = dangers.defense_fire_at(&profiles, &army);
    assert_eq!(fire[0], 0);
    assert!(fire[1] > 0);
}

#[test]
fn a_ground_way_detours_around_a_thin_cliff_splitting_a_tile() {
    use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid, zone_class};
    use crate::rules::locomotor_type::MovementZone;
    use crate::sim::pathfinding::{PathGrid, passability::LandType, zone_map::ZoneGrid};

    // 80x80 ground arena with a 2-cell vertical cliff at x = 41..=42 (inside
    // tile tx = 10, which spans x = 40..=43!) for y = 20..=60. An opening
    // exists above y < 20 (and below y > 60). Neither A* nor turn
    // simplification may tunnel straight across x = 41..=42.
    let (w, h) = (80u16, 80u16);
    let mut cells = Vec::with_capacity(usize::from(w) * usize::from(h));
    for y in 0..h {
        for x in 0..w {
            let mut cell = ResolvedTerrainCell::clear_for_test(x, y);
            let cliff = (41..=42).contains(&x) && (20..=60).contains(&y);
            cell.zone_type = if cliff {
                zone_class::IMPASSABLE
            } else {
                zone_class::GROUND
            };
            cell.land_type = if cliff {
                LandType::Rock.as_index()
            } else {
                LandType::Clear.as_index()
            };
            cell.ground_walk_blocked = cliff;
            cells.push(cell);
        }
    }
    let terrain = ResolvedTerrainGrid::from_cells(w, h, cells);
    let path_grid = PathGrid::from_resolved_terrain(&terrain);
    let zones = ZoneGrid::build_with_terrain(&path_grid, &terrain, &[], w, h);
    let mut sim = Simulation::new();
    *sim.resolved_terrain_mut_for_test() = Some(terrain);
    *sim.zone_grid_mut_for_test() = Some(zones.into());

    let reach = super::super::army::reach_at(&sim, MovementZone::Infantry, (36, 40)).unwrap();
    let dangers = Dangers::cover(Vec::new(), &[], (i32::from(w), i32::from(h)));
    let way = find(
        &sim,
        &dangers,
        &[],
        75,
        Some(reach),
        (36, 40),
        (48, 40),
        &[],
    )
    .expect("route exists around the cliff");
    assert!(
        way.turns.iter().any(|&(_, y)| y < 20 || y > 60),
        "turns {:?} must go around the cliff instead of jumping across x=41..=42",
        way.turns
    );
    assert!(
        way.turns
            .iter()
            .all(|&(x, y)| !((41..=42).contains(&x) && (20..=60).contains(&y))),
        "no turn may land inside the cliff: {:?}",
        way.turns
    );

    // Same-tile opposite sides: (40, 40) and (43, 40) are both in tile (10, 10)
    // but separated by the cliff at x = 41..=42.
    let same_tile = find(
        &sim,
        &dangers,
        &[],
        75,
        Some(reach),
        (40, 40),
        (43, 40),
        &[],
    )
    .expect("route exists around cliff even when start and goal share a 4x4 tile");
    assert!(
        same_tile.turns.iter().any(|&(_, y)| y < 20 || y > 60),
        "same-tile opposite sides must still detour around cliff: {:?}",
        same_tile.turns
    );
}

#[test]
fn a_ground_way_takes_a_bridge_an_engineer_just_repaired() {
    use crate::rules::locomotor_type::MovementZone;
    use crate::sim::world::FrameEffects;
    use crate::sim::world::bridge_orchestrator::repair_from_engineer;
    use crate::sim::world::entry_test_fixture::{FORD_BRIDGE_ROW, broken_bridge_beside_a_ford};

    let (mut sim, rules, engineer) = broken_bridge_beside_a_ford();
    let (from, to) = ((14, FORD_BRIDGE_ROW), (25, FORD_BRIDGE_ROW));
    let way = |sim: &Simulation| {
        let reach = super::super::army::reach_at(sim, MovementZone::Normal, from).unwrap();
        let dangers = Dangers::cover(Vec::new(), &[], (33, 33));
        let way = find(sim, &dangers, &[], 400, Some(reach), from, to, &[])
            .expect("the ford joins the banks");
        let column =
            army(sim, &dangers, &[], 400, Some(reach), from, to).expect("the army can get across");
        assert_eq!(column.path, way.path);
        way
    };
    let uses_ford = |way: &Way| way.path.iter().any(|&(_, y)| y >= 24);
    let broken = way(&sim);
    assert!(uses_ford(&broken), "{:?}", broken.path);

    assert!(
        repair_from_engineer(&mut sim, &rules, engineer, &mut FrameEffects::default()).unwrap()
    );
    assert!(sim.rebuild_dynamic_navigation(&rules));
    let repaired = way(&sim);
    assert!(!uses_ford(&repaired), "{:?}", repaired.path);
    assert!(repaired.path.len() < broken.path.len());
}

#[test]
fn an_army_uses_the_distant_ramp_even_when_both_cliff_edges_share_a_zone() {
    use crate::map::resolved_terrain::{test_clear_cell, test_grid};
    use crate::rules::locomotor_type::MovementZone;
    use crate::sim::pathfinding::{PathGrid, zone_map::ZoneGrid};

    // Place the drop both inside a routing tile and on a tile boundary.
    // Every cell is walkable, but the only descent is near the top of the map.
    for edge in [40, 42] {
        let terrain = test_grid(80, 80, |x, y| {
            let mut cell = test_clear_cell(x, y);
            cell.level = if x < edge {
                4
            } else if (8..=11).contains(&y) {
                3u16.saturating_sub(x - edge) as u8
            } else {
                0
            };
            cell
        });
        let paths = PathGrid::from_resolved_terrain(&terrain);
        let zones = ZoneGrid::build_with_terrain(&paths, &terrain, &[], 80, 80);
        let mut sim = Simulation::new();
        *sim.path_grid_mut_for_test() = Some(paths.into());
        *sim.zone_grid_mut_for_test() = Some(zones.into());
        *sim.resolved_terrain_mut_for_test() = Some(terrain);
        let dangers = Dangers::cover(Vec::new(), &[], (80, 80));
        let left = (edge - 1, 52);
        let right = (edge + 1, 52);
        let reach = super::super::army::reach_at(&sim, MovementZone::Normal, left).unwrap();
        assert_eq!(
            Some(reach),
            super::super::army::reach_at(&sim, MovementZone::Normal, right)
        );
        for (from, to) in [(left, right), (right, left)] {
            let way = army(&sim, &dangers, &[], 400, Some(reach), from, to).unwrap();
            assert!(
                way.turns.iter().any(|&(_, y)| (8..=11).contains(&y)),
                "{way:?}"
            );
            assert_eq!(way.turns.last(), Some(&to));
            let air = army(&sim, &dangers, &[], 400, None, from, to).unwrap();
            assert_eq!(air.turns, [to]);
            // A burrowing column passes under the cliff.
            let under = super::super::army::reach_at(&sim, MovementZone::Subterranean, from);
            let way = army(&sim, &dangers, &[], 400, under, from, to).unwrap();
            assert!(under.is_some());
            assert_eq!(way.turns, [to]);
        }
    }
}
