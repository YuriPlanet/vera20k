//! Let vehicles back out of a head-on jam. Two columns that meet in a narrow
//! place can hold each other there for good: every driver waits for the one
//! in front. A driver that has made no headway for a while, with friendly
//! traffic coming the other way, pulls over beside the road, lets that
//! traffic by and then resumes its own order.
//!
//! Only a driver with free ground next to it can leave, so a jam comes apart
//! from its outer end. One direction gives way first, or both columns would
//! back out together and meet again. Enemies never count as traffic: a
//! blockade still holds.
//!
//! Only a player's plain move of a vehicle that drives backs out. Miners stay
//! out of it: left idle beside the road they go and look for ore.

use super::{
    EntityStore, GameEntity, InternedId, LocomotorKind, MissionId, MissionType, MovementZone,
    NavTargetRef, OccupancyGrid, PathBatch, PathGrid, RuleSet, StringInterner, TeamRoster,
    ZoneGrid, formation_arrival,
};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::terrain_rules::LandType;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::movement::locomotor::MovementLayer;
use crate::util::direction::DIRECTION_DELTAS;
use std::collections::{BTreeMap, BTreeSet};

type Point = (u16, u16);

/// A cell a vehicle can be in, and whether it is up on a bridge there.
type Spot = (Point, bool);

/// Frames between looks at the jam.
const INTERVAL: u32 = 15;
/// Movement within this many cells of one spot is shuffling, not headway.
const SHUFFLE: u16 = 2;
/// How long a driver stands before it gives way, in frames at 15 a second.
const PATIENCE: u32 = 8 * 15;
/// The other direction waits this many times as long.
const RIGHT_OF_WAY: u32 = 3;
/// How far from its goal a driver still gives way. Nearer, it is parking.
const PARKING: u16 = 8;
/// How far ahead oncoming traffic holds a driver up.
const AHEAD: u16 = 16;
/// How far ahead the road must be clear before a driver sets off again.
const CLEAR: u16 = 24;
/// Free cells to keep on each side of the oncoming driver's line.
const LANE: i64 = 3;
/// The most cells one driver looks at for a place to pull over.
const REACH: usize = 320;
/// The shortest and longest time to stay pulled over.
const PAUSE: u32 = 4 * 15;
const LONGEST: u32 = 60 * 15;
/// How often one order may give way.
const TRIES: u8 = 10;

/// A long ground move and how it is getting on.
#[derive(Clone, Debug, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct Trip {
    owner: InternedId,
    goal: Point,
    /// Where the driver last made headway, and when.
    at: Point,
    since: u32,
    tries: u8,
    /// Friendly traffic has held it up. Its order may run out meanwhile.
    jammed: bool,
    /// The place it has pulled over to, until it resumes its order.
    aside: Option<Point>,
    /// The formation slot to take up again afterwards.
    slot: Option<formation_arrival::Arrival>,
}

/// Where a vehicle that is not on a watched move stands, and since when.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(super) struct Stand {
    at: Point,
    since: u32,
}

impl Stand {
    /// The same stand, or a new one once the vehicle has made headway.
    fn next(last: Option<&Self>, at: Point, now: u32) -> Self {
        match last {
            Some(last) if distance(at, last.at) <= SHUFFLE => *last,
            _ => Self { at, since: now },
        }
    }
}

/// A driver under way, as the others see it.
struct Driver {
    id: u64,
    owner: InternedId,
    at: Point,
    on_bridge: bool,
    goal: Point,
    /// It has made no headway either. Traffic that still flows clears a
    /// crossing by itself.
    stuck: bool,
}

/// The ground one kind of vehicle can use.
struct Ground<'a> {
    grid: &'a PathGrid,
    zones: Option<&'a ZoneGrid>,
    terrain: Option<&'a ResolvedTerrainGrid>,
    kind: MovementZone,
}

impl Ground<'_> {
    /// Whether the vehicle can drive on `cell` as well as on `from`, away
    /// from bridges. The path grid alone also calls water and the map's
    /// border walkable.
    fn open(&self, from: Point, cell: Point) -> bool {
        use MovementLayer::Ground;
        self.grid.cell(cell.0, cell.1).is_some_and(|c| {
            c.ground_walkable && !c.has_structural_bridge() && c.tube_index.is_none()
        }) && self
            .zones
            .is_none_or(|zones| zones.can_reach(self.kind, from, Ground, cell, Ground))
    }

    /// Whether `cell` is ice that can give way under a vehicle.
    fn thin_ice(&self, (x, y): Point) -> bool {
        self.terrain.is_some_and(|terrain| {
            terrain.ice_tiles().is_some()
                && terrain
                    .cell(x, y)
                    .is_some_and(|cell| cell.land_type == LandType::Ice.as_index())
        })
    }

    fn height(&self, (cell, on_bridge): Spot) -> Option<u8> {
        let cell = self.grid.cell(cell.0, cell.1)?;
        if on_bridge {
            cell.bridge_deck_level_if_any()
        } else {
            Some(cell.ground_level)
        }
    }

    /// Whether the vehicle can drive from `from` onto its neighbour `to`: to
    /// open ground or along a bridge, at about the same height. Only one
    /// that is on thin ice already may cross more of it.
    fn leads(&self, from: Spot, to: Spot) -> bool {
        let level = self
            .height(from)
            .zip(self.height(to))
            .is_some_and(|(a, b)| a.abs_diff(b) <= 1);
        level
            && if to.1 {
                self.grid
                    .cell(to.0.0, to.0.1)
                    .is_some_and(|cell| cell.has_structural_bridge())
            } else {
                // The land at the end of a bridge starts a zone of its own.
                self.open(if from.1 { to.0 } else { from.0 }, to.0)
                    && (!self.thin_ice(to.0) || !from.1 && self.thin_ice(from.0))
            }
    }
}

fn delta(from: Point, to: Point) -> (i64, i64) {
    (
        i64::from(to.0) - i64::from(from.0),
        i64::from(to.1) - i64::from(from.1),
    )
}

fn dot(a: (i64, i64), b: (i64, i64)) -> i64 {
    a.0 * b.0 + a.1 * b.1
}

fn distance(a: Point, b: Point) -> u16 {
    a.0.abs_diff(b.0).max(a.1.abs_diff(b.1))
}

/// Whether two trips run against each other, within 60 degrees of head-on.
/// Traffic that only crosses the road moves on without anyone's help.
fn opposed(a: (i64, i64), b: (i64, i64)) -> bool {
    let along = dot(a, b);
    along < 0 && 4 * along * along >= dot(a, a) * dot(b, b)
}

/// Whether two trips go the same way, within 60 degrees.
fn aligned(a: (i64, i64), b: (i64, i64)) -> bool {
    opposed(a, (-b.0, -b.1))
}

/// Whether `a` gives way to the opposing driver `b` first. Comparing the
/// difference of the two trips answers opposite for the two drivers. The
/// uneven weights keep the dividing line away from the eight directions
/// roads run in, so a whole column gets one answer.
fn yields(a: &Driver, b: &Driver) -> bool {
    let (ax, ay) = delta(a.at, a.goal);
    let (bx, by) = delta(b.at, b.goal);
    let side = 12 * (ax - bx) + 5 * (ay - by);
    (side, a.id) < (0, b.id)
}

/// The vehicles under way, by the square of the map they are in.
#[derive(Default)]
struct Traffic(BTreeMap<Point, Vec<Driver>>);

impl Traffic {
    /// Small enough that a look in a packed jam skips most of it.
    const SQUARE: u16 = 8;

    fn add(&mut self, driver: Driver) {
        let square = (driver.at.0 / Self::SQUARE, driver.at.1 / Self::SQUARE);
        self.0.entry(square).or_default().push(driver);
    }

    /// Everyone in the squares within `radius` cells, and some beyond it.
    fn near(&self, (x, y): Point, radius: u16) -> impl Iterator<Item = &Driver> {
        let squares = move |v: u16| {
            v.saturating_sub(radius) / Self::SQUARE..=v.saturating_add(radius) / Self::SQUARE
        };
        squares(x)
            .flat_map(move |i| {
                let (from, to) = squares(y).into_inner();
                self.0.range((i, from)..=(i, to))
            })
            .flat_map(|(_, drivers)| drivers)
    }
}

/// The nearest driver within `radius` ahead of `me` that is coming the other
/// way.
fn oncoming<'a>(
    me: &Driver,
    traffic: &'a Traffic,
    radius: u16,
    friendly: &impl Fn(InternedId, InternedId) -> bool,
) -> Option<&'a Driver> {
    let trip = delta(me.at, me.goal);
    traffic
        .near(me.at, radius)
        .filter(|other| {
            other.id != me.id
                && distance(me.at, other.at) <= radius
                && dot(trip, delta(me.at, other.at)) >= 0
                && opposed(trip, delta(other.at, other.goal))
                && friendly(me.owner, other.owner)
        })
        .min_by_key(|other| (distance(me.at, other.at), other.id))
}

/// The cell one step from `from`, on the map's own coordinates.
fn step((x, y): Point, (dx, dy): (i32, i32)) -> Option<Point> {
    Some((
        x.checked_add_signed(dx as i16)?,
        y.checked_add_signed(dy as i16)?,
    ))
}

/// The nearest free cell to pull over to: behind the driver, clear of the
/// oncoming line and with open ground all round, so it does not plug the
/// same passage. The search only crosses free cells, which the driver can
/// reach at once. From a bridge it runs back along the deck to land. Nobody
/// waits on thin ice.
fn pull_over(
    me: &Driver,
    other: &Driver,
    ground: &Ground<'_>,
    taken: impl Fn(Spot) -> bool,
) -> Option<Point> {
    let start = (me.at, me.on_bridge);
    let level = ground.height(start)?;
    let trip = delta(me.at, me.goal);
    let line = delta(other.at, other.goal);
    let length = dot(line, line);
    let mut seen = BTreeSet::from([start]);
    let mut queue = vec![start];
    let mut head = 0;
    while let Some(&spot) = queue.get(head) {
        head += 1;
        let (here, on_bridge) = spot;
        let (u, v) = delta(other.at, here);
        let cross = line.0 * v - line.1 * u;
        if here != me.at
            && !on_bridge
            && !ground.thin_ice(here)
            && dot(trip, delta(me.at, here)) <= 0
            && cross * cross >= LANE * LANE * length
            && ground
                .height(spot)
                .is_some_and(|height| height.abs_diff(level) <= 1)
            && DIRECTION_DELTAS
                .iter()
                .all(|&d| step(here, d).is_some_and(|cell| ground.open(here, cell)))
        {
            return Some(here);
        }
        for &d in &DIRECTION_DELTAS {
            let Some(cell) = step(here, d) else {
                continue;
            };
            for next in [(cell, false), (cell, true)] {
                if seen.len() < REACH
                    && ground.leads(spot, next)
                    && !taken(next)
                    && seen.insert(next)
                {
                    queue.push(next);
                }
            }
        }
    }
    None
}

impl Trip {
    /// Whether an order given now finds the vehicle in a jam, not standing
    /// idle after its last move.
    pub(super) fn held_up(&self, entities: &EntityStore, id: u64) -> bool {
        self.aside.is_none()
            && (self.jammed
                || entities
                    .mission(id)
                    .is_some_and(|mission| mission.current().known() == Some(MissionType::Move)))
    }

    /// Whether the vehicle is on its way to the goal, or to the free cell
    /// near it that stands in for an occupied one.
    fn under_way(&self, actor: &GameEntity) -> bool {
        matches!(
            actor.navigation.nav_com(),
            Some(NavTargetRef::Cell { rx, ry }) if distance((rx, ry), self.goal) <= PARKING
        )
    }

    /// Take the formation slot of this trip's own order. One made on the way
    /// off the road goes.
    fn take_slot(
        &mut self,
        id: u64,
        arrivals: &mut BTreeMap<u64, formation_arrival::Arrival>,
    ) -> Option<formation_arrival::Arrival> {
        let current = arrivals.remove(&id);
        self.slot
            .take()
            .or_else(|| current.filter(|slot| distance(slot.goal(), self.goal) <= PARKING))
    }

    /// Whether the order can still be given: nothing has replaced it and the
    /// vehicle is free to drive.
    fn stands(&self, entities: &EntityStore, actor: &GameEntity) -> bool {
        let id = actor.stable_id();
        entities.get_with_core(id).is_some_and(|(_, core)| {
            core.status().is_live_on_map(core.is_alive()) && !core.status().is_dying()
        }) && self.owner == actor.owner()
            && actor.unit_follower().is_none()
            && actor.navigation.nav_queue().is_empty()
            && actor.navigation.suspended_nav_com().is_none()
            && actor.seldom.tether.partner().is_none()
    }

    /// Whether the vehicle is on a plain move, or idle after one. Some types
    /// and veterans idle on Area Guard. One ordered to guard has no trip.
    fn ready(&self, entities: &EntityStore, actor: &GameEntity) -> bool {
        let id = actor.stable_id();
        entities.attack_target_of(id).is_none()
            && entities.active_tube(id).is_none()
            && entities.mission(id).is_some_and(|mission| {
                mission.suspended() == MissionId::NONE
                    && matches!(
                        mission.effective().known(),
                        Some(MissionType::Move | MissionType::Guard | MissionType::AreaGuard)
                    )
                    && matches!(
                        mission.queued().known(),
                        None | Some(
                            MissionType::Guard | MissionType::Move | MissionType::AreaGuard
                        )
                    )
            })
    }
}

impl PathBatch {
    /// Watch a new ground move, in place of the `last` one if that is held up
    /// in a jam. Asking again for the same way does not start the wait afresh.
    pub(super) fn watch_trip(
        &mut self,
        actor: &GameEntity,
        goal: Point,
        last: Option<Trip>,
        now: u32,
        interner: &StringInterner,
        rules: &RuleSet,
    ) {
        let at = (actor.position.rx(), actor.position.ry());
        if distance(at, goal) <= PARKING
            || !actor.category().is_unit()
            || interner
                .object_type(actor.type_ref(), rules)
                .is_none_or(|ty| {
                    ty.is_train
                        || ty.speed <= 0
                        || ty.harvester
                        || ty.weeder
                        || ty.enslaves.is_some()
                })
        {
            return;
        }
        let stand = last
            .filter(|last| aligned(delta(at, goal), delta(at, last.goal)))
            .map(|last| Stand {
                at: last.at,
                since: last.since,
            });
        let Stand { at, since } = Stand::next(stand.as_ref(), at, now);
        self.trips.insert(
            actor.stable_id(),
            Trip {
                owner: actor.owner(),
                goal,
                at,
                since,
                tries: 0,
                jammed: false,
                aside: None,
                slot: None,
            },
        );
    }

    /// Choose who backs out and who resumes, from one view of the world. The
    /// object pass gives the orders through the ordinary destination setter.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn back_out_moves(
        &mut self,
        entities: &EntityStore,
        occupancy: &OccupancyGrid,
        grid: Option<&PathGrid>,
        zones: Option<&ZoneGrid>,
        terrain: Option<&ResolvedTerrainGrid>,
        teams: &dyn TeamRoster,
        alliances: &HouseAlliances,
        interner: &StringInterner,
        now: u32,
        rules: &RuleSet,
    ) -> Vec<(u64, NavTargetRef)> {
        if self.trips.is_empty() {
            self.standing.clear();
            return Vec::new();
        }
        if !rules.general.astar_corridor {
            self.trips.clear();
            self.standing.clear();
            return Vec::new();
        }
        let Some(grid) = grid.filter(|_| now.is_multiple_of(INTERVAL)) else {
            return Vec::new();
        };
        let mut waiting = Vec::new();
        let mut claimed = BTreeSet::new();
        self.trips.retain(|&id, trip| {
            let Some(actor) = entities.get(id) else {
                return false;
            };
            if !trip.stands(entities, actor) || teams.team_of(id).is_some() {
                return false;
            }
            let at = (actor.position.rx(), actor.position.ry());
            let bound = trip.aside.unwrap_or(trip.goal);
            match actor.navigation.nav_com() {
                Some(NavTargetRef::Cell { rx, ry }) if (rx, ry) == bound => {}
                Some(_) if trip.aside.is_none() && trip.under_way(actor) => {}
                // Asked to step aside by a neighbour, it has lost its order.
                Some(NavTargetRef::Cell { rx, ry }) if distance(at, (rx, ry)) <= PARKING => {
                    trip.jammed = true;
                }
                // Shut in on its way off the road, it is still in the way.
                None if trip
                    .aside
                    .is_some_and(|aside| distance(at, aside) > SHUFFLE) =>
                {
                    trip.aside = None;
                }
                // Stopped short of its slot, it may still be sent on.
                None if trip.aside.is_some() || distance(at, trip.goal) > PARKING => {}
                _ => return false,
            }
            claimed.extend(trip.aside);
            if trip.aside.is_none() {
                if distance(at, trip.at) > SHUFFLE {
                    (trip.at, trip.since) = (at, now);
                }
                if now.wrapping_sub(trip.since) < PATIENCE
                    || trip.tries >= TRIES
                    || distance(at, trip.goal) <= PARKING
                {
                    return true;
                }
            } else if now.wrapping_sub(trip.since) < PAUSE {
                return true;
            }
            if trip.ready(entities, actor) {
                waiting.push(Driver {
                    id,
                    owner: trip.owner,
                    at,
                    on_bridge: entities.on_bridge(id),
                    goal: trip.goal,
                    stuck: true,
                });
            }
            true
        });
        let last = std::mem::take(&mut self.standing);
        if waiting.is_empty() {
            return Vec::new();
        }
        // Someone already pulled over is no longer in the way. Nor is anyone
        // in the air or on the water.
        let mut traffic = Traffic::default();
        for e in entities.values().filter(|e| {
            use LocomotorKind::{Drive, Hover, Mech, Walk};
            e.category().is_unit()
                && e.locomotor
                    .as_ref()
                    .is_some_and(|l| matches!(l.active_kind(), Drive | Hover | Mech | Walk))
        }) {
            let id = e.stable_id();
            let trip = self.trips.get(&id);
            let goal = match (trip, e.navigation.nav_com()) {
                (Some(Trip { aside: Some(_), .. }), _) => continue,
                (_, Some(NavTargetRef::Cell { rx, ry })) => (rx, ry),
                // A building or another vehicle.
                (_, Some(NavTargetRef::Object { id })) => match entities.get(id) {
                    Some(to) => (to.position.rx(), to.position.ry()),
                    None => continue,
                },
                (Some(trip), None) => trip.goal,
                _ => continue,
            };
            if entities.is_live_on_map(id) {
                let at = (e.position.rx(), e.position.ry());
                let since = trip.map_or_else(
                    || {
                        let stand = Stand::next(last.get(&id), at, now);
                        self.standing.insert(id, stand);
                        stand.since
                    },
                    |trip| trip.since,
                );
                traffic.add(Driver {
                    id,
                    owner: e.owner(),
                    at,
                    on_bridge: entities.on_bridge(id),
                    goal,
                    stuck: now.wrapping_sub(since) >= PATIENCE,
                });
            }
        }
        let friendly = |a, b| alliances.is_allied(interner, a, b);
        let mut moves = Vec::new();
        for me in &waiting {
            let trip = self.trips.get_mut(&me.id).expect("a watched trip");
            let waited = now.wrapping_sub(trip.since);
            if trip.aside.is_some() {
                if waited < LONGEST && oncoming(me, &traffic, CLEAR, &friendly).is_some() {
                    continue;
                }
                (trip.at, trip.since) = (me.at, now);
                trip.aside = None;
                if let Some(slot) = trip.take_slot(me.id, &mut self.arrivals) {
                    self.arrivals.insert(me.id, slot.resumed(now));
                }
                moves.push((me.id, NavTargetRef::cell(me.goal.0, me.goal.1)));
                continue;
            }
            let taken = |(cell, on_bridge): Spot| {
                let layer = if on_bridge {
                    MovementLayer::Bridge
                } else {
                    MovementLayer::Ground
                };
                (!on_bridge && claimed.contains(&cell))
                    || occupancy
                        .get(cell.0, cell.1)
                        .is_some_and(|c| c.iter_layer(layer).any(|p| p.entity_id != me.id))
            };
            let Some(other) = oncoming(me, &traffic, AHEAD, &friendly) else {
                // The jam is gone. An order that ran out in it starts again.
                let goal = NavTargetRef::cell(me.goal.0, me.goal.1);
                let strayed = entities
                    .get(me.id)
                    .is_some_and(|actor| !trip.under_way(actor));
                if trip.jammed && strayed {
                    (trip.at, trip.since) = (me.at, now);
                    trip.tries += 1;
                    if let Some(slot) = trip.take_slot(me.id, &mut self.arrivals) {
                        self.arrivals.insert(me.id, slot.resumed(now));
                    }
                    moves.push((me.id, goal));
                }
                continue;
            };
            trip.jammed = true;
            if !other.stuck {
                continue;
            }
            if !yields(me, other) && waited < PATIENCE * RIGHT_OF_WAY {
                continue;
            }
            let kind = entities
                .get(me.id)
                .and_then(|actor| actor.locomotor.as_ref())
                .map_or(MovementZone::Normal, |l| l.movement_zone());
            let ground = Ground {
                grid,
                zones,
                terrain,
                kind,
            };
            let Some(aside) = pull_over(me, other, &ground, taken) else {
                continue;
            };
            claimed.insert(aside);
            trip.aside = Some(aside);
            trip.since = now;
            trip.tries += 1;
            trip.slot = trip.take_slot(me.id, &mut self.arrivals);
            moves.push((me.id, NavTargetRef::cell(aside.0, aside.1)));
        }
        moves
    }
}

#[cfg(all(test, tests_sim_movement))]
#[path = "back_out_tests.rs"]
mod tests;
