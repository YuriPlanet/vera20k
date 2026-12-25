//! Physical fuel runs. The ordinary ground locomotor owns the journey.
//! The mod stores only the client, last issued destination and dispatch time.
use std::collections::{BTreeMap, BTreeSet};

use super::{Cell, FULL, FuelFlow, Refinery, TOP_UP, Vehicle, alongside, cell, location};
use crate::rules::locomotor_type::MovementZone;
use crate::rules::ruleset::RuleSet;
use crate::sim::components::NavTargetRef;
use crate::sim::ext_state::{ModuleSource, VarStore, vars::Holder};
use crate::sim::intern::InternedId;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::world::{FrameEffects, Simulation};
use vera20k_wasm_ext_abi::VarScope;

const REVIEW: u32 = 18;
const HOLD: i64 = -1;
const MANUAL: i64 = -2;

#[derive(Clone, Copy)]
pub(super) struct Dispatch {
    client: i32,
    drive: i32,
    review: i32,
}

impl Dispatch {
    pub(super) fn bind(vars: &VarStore) -> Option<Self> {
        let key = |name| {
            let k = vars.lookup(ModuleSource::Mod, name)?;
            let (scope, _, initial) = vars.declared(k)?;
            (scope == VarScope::Object && initial == 0).then_some(k)
        };
        Some(Self {
            client: key("FuelClient")?,
            drive: key("FuelDrive")?,
            review: key("FuelReview")?,
        })
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
struct Route {
    client: i64,
    // Zero means parked. A negative stop is a reload, positive is outbound.
    drive: i64,
    review: i64,
}

fn encode((x, y): Cell, reload: bool) -> i64 {
    let packed = 1 + ((i64::from(x) << 16) | i64::from(y));
    if reload { -packed } else { packed }
}

impl Route {
    fn read(sim: &Simulation, keys: Dispatch, id: u64) -> Self {
        let read = |k| sim.ext_modules.vars().read(k, Some(Holder::Object(id))).0;
        Self {
            client: read(keys.client),
            drive: read(keys.drive),
            review: read(keys.review),
        }
    }

    fn write(self, sim: &mut Simulation, keys: Dispatch, id: u64, old: Self) {
        for (key, value, previous) in [
            (keys.client, self.client, old.client),
            (keys.drive, self.drive, old.drive),
            (keys.review, self.review, old.review),
        ] {
            if value != previous {
                sim.set_module_var(key, Holder::Object(id), value);
            }
        }
    }

    fn goal(self) -> Option<Cell> {
        let packed = self.drive.checked_abs()?.checked_sub(1)?;
        let word = u32::try_from(packed).ok()?;
        Some(((word >> 16) as u16, word as u16))
    }
}

fn squared(a: Cell, b: Cell) -> i64 {
    let x = i64::from(a.0) - i64::from(b.0);
    let y = i64::from(a.1) - i64::from(b.1);
    x * x + y * y
}

struct Request {
    client: u64,
    at: Cell,
    layer: MovementLayer,
    missing: i64,
    forecast: bool,
    claimed: bool,
}

impl Request {
    // Match the hose's layer check even when the two vehicles already
    // look adjacent in map coordinates. A stop underneath a bridge cannot
    // serve its deck. Skip an unreachable call and try the next vehicle.
    fn service_stop(
        &self,
        from: Cell,
        layer: MovementLayer,
        pending: Option<Cell>,
        clear: impl Fn(Cell, MovementLayer) -> bool,
    ) -> Option<Cell> {
        if layer == self.layer && alongside(from, self.at) {
            return Some(from);
        }
        let available = |p| p != from && clear(p, self.layer);
        if let Some(goal) = pending
            && alongside(goal, self.at)
            && available(goal)
        {
            return Some(goal);
        }
        approach(from, self.at, available)
    }

    fn rank(&self, from: Cell, previous: i64) -> (u8, bool, i64, u64) {
        // Keep a truck committed unless a more urgent call comes in.
        let priority = if self.missing >= FULL * 4 / 5 {
            0
        } else if self.missing >= FULL * 2 / 5 {
            1
        } else if !self.forecast {
            2
        } else {
            3
        };
        (
            priority,
            self.client as i64 != previous,
            squared(self.at, from),
            self.client,
        )
    }
}

// Live calls leave as soon as there is a useful delivery, even if the
// refinery is still producing the rest. When the only calls are long
// marches, use the lead time to load for the column before setting out.
fn departure_load(needs: &[Request], capacity: i64) -> i64 {
    let mut immediate = 0;
    let mut expected = 0;
    for r in needs.iter().filter(|r| !r.claimed) {
        if r.forecast && r.missing < FULL / 3 {
            expected = capacity.min(expected + FULL);
        } else {
            immediate = (immediate + r.missing).min(FULL / 2);
        }
    }
    if immediate > 0 {
        immediate.min(capacity)
    } else if expected > 0 {
        expected
    } else {
        capacity
    }
}

// On a trip longer than the tank's remaining range, meet the column
// partway along its current move. Recompute from current position so detours
// and new orders naturally move or cancel the request. Short moves are quiet.
fn rendezvous(at: Cell, to: Cell, range: u16, used: i64) -> Option<Cell> {
    let distance = squared(at, to).isqrt();
    let left = (FULL - used) * i64::from(range) / FULL;
    if distance <= left || left == 0 {
        return None;
    }
    let ahead = (left - i64::from(range) / 4).max(0);
    let project =
        |x: u16, y: u16| (i64::from(x) + (i64::from(y) - i64::from(x)) * ahead / distance) as u16;
    Some((project(at.0, to.0), project(at.1, to.1)))
}

// A client owns one request, even in a tightly packed formation. Two
// trucks may work the same column but should never chase the same vehicle.
fn requests(
    vehicles: &[Vehicle],
    mut forecast: impl FnMut(&Vehicle) -> Option<(Cell, MovementLayer)>,
) -> BTreeMap<InternedId, Vec<Request>> {
    let mut result = BTreeMap::new();
    for v in vehicles {
        if v.cargo || v.signal == FuelFlow::Filling {
            continue;
        }
        let meeting = forecast(v);
        let (at, layer) = match meeting {
            Some(stop) => stop,
            None if v.used < TOP_UP => continue,
            None if v.on_bridge => (cell(v.xy), MovementLayer::Bridge),
            None => (cell(v.xy), MovementLayer::Ground),
        };
        result
            .entry(v.owner)
            .or_insert_with(Vec::new)
            .push(Request {
                client: v.id,
                at,
                layer,
                missing: v.used,
                forecast: meeting.is_some(),
                claimed: false,
            });
    }
    result
}

#[derive(Clone, Copy)]
struct Source {
    at: Cell,
    stock: i64,
}

// Prefer the nearest free neighboring cell. A diagonal stop gives a
// boxed-in vehicle a chance to be served without displacing its neighbors.
fn approach(from: Cell, at: Cell, mut clear: impl FnMut(Cell) -> bool) -> Option<Cell> {
    let mut best = None;
    for dx in -1..=1 {
        for dy in -1..=1 {
            let (Some(x), Some(y)) = (at.0.checked_add_signed(dx), at.1.checked_add_signed(dy))
            else {
                continue;
            };
            let p = (x, y);
            let key = (squared(from, p), p);
            if p != at && best.is_none_or(|prev| key < prev) && clear(p) {
                best = Some(key);
            }
        }
    }
    best.map(|(_, p)| p)
}

struct Truck {
    index: usize,
    route: Route,
    at: Cell,
    zone: MovementZone,
    layer: MovementLayer,
    idle: bool,
    own_move: bool,
}

impl Simulation {
    fn truck_dispatch(&self, id: u64, rules: &RuleSet) -> Option<Dispatch> {
        let actor = self.substrate.entities.get(id)?;
        if actor.category() != crate::map::entities::EntityCategory::Unit {
            return None;
        }
        let ty = self.interner.object_type(actor.type_ref(), rules)?;
        if ty.fuel_cargo == 0 || ty.fuel_radius == 0 {
            return None;
        }
        Dispatch::bind(self.ext_modules.vars())
    }

    /// The order mode is independent of pump activity. A truck on hold can
    /// still be supplying vehicles or loading at a refinery.
    pub fn fuel_dispatch_held(&self, id: u64, rules: &RuleSet) -> Option<bool> {
        let keys = self.truck_dispatch(id, rules)?;
        Some(
            self.ext_modules
                .vars()
                .read(keys.review, Some(Holder::Object(id)))
                .0
                == HOLD,
        )
    }

    pub(in crate::sim::world) fn fuel_player_order(
        &mut self,
        id: u64,
        order: super::DispatchOrder,
        rules: &RuleSet,
    ) -> bool {
        if self.ext_modules.is_empty() {
            return false;
        }
        let Some(keys) = self.truck_dispatch(id, rules) else {
            return false;
        };
        let old = Route::read(self, keys, id);
        let review = match order {
            super::DispatchOrder::Auto => 0,
            super::DispatchOrder::Hold => HOLD,
            super::DispatchOrder::Manual => MANUAL,
        };
        Route {
            review,
            ..Route::default()
        }
        .write(self, keys, id, old);
        true
    }

    fn can_stage(&self, truck: &Truck, (x, y): Cell, layer: MovementLayer) -> bool {
        self.path_grid().is_some_and(|grid| {
            grid.is_walkable_on_layer(x, y, layer)
                && (layer != MovementLayer::Bridge
                    || grid.cell(x, y).is_some_and(|c| c.bridge_structural))
        }) && self.substrate.occupancy.is_empty_on_layer(x, y, layer)
            && self.map.zone_grid.as_ref().is_none_or(|zones| {
                zones.can_reach(truck.zone, truck.at, truck.layer, (x, y), layer)
            })
    }

    fn convoy_truck(
        &self,
        route: Route,
        index: usize,
        v: &Vehicle,
        rules: &RuleSet,
    ) -> Option<Truck> {
        let (e, hot) = self.substrate.entities.get_with_hot(v.id)?;
        let ty = self.interner.object_type(e.type_ref(), rules)?;
        if ty.fuel_radius == 0 {
            return None;
        }
        let mission = hot.mission();
        let nav = &e.navigation;
        let unclaimed = mission.queued() == MissionId::NONE
            && mission.suspended() == MissionId::NONE
            && nav.nav_list().is_empty()
            && nav.nav_queue().is_empty()
            && nav.suspended_nav_com().is_none()
            && e.seldom.tether.partner().is_none()
            && self.team_script_vm.team_of(v.id).is_none();
        let idle = unclaimed
            && mission.current().known() == Some(MissionType::Guard)
            && nav.nav_com().is_none()
            && v.old_position == location(v.xy);
        let own_move = unclaimed
            && mission.current().known() == Some(MissionType::Move)
            && route
                .goal()
                .is_some_and(|(x, y)| nav.nav_com() == Some(NavTargetRef::cell(x, y)));
        let (_, status) = self.substrate.entities.get_with_status(v.id)?;
        Some(Truck {
            index,
            route,
            at: (e.position.rx(), e.position.ry()),
            zone: ty.movement_zone,
            layer: if status.on_bridge() {
                MovementLayer::Bridge
            } else {
                MovementLayer::Ground
            },
            idle,
            own_move,
        })
    }

    fn supply_points(sites: &[Refinery]) -> BTreeMap<InternedId, Vec<Source>> {
        let mut points: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for site in sites.iter().filter(|s| s.powered) {
            for at in site.stops.into_iter().flatten() {
                points.entry(site.owner).or_default().push(Source {
                    at,
                    stock: site.stock,
                });
            }
        }
        points
    }

    // Only run this small planner on a service cadence. Commands from the
    // player come through the ordinary order receivers and take precedence.
    pub(super) fn dispatch_fuel(
        &mut self,
        units: &mut [Vehicle],
        sites: &[Refinery],
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(keys) = Dispatch::bind(self.ext_modules.vars()) else {
            return;
        };
        let frame = self.session.binary_frame();
        let now = i64::from(frame);
        let mut trucks = Vec::new();
        for (i, v) in units.iter_mut().enumerate().filter(|(_, v)| v.cargo) {
            let route = Route::read(self, keys, v.id);
            if route.review == HOLD {
                if v.signal == FuelFlow::Parked {
                    v.signal = FuelFlow::Holding;
                }
                continue;
            }
            if v.signal == FuelFlow::Idle {
                if route.drive > 0 {
                    v.signal = FuelFlow::Outbound;
                }
                if route.drive < 0 {
                    v.signal = FuelFlow::Returning;
                }
            }
            if !frame.is_multiple_of(REVIEW) {
                continue;
            }
            let Some(truck) = self.convoy_truck(route, i, v, rules) else {
                continue;
            };
            if !truck.idle && !truck.own_move {
                continue;
            }
            if route.review == MANUAL {
                Route {
                    review: now + 120,
                    ..Route::default()
                }
                .write(self, keys, v.id, route);
                continue;
            }
            if route.drive == 0 && route.review > now {
                continue;
            }
            trucks.push(truck);
        }
        if trucks.is_empty() {
            return;
        }
        let bounds = self.map_size_diamond();
        let mut jobs = requests(units, |v| {
            let entity = self.substrate.entities.get(v.id)?;
            let NavTargetRef::Cell { rx, ry } = entity.navigation.nav_com()? else {
                return None;
            };
            let ty = self.interner.object_type(entity.type_ref(), rules)?;
            let range = super::scaled_range(ty.fuel_range, bounds);
            let at = rendezvous(cell(v.xy), (rx, ry), range, v.used)?;
            let layer = if self.path_grid()?.cell(at.0, at.1)?.bridge_structural {
                MovementLayer::Bridge
            } else {
                MovementLayer::Ground
            };
            Some((at, layer))
        });
        let pumps = Self::supply_points(sites);
        // Preserve claims already on the road, then assign the fullest
        // trucks first. Stable IDs resolve ties independently of map order.
        trucks
            .sort_unstable_by_key(|t| (t.route.drive == 0, units[t.index].used, units[t.index].id));
        let waiting: BTreeSet<_> = trucks
            .iter()
            .filter_map(|truck| {
                let unit = &units[truck.index];
                (truck.idle && unit.used == unit.capacity && unit.signal != FuelFlow::Loading)
                    .then_some(unit.owner)
            })
            .collect();
        let mut stops = BTreeSet::new();
        for t in trucks {
            let v = &mut units[t.index];
            let prev = t.route;
            let mut route = prev;
            let mut next = None;
            let remaining = v.capacity - v.used;
            let filling = v.signal == FuelFlow::Loading;
            let offering = v.signal == FuelFlow::Supplying;
            let needs = jobs.entry(v.owner).or_default();
            let local = pumps.get(&v.owner).map_or(&[][..], Vec::as_slice);
            let clear = |p: Cell, layer| !stops.contains(&p) && self.can_stage(&t, p, layer);
            let ground_free = |p| clear(p, MovementLayer::Ground);
            // When stock is available a truck loads in at most 12 bursts.
            // If production is the bottleneck, a partial load can leave early.
            let wait_for_cargo = filling
                && (remaining < departure_load(needs, v.capacity)
                    || local.iter().any(|p| p.at == t.at && p.stock > 0));
            let wait = offering || wait_for_cargo;
            if !wait && prev.review > now && t.own_move {
                if let Some(goal) = prev.goal() {
                    stops.insert(goal);
                }
                if let Some(r) = needs.iter_mut().find(|r| r.client as i64 == prev.client) {
                    r.claimed = true;
                }
                continue;
            }

            // Never turn a partial delivery around just for having less
            // than a full tank left. Spend it on the front before returning.
            let reload = remaining == 0
                || (!filling
                    && (remaining < TOP_UP
                        || (needs.is_empty()
                            && (v.used >= v.capacity / 2 || (prev.drive < 0 && v.used > 0)))));
            if !wait && reload && !local.is_empty() {
                let mut points: Vec<_> = local.iter().collect();
                points.sort_by_key(|p| (p.stock < FULL / 2, squared(t.at, p.at), p.at));
                for pump in points {
                    if ground_free(pump.at) {
                        route.client = 0;
                        next = Some((pump.at, true));
                        break;
                    }
                }
            }

            if !wait && next.is_none() && remaining > 0 {
                let mut best = None;
                let pending = prev.goal().filter(|_| t.own_move && prev.drive > 0);
                for (i, r) in needs.iter().enumerate().filter(|(_, r)| !r.claimed) {
                    let rank = r.rank(t.at, prev.client);
                    if best.as_ref().is_some_and(|(k, _, _)| *k <= rank) {
                        continue;
                    }
                    let target = r.service_stop(t.at, t.layer, pending, clear);
                    if let Some(target) = target {
                        best = Some((rank, i, target));
                    }
                }
                if let Some((_, i, goal)) = best {
                    let request = &mut needs[i];
                    route.client = request.client as i64;
                    request.claimed = true;
                    if t.at != goal {
                        next = Some((goal, false));
                    }
                } else {
                    route.client = 0;
                }
            }

            // A full idle truck should not pin a refinery's last usable
            // pump when another automatic truck is waiting to load.
            if next.is_none()
                && t.idle
                && v.signal == FuelFlow::Docked
                && needs.is_empty()
                && waiting.contains(&v.owner)
                && let Some(exit) = approach(t.at, t.at, |p| {
                    !local.iter().any(|s| s.at == p) && ground_free(p)
                })
            {
                next = Some((exit, true));
            }

            if let Some((goal, returning)) = next {
                let drive = encode(goal, returning);
                if (drive == prev.drive && t.own_move)
                    || self
                        .assign_destination_represented(
                            v.id,
                            Some(NavTargetRef::cell(goal.0, goal.1)),
                            rules,
                            effects,
                        )
                        .is_ok()
                {
                    if !t.own_move {
                        crate::sim::mission::authority::queue_mission(
                            &mut self.substrate.entities,
                            v.id,
                            MissionType::Move,
                        );
                    }
                    route.drive = drive;
                    route.review = now + i64::from(REVIEW) * 2;
                    stops.insert(goal);
                    v.signal = if returning {
                        FuelFlow::Returning
                    } else {
                        FuelFlow::Outbound
                    };
                }
            } else {
                if t.own_move {
                    let _ = self.assign_destination_represented(v.id, None, rules, effects);
                }
                route.drive = 0;
                route.review = 0;
            }
            route.write(self, keys, v.id, prev);
        }
    }
}

#[cfg(all(test, tests_sim_world_c_o))]
mod tests {
    use super::*;

    #[test]
    fn long_drive_predicts_one_meeting_point_and_cancels_on_a_shorter_order() {
        assert_eq!(rendezvous((230, 500), (750, 500), 360, 0), Some((500, 500)));
        assert_eq!(
            rendezvous((320, 500), (750, 500), 360, FULL / 4),
            Some((500, 500))
        );
        assert_eq!(rendezvous((320, 500), (450, 500), 360, FULL / 4), None);
        assert_eq!(
            rendezvous((510, 500), (12, 500), 360, FULL / 4),
            Some((330, 500))
        );
        assert_eq!(rendezvous((510, 500), (12, 500), 360, FULL), None);
        assert_eq!(rendezvous((0, 0), (0, 0), 0, 0), None);
    }

    #[test]
    fn stops_are_distinct_from_clients_and_avoid_blocked_cells() {
        assert_eq!(approach((3, 12), (50, 12), |_| true), Some((49, 12)));
        let alternative = approach((3, 12), (50, 12), |p| p.1 != 12).unwrap();
        assert!(alongside(alternative, (50, 12)));
        assert_eq!(approach((3, 12), (0, 0), |p| p == (1, 1)), Some((1, 1)));
        assert_eq!(approach((3, 12), (1, 0), |_| false), None);
        for point in [(0, 0), (5, 123), (u16::MAX, u16::MAX)] {
            for reload in [true, false] {
                let route = Route {
                    drive: encode(point, reload),
                    ..Route::default()
                };
                assert_eq!(route.goal(), Some(point));
                assert_eq!(route.drive < 0, reload);
            }
        }
        assert_eq!(Route::default().goal(), None);
        assert_eq!(
            Route {
                drive: i64::MIN,
                ..Route::default()
            }
            .goal(),
            None
        );
    }

    #[test]
    fn load_for_the_march_but_leave_early_for_a_front_line_call() {
        let mut requests: Vec<_> = (1..=9)
            .map(|client| Request {
                client,
                at: (30, 40),
                layer: MovementLayer::Ground,
                missing: 0,
                forecast: true,
                claimed: false,
            })
            .collect();
        let capacity = 6 * FULL;
        assert_eq!(departure_load(&[], capacity), capacity);
        assert_eq!(departure_load(&requests, capacity), capacity);
        requests[0].missing = FULL / 3;
        assert_eq!(departure_load(&requests, capacity), FULL / 3);
        requests[0].forecast = false;
        requests[0].missing = TOP_UP;
        assert_eq!(departure_load(&requests, capacity), TOP_UP);
        requests[0].missing = FULL;
        assert_eq!(departure_load(&requests, capacity), FULL / 2);
        requests[0].claimed = true;
        assert_eq!(departure_load(&requests, capacity), capacity);
    }

    #[test]
    fn a_ground_truck_leaves_a_blocked_bridge_call_for_an_accessible_client() {
        use MovementLayer::{Bridge, Ground};
        let mut deck = super::super::tests::vehicle(1, 9, false, FULL);
        deck.on_bridge = true;
        let ground = super::super::tests::vehicle(2, 13, false, TOP_UP);
        let owner = deck.owner;
        let jobs = requests(&[deck, ground], |_| None);
        let clients = &jobs[&owner];
        let from = (8, 1);
        let old_goal = Some((9, 2));
        let available = |_, layer| layer == Ground;
        assert_eq!(
            clients[0].service_stop(from, Ground, old_goal, available),
            None
        );
        let reachable = clients.iter().find_map(|r| {
            r.service_stop(from, Ground, old_goal, available)
                .map(|p| (r.client, p))
        });
        assert_eq!(reachable, Some((2, (12, 1))));
        assert_eq!(
            clients[0].service_stop(from, Bridge, None, |_, _| false),
            Some(from)
        );
        assert_eq!(
            clients[0].service_stop(from, Ground, None, |p, layer| layer == Bridge
                && p == (10, 1)),
            Some((10, 1))
        );
    }

    #[test]
    fn dispatch_is_per_house_with_no_extra_runs_for_healthy_or_supplied_vehicles() {
        let make = |id, owner, used| Vehicle {
            id,
            owner: InternedId::from_index(owner),
            xy: [15 * 256, 15 * 256],
            on_bridge: false,
            old_position: 0,
            old_used: used,
            old_signal: 0,
            used,
            signal: FuelFlow::Idle,
            capacity: FULL,
            cargo: false,
            slowed: false,
        };
        let mut units = vec![
            make(9, 1, TOP_UP),
            make(2, 1, FULL),
            make(3, 2, TOP_UP),
            make(4, 3, TOP_UP - 1),
            make(5, 4, FULL),
            make(6, 1, FULL),
        ];
        units[4].signal = FuelFlow::Filling;
        units[5].cargo = true;
        let jobs = requests(&units, |_| None);
        assert_eq!(jobs.len(), 2);
        let first = &jobs[&InternedId::from_index(1)];
        assert_eq!(first.len(), 2);
        assert_eq!((first[0].client, first[1].client), (9, 2));
        assert!(first[1].rank((0, 0), 0) < first[0].rank((0, 0), 0));
        assert_eq!(jobs[&InternedId::from_index(2)][0].client, 3);
        let forecast = requests(&units, |v| {
            (v.id == 4).then_some(((90, 15), MovementLayer::Ground))
        });
        assert_eq!(forecast[&InternedId::from_index(3)][0].at, (90, 15));
    }
}
