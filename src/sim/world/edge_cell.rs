//! House edges and `MapClass::PickCellOnEdge @ 0x004AA440` for aircraft
//! reinforcements and Foot Retreat. Both search the height-aware LocalSize
//! boundary. Ground candidates also have to pass the native two-cell check.
//!
//! ## Dependency rules
//! - Part of sim/ — depends on map/ and sim/cell_rect.
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

use super::Simulation;
use crate::map::playfield::{PlayfieldBounds, cell_to_local_point, local_to_packed_cell};
use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::rules::locomotor_type::{MovementZone, SpeedType};
use crate::sim::cell_kernel::nearest_cell_object;
use crate::sim::cell_rect::{
    CellPassabilityArgs, CellRef, cell_is_in_playfield_height_aware, cell_passability_map,
    check_cell_passability, native_cell_ref,
};
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::rng::SimRng;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    North,
    East,
    South,
    West,
}

impl Edge {
    /// `HouseClass @ 0x0050DA80`: the house's own edge, `+0x577C`
    /// (`HouseState::waypoint_edge`) when it is 0..3, else North.
    pub(crate) fn own_edge(waypoint_edge: u8) -> Self {
        Self::from_index(waypoint_edge).unwrap_or(Edge::North)
    }

    /// Shared authored-edge choice in Retreat415A50, SendParadrop65E6C5
    /// and SendSpyPlanes65EB17. Their 0..3 override falls back to the sole
    /// GetEdge50DA80 owner above; it does not overwrite the waypoint field.
    pub(crate) fn authored_or_waypoint(authored: i32, waypoint_edge: u8) -> Self {
        u8::try_from(authored)
            .ok()
            .and_then(Self::from_index)
            .unwrap_or_else(|| Self::own_edge(waypoint_edge))
    }

    /// `HouseClass @ 0x0050DAC0`: the edge across from `+0x577C`, through
    /// its jump table `0x0050DAE8` (North to South, East to West and back);
    /// a value past 3 is North (`0x0050DAE4`).
    pub(crate) fn opposite_edge(waypoint_edge: u8) -> Self {
        match Self::from_index(waypoint_edge) {
            Some(Edge::North) => Edge::South,
            Some(Edge::East) => Edge::West,
            Some(Edge::West) => Edge::East,
            Some(Edge::South) | None => Edge::North,
        }
    }

    pub fn from_index(i: u8) -> Option<Self> {
        match i {
            0 => Some(Edge::North),
            1 => Some(Edge::East),
            2 => Some(Edge::South),
            3 => Some(Edge::West),
            _ => None,
        }
    }
}

/// Find the paradrop carrier spawn/exit cell along a MapClass edge.
///
/// Active spawner and Approach/Overfly callers pass sentinel references and
/// criterion `4`, as does Aircraft Mission_Attack's state 10 (`0x00418C43`).
/// `FUN_004AA440 @ 0x004AA440` first rejects cells that are inside mode-one
/// playfield geometry, then criterion 4 accepts the first outside candidate
/// unconditionally. Every edge spends its initial Scenario RandomRanged call;
/// North scans local row 0 (the sentinel arm leaves `param_4` 0), East and
/// West the local columns `LocalWidth` and 0; South gathers one outside
/// candidate per local X and spends a second draw to choose among the full
/// vector. Original rows: `tools/spatial_oracle/aircraft_states.py`
/// (`state10`, `state10_seeds`: all four edges over a flat map).
pub fn find_paradrop_edge_cell(
    playfield_bounds: Option<PlayfieldBounds>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    edge: Edge,
    scenario_rng: &mut SimRng,
) -> Option<(u16, u16)> {
    Some(pick_on_edge(
        playfield_bounds?,
        resolved_terrain,
        edge,
        None,
        scenario_rng,
        |_, _| true,
    ))
}

impl Simulation {
    /// Both Foot4DA2C0 calls pass `ValidateReachability=1, MovZone=0`
    /// (4DA362..4DA364 / 4DA40D..4DA40F). For a real reference the
    /// selector reads its Normal bridge-aware zone before trying cells.
    pub(crate) fn pick_retreat_edge_cell(
        &mut self,
        house_edge: Edge,
        reference: (i16, i16),
        speed: SpeedType,
    ) -> Option<(u16, u16)> {
        let bounds = self.playfield_bounds()?;
        let terrain = self.map.resolved_terrain.as_ref()?;
        let reference = (reference != (0, 0)).then_some(reference);
        let cells = NativeCellQuery::canonical(terrain);
        let mut passability = cell_passability_map(
            &self.substrate.raw_cell_occupation,
            self.map.zone_grid.as_ref(),
            Some(terrain),
            self.map.overlay_grid.as_ref(),
        );
        passability.native_cells = Some(&cells);
        let zone = reference.and_then(|(x, y)| {
            passability.zones?.get_zone_id_native_in_query(
                terrain,
                (x as u16, y as u16),
                MovementZone::Normal,
                true,
                Some(&cells),
            )
        });
        let pair_clear = |entry, inside| {
            if speed == SpeedType::Winged {
                return true;
            }
            // CanUseEdgeCellPair4AAB30 checks passability of both cells first,
            // then asks the ground list for an eligible object in each cell.
            let passable = |(x, y): (i32, i32), zone| {
                let cell = native_cell_ref(&cells, cells.lookup((x as i16, y as i16)));
                check_cell_passability(
                    &cell,
                    CellPassabilityArgs {
                        speed_type: speed,
                        ignore_infantry: true,
                        ignore_vehicles: true,
                        zone,
                        movement_zone: MovementZone::Normal,
                        level: None,
                        is_bridge: true,
                    },
                    &passability,
                )
                .admits()
            };
            let empty = |(x, y): (i32, i32)| {
                let cell = native_cell_ref(&cells, cells.lookup((x as i16, y as i16)));
                match cell {
                    CellRef::Real(cell) => nearest_cell_object(
                        &self.substrate.occupancy,
                        &self.substrate.entities,
                        (cell.rx, cell.ry),
                        MovementLayer::Ground,
                        None,
                    )
                    .is_none(),
                    CellRef::Dummy { .. } => true,
                }
            };
            passable(entry, None) && passable(inside, zone) && empty(entry) && empty(inside)
        };
        Some(pick_on_edge(
            bounds,
            Some(terrain),
            house_edge,
            reference,
            &mut self.scenario_rng,
            pair_clear,
        ))
    }
}

fn pick_on_edge(
    bounds: PlayfieldBounds,
    terrain: Option<&ResolvedTerrainGrid>,
    house_edge: Edge,
    reference: Option<(i16, i16)>,
    rng: &mut SimRng,
    mut pair_clear: impl FnMut((i32, i32), (i32, i32)) -> bool,
) -> (u16, u16) {
    let width = bounds.off_104;
    let twice_height = bounds.off_108.wrapping_mul(2);
    let (edge, start, outside) = if let Some(reference) = reference {
        let (x, y) = cell_to_local_point(bounds, reference);
        // 4AA524..4AA611 applies the rect offsets again to these local
        // coordinates when choosing a side. Ties take the horizontal scan.
        let left = x.wrapping_sub(bounds.off_fc);
        let right = width.wrapping_sub(left);
        let top = y.wrapping_sub(bounds.off_100.wrapping_mul(2));
        let bottom = twice_height.wrapping_sub(top);
        if left.min(right).wrapping_mul(2) < top.min(bottom) {
            let row = y.wrapping_sub(bounds.off_100);
            if left < width / 2 {
                (Edge::West, row, -1)
            } else {
                (Edge::East, row, width)
            }
        } else if top < twice_height / 2 {
            (Edge::North, left, -1)
        } else {
            (Edge::South, left, twice_height)
        }
    } else {
        let (min, max, outside) = match house_edge {
            Edge::North => (1, width, 0),
            Edge::South => (1, width, twice_height),
            Edge::East => (1, twice_height, width),
            Edge::West => (0, twice_height, 0),
        };
        (
            house_edge,
            rng.next_range_i32_inclusive(min, max).wrapping_sub(1),
            outside,
        )
    };
    let fallback = local_to_packed_cell(bounds, 1, width / 2);
    let mut legal =
        |entry, inside| candidate_is_outside(entry, bounds, terrain) && pair_clear(entry, inside);

    let cell = match edge {
        Edge::North => (0..width)
            .find_map(|n| {
                let u = n.wrapping_add(start) % width;
                let entry = local_to_packed_cell(bounds, u, outside);
                let inside = local_to_packed_cell(bounds, u, outside.wrapping_add(1));
                legal(entry, inside).then_some(entry)
            })
            .unwrap_or(fallback),
        Edge::East | Edge::West => {
            let inner_column = if edge == Edge::East {
                outside.wrapping_sub(1)
            } else {
                outside.wrapping_add(1)
            };
            (0..twice_height)
                .find_map(|n| {
                    let v = n.wrapping_add(start) % twice_height;
                    let entry = local_to_packed_cell(bounds, outside, v);
                    let inside = local_to_packed_cell(bounds, inner_column, v);
                    legal(entry, inside).then_some(entry)
                })
                .unwrap_or(fallback)
        }
        Edge::South => {
            // 4AA89F passes the selector's reference itself as the second
            // cell on the south sweep. On failure it returns the empty Cell.
            let inside = reference.map_or((0, 0), |(x, y)| (i32::from(x), i32::from(y)));
            let candidates: Vec<_> = (0..width)
                .filter_map(|u| {
                    (0..15)
                        .map(|offset| {
                            local_to_packed_cell(bounds, u, twice_height.wrapping_add(offset))
                        })
                        .find(|&entry| legal(entry, inside))
                })
                .collect();
            if let Some((x, y)) = reference {
                candidates
                    .into_iter()
                    .min_by_key(|&(rx, ry)| {
                        let dx = x.wrapping_sub(rx as i16);
                        let dy = y.wrapping_sub(ry as i16);
                        crate::util::native_x87::sqrt_approx_length([i32::from(dx), i32::from(dy)])
                            as i16
                    })
                    .unwrap_or((0, 0))
            } else if candidates.is_empty() {
                (0, 0)
            } else {
                let index = rng.next_range_i32_inclusive(0, candidates.len() as i32 - 1);
                candidates[index as usize]
            }
        }
    };
    pack_cell(cell)
}

fn candidate_is_outside(
    candidate: (i32, i32),
    bounds: PlayfieldBounds,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
) -> bool {
    !cell_is_in_playfield_height_aware(candidate, Some(bounds), resolved_terrain)
}

const fn pack_cell(cell: (i32, i32)) -> (u16, u16) {
    (cell.0 as i16 as u16, cell.1 as i16 as u16)
}

#[cfg(all(test, tests_sim_world_c_o))]
mod tests {
    use super::*;

    fn square_bounds() -> PlayfieldBounds {
        PlayfieldBounds {
            base: 100,
            off_fc: 0,
            off_100: 0,
            off_104: 100,
            off_108: 100,
        }
    }

    /// A regression over one square LocalSize: the cell is VERA's arithmetic.
    /// The native evidence for North's row 0 is the oracle replay
    /// (`aircraft::attack_mission::tests::original_state10_rows`).
    #[test]
    fn paradrop_north_spends_initial_draw_and_returns_first_outside_cell() {
        let bounds = square_bounds();
        let mut expected_rng = SimRng::new(0xAA44_0000);
        let start = expected_rng.next_range_u32_inclusive(1, 100) as i32 - 1;
        assert_eq!(start, 36);
        let expected = pack_cell(local_to_packed_cell(bounds, start, 0));
        assert_eq!(expected, (36, 64));
        let mut actual_rng = SimRng::new(0xAA44_0000);
        assert_eq!(
            find_paradrop_edge_cell(Some(bounds), None, Edge::North, &mut actual_rng),
            Some(expected)
        );
        assert_eq!(actual_rng.logical_state(), expected_rng.logical_state());
    }

    #[test]
    fn retreat_scans_past_a_blocked_pair_at_the_reference_edge() {
        let bounds = PlayfieldBounds::from_normalized_local_size(64, 2, 4, 60, 50);
        let mut rng = SimRng::new(1);
        let before = rng.logical_state();
        let mut pairs = Vec::new();
        let chosen = pick_on_edge(
            bounds,
            None,
            Edge::South,
            Some((40, 32)),
            &mut rng,
            |entry, inside| {
                pairs.push((entry, inside));
                pairs.len() == 2
            },
        );
        assert_eq!(pairs, [((36, 31), (36, 32)), ((37, 30), (37, 31))]);
        assert_eq!(chosen, (37, 30));
        assert_eq!(rng.logical_state(), before);
    }

    #[test]
    fn retreat_south_tests_the_reference_and_uses_the_first_nearest_cell() {
        let bounds = PlayfieldBounds::from_normalized_local_size(64, 2, 4, 60, 50);
        let mut rng = SimRng::new(1);
        let before = rng.logical_state();
        let chosen = pick_on_edge(
            bounds,
            None,
            Edge::North,
            Some((72, 83)),
            &mut rng,
            |_, inside| {
                assert_eq!(inside, (72, 83));
                true
            },
        );
        assert_eq!(chosen, (79, 96));
        assert_eq!(rng.logical_state(), before);
    }

    #[test]
    fn retreat_keeps_the_full_local_point_for_a_distant_team_waypoint() {
        let bounds = PlayfieldBounds::from_normalized_local_size(64, 2, 4, 60, 50);
        let mut first_pair = None;
        // Executed Map4AA440 with waypoint 32767100; every pair is clear.
        let chosen = pick_on_edge(
            bounds,
            None,
            Edge::North,
            Some((100, 32767)),
            &mut SimRng::new(1),
            |entry, inside| {
                first_pair.get_or_insert((entry, inside));
                true
            },
        );
        assert_eq!(first_pair, Some(((54, 114), (100, 32767))));
        assert_eq!(chosen, (59, 116));
    }

    #[test]
    fn retreat_rejects_live_land_and_occupation() {
        let rules = crate::rules::ruleset::RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            "[VehicleTypes]\n0=TRACK\n[TRACK]\nStrength=100\nSpeed=6\nSpeedType=Track\nMovementZone=Normal\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
        )).unwrap();
        let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 1, 128);
        // Supply the native control's flat cells, then place an occupant on
        // the secondary inside cell before installing the narrower LocalSize.
        sim.spawn_object("TRACK", "Americans", 37, 31, 0, &rules)
            .unwrap();
        sim.set_playfield_bounds_for_test(Some(PlayfieldBounds::from_normalized_local_size(
            64, 2, 4, 60, 50,
        )));
        *sim.map.zone_grid = None;
        let water = sim
            .map
            .resolved_terrain
            .as_mut()
            .unwrap()
            .cell_mut_for_test(36, 31)
            .unwrap();
        water.land_type = crate::rules::terrain_rules::LandType::Water.as_index();
        water.speed_costs = Default::default();
        let chosen = sim.pick_retreat_edge_cell(Edge::South, (40, 32), SpeedType::Track);
        assert_eq!(chosen, Some((38, 29)));
    }

    #[test]
    fn paradrop_south_grows_past_ten_and_randomly_selects_full_vector() {
        let bounds = square_bounds();
        let mut expected_rng = SimRng::new(0xAA44_0002);
        let _unused_start_draw = expected_rng.next_range_u32_inclusive(1, 100);
        assert_eq!(_unused_start_draw, 61);
        let mut candidates = Vec::new();
        for local_u in 0..100 {
            let candidate = (0..15)
                .map(|offset| local_to_packed_cell(bounds, local_u, 200 + offset))
                .find(|&candidate| candidate_is_outside(candidate, bounds, None))
                .expect("each square south column reaches outside within fifteen rows");
            candidates.push(pack_cell(candidate));
        }
        assert_eq!(candidates.len(), 100, "ten is capacity, not a cap");
        let selected = expected_rng.next_range_u32_inclusive(0, 99) as usize;
        assert_eq!(selected, 29, "fixed witness exercises grown storage");
        assert_eq!(candidates[selected], (131, 172));
        let mut actual_rng = SimRng::new(0xAA44_0002);
        assert_eq!(
            find_paradrop_edge_cell(Some(bounds), None, Edge::South, &mut actual_rng),
            Some(candidates[selected])
        );
        assert_eq!(actual_rng.logical_state(), expected_rng.logical_state());
    }
}
