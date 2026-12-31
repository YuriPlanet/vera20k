// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Pace straight drive tracks behind a slower column. Use the same query
//! on an immutable movement view and on the ordered fallback. No prediction
//! grants entry to a cell or survives the turn.

use super::{EntityStore, GameEntity, LocomotorKind, NavTargetRef, PathBatch};
use crate::sim::components::{DriveCoord, TrackProgress};
use crate::sim::movement::path_batch::{corridor_move, group_pace};
use crate::sim::movement::{
    SpeedRules, ground_pose, locomotor::MovementLayer, track_process::TrackFamily,
};
use crate::sim::occupancy::OccupancyGrid;
use crate::util::direction::DIRECTION_DELTAS;

const CELL: i32 = 256;
const POINT: i32 = 7;
/// How many vehicles beyond the nearest one a driver reads for a slowdown.
/// Each one costs a cell lookup per follower and tick.
const LOOK_AHEAD: u32 = 2;

fn rolling_limit(budget: i32, lead: i32, gap: i32) -> i32 {
    // One cell and about one tick of travel at cruising speed.
    const CLEARANCE: i32 = CELL + CELL / 8;
    if lead <= 0 || lead >= budget || budget <= POINT {
        return budget;
    }
    // A drive point costs seven and advances about eleven leptons. Bleed
    // off the closing speed over roughly ten ticks, leaving one paid point.
    let margin = (gap - CLEARANCE) / 16;
    budget.min(lead.saturating_add(margin).max(POINT))
}

/// A deck file already has a speed limit. Check only for a very
/// close pair or a change in speed farther along this same lane.
fn lane_limit(budget: i32, lead: i32, gap: i32) -> i32 {
    if lead <= 0 {
        return budget;
    }
    const CLEARANCE: i32 = CELL + CELL / 32;
    budget.min(lead.saturating_add((gap - CLEARANCE) / 16).max(POINT))
}

struct Column<'a> {
    batch: &'a PathBatch,
    entities: &'a EntityStore,
    occupancy: &'a OccupancyGrid,
    speeds: SpeedRules<'a>,
    direction: u8,
    layer: MovementLayer,
    dx: i32,
    dy: i32,
}

impl<'a> Column<'a> {
    /// A vehicle straddling a boundary may have changed cells before its
    /// neighbour. Measure the physical distance from their actual centres.
    fn ahead(&self, actor: &GameEntity, steps: i32) -> Option<(&'a GameEntity, i32)> {
        let start = &actor.position;
        let [x, y] = ground_pose::position_world_xy(start);
        for step in 1..=steps {
            let tx = u16::try_from(i32::from(start.rx()) + self.dx * step).ok()?;
            let ty = u16::try_from(i32::from(start.ry()) + self.dy * step).ok()?;
            let Some(cell) = self.occupancy.get(tx, ty) else {
                continue;
            };
            for peer in cell.iter_layer(self.layer) {
                if peer.is_building || peer.entity_id == actor.stable_id() {
                    continue;
                }
                let Some((slot, other)) =
                    self.entities.get_with_slot_hint(peer.slot, peer.entity_id)
                else {
                    continue;
                };
                if actor.owner() != other.owner() {
                    continue;
                }
                let [u, v] = ground_pose::position_world_xy(&other.position);
                // The dot product counts both axes on a diagonal.
                // Keep one cell of separation worth 256 on every track.
                let dot = (u - x) * self.dx + (v - y) * self.dy;
                let gap = if self.direction & 1 == 0 {
                    dot
                } else {
                    (dot + 1) / 2
                };
                if gap <= 0 || ((u - x) * self.dy - (v - y) * self.dx).abs() > CELL / 4 {
                    continue;
                }
                let status = self.entities.status_at(slot);
                let loco = other.locomotor.as_ref()?;
                if status.on_bridge() != (self.layer == MovementLayer::Bridge)
                    || !status.is_live_on_map(self.entities.health_at(slot).is_alive())
                    || loco.active_kind() != LocomotorKind::Drive
                    || !loco
                        .track_progress(TrackFamily::Drive)
                        .is_some_and(|track| {
                            !track.reversed() && track.turn_index() == 9 * i32::from(self.direction)
                        })
                    || !corridor_move(self.entities, other)
                {
                    return None;
                }
                return Some((other, gap));
            }
        }
        None
    }

    fn speed(&self, actor: &GameEntity) -> i32 {
        group_pace::limit(
            Some(self.batch),
            actor.stable_id(),
            self.speeds.owner_current_speed(actor),
        )
    }

    /// The speed `vehicle` can hold behind the next `depth` vehicles in its
    /// lane. The applied speed fraction does not include this turn's local
    /// following limit. A vehicle farther up the column can explain an
    /// imminent slowdown even while the nearest ones are cruising at the
    /// same speed.
    fn pace(&self, vehicle: &GameEntity, depth: u32) -> i32 {
        let speed = self.speed(vehicle);
        let same_way = |other: &GameEntity| {
            other.navigation.path_replay().first_direction() == Some(self.direction)
        };
        if depth == 0 || !same_way(vehicle) {
            return speed;
        }
        match self.ahead(vehicle, 1) {
            Some((front, space)) if same_way(front) => {
                let ahead = self.pace(front, depth - 1);
                if self.layer == MovementLayer::Bridge {
                    lane_limit(speed, ahead, space)
                } else {
                    rolling_limit(speed, ahead, space)
                }
            }
            _ => speed,
        }
    }

    fn limit(&self, actor: &GameEntity, budget: i32) -> i32 {
        let Some((lead, gap)) = self.ahead(actor, 2) else {
            return budget;
        };
        let speed = if gap < 2 * CELL {
            self.pace(lead, LOOK_AHEAD)
        } else {
            self.speed(lead)
        };
        if self.layer == MovementLayer::Bridge {
            lane_limit(budget, speed.min(budget), gap)
        } else {
            rolling_limit(budget, speed, gap)
        }
    }
}

impl PathBatch {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn column_budget(
        &self,
        actor: &GameEntity,
        progress: &TrackProgress,
        head: DriveCoord,
        next: Option<u8>,
        on_deck: bool,
        budget: i32,
        entities: &EntityStore,
        occupancy: &OccupancyGrid,
        speeds: SpeedRules<'_>,
    ) -> i32 {
        let Some(direction @ 0..=7) = next else {
            return budget;
        };
        // Require the current and next tracks to continue straight. Turns,
        // new destinations and the final positioning step keep full control.
        if (on_deck && direction & 1 != 0)
            || budget <= POINT
            || progress.reversed()
            || progress.turn_index() != i32::from(direction) * 9
            || actor.unit_follower().is_some()
            || actor.is_unit_follower()
            || actor.seldom.tether.partner().is_some()
            || entities.active_tube(actor.stable_id()).is_some()
        {
            return budget;
        }
        let Some(NavTargetRef::Cell { rx, ry }) = actor.navigation.nav_com() else {
            return budget;
        };
        let (dx, dy) = DIRECTION_DELTAS[usize::from(direction)];
        let forward = dx * (i32::from(rx) - i32::from(actor.position.rx()))
            + dy * (i32::from(ry) - i32::from(actor.position.ry()));
        let [x, y] = ground_pose::position_world_xy(&actor.position);
        let axes = 1 + i32::from(direction & 1);
        if forward <= axes
            || (head.x - x) * dy != (head.y - y) * dx
            || !(1..=axes * CELL).contains(&((head.x - x) * dx + (head.y - y) * dy))
            || !corridor_move(entities, actor)
        {
            return budget;
        }
        // The ramp approach already spaces the files. Start predicting
        // local slowdowns when this file reaches the crossing.
        if self.files.get(&actor.stable_id()).is_some_and(|entry| {
            entry.files.deck_length().is_some() && entry.distance_past(actor) < 0
        }) {
            return budget;
        }
        Column {
            batch: self,
            entities,
            occupancy,
            speeds,
            direction,
            layer: if on_deck {
                MovementLayer::Bridge
            } else {
                MovementLayer::Ground
            },
            dx,
            dy,
        }
        .limit(actor, budget)
    }
}

#[cfg(all(test, tests_sim_movement))]
mod tests {
    use super::*;

    #[test]
    fn closing_speed_tapers_without_borrowing_a_step() {
        assert_eq!(rolling_limit(25, 15, 2 * CELL), 25);
        assert_eq!(rolling_limit(25, 15, CELL + 96), 19);
        assert_eq!(rolling_limit(25, 15, CELL + 32), 15);
        assert_eq!(rolling_limit(25, 15, CELL), 13);
        assert_eq!(rolling_limit(25, 9, CELL / 2), POINT);
        assert_eq!(rolling_limit(4, 2, CELL / 2), 4);
        // A stopped object needs normal admission and detour handling.
        for speed in [0, 25, 30] {
            assert_eq!(rolling_limit(25, speed, CELL), 25);
        }
    }

    #[test]
    fn the_deck_spacing_never_adds_speed_or_uses_a_stopped_leader() {
        assert_eq!(lane_limit(18, 18, CELL), 18);
        assert_eq!(lane_limit(18, 18, CELL - 24), 16);
        assert_eq!(lane_limit(18, 0, CELL), 18);
        assert_eq!(lane_limit(18, 15, 2 * CELL), 18);
        assert_eq!(lane_limit(5, 3, CELL / 2), 5);
    }

    #[test]
    fn the_back_of_a_column_anticipates_a_slower_front() {
        let middle = rolling_limit(25, 15, CELL + 32);
        assert_eq!(rolling_limit(25, middle, CELL + 32), 15);
        assert_eq!(rolling_limit(25, middle, 2 * CELL), 25);
    }

    #[test]
    fn faster_driver_keeps_rolling_behind_a_slower_vehicle() {
        follow_column(false, 1);
    }

    #[test]
    fn spacing_follows_a_diagonal_track_in_both_axes() {
        follow_column(true, 1);
    }

    #[test]
    fn the_tail_of_a_longer_column_keeps_rolling_too() {
        follow_column(false, 3);
    }

    /// Fast vehicles line up behind a slow one. The rearmost may not stop
    /// and start its way there.
    fn follow_column(diagonal: bool, followers: u16) {
        use super::super::RuleSet;
        use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
        use crate::sim::command::{Command, CommandEnvelope};
        use crate::sim::movement::FacingClass;
        use crate::sim::overlay_grid::OverlayGrid;
        use crate::sim::world::path_grid_snapshot;

        let mut rules = RuleSet::from_ini(&clear_ground_ini(
            "[VehicleTypes]\n0=FAST\n1=SLOW\n\
             [FAST]\nStrength=200\nSpeed=10\n\
             Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
             [SLOW]\nStrength=300\nSpeed=6\n\
             Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n",
        ))
        .unwrap();
        rules.general.astar_corridor = true;
        let mut sim = rival_arena(&rules, 123);
        sim.map.overlay_grid = Some(OverlayGrid::new(32, 32));
        let grid = path_grid_snapshot(&sim.map.path_grid).unwrap();
        sim.batch_path_searches();
        let row = |x| if diagonal { x } else { 12 };
        let column: Vec<_> = (0..=followers)
            .map(|place| {
                let name = if place == followers { "SLOW" } else { "FAST" };
                let x = 5 + place;
                let id = sim
                    .spawn_object_at_height(name, "Americans", x, row(x), 0, 0, &rules)
                    .unwrap();
                let (_, facing) = sim.substrate.entities.get_mut_with_body_facing(id).unwrap();
                *facing = FacingClass::new(if diagonal { 0x6000 } else { 0x4000 }, 0);
                id
            })
            .collect();
        let orders: Vec<_> = column
            .iter()
            .zip(25..)
            .map(|(&entity_id, target_rx)| {
                let command = Command::Move {
                    entity_id,
                    target_rx,
                    target_ry: row(target_rx),
                };
                let owner = sim.substrate.entities.get(entity_id).unwrap().owner();
                let record = sim.encode_megamission_record(owner, &command).unwrap();
                CommandEnvelope::synchronized(record, sim.session.tick())
            })
            .collect();
        let mut stops = 0;
        let mut moving = false;
        let mut last = None;
        for tick in 0..400 {
            let commands = if tick == 0 { &orders[..] } else { &[] };
            sim.advance_tick(commands, Some(&rules), Some(&grid), None, 67);
            let places: Vec<_> = column
                .iter()
                .map(|&id| {
                    let actor = sim.substrate.entities.get(id).unwrap();
                    ground_pose::position_world_xy(&actor.position)
                })
                .collect();
            assert!(places.windows(2).all(|pair| pair[0][0] < pair[1][0]));
            let rear = places[0];
            if places.iter().zip(25u16..).all(|(place, x)| {
                place[0] / CELL == i32::from(x) && place[1] / CELL == i32::from(row(x))
            }) {
                assert!(stops <= 2, "{stops} stops in a straight column");
                return;
            }
            if let Some(previous) = last {
                let rolling = rear != previous;
                stops += i32::from(moving && !rolling);
                moving = rolling;
            }
            last = Some(rear);
        }
        panic!("the column did not reach both assigned cells");
    }
}
