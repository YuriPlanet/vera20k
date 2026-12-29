//! The widening search on an east-west corridor one cell wide.
use super::*;

fn search(
    grid: &PathGrid,
    start: (u16, u16),
    goal: (u16, u16),
    entry: &dyn SearchFootEntry,
) -> Result<Vec<LayeredPathStep>, PathSearchFailure> {
    let (width, height) = (grid.width(), grid.height());
    let zones = (0..height)
        .flat_map(|y| (0..width).map(move |_| if y == start.1 { 1 } else { 2 }))
        .collect();
    let graph = ZoneLevelGraph::new(2).with_cell_zone_ids(zones, width, height);
    let blockers = BlockerNeighborCounts::new(width, height);
    let gate = HierarchyGate {
        route_zones: &graph,
        marked_zones: &MarkedZones::from_iter([1]),
        blocker_neighbor_counts: blockers.view(None),
        zone_route: &[1],
    };
    astar_search_along_route_in::<_, true>(
        grid,
        start,
        MovementLayer::Ground,
        goal,
        entry,
        None,
        2,
        Some(gate),
        None,
        None,
    )
}
fn route(
    grid: &PathGrid,
    start: (u16, u16),
    goal: (u16, u16),
) -> Result<Vec<LayeredPathStep>, PathSearchFailure> {
    search(grid, start, goal, &WalkableEntry::new(grid))
}

#[test]
fn drivers_can_continue_straight_across_a_bending_zone() {
    struct Driver<'a> {
        grid: &'a PathGrid,
        peer: Option<(u16, u16)>,
    }

    impl SearchFootEntry for Driver<'_> {
        fn corridor_driver(&self) -> bool {
            true
        }

        fn corridor_window(&self) -> Option<u16> {
            Some(24)
        }

        fn corridor_peer(&self, pos: (u16, u16), layer: MovementLayer) -> Option<(u16, u16)> {
            let peer = self.peer?;
            if layer != MovementLayer::Ground {
                return None;
            }
            match pos {
                (3, 10) => Some(peer),
                (2, 9) => Some((19, 8)),
                (2, 10) => Some((19, 9)),
                _ => None,
            }
        }

        fn classify(&self, q: SearchEntryQuery) -> Result<u8, String> {
            WalkableEntry::new(self.grid).classify(q)
        }
    }
    let mut grid = PathGrid::new(24, 16);
    let start = (3, 9);
    let goal = (20, 8);
    let solve = |grid: &PathGrid, peer| {
        let zones = (0..16)
            .flat_map(|y| {
                (0..24).map(move |x| {
                    if (x < 15 && y == 9) || (x >= 15 && y == 8) {
                        1
                    } else {
                        2
                    }
                })
            })
            .collect();
        let graph = ZoneLevelGraph::new(2).with_cell_zone_ids(zones, 24, 16);
        let blockers = BlockerNeighborCounts::new(24, 16);
        let gate = HierarchyGate {
            route_zones: &graph,
            marked_zones: &MarkedZones::from_iter([1]),
            blocker_neighbor_counts: blockers.view(None),
            zone_route: &[1],
        };
        let driver = Driver { grid, peer };
        let path = astar_search_along_route_in::<_, true>(
            grid,
            start,
            MovementLayer::Ground,
            goal,
            &driver,
            None,
            2,
            Some(gate),
            None,
            None,
        )
        .unwrap();
        assert_eq!(path.len(), 18);
        assert_eq!(path.last().map(|p| (p.rx, p.ry)), Some(goal));
        path[15 - 3].ry
    };
    assert_eq!(solve(&grid, None), 9);
    assert_eq!(solve(&grid, Some((1, 10))), 8);
    assert_eq!(solve(&grid, Some((20, 9))), 9);
    grid.set_blocked(15, 10, true);
    assert_eq!(solve(&grid, Some((20, 9))), 8);
    assert_eq!(solve(&grid, None), 9);
    grid.set_blocked(15, 9, true);
    assert_eq!(solve(&grid, None), 8);
}

#[test]
fn following_a_parallel_order_requires_a_clear_approach_and_space_to_park() {
    let mut grid = PathGrid::new(48, 24);
    let route = ((3, 10), (40, 10));
    let leader = ((4, 10), (41, 10));
    assert!(grid.can_follow_on_ground(route, leader, 24));
    assert!(grid.can_follow_on_ground(route, ((5, 10), (41, 10)), 24));
    assert!(!grid.can_follow_on_ground(route, ((4, 10), (5, 10)), 24));
    assert!(!grid.can_follow_on_ground(((32, 10), (40, 10)), ((33, 10), (41, 10)), 24));
    assert!(!grid.can_follow_on_ground(((3, 0), (40, 0)), ((4, 0), (41, 0)), 24));
    grid.set_blocked(30, 11, true);
    assert!(grid.can_follow_on_ground(route, leader, 24));
    grid.set_blocked(27, 11, true);
    assert!(!grid.can_follow_on_ground(route, leader, 24));
}

#[test]
fn clear_routes_have_one_bend_in_every_octant() {
    for dx in [-12i32, -3, 0, 3, 12] {
        for dy in [-12i32, -3, 0, 3, 12] {
            let goal = ((24 + dx) as u16, (24 + dy) as u16);
            let mut here = (24u16, 24u16);
            let mut runs = Vec::new();
            for _ in 0..dx.abs().max(dy.abs()) {
                let step = DIRECTION_DELTAS
                    .iter()
                    .find(|&&(x, y)| {
                        let p = (
                            (i32::from(here.0) + x) as u16,
                            (i32::from(here.1) + y) as u16,
                        );
                        corridor::direct_step(here, p, goal)
                    })
                    .copied()
                    .unwrap();
                here = (
                    (i32::from(here.0) + step.0) as u16,
                    (i32::from(here.1) + step.1) as u16,
                );
                if runs.last() != Some(&step) {
                    runs.push(step);
                }
            }
            assert_eq!(here, goal);
            assert!(runs.len() <= 2);
        }
    }
}

#[test]
fn a_group_splits_by_gap_width_and_rechecks_after_a_closure() {
    let mut grid = PathGrid::new(31, 31);
    for x in 0..31 {
        grid.set_blocked(x, 15, !matches!(x, 11 | 17..=19));
    }
    // Southbound. The right of the formation is on the low-x side.
    let lane = |grid: &PathGrid, x: u16| {
        let hint = Passage::for_group(grid, (x, 5), (x, 25), 24, u64::from(x), |(i, j)| {
            (j == 5 && (13..=16).contains(&i))
                .then_some((u64::from(i), (i, 25)))
                .into_iter()
        })
        .unwrap();
        (0..31)
            .find(|&col| hint.approach((col, 15)).0 == 0)
            .unwrap()
    };
    assert_eq!([13, 14, 15, 16].map(|x| lane(&grid, x)), [11, 17, 18, 19]);
    grid.set_blocked(11, 15, true);
    assert_eq!(lane(&grid, 13), 17);
}

#[test]
fn single_file_queues_keep_immediate_avoidance_and_ignore_unrelated_orders() {
    let mut grid = PathGrid::new(26, 12);
    for y in 0..12 {
        grid.set_blocked(10, y, y != 2);
    }
    let plan = |start, goal, target| {
        Passage::for_group(&grid, start, goal, 24, 1, |cell| {
            (cell == (2, 2)).then_some((2, target)).into_iter()
        })
    };
    let queue = plan((1, 1), (21, 1), (21, 2)).unwrap();
    assert_eq!(queue.approach((10, 2)), (0, None));
    assert!(passage::wait_for_traffic(1, true));
    assert!(!passage::wait_for_traffic(2, true));
    assert!(passage::wait_for_traffic(2, false));
    assert!(plan((1, 1), (21, 1), (9, 2)).is_none());
    assert!(plan((8, 1), (13, 1), (13, 2)).is_none());
}

#[test]
fn single_file_alternates_sides_and_yields_to_an_opposing_move() {
    let mut grid = PathGrid::new(36, 36);
    for y in 0..36 {
        grid.set_blocked(18, y, y != 16);
    }
    let file = |row: u16, opposing: bool| {
        Passage::for_group(&grid, (7, row), (28, row), 24, u64::from(row), |(x, y)| {
            if x == 7 && (13..=18).contains(&y) {
                Some((u64::from(y), (28, y)))
            } else if opposing && (x, y) == (25, 16) {
                Some((99, (7, 16)))
            } else {
                None
            }
            .into_iter()
        })
        .unwrap()
        .files()
    };
    assert_eq!(
        [16, 17, 15, 18, 14, 13].map(|y| file(y, false).unwrap().wave),
        [0, 1, 2, 3, 4, 5]
    );
    assert!(file(16, true).is_none());
}

#[test]
fn a_sparse_queue_on_a_long_trip_stops_redistributing_at_the_entrance() {
    let mut grid = PathGrid::new(108, 40);
    for y in 0..40 {
        grid.set_blocked(16, y, !matches!(y, 14..=15 | 21..=23));
    }
    let plan = |x: u16, end: u16| {
        Passage::for_group(&grid, (x, 14), (end, 14), 24, 1, |pos| {
            (pos == (x - 1, 15))
                .then_some((2, (end - 1, 15)))
                .into_iter()
        })
    };
    assert!(plan(5, 92).is_some());
    assert!(plan(11, 92).is_none());
    assert!(plan(11, 34).is_some());
}

#[test]
fn opposite_directions_use_whole_openings_in_an_uneven_split() {
    let mut grid = PathGrid::new(40, 40);
    for y in 0..40 {
        grid.set_blocked(20, y, !matches!(y,14..=15|21..=23));
    }
    let groups = |x: u16| if x < 20 { 30 } else { 10 };
    let id = |x: u16, y: u16| u64::from(x) * 40 + u64::from(y);
    let at = |(x, y)| {
        (matches!(x, 9 | 10 | 30 | 31) && (16..=21).contains(&y))
            .then(|| (id(x, y), (groups(x), y)))
            .into_iter()
    };
    let lanes = |x| {
        (16..=21)
            .map(|y| {
                Passage::for_group(&grid, (x, y), (groups(x), y), 24, id(x, y), at)
                    .unwrap()
                    .files()
                    .unwrap()
                    .crossing
                    .1
            })
            .collect::<std::collections::BTreeSet<_>>()
    };
    assert_eq!(lanes(10), [14, 15].into());
    assert_eq!(lanes(30), [21, 22, 23].into());
}

#[test]
fn separated_columns_keep_the_nearer_opening_in_both_directions() {
    let mut grid = PathGrid::new(40, 40);
    for y in 0..40 {
        grid.set_blocked(20, y, !matches!(y,14..=15|21..=23));
    }
    let id = |x: u16, y: u16| u64::from(x) * 40 + u64::from(y);
    let at = |(x, y)| {
        if matches!(x, 9 | 10) && (20..=23).contains(&y) {
            Some((id(x, y), (30, y)))
        } else if matches!(x, 30 | 31) && (13..=16).contains(&y) {
            Some((id(x, y), (10, y)))
        } else {
            None
        }
        .into_iter()
    };
    for (x, y, target, opening) in [(10, 21, 30, 21..=23), (30, 14, 10, 14..=15)] {
        let hint = Passage::for_group(&grid, (x, y), (target, y), 24, id(x, y), at).unwrap();
        assert!(opening.contains(&hint.files().unwrap().crossing.1));
    }
}

#[test]
fn a_ground_file_clears_the_merging_area_before_recovering_its_width() {
    let mut grid = PathGrid::new(64, 32);
    for y in 0..32 {
        grid.set_blocked(16, y, !(13..=14).contains(&y));
    }
    let goal = (60, 11);
    let approach = Passage::for_group(&grid, (6, 10), goal, 24, 10, |(x, y)| {
        (x == 6 && (10..16).contains(&y))
            .then_some((u64::from(y), (60, y + 1)))
            .into_iter()
    })
    .unwrap();
    let file = approach.files().unwrap();
    let lane = file.crossing.1;
    assert!(Passage::leaving(&grid, (19, lane), goal, file).is_none());
    assert!(Passage::leaving(&grid, (26, lane + 1), goal, file).is_none());
    assert!(Passage::leaving(&grid, (26, lane), (40, 11), file).is_none());
    let exit = Passage::leaving(&grid, (26, lane), goal, file).unwrap();
    assert!(exit.approach((29, 11)).0 < exit.approach((29, lane)).0);
    assert!(Passage::leaving(&grid, (34, lane), goal, file).is_none());
}

#[test]
fn two_cells_pair_the_inner_files_then_fold_the_extra_rows_in_order() {
    let mut grid = PathGrid::new(32, 32);
    for y in 0..32 {
        grid.set_blocked(16, y, !(13..=14).contains(&y));
    }
    let plan = |row: u16, opposing: bool| {
        Passage::for_group(
            &grid,
            (6, row),
            (25, row + 1),
            24,
            u64::from(row),
            |(x, y)| {
                if x == 6 && (10..16).contains(&y) {
                    Some((u64::from(y), (25, y + 1)))
                } else if opposing && x == 22 && y == 13 {
                    Some((90, (5, 13)))
                } else {
                    None
                }
                .into_iter()
            },
        )
        .unwrap()
    };
    let mut slots = Vec::new();
    for row in 10..16 {
        let approach = plan(row, false);
        let lane = (13..=14)
            .find(|&y| approach.approach((16, y)).0 == 0)
            .unwrap();
        slots.push((lane, approach.files().unwrap().wave));
        assert!(plan(row, true).files().is_none());
    }
    assert_eq!(
        slots,
        [(13, 2), (14, 2), (13, 1), (13, 0), (14, 0), (14, 1)]
    );
}

#[test]
fn a_pair_of_lanes_accepts_a_column_from_either_side_in_order() {
    for reflected in [false, true] {
        let y = |v: u16| {
            if reflected {
                31_u16.saturating_sub(v)
            } else {
                v
            }
        };
        let mut grid = PathGrid::new(32, 32);
        for row in 0..32 {
            grid.set_blocked(16, y(row), !(15..=16).contains(&row));
        }
        let files = |row: u16| {
            Passage::for_group(
                &grid,
                (5, y(row)),
                (28, y(row + 4)),
                24,
                u64::from(row),
                |(x, side)| {
                    let r = y(side);
                    (x == 5 && (9..15).contains(&r))
                        .then(|| (u64::from(r), (28, y(r + 4))))
                        .into_iter()
                },
            )
            .unwrap()
            .files()
            .unwrap()
        };
        for (wave, pair) in [[13, 14], [11, 12], [9, 10]].into_iter().enumerate() {
            let [a, b] = pair.map(files);
            assert_eq!(a.wave, wave as u8);
            assert_eq!(b.wave, a.wave);
            assert_eq!((a.crossing, b.crossing), ((16, y(15)), (16, y(16))));
        }
    }
}

#[test]
fn a_busy_pair_leaves_room_for_the_entire_preceding_file() {
    let mut grid = PathGrid::new(48, 48);
    for row in 0..48 {
        grid.set_blocked(22, row, !(21..=22).contains(&row));
    }
    let file = Passage::for_group(&grid, (6, 16), (36, 16), 24, 0, |(x, y)| {
        ((6..14).contains(&x) && (16..28).contains(&y))
            .then(|| (u64::from(x - 6) * 12 + u64::from(y - 16), (x + 30, y)))
            .into_iter()
    })
    .unwrap()
    .files()
    .unwrap();
    assert_eq!(file.spacing, 8);
    assert_eq!(file.wave, 5);
}

#[test]
fn a_partial_view_of_two_openings_does_not_schedule_a_single_queue() {
    let mut grid = PathGrid::new(40, 40);
    for y in 0..40 {
        grid.set_blocked(18, y, !matches!(y, 14..=15 | 25..=27));
    }
    // The projected strip from row 11 ends inside the second gap.
    let hint = Passage::for_group(&grid, (4, 11), (30, 11), 24, 1, |(x, y)| {
        (x == 4 && (12..=16).contains(&y))
            .then_some((u64::from(y), (30, y)))
            .into_iter()
    })
    .unwrap();
    assert!(hint.files().is_none());
}

#[test]
fn a_ground_approach_to_a_deck_keeps_the_layered_route() {
    let mut grid = PathGrid::new(32, 24);
    for y in 0..24 {
        grid.set_blocked(9, y, !(11..=13).contains(&y));
    }
    let plan = |grid: &PathGrid| {
        Passage::for_group(grid, (2, 12), (28, 12), 24, 1, |cell| {
            (cell == (2, 13)).then_some((2, (28, 13))).into_iter()
        })
    };
    assert!(plan(&grid).is_some());
    grid.set_cell_for_test(13, 12, 0, true, true);
    assert!(plan(&grid).is_none());
}

#[test]
fn open_routes_do_not_scan_traffic_or_wrap_at_map_edges() {
    let grid = PathGrid::new(64, 64);
    for (start, end) in [((0, 0), (50, 0)), ((4, 4), (60, 60)), ((1, 60), (1, 1))] {
        assert!(
            Passage::for_group(&grid, start, end, 24, 1, |_| -> std::iter::Empty<_> {
                panic!("an open strip needs no vehicle lookup")
            })
            .is_none()
        );
    }
}

#[test]
fn the_corridor_opens_in_both_directions_and_forgets_the_previous_route() {
    let mut grid = PathGrid::new(21, 17);
    for y in 0..16 {
        grid.set_blocked(10, y, true);
    }
    let a = (2, 8);
    let b = (18, 8);
    for (start, goal) in [(a, b), (b, a)] {
        let path = route(&grid, start, goal).unwrap();
        assert!(path.iter().any(|s| (s.rx, s.ry) == (10, 16)));
        assert_eq!(path, route(&grid, start, goal).unwrap());
    }
    grid.set_blocked(10, 16, true);
    assert_eq!(
        route(&grid, a, b),
        Err(PathSearchFailure::CellSearchExhausted)
    );
    grid.set_blocked(10, 8, false);
    let straight = route(&grid, a, b).unwrap();
    assert_eq!(straight.len(), 17);
    assert!(straight.iter().all(|s| s.ry == 8));
}

#[test]
fn a_costly_but_passable_barrier_also_releases_the_boundary() {
    struct Traffic;
    impl SearchFootEntry for Traffic {
        fn classify(&self, query: SearchEntryQuery) -> Result<u8, String> {
            Ok(match query.candidate {
                SearchEntryCandidate::CopiedCoord((5, 2..=4)) => 2,
                _ => 0,
            })
        }
    }
    let grid = PathGrid::new(11, 7);
    let path = search(&grid, (1, 3), (9, 3), &Traffic).unwrap();
    assert!(path.iter().any(|s| s.rx == 5 && !(2..=4).contains(&s.ry)));
}

#[test]
fn an_urgent_retry_only_counts_on_a_distant_driver_clearing_a_different_slot() {
    struct Column {
        at: u16,
        slot: (u16, u16),
    }
    impl SearchFootEntry for Column {
        fn classify(&self, query: SearchEntryQuery) -> Result<u8, String> {
            Ok(match query.candidate {
                SearchEntryCandidate::CopiedCoord((x, 3)) if x == self.at => 2,
                _ => 0,
            })
        }
        fn corridor_peer(&self, pos: (u16, u16), layer: MovementLayer) -> Option<(u16, u16)> {
            (pos == (self.at, 3) && layer == MovementLayer::Ground).then_some(self.slot)
        }
    }

    let grid = PathGrid::new(18, 7);
    let goal = (16, 3);
    let waits = |at, slot| {
        let path = search(&grid, (1, 3), goal, &Column { at, slot }).unwrap();
        assert_eq!(path.last().map(|p| (p.rx, p.ry)), Some(goal));
        path.iter().any(|p| (p.rx, p.ry) == (at, 3))
    };
    assert!(waits(7, (16, 4)));
    assert!(!waits(7, goal));
    assert!(!waits(7, (7, 3)));
    assert!(!waits(3, (16, 4)));
}

#[test]
fn an_urgent_retry_prices_a_moving_column_below_a_long_detour() {
    struct Line {
        ahead: (u16, u16),
        other: Option<(u16, u16)>,
        closed: bool,
        opposing: bool,
    }

    impl SearchFootEntry for Line {
        fn corridor_driver(&self) -> bool {
            true
        }

        fn corridor_peer(&self, pos: (u16, u16), layer: MovementLayer) -> Option<(u16, u16)> {
            match (layer, pos) {
                (MovementLayer::Ground, (4, 18)) => Some(self.ahead),
                (MovementLayer::Ground, (3, 17)) => self.other,
                (MovementLayer::Ground, (3, 19)) if self.opposing => Some((0, 19)),
                _ => None,
            }
        }

        fn classify(&self, query: SearchEntryQuery) -> Result<u8, String> {
            Ok(match query.candidate {
                SearchEntryCandidate::CopiedCoord((4, 18)) if !self.closed => 2,
                SearchEntryCandidate::CopiedCoord((4, 1..=35)) => 7,
                _ => 0,
            })
        }

        fn code2_chain_jams(&self, _: (u16, u16), _: MovementLayer) -> Result<bool, String> {
            Ok(false)
        }
    }

    let grid = PathGrid::new(32, 37);
    let goal = (25, 18);
    let through = |ahead, other, closed, opposing| {
        let line = Line {
            ahead,
            other,
            closed,
            opposing,
        };
        let path = search(&grid, (3, 18), goal, &line).unwrap();
        assert_eq!(path.last().map(|p| (p.rx, p.ry)), Some(goal));
        path.iter().any(|p| (p.rx, p.ry) == (4, 18))
    };
    let adjacent = Some((25, 17));
    assert!(through((25, 19), adjacent, false, false));
    assert!(!through((25, 19), None, false, false));
    assert!(!through((25, 19), Some((3, 17)), false, false));
    assert!(!through((1, 18), adjacent, false, false));
    assert!(!through((4, 18), adjacent, false, false));
    assert!(!through(goal, adjacent, false, false));
    assert!(!through((25, 19), adjacent, true, false));
    assert!(!through((25, 19), adjacent, false, true));
}

#[test]
fn an_urgent_retry_leaves_a_column_that_opposing_traffic_has_stopped() {
    struct Lane {
        /// A friendly vehicle heading west.
        opposing: Option<(u16, u16)>,
        /// Destination of a second vehicle on the lane's row.
        along: Option<(u16, u16)>,
        /// Whether the traffic in front of the column is jammed.
        jammed: bool,
        /// An allied player's vehicle heading west.
        ally: Option<(u16, u16)>,
        /// Whether the vehicles in front of the column can be followed.
        readable: bool,
    }

    impl SearchFootEntry for Lane {
        fn corridor_driver(&self) -> bool {
            true
        }

        fn corridor_peer(&self, pos: (u16, u16), layer: MovementLayer) -> Option<(u16, u16)> {
            match (layer, pos) {
                (MovementLayer::Ground, (4, 18)) => Some((25, 19)),
                (MovementLayer::Ground, (3, 17)) => Some((25, 17)),
                (MovementLayer::Ground, (12, 18)) if self.along.is_some() => self.along,
                (MovementLayer::Ground, cell) if Some(cell) == self.opposing => Some((0, cell.1)),
                _ => None,
            }
        }

        fn corridor_traffic(&self, pos: (u16, u16), layer: MovementLayer) -> Option<(u16, u16)> {
            self.corridor_peer(pos, layer).or_else(|| {
                (layer == MovementLayer::Ground && Some(pos) == self.ally).then_some((0, pos.1))
            })
        }

        fn classify(&self, query: SearchEntryQuery) -> Result<u8, String> {
            Ok(match query.candidate {
                SearchEntryCandidate::CopiedCoord((4, 18)) => 2,
                SearchEntryCandidate::CopiedCoord((4, 1..=35)) => 7,
                _ => 0,
            })
        }

        fn code2_chain_jams(&self, cell: (u16, u16), layer: MovementLayer) -> Result<bool, String> {
            assert_eq!((cell, layer), ((4, 18), MovementLayer::Ground));
            if self.readable {
                Ok(self.jammed)
            } else {
                Err("the line ahead cannot be followed".into())
            }
        }
    }

    let grid = PathGrid::new(32, 37);
    let goal = (25, 18);
    let queues_beside = |opposing, along, jammed, ally| {
        let lane = Lane {
            opposing,
            along,
            jammed,
            ally,
            readable: true,
        };
        let path = search(&grid, (3, 18), goal, &lane).unwrap();
        assert_eq!(path.last().map(|p| (p.rx, p.ry)), Some(goal));
        path.iter().any(|p| (p.rx, p.ry) == (4, 18))
    };
    let queues = |opposing, along, jammed| queues_beside(opposing, along, jammed, None);
    // One-way traffic queues whatever the vehicles ahead are doing.
    assert!(queues(None, None, true));
    assert!(queues(None, Some((25, 20)), true));
    // An opposing vehicle ahead matters once the column has nowhere to go.
    assert!(queues(Some((12, 18)), None, false));
    assert!(!queues(Some((12, 18)), None, true));
    assert!(!queues(Some((19, 30)), None, true));
    // Beyond the scan or behind the driver it does not.
    assert!(queues(Some((20, 18)), None, true));
    assert!(queues(Some((1, 18)), None, true));
    // An ally's vehicle counts like the player's own.
    assert!(queues_beside(None, None, false, Some((12, 18))));
    assert!(!queues_beside(None, None, true, Some((12, 18))));
    assert!(queues_beside(None, None, true, Some((20, 18))));
    // One driving the other way right beside the driver always counts.
    assert!(!queues_beside(None, None, false, Some((3, 19))));
    assert!(!queues_beside(Some((2, 19)), None, false, None));
    // A line that cannot be followed fails the search, as an unreadable
    // cell does.
    let unreadable = Lane {
        opposing: None,
        along: None,
        jammed: true,
        ally: None,
        readable: false,
    };
    assert!(matches!(
        search(&grid, (3, 18), goal, &unreadable),
        Err(PathSearchFailure::CellEntryUnavailable(_))
    ));
}

#[test]
fn a_moving_bridge_queue_can_beat_a_long_retreat_on_an_urgent_retry() {
    struct Ramp {
        slot: (u16, u16),
        class: u8,
    }
    const MOUTH: (u16, u16) = (4, 18);
    impl SearchFootEntry for Ramp {
        fn corridor_driver(&self) -> bool {
            true
        }

        fn corridor_peer(&self, pos: (u16, u16), layer: MovementLayer) -> Option<(u16, u16)> {
            (pos == MOUTH && layer == MovementLayer::Ground).then_some(self.slot)
        }

        fn classify(&self, query: SearchEntryQuery) -> Result<u8, String> {
            Ok(match query.candidate {
                SearchEntryCandidate::CopiedCoord(MOUTH) => self.class,
                SearchEntryCandidate::CopiedCoord((4, 1..=35)) => 7,
                _ => 0,
            })
        }
    }

    let mut grid = PathGrid::new(32, 37);
    let goal = (25, 18);
    let through = |grid: &PathGrid, slot, class| {
        let path = search(grid, (3, 18), goal, &Ramp { slot, class }).unwrap();
        assert_eq!(path.last().map(|p| (p.rx, p.ry)), Some(goal));
        path.iter().any(|p| (p.rx, p.ry) == MOUTH)
    };
    let next = (25, 19);
    assert!(!through(&grid, next, 2));
    grid.set_cell_for_test(9, 18, 0, true, true);
    assert!(through(&grid, next, 2));
    assert!(!through(&grid, goal, 2));
    assert!(!through(&grid, MOUTH, 2));
    assert!(!through(&grid, (1, 18), 2));
    assert!(!through(&grid, next, 7));
}

#[test]
fn widening_keeps_the_budget_and_does_not_restart_a_cancelled_search() {
    struct Cancellable;
    impl SearchFootEntry for Cancellable {
        fn classify(&self, query: SearchEntryQuery) -> Result<u8, String> {
            Ok(match query.candidate {
                SearchEntryCandidate::CopiedCoord((40, _)) => 7,
                _ => 0,
            })
        }
        fn keeps_searching(&self, expanded: u32) -> bool {
            assert_eq!(expanded, PROGRESS_STRIDE);
            false
        }
    }
    let grid = PathGrid::new(64, 64);
    let before = search_steps();
    let result = search(&grid, (2, 32), (60, 32), &Cancellable);
    assert_eq!(result, Err(PathSearchFailure::Stopped));
    assert_eq!(search_steps() - before, u64::from(PROGRESS_STRIDE));
}

/// A bounded corridor search that its limit stops answers with the stretch
/// to the cell nearest the goal it has expanded on its coarse route, when
/// that cell is at least four cells nearer the goal than the start. Without
/// a window, without a bound, or short of that progress, it fails as any
/// stopped search does.
#[test]
fn a_stopped_corridor_search_answers_with_its_nearest_stretch() {
    struct Bounded {
        window: Option<u16>,
        bounded: bool,
    }
    impl SearchFootEntry for Bounded {
        fn corridor_window(&self) -> Option<u16> {
            self.window
        }
        fn classify(&self, query: SearchEntryQuery) -> Result<u8, String> {
            Ok(match query.candidate {
                SearchEntryCandidate::CopiedCoord((40, _)) => 7,
                _ => 0,
            })
        }
        fn keeps_searching(&self, expanded: u32) -> bool {
            assert_eq!(expanded, PROGRESS_STRIDE);
            false
        }
        fn bounded_search(&self) -> bool {
            self.bounded
        }
    }
    // A wall as high as the map stands between the start and the goal, so
    // the search floods its own side until its limit stops it. The trip is
    // too short for a refined window to end the search first, and only the
    // start's row lies on the coarse route.
    let grid = PathGrid::new(64, 64);
    let goal = (45, 32);
    let stop = |start, window, bounded| {
        let before = search_steps();
        let found = search(&grid, start, goal, &Bounded { window, bounded });
        assert_eq!(search_steps() - before, u64::from(PROGRESS_STRIDE));
        found
    };
    let path = stop((2, 32), Some(24), true).expect("the stretch to the wall");
    assert_eq!(path.first().map(|s| (s.rx, s.ry)), Some((2, 32)));
    assert_eq!(path.last().map(|s| (s.rx, s.ry)), Some((39, 32)));
    assert!(
        path.iter()
            .all(|s| s.ry == 32 && s.layer == MovementLayer::Ground)
    );
    assert_eq!(stop((2, 32), None, true), Err(PathSearchFailure::Stopped));
    assert_eq!(
        stop((2, 32), Some(24), false),
        Err(PathSearchFailure::Stopped)
    );
    // The wall is three cells nearer the goal than this start.
    assert_eq!(
        stop((36, 32), Some(24), true),
        Err(PathSearchFailure::Stopped)
    );
}

/// A re-path that takes its route a queue at a time follows a moving
/// friendly more than a positioning radius ahead whatever its trip's length,
/// where a search without a window, or one with that friendly nearer, goes
/// the long way round. The trip here is too short for a refined window.
#[test]
fn a_short_corridor_repath_queues_behind_distant_traffic() {
    struct Traffic<'a> {
        grid: &'a PathGrid,
        window: Option<u16>,
    }
    impl SearchFootEntry for Traffic<'_> {
        fn corridor_window(&self) -> Option<u16> {
            self.window
        }
        fn classify(&self, query: SearchEntryQuery) -> Result<u8, String> {
            match query.candidate {
                SearchEntryCandidate::CopiedCoord((14, 4)) => Ok(2),
                _ => WalkableEntry::new(self.grid).classify(query),
            }
        }
    }
    // A wall across the map with a moving friendly in its near gap and a
    // far gap the long way round.
    let mut grid = PathGrid::new(30, 34);
    for y in 0..34 {
        if y != 4 && y != 30 {
            grid.set_blocked(14, y, true);
        }
    }
    let goal = (22, 4);
    let through = |start, window| {
        let path = search(
            &grid,
            start,
            goal,
            &Traffic {
                grid: &grid,
                window,
            },
        )
        .unwrap();
        assert_eq!(path.last().map(|s| (s.rx, s.ry)), Some(goal));
        path.iter().any(|s| (s.rx, s.ry) == (14, 4))
    };
    assert!(through((2, 4), Some(24)), "the friendly twelve cells ahead");
    assert!(!through((2, 4), None), "no window");
    assert!(!through((8, 4), Some(24)), "the friendly six cells ahead");
}

#[test]
fn an_open_corridor_defers_lane_exits_without_asking_the_mover() {
    struct OnlyRow(Cell<usize>);
    impl SearchFootEntry for OnlyRow {
        fn classify(&self, query: SearchEntryQuery) -> Result<u8, String> {
            assert!(matches!(
                query.candidate,
                SearchEntryCandidate::CopiedCoord((_, 1))
            ));
            self.0.set(self.0.get() + 1);
            Ok(0)
        }
    }
    let entry = OnlyRow(Cell::new(0));
    let path = search(&PathGrid::new(20, 3), (0, 1), (19, 1), &entry).unwrap();
    assert_eq!(path.len(), 20);
    assert_eq!(entry.0.get(), 19);
}

#[test]
fn widening_keeps_the_layer_and_height_of_a_bridge_exit() {
    let mut grid = PathGrid::new(9, 3);
    for x in 0..9 {
        grid.set_cell_for_test(
            x,
            1,
            if (2..7).contains(&x) { 0 } else { 4 },
            (2..7).contains(&x),
            false,
        );
    }
    let path = route(&grid, (0, 1), (8, 1)).unwrap();
    assert_eq!(path.len(), 9);
    for step in path {
        let expected = if (2..7).contains(&step.rx) {
            MovementLayer::Bridge
        } else {
            MovementLayer::Ground
        };
        assert_eq!((step.layer, step.path_height()), (expected, 4));
    }
}

#[test]
fn a_detour_away_from_the_goal_needs_more_than_one_window() {
    struct Partial<'a>(&'a PathGrid);
    impl SearchFootEntry for Partial<'_> {
        fn corridor_window(&self) -> Option<u16> {
            Some(4)
        }
        fn classify(&self, query: SearchEntryQuery) -> Result<u8, String> {
            WalkableEntry::new(self.0).classify(query)
        }
    }
    let mut grid = PathGrid::new(21, 13);
    for y in 0..12 {
        grid.set_blocked(3, y, true);
    }
    let start = (2, 1);
    let goal = (18, 1);
    let path = search(&grid, start, goal, &Partial(&grid)).unwrap();
    assert_eq!(path.last().map(|s| (s.rx, s.ry)), Some(goal));
    grid.set_blocked(3, 1, false);
    let path = search(&grid, start, goal, &Partial(&grid)).unwrap();
    assert_eq!(path.last().map(|s| (s.rx, s.ry)), Some((6, 1)));
}

#[test]
fn a_tube_is_offered_once_even_when_its_entrance_is_on_the_boundary() {
    use crate::map::tube_facts::TubeFact;
    struct Tube(Cell<u32>);
    impl SearchFootEntry for Tube {
        fn classify(&self, query: SearchEntryQuery) -> Result<u8, String> {
            if query.direction == 8 {
                self.0.set(self.0.get() + 1);
                return Ok(7);
            }
            Ok(
                if matches!(query.candidate, SearchEntryCandidate::CopiedCoord((1, 1))) {
                    7
                } else {
                    0
                },
            )
        }
    }
    let mut cells: Vec<_> = (0..3)
        .flat_map(|y| (0..5).map(move |x| crate::map::resolved_terrain::test_flat_cell(x, y)))
        .collect();
    cells[5].tube_index = Some(TubeId(0));
    let terrain = ResolvedTerrainGrid::from_cells_with_tubes(
        5,
        3,
        cells,
        vec![TubeFact::explicit((0, 1), (3, 1), 2, vec![2, 2, 2])],
    );
    let graph = ZoneLevelGraph::new(2).with_cell_zone_ids(
        vec![2, 2, 2, 2, 2, 1, 1, 1, 1, 1, 2, 2, 2, 2, 2],
        5,
        3,
    );
    let blockers = BlockerNeighborCounts::new(5, 3);
    let gate = HierarchyGate {
        route_zones: &graph,
        marked_zones: &MarkedZones::from_iter([1]),
        blocker_neighbor_counts: blockers.view(None),
        zone_route: &[1],
    };
    let tube = Tube(Cell::new(0));
    let path = astar_search_along_route_in::<_, true>(
        &PathGrid::new(5, 3),
        (0, 1),
        MovementLayer::Ground,
        (4, 1),
        &tube,
        None,
        0,
        Some(gate),
        Some(&terrain),
        None,
    )
    .unwrap();
    assert_eq!(tube.0.get(), 1);
    assert_ne!(path[1].ry, 1);
}

mod bridge {
    use super::*;
    use crate::map::bridge_facts::{BridgeAnchorRelation, BridgeStampFamily, BridgeStampSlot};
    use crate::map::resolved_terrain::test_flat_cell;

    type Point = (u16, u16);

    struct Traffic(Vec<(Point, MovementLayer, Point)>);

    impl SearchFootEntry for Traffic {
        fn corridor_driver(&self) -> bool {
            true
        }

        fn corridor_peer(&self, pos: Point, layer: MovementLayer) -> Option<Point> {
            self.0
                .iter()
                .find_map(|&(at, plane, goal)| (at == pos && plane == layer).then_some(goal))
        }

        fn classify(&self, _query: SearchEntryQuery) -> Result<u8, String> {
            Ok(0)
        }
    }

    fn stacked_crossings() -> ResolvedTerrainGrid {
        use crate::map::{
            bridge_spans::BridgeSpans, map_file::parse_header, resolved_terrain::test_grid,
        };
        use crate::rules::ini_parser::IniFile;

        // A ground destination enables lane guidance. Two higher roads cross
        // the direct route, and ramps on both banks offer a longer way down.
        let ini = IniFile::from_str(
            "[Map]\nSize=0,0,24,24\n[VERABridgeSpans]\n\
             1=Concrete,X,14,24,34,24,4\n2=Concrete,Y,20,15,20,33,8\n3=Wood,Y,27,15,27,33,8",
        );
        let mut terrain = test_grid(48, 48, |x, y| {
            let mut cell = test_flat_cell(x, y);
            if !(14..=34).contains(&x) {
                cell.level = y.saturating_sub(20).min(4) as u8;
            }
            cell
        });
        terrain.install_bridge_spans(
            BridgeSpans::parse(&ini, &parse_header(&ini).unwrap())
                .unwrap()
                .unwrap(),
        );
        terrain
    }

    #[test]
    fn lane_guidance_follows_the_deck_when_revisiting_the_same_cell() {
        let terrain = stacked_crossings();
        let grid = PathGrid::from_resolved_terrain(&terrain);
        let driver = Traffic(Vec::new());
        let mut guide = bridge_route::Guide::new(&grid, &terrain, &driver, (37, 37));
        let crossing = (20, 24);
        for (level, straight, sideways) in [
            (4, (21, 24), (20, 25)),
            (8, (20, 25), (21, 24)),
            (4, (21, 24), (20, 25)),
        ] {
            assert_eq!(guide.cost(crossing, straight, true, true, level), 0.0);
            assert!(guide.cost(crossing, sideways, true, true, level) > 0.0);
        }
    }

    #[test]
    fn a_parked_tank_at_a_crossing_only_blocks_its_own_deck() {
        struct Parked(i16);
        impl SearchFootEntry for Parked {
            fn deck_peer(&self, at: Point, level: i16) -> Option<Point> {
                (at == (20, 24) && level == self.0).then_some(at)
            }
            fn classify(&self, _: SearchEntryQuery) -> Result<u8, String> {
                Ok(0)
            }
        }
        let terrain = stacked_crossings();
        let grid = PathGrid::from_resolved_terrain(&terrain);
        for parked in [4, 8] {
            let traffic = Parked(parked);
            let mut guide = bridge_route::Guide::new(&grid, &terrain, &traffic, (37, 37));
            for (level, from, side) in [(4, (19, 24), (20, 25)), (8, (20, 23), (21, 24))] {
                let cost = guide.cost(from, (20, 24), true, true, level);
                assert_eq!(cost > 0.0, level == parked);
                let pass = guide.cost(from, side, true, true, level);
                let merge = guide.cost(from, side, false, true, level);
                assert_eq!(pass == merge, level == parked);
            }
        }
    }

    #[test]
    fn a_parked_friend_between_crossings_keeps_drivers_on_the_lower_road() {
        const BLOCKER: Point = (23, 24);
        struct Driver<'a>(&'a ResolvedTerrainGrid);
        impl SearchFootEntry for Driver<'_> {
            fn corridor_driver(&self) -> bool {
                true
            }

            fn deck_peer(&self, at: Point, level: i16) -> Option<Point> {
                (at == BLOCKER && level == 4).then_some(at)
            }

            fn classify(&self, query: SearchEntryQuery) -> Result<u8, String> {
                let SearchEntryCandidate::CopiedCoord(p) = query.candidate else {
                    unreachable!()
                };
                let height = query.path_height as i16;
                if self.0.deck_at_level(p, height) == Some(height) {
                    return Ok(if p == BLOCKER { 2 } else { 0 });
                }
                // Bare Traffic allows driving straight off a four-level
                // cliff next to the ramp. Keep the real valley approaches.
                Ok(
                    if self
                        .0
                        .cell(p.0, p.1)
                        .is_some_and(|cell| height.abs_diff(i16::from(cell.level)) <= 1)
                    {
                        0
                    } else {
                        7
                    },
                )
            }
        }
        let terrain = stacked_crossings();
        let grid = PathGrid::from_resolved_terrain(&terrain);
        let driver = Driver(&terrain);
        let mut options = AStarOptions::new(&driver);
        options.resolved_terrain = Some(&terrain);
        for (x, goal) in [(11, 37), (37, 11)] {
            let route =
                astar_search(&grid, (x, 24), MovementLayer::Ground, (goal, 24), &options).unwrap();
            assert_eq!(route.last().map(|s| (s.rx, s.ry)), Some((goal, 24)));
            assert!(route.iter().all(|s| s.path_height() == 4), "{route:?}");
            assert!(
                route
                    .iter()
                    .any(|s| s.rx == 23 && s.layer == MovementLayer::Bridge)
            );
            assert!(!route.iter().any(|s| (s.rx, s.ry) == BLOCKER));
        }
    }

    #[test]
    fn drivers_take_the_lower_bridge_over_a_ground_detour_in_both_directions() {
        let mut terrain = stacked_crossings();
        let route = |terrain: &ResolvedTerrainGrid, x, goal| {
            let grid = PathGrid::from_resolved_terrain(terrain);
            let driver = Traffic(Vec::new());
            let mut options = AStarOptions::new(&driver);
            options.resolved_terrain = Some(terrain);
            astar_search(&grid, (x, 24), MovementLayer::Ground, (goal, 24), &options).unwrap()
        };
        for (x, goal) in [(11, 37), (37, 11)] {
            let path = route(&terrain, x, goal);
            assert_eq!(path.len(), 27, "{path:?}");
            assert!(path.iter().all(|s| s.ry == 24 && s.path_height() == 4));
            assert!(path[3..24].iter().all(|s| s.layer == MovementLayer::Bridge));
        }
        let section = terrain
            .bridge_spans()
            .unwrap()
            .at_level((20, 24), 4)
            .unwrap()
            .section;
        assert!(terrain.damage_span_section(section, true));
        assert!(
            route(&terrain, 11, 37)
                .iter()
                .all(|s| s.layer == MovementLayer::Ground)
        );
        assert!(terrain.repair_span(section.span));
        assert!(
            route(&terrain, 11, 37)
                .iter()
                .all(|s| s.ry == 24 && s.path_height() == 4)
        );
    }

    fn crossing(vertical: bool) -> (PathGrid, ResolvedTerrainGrid) {
        crossing_on(vertical, 18, false)
    }

    fn crossing_on(
        vertical: bool,
        size: u16,
        another_span: bool,
    ) -> (PathGrid, ResolvedTerrainGrid) {
        let mut cells = Vec::new();
        let mut terrain = Vec::new();
        for y in 0..size {
            for x in 0..size {
                let mut tile = test_flat_cell(x, y);
                let mut cell = DEFAULT_WALKABLE_CELL;
                let (along, side) = if vertical { (y, x) } else { (x, y) };
                if ((5..=12).contains(&along) || (another_span && (29..=34).contains(&along)))
                    && (8..=10).contains(&side)
                {
                    cell.bridge_walkable = true;
                    cell.bridge_structural = true;
                    cell.bridge_marker_0x80 = side == 9;
                    cell.bridge_deck_level = 4;
                    cell.transition = true;
                    tile.has_bridge_deck = true;
                    tile.bridge_deck_level = 4;
                    tile.bridge_facts.anchor = Some(BridgeAnchorRelation {
                        anchor: if vertical { (9, y) } else { (x, 9) },
                        direction: if vertical { 6 } else { 0 },
                        family: if vertical {
                            BridgeStampFamily::Nwse
                        } else {
                            BridgeStampFamily::Nesw
                        },
                        slot: match side {
                            8 => BridgeStampSlot::Forward1,
                            9 => BridgeStampSlot::Anchor,
                            _ => BridgeStampSlot::Opposite,
                        },
                    });
                } else {
                    cell.ground_level = 4;
                    tile.level = 4;
                }
                cells.push(cell);
                terrain.push(tile);
            }
        }
        (
            PathGrid::from_cells(cells, size, size),
            ResolvedTerrainGrid::from_cells(size, size, terrain),
        )
    }

    #[test]
    fn open_bank_leaves_room_to_choose_a_turn_and_respects_the_next_crossing() {
        for vertical in [false, true] {
            let p = |x, y| if vertical { (y, x) } else { (x, y) };
            let (mut grid, terrain) = crossing_on(vertical, 48, false);
            let mut traffic = Traffic(Vec::new());
            let mut offset = Traffic(Vec::new());
            for x in 1..=2 {
                for y in 6..=12 {
                    if (x, y) != (2, 8) {
                        let row = if (x, y) == (2, 6) { 8 } else { y };
                        traffic
                            .0
                            .push((p(x, y), MovementLayer::Ground, p(x + 41, row)));
                        offset
                            .0
                            .push((p(x, y), MovementLayer::Ground, p(x + 41, y - 2)));
                    }
                }
            }
            let goal = p(43, 6);
            let approach =
                Passage::for_bridge(&grid, &terrain, p(2, 8), goal, 24, &traffic, None).unwrap();
            let file = approach.files().unwrap();
            let (_, lane) = p(file.crossing.0, file.crossing.1);
            let deck = file.deck_length().unwrap();
            assert_eq!(lane, 8);
            assert!(file.on_landing(&grid, goal, deck + 7));
            assert!(!file.on_landing(&grid, goal, deck + 11));
            for x in [9, 12, 16, 20] {
                let renewed = Passage::leaving(&grid, p(x, lane), goal, file).unwrap();
                for path in [approach, renewed] {
                    assert_eq!(path.approach(p(14, lane)).0, 0);
                    assert!(path.approach(p(14, 7)).0 > 0);
                    // Staying straight and taking one open diagonal are
                    // equally useful. A full swing out is premature.
                    assert_eq!(path.approach(p(21, lane)).0, 0);
                    assert_eq!(path.approach(p(21, 7)).0, 0);
                    assert!(path.approach(p(21, 6)).0 > 0);
                    assert!(path.approach(p(21, 9)).0 > 0);
                    assert_eq!(path.approach(p(42, 6)).0, 0);
                    assert!(path.approach(p(42, lane)).0 > 0);
                }
            }
            let start = p(12, lane);
            // A closer destination permits an earlier move to the outer column.
            let closer = Passage::leaving(&grid, start, p(33, 6), file).unwrap();
            assert_eq!(closer.approach(p(21, 6)).0, 0);
            // The same vehicle and slot in a group shifted two files
            // sideways must hold the original lane instead of cutting in.
            let shifted = Passage::for_bridge(&grid, &terrain, p(2, 8), goal, 24, &offset, None)
                .unwrap()
                .files()
                .unwrap();
            assert!(shifted.full_deck());
            assert!(shifted.merges_in_parallel());
            assert!(Passage::leaving(&grid, start, goal, shifted).is_none());
            assert!(Passage::leaving(&grid, start, p(21, 6), file).is_none());
            assert!(Passage::leaving(&grid, start, p(43, 12), file).is_none());
            let (paired, _) = crossing_on(vertical, 48, true);
            assert!(Passage::leaving(&paired, start, goal, file).is_none());
            let (x, y) = p(22, 6);
            grid.set_blocked(x, y, true);
            assert!(Passage::leaving(&grid, start, goal, file).is_none());
            assert!(!file.on_landing(&grid, goal, deck + 7));
        }
    }

    #[test]
    fn only_a_driver_with_another_window_ahead_renews_the_deck_passage() {
        use crate::rules::locomotor_type::MovementZone;
        use crate::sim::pathfinding::zone_map::ZoneGrid;
        use crate::sim::pathfinding::zone_search::find_layered_path_after_entry;
        use crate::sim::pathfinding::zone_search::native_path_entry::NativePathEntry;
        use crate::util::native_x87::NativeF64Bits;

        struct Driver {
            coordinated: bool,
            consulted: Cell<bool>,
        }
        impl SearchFootEntry for Driver {
            fn corridor_driver(&self) -> bool {
                self.coordinated
            }
            fn corridor_window(&self) -> Option<u16> {
                Some(24)
            }
            fn classify(&self, _: SearchEntryQuery) -> Result<u8, String> {
                Ok(0)
            }
            fn finishing_threat_coefficient(&self) -> Result<NativeF64Bits, String> {
                Ok(NativeF64Bits::POSITIVE_ZERO)
            }
            fn hierarchy_house_threat(&self, _: i32) -> Result<i32, String> {
                Ok(0)
            }
            fn passage(&self, _: &PathGrid, _: Point, _: Point) -> Option<Passage> {
                self.consulted.set(true);
                None
            }
        }

        let (grid, terrain) = crossing_on(false, 48, false);
        let zones = ZoneGrid::build_with_native_bridge_geometry(
            &grid,
            &terrain,
            &[],
            48,
            48,
            Some((48, 48)),
        );
        // This synthetic deck has no map bridge records. Start at the
        // route decision after admission, with the exit as the first zone.
        for (coordinated, distance, renew) in
            [(true, 25, true), (true, 24, false), (false, 25, false)]
        {
            let goal = (10 + distance, 9);
            let entry = NativePathEntry {
                raw_equal: Some(true),
                goal_bridge: false,
                hierarchy_start: (13, 9),
                hierarchy_goal: goal,
                endpoints_in_playfield: true,
            };
            let driver = Driver {
                coordinated,
                consulted: Cell::new(false),
            };
            let route = find_layered_path_after_entry(
                &grid,
                (10, 9),
                MovementLayer::Bridge,
                goal,
                &entry,
                Some(&zones),
                MovementZone::Normal,
                Some(MovementZone::Normal),
                Some(&terrain),
                None,
                MoverSearchFacts {
                    urgency: 1,
                    foot_entry: &driver,
                },
                Some(BlockerNeighborCounts::new(48, 48).view(None)),
                None,
            )
            .unwrap();
            assert_eq!(driver.consulted.get(), renew);
            assert_eq!(route[0].layer, MovementLayer::Bridge);
            assert!(route.iter().any(|step| step.layer == MovementLayer::Ground));
        }
    }

    #[test]
    fn a_parked_friend_only_prompts_a_lane_change_with_room_to_pass() {
        for vertical in [false, true] {
            let (grid, terrain) = crossing(vertical);
            let point = |a, b| if vertical { (b, a) } else { (a, b) };
            for (before, after, goal) in [(8, 10, 15), (10, 8, 2)] {
                let cost = |obstacles: &[(u16, u16)]| {
                    let traffic = Traffic(
                        obstacles
                            .iter()
                            .map(|&(a, b)| {
                                let at = point(a, b);
                                (at, MovementLayer::Bridge, at)
                            })
                            .collect(),
                    );
                    bridge_route::Guide::new(&grid, &terrain, &traffic, point(goal, 9)).cost(
                        point(before, 9),
                        (9, 9),
                        true,
                        true,
                        4,
                    )
                };
                assert!(cost(&[(9, 9)]) > cost(&[]));
                assert_eq!(cost(&[(9, 9), (9, 8), (after, 10)]), cost(&[]));
            }
        }
    }

    #[test]
    fn lane_changes_cost_more_than_merging_and_do_not_close_a_blocked_lane() {
        let (grid, terrain) = crossing(true);
        let traffic = Traffic(Vec::new());
        let mut guide = bridge_route::Guide::new(&grid, &terrain, &traffic, (9, 15));
        let straight = guide.cost((9, 8), (9, 9), true, true, 4);
        let merge = guide.cost((8, 4), (9, 5), false, true, 4);
        let change = guide.cost((8, 8), (9, 9), true, true, 4);
        assert_eq!(straight, 0.0);
        assert!(straight < merge && merge < change);
        assert!(change < CODE2_MULT_ROUTE_AROUND as f32);
        assert_eq!(guide.cost((9, 12), (10, 13), true, false, 4), merge);
    }

    #[test]
    fn a_driver_passes_a_parked_friend_on_the_deck_and_follows_a_moving_one() {
        use MovementLayer::{Bridge, Ground};
        struct Deck {
            vertical: bool,
            allied: bool,
            /// Each vehicle's cell, layer and destination.
            vehicles: Vec<(Point, MovementLayer, Point)>,
        }
        impl SearchFootEntry for Deck {
            fn corridor_driver(&self) -> bool {
                true
            }
            fn corridor_peer(&self, pos: Point, layer: MovementLayer) -> Option<Point> {
                self.corridor_traffic(pos, layer).filter(|_| !self.allied)
            }
            fn corridor_traffic(&self, pos: Point, layer: MovementLayer) -> Option<Point> {
                self.vehicles
                    .iter()
                    .find_map(|&(at, plane, dest)| (at == pos && plane == layer).then_some(dest))
            }
            fn classify(&self, query: SearchEntryQuery) -> Result<u8, String> {
                let SearchEntryCandidate::CopiedCoord(pos) = query.candidate else {
                    return Err("the search asks about coordinates".into());
                };
                let (along, side) = if self.vertical { (pos.1, pos.0) } else { pos };
                if (5..=12).contains(&along) && !(8..=10).contains(&side) {
                    return Ok(7);
                }
                Ok(match self.corridor_traffic(pos, Bridge) {
                    None => 0,
                    Some(dest) if dest == pos => 6,
                    Some(_) => 2,
                })
            }
        }
        for vertical in [false, true] {
            let (grid, terrain) = crossing(vertical);
            let p = |x, y| if vertical { (y, x) } else { (x, y) };
            let deck = |allied, vehicles: &[_]| Deck {
                vertical,
                allied,
                vehicles: vehicles.to_vec(),
            };
            let passes = |entry: &Deck, start: Point, goal: Point| {
                let on_deck = grid.cell(start.0, start.1).unwrap().bridge_walkable;
                let route = astar_search_along_route_in::<_, true>(
                    &grid,
                    start,
                    if on_deck { Bridge } else { Ground },
                    goal,
                    entry,
                    None,
                    0,
                    None,
                    Some(&terrain),
                    None,
                )
                .unwrap();
                assert_eq!(route.last().map(|step| (step.rx, step.ry)), Some(goal));
                let at = entry.vehicles[0].0;
                route.iter().all(|step| (step.rx, step.ry) != at)
            };
            let at = p(9, 9);
            for allied in [false, true] {
                let ahead = |layer, dest| deck(allied, &[(at, layer, dest)]);
                assert!(passes(&ahead(Bridge, at), p(6, 9), p(15, 9)));
                assert!(!passes(&ahead(Bridge, p(16, 9)), p(6, 9), p(15, 9)));
                // Parked on the ground below.
                assert!(!passes(&ahead(Ground, at), p(6, 9), p(15, 9)));
            }

            // Parked in the entrance of the one lane that oncoming traffic
            // leaves this driver. Low sides keep left on one axis, high
            // sides on the other.
            let lane = if vertical { 10 } else { 8 };
            let entrance = deck(
                false,
                &[
                    (p(5, lane), Bridge, p(5, lane)),
                    (p(11, 18 - lane), Bridge, p(2, 18 - lane)),
                ],
            );
            assert!(passes(&entrance, p(4, lane), p(15, lane)));

            // Without a lane clear through two rows, the price stays as usual.
            let park = |along, side| (p(along, side), Bridge, p(along, side));
            let row = [8, 9, 10].map(|side| park(9, side));
            let scattered = [park(9, 8), park(9, 9), park(10, 9), park(10, 10)];
            let price = |parked: &[_]| {
                let entry = deck(false, parked);
                bridge_route::Guide::new(&grid, &terrain, &entry, p(15, 9)).cost(
                    p(8, 8),
                    p(9, 8),
                    true,
                    true,
                    4,
                )
            };
            assert_eq!(price(&row), 0.0);
            assert_eq!(price(&scattered), 0.0);
            assert!(price(&row[..2]) > 0.0);
        }
    }

    #[test]
    fn a_landing_queue_does_not_make_retreat_across_the_bridge_cheap() {
        for vertical in [true, false] {
            let (grid, terrain) = crossing(vertical);
            let traffic = Traffic(Vec::new());
            let point = |u| if vertical { (9, u) } else { (u, 9) };
            for (here, next, near, across) in [(13, 12, 15, 2), (4, 5, 2, 15)] {
                let score = |goal| {
                    bridge_route::Guide::new(&grid, &terrain, &traffic, point(goal)).cost(
                        point(here),
                        point(next),
                        false,
                        true,
                        4,
                    )
                };
                assert!(score(near) > CODE2_MULT_ROUTE_AROUND as f32);
                assert_eq!(score(across), 0.0);
            }
        }
    }

    #[test]
    fn bridge_arrivals_fill_the_far_rows_first_and_preserve_the_footprint() {
        let (_, terrain) = crossing(false);
        let sources: Vec<_> = (1_i16..=2)
            .flat_map(|x| (6_i16..=12).map(move |y| (x, y)))
            .collect();
        let mut slots: Vec<_> = sources.iter().map(|&(x, y)| (x + 14, y)).collect();
        let mut landed =
            Passage::landing_slots(&terrain, (2, 9), (16, 9), sources.iter().copied(), &slots)
                .unwrap();
        for row in [8, 9, 10] {
            let driver = sources.iter().position(|&s| s == (2, row)).unwrap();
            assert_eq!(landed[driver].0, 16);
        }
        slots.sort_unstable();
        landed.sort_unstable();
        assert_eq!(landed, slots);
        assert!(
            Passage::landing_slots(&terrain, (1, 9), (4, 9), sources.iter().copied(), &slots)
                .is_none()
        );
    }

    #[test]
    fn one_way_files_fill_the_deck_in_parallel_in_both_orientations() {
        for vertical in [false, true] {
            let p = |x, y| if vertical { (y, x) } else { (x, y) };
            let (mut grid, terrain) = crossing(vertical);
            use crate::sim::pathfinding::zone_map::ZoneMap;
            let plan = |g: &PathGrid, side: u16, zones: Option<&ZoneMap>| {
                let mut traffic = Traffic(Vec::new());
                for x in 1..=2 {
                    for y in 6..=12 {
                        if (x, y) != (2, side) {
                            traffic
                                .0
                                .push((p(x, y), MovementLayer::Ground, p(x + 14, y)));
                        }
                    }
                }
                Passage::for_bridge(g, &terrain, p(2, side), p(16, side), 24, &traffic, zones)
                    .and_then(|a| a.files())
            };
            let mut queue = std::collections::BTreeMap::new();
            for side in 6..=12 {
                let file = plan(&grid, side, None).unwrap();
                assert!(file.crossing_open(&grid));
                let (_, lane) = p(file.crossing.0, file.crossing.1);
                if (8..=10).contains(&side) {
                    assert_eq!((file.wave, lane), (0, side));
                }
                queue.entry(file.wave).or_insert_with(Vec::new).push(lane);
            }
            assert_eq!(queue[&1], [8, 9, 10]);
            assert_eq!(queue[&2].len(), 1);
            let mut zones = ZoneMap::new(vec![2; 18 * 18], None, 18, 18);
            assert!(plan(&grid, 8, Some(&zones)).is_some());
            let (x, y) = p(1, 7);
            zones.set_ground_zone_at_index(usize::from(y) * 18 + usize::from(x), 3);
            assert!(plan(&grid, 8, Some(&zones)).is_none());
            let (x, y) = p(8, 8);
            grid.set_cell_for_test(x, y, 0, false, false);
            assert!(plan(&grid, 8, None).is_none());
        }
    }

    #[test]
    fn a_waiting_column_beyond_the_ramp_leaves_a_return_lane() {
        let (mut grid, terrain) = crossing(false);
        for x in 10..=12 {
            for y in 8..=10 {
                grid.set_cell_for_test(x, y, 4, false, false);
            }
        }
        let width = |t: &Traffic| {
            bridge_route::Span::inspect(&grid, &terrain, (5, 9), (17, 9), t)
                .unwrap()
                .entrance((1, 0))
                .unwrap()
                .2
        };
        let mut t = Traffic(vec![((16, 8), MovementLayer::Ground, (16, 8))]);
        assert_eq!(width(&t), 3);
        t.0.push(((16, 9), MovementLayer::Ground, (16, 9)));
        assert_eq!(width(&t), 1);
    }

    #[test]
    fn approaching_groups_split_the_deck_but_ignore_traffic_under_it() {
        let (grid, terrain) = crossing(false);
        let first = (2, 9);
        let last = (15, 9);
        let mut traffic = Traffic(vec![
            (first, MovementLayer::Ground, last),
            (last, MovementLayer::Ground, first),
        ]);
        for (start, goal) in [(first, last), (last, first)] {
            for x in [start.0 - 1, start.0] {
                for y in 8..=10 {
                    if (x, y) != start {
                        traffic.0.push(((x, y), MovementLayer::Ground, goal));
                    }
                }
            }
        }
        let files = |start, goal| {
            Passage::for_bridge(&grid, &terrain, start, goal, 24, &traffic, None)
                .unwrap()
                .files()
                .unwrap()
        };
        let a = files(first, last);
        let b = files(last, first);
        assert_eq!((a.left, a.right), ((5, 8), (5, 8)));
        assert_eq!((b.left, b.right), ((12, 10), (12, 9)));

        let mut changed = grid.clone();
        let (x, y) = a.crossing;
        changed.set_blocked(x, y, true);
        assert!(a.crossing_open(&changed), "the ground below is irrelevant");
        changed.set_cell_for_test(8, y, 4, false, false);
        assert!(
            a.crossing_open(&changed),
            "a level landing connects the spans"
        );
        changed.set_cell_for_test(8, y, 0, false, false);
        assert!(changed.is_walkable(8, y));
        assert!(
            !a.crossing_open(&changed),
            "the lane has lost a middle section"
        );
        assert!(b.crossing_open(&changed), "the opposite lane is intact");
        changed.set_cell_for_test(b.crossing.0, b.crossing.1, 0, false, false);
        assert!(!b.crossing_open(&changed), "the entrance has collapsed");

        let mut beneath = Traffic(vec![((8, 9), MovementLayer::Ground, first)]);
        let split = |t: &Traffic| {
            bridge_route::Span::inspect(&grid, &terrain, (5, 9), last, t)
                .unwrap()
                .entrance((1, 0))
        };
        assert_eq!(split(&beneath), Some(((5, 9), 7, 3)));
        beneath.0[0].1 = MovementLayer::Bridge;
        assert_eq!(split(&beneath), Some(((5, 9), 7, 1)));
        // A new order in the same lane is visible to the next search.
        beneath.0[0].2 = last;
        assert_eq!(split(&beneath), Some(((5, 9), 7, 3)));
    }

    #[test]
    fn level_landings_keep_traffic_on_successive_spans_in_the_same_lanes() {
        let (mut grid, terrain) = crossing(false);
        for y in 8..=10 {
            grid.set_cell_for_test(8, y, 4, false, false);
        }
        let traffic = Traffic(vec![((10, 9), MovementLayer::Bridge, (2, 9))]);
        let span = bridge_route::Span::inspect(&grid, &terrain, (5, 9), (15, 9), &traffic).unwrap();
        assert_eq!(span.entrance((1, 0)), Some(((5, 9), 7, 1)));
        let landed = Traffic(vec![((8, 9), MovementLayer::Ground, (2, 9))]);
        let span = bridge_route::Span::inspect(&grid, &terrain, (5, 9), (15, 9), &landed).unwrap();
        assert_eq!(span.entrance((1, 0)), Some(((5, 9), 7, 1)));
    }

    #[test]
    fn an_interrupted_span_does_not_consult_the_disconnected_deck() {
        let (mut grid, terrain) = crossing(false);
        let t = Traffic(vec![((11, 9), MovementLayer::Bridge, (2, 9))]);
        let inspect = |g: &PathGrid| {
            bridge_route::Span::inspect(g, &terrain, (5, 9), (15, 9), &t)
                .unwrap()
                .entrance((1, 0))
        };
        assert_eq!(inspect(&grid), Some(((5, 9), 7, 1)));
        grid.set_cell_for_test(8, 9, 0, false, false);
        assert_eq!(inspect(&grid), Some(((5, 9), 2, 3)));
    }
}

#[test]
fn a_convex_corner_keeps_separate_approaches_and_releases_a_closed_lane() {
    struct Column<'a>(&'a PathGrid, (u16, u16), bool);
    impl SearchFootEntry for Column<'_> {
        fn corridor_driver(&self) -> bool {
            true
        }
        fn corridor_window(&self) -> Option<u16> {
            Some(24)
        }
        fn corridor_peer(&self, pos: (u16, u16), layer: MovementLayer) -> Option<(u16, u16)> {
            let pos = if self.2 { (pos.1, pos.0) } else { pos };
            (layer == MovementLayer::Ground && pos.0 == 4 && (14..=20).contains(&pos.1))
                .then_some(self.1)
        }
        fn classify(&self, q: SearchEntryQuery) -> Result<u8, String> {
            WalkableEntry::new(self.0).classify(q)
        }
    }
    for transpose in [false, true] {
        let p = |x, y| if transpose { (y, x) } else { (x, y) };
        let mut g = PathGrid::new(32, 32);
        for x in 0..=17 {
            for y in 0..=13 {
                let (x, y) = p(x, y);
                g.set_blocked(x, y, true);
            }
        }
        let mut lanes = Vec::new();
        for k in 1..=6 {
            let goal = p(17 + k, 2);
            let start = p(5, 13 + k);
            let entry = Column(&g, goal, transpose);
            let path = search(&g, start, goal, &entry).unwrap();
            assert!(path.iter().all(|pt| g.is_walkable(pt.rx, pt.ry)));
            let lane = path
                .iter()
                .map(|pt| p(pt.rx, pt.ry))
                .find(|&(_, y)| y == 12)
                .unwrap()
                .0;
            lanes.push(lane);
        }
        assert!(lanes.windows(2).all(|a| a[0] < a[1]), "{lanes:?}");
        let (x, y) = p(20, 12);
        g.set_blocked(x, y, true);
        let goal = p(20, 2);
        let route = search(&g, p(5, 16), goal, &Column(&g, goal, transpose)).unwrap();
        assert!(route.iter().all(|pt| g.is_walkable(pt.rx, pt.ry)));
    }
}

#[test]
fn coordinated_rows_only_shift_across_a_clear_approach() {
    struct Row<'a>(&'a PathGrid, bool);

    impl SearchFootEntry for Row<'_> {
        fn corridor_driver(&self) -> bool {
            true
        }
        fn coordinated_departure(&self) -> bool {
            true
        }
        fn corridor_window(&self) -> Option<u16> {
            Some(24)
        }
        fn corridor_peer(&self, (x, y): (u16, u16), _: MovementLayer) -> Option<(u16, u16)> {
            let (x, y) = if self.1 { (y, x) } else { (x, y) };
            (x == 4 && (12..=14).contains(&y)).then_some(if self.1 {
                (y + 1, x + 24)
            } else {
                (x + 24, y + 1)
            })
        }
        fn classify(&self, q: SearchEntryQuery) -> Result<u8, String> {
            WalkableEntry::new(self.0).classify(q)
        }
    }

    for transpose in [false, true] {
        let p = |x, y| if transpose { (y, x) } else { (x, y) };
        let mut grid = PathGrid::new(36, 36);
        let shift = |grid: &PathGrid| {
            corner::Shift::find(&Row(grid, transpose), grid, None, p(5, 13), p(29, 14))
        };
        let lane = shift(&grid).unwrap();
        assert!(lane.cost(p(8, 13)) < lane.cost(p(8, 14)));
        assert!(lane.cost(p(18, 13)) > lane.cost(p(18, 14)));
        let (x, y) = p(18, 14);
        grid.set_blocked(x, y, true);
        assert!(shift(&grid).is_none());
    }
}

#[test]
fn an_alley_behind_a_solid_row_does_not_redirect_the_approach() {
    struct Factories<'a> {
        grid: &'a PathGrid,
        scanned: std::cell::Cell<bool>,
    }
    impl SearchFootEntry for Factories<'_> {
        fn corridor_driver(&self) -> bool {
            true
        }
        fn corridor_window(&self) -> Option<u16> {
            Some(24)
        }
        fn corridor_peer(&self, pos: (u16, u16), _: MovementLayer) -> Option<(u16, u16)> {
            (pos == (6, 26)).then_some((30, 3))
        }
        fn passage(&self, _: &PathGrid, _: (u16, u16), _: (u16, u16)) -> Option<Passage> {
            self.scanned.set(true);
            None
        }
        fn classify(&self, q: SearchEntryQuery) -> Result<u8, String> {
            WalkableEntry::new(self.grid).classify(q)
        }
    }

    let mut grid = PathGrid::new(40, 40);
    for x in 3..=27 {
        for y in (20..=22).chain(14..=16) {
            grid.set_blocked(x, y, true);
        }
    }
    let entry = Factories {
        grid: &grid,
        scanned: std::cell::Cell::new(false),
    };
    let path = search(&grid, (7, 26), (31, 3), &entry).unwrap();
    assert!(!entry.scanned.get());
    assert!(path.iter().all(|p| p.rx > 27 || p.ry >= 23));

    // A second obstruction beyond the corner spoils the apparent exit.
    grid.set_blocked(31, 8, true);
    let entry = Factories {
        grid: &grid,
        scanned: std::cell::Cell::new(false),
    };
    assert!(corner::Bend::find(&grid, None, &entry, (7, 26), (31, 3)).is_none());
    grid.set_blocked(31, 8, false);

    grid.set_blocked(18, 26, true);
    let entry = Factories {
        grid: &grid,
        scanned: std::cell::Cell::new(false),
    };
    let path = search(&grid, (7, 26), (31, 3), &entry).unwrap();
    assert!(entry.scanned.get());
    assert!(path.iter().all(|p| grid.is_walkable(p.rx, p.ry)));
}

/// On flat grids whose rows start anywhere in a closed-list word, the
/// corridor opens around a wall to its one gap, each step to a free
/// neighbour, and a repeated search takes the same route.
#[test]
fn the_corridor_finds_the_gap_on_rows_of_any_width() {
    for width in [63, 64, 65, 250] {
        let mut grid = PathGrid::new(width, 17);
        let wall = width / 2;
        for y in 0..16 {
            grid.set_blocked(wall, y, true);
        }
        let (start, goal) = ((2, 8), (width - 3, 8));
        let path = route(&grid, start, goal).unwrap();
        let cells: Vec<_> = path.iter().map(|step| (step.rx, step.ry)).collect();
        assert_eq!(cells.first(), Some(&start), "width {width}");
        assert_eq!(cells.last(), Some(&goal), "width {width}");
        assert!(cells.contains(&(wall, 16)), "width {width}: the gap");
        for step in cells.windows(2) {
            let dx = step[0].0.abs_diff(step[1].0);
            let dy = step[0].1.abs_diff(step[1].1);
            assert_eq!(dx.max(dy), 1, "width {width}: {step:?}");
            let (x, y) = step[1];
            assert!(grid.is_walkable(x, y), "width {width}: {step:?}");
        }
        assert_eq!(path, route(&grid, start, goal).unwrap(), "width {width}");
    }
}
