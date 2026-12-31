//! Optional field supply. A mod supplies vehicle capabilities and declares
//! the values in its rules module. They follow the object's life, snapshot,
//! checksum and ownership using the same machinery as the mod's other stats.

mod convoy;
mod flight;
pub use flight::{FlightLoad, FlightPanel};
pub(crate) use flight::{FlightStep, flight_controls, has_flight_controls};

pub(super) enum DispatchOrder {
    Auto,
    Hold,
    Manual,
}

use std::collections::BTreeMap;

use super::{RuleSet, Simulation};
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::object_type::ObjectType;
use crate::sim::ext_state::{ModuleSource, VarStore, vars::Holder};
use crate::sim::intern::InternedId;
use crate::sim::movement::ground_pose::position_world_xy;
use crate::sim::movement::locomotor::MovementLayer;
use vera20k_wasm_ext_abi::VarScope;

const FULL: i64 = 1_000_000;
const CELL: i64 = 256;
const INTERVAL: u32 = 6;
const BUCKET: i64 = 16 * CELL;
// The same threshold starts a convoy trip and a new parked refill.
const TOP_UP: i64 = FULL / 10;

#[derive(Clone, Copy)]
struct Keys {
    used: i32,
    position: i32,
    pumping: i32,
    slow: i32,
    stock: Option<i32>,
}

impl Keys {
    fn bind(vars: &VarStore) -> Option<Self> {
        let key = |name, scope| {
            let id = vars.lookup(ModuleSource::Mod, name)?;
            let (kind, _, initial) = vars.declared(id)?;
            (kind == scope && initial == 0).then_some(id)
        };
        Some(Self {
            used: key("FuelUsed", VarScope::Object)?,
            position: key("FuelPosition", VarScope::Object)?,
            pumping: key("FuelPumping", VarScope::Object)?,
            slow: key("FuelSlow", VarScope::Object)?,
            stock: key("OilStock", VarScope::Object),
        })
    }
}

// Quantities are millionths of a full vehicle tank. The cost of travelling
// a given distance differs by type, while each full refill costs one load.
fn capacity(ty: &ObjectType) -> i64 {
    FULL * i64::from(ty.fuel_cargo.max(1))
}

// Before the first service pass the mod's usage counter is still zero.
// Display and charge the same initial amount, including an empty truck.
fn initial_usage(ty: &ObjectType) -> i64 {
    capacity(ty) * i64::from(100 - ty.fuel_initial) / 100
}

fn location([x, y]: [i32; 2]) -> i64 {
    (i64::from(x) << 32) | i64::from(y as u32)
}

fn distance2([x, y]: [i32; 2], [a, b]: [i32; 2]) -> i64 {
    let dx = i64::from(x) - i64::from(a);
    let dy = i64::from(y) - i64::from(b);
    dx.saturating_mul(dx).saturating_add(dy.saturating_mul(dy))
}

fn fuel_cost(
    previous: i64,
    xy: [i32; 2],
    range: u16,
    speed: i32,
    locomotor: LocomotorKind,
    frame: u32,
) -> i64 {
    if previous <= 0 || range == 0 {
        return 0;
    }
    if previous == location(xy) {
        // A stopped engine burns 30% of its type's level cruising rate.
        // Difference cumulative integer costs so rounding doesn't drift
        // over long waits or require an extra per-unit timer in saves.
        let per_cell = match locomotor {
            LocomotorKind::Drive => {
                i64::from(crate::sim::movement::track_process::STRAIGHT_CELL_BUDGET)
            }
            _ => CELL,
        };
        let cruise = i64::from(crate::util::fixed_math::ra2_speed_to_leptons_per_frame(
            speed,
        ));
        let rate = 3 * cruise * FULL;
        let scale = 10 * per_cell * i64::from(range);
        let cost_at = |tick| i64::from(tick) * rate / scale;
        return cost_at(frame) - cost_at(frame.saturating_sub(INTERVAL));
    }
    let last = [(previous >> 32) as i32, previous as i32];
    let travel = distance2(last, xy).isqrt();
    // Relocations such as a Chronosphere jump aren't engine travel.
    if travel > 4 * CELL {
        return 0;
    }
    let distance = i64::from(range) * CELL;
    (travel * FULL + distance / 2) / distance
}

// Beyond a 180 by 180 map, add one percent of range per four
// extra cells along the long dimension. A 500 map gives 80% more.
// Cap the bonus so the longest raids still need a supply stop.
fn scaled_range(base: u16, bounds: Option<(i32, i32)>) -> u16 {
    let (w, h) = bounds.unwrap_or_default();
    let bonus = w.max(h).saturating_sub(180).clamp(0, 500) as u32;
    ((u32::from(base) * (400 + bonus) + 200) / 400).min(u32::from(u16::MAX)) as u16
}

// The two near faces of the isometric plot are visible even behind a tall
// storage tank. Use the next ground cell, never the structure's artwork.
fn loading_stops(ty: &ObjectType, x: u16, y: u16) -> [Option<(u16, u16)>; 2] {
    let (width, height) = ty.foundation.dimensions();
    if width == 0 || height == 0 {
        return [None; 2];
    }
    [
        x.checked_add(width).zip(y.checked_add(height / 2)),
        x.checked_add(width / 2).zip(y.checked_add(height)),
    ]
}

type Cell = (u16, u16);

fn cell([x, y]: [i32; 2]) -> Cell {
    (
        x.div_euclid(CELL as i32) as u16,
        y.div_euclid(CELL as i32) as u16,
    )
}

// The navigation planner and the hose must agree about a legal stop,
// including diagonals. Never serve a unit on the opposite bridge layer.
fn alongside(a: Cell, b: Cell) -> bool {
    a.0.abs_diff(b.0).max(a.1.abs_diff(b.1)) == 1
}

// Centres in half cells keep odd and even foundations on the same grid.
fn building_center(ty: &ObjectType, x: u16, y: u16) -> [i32; 2] {
    let (w, h) = ty.foundation.dimensions();
    [
        2 * i32::from(x) + i32::from(w),
        2 * i32::from(y) + i32::from(h),
    ]
}

struct Reserve {
    center: [i32; 2],
    id: u64,
    owner: InternedId,
    stock: i64,
    capacity: i64,
    signal: FuelFlow,
}

struct Refinery {
    center: [i32; 2],
    stops: [Option<Cell>; 2],
    id: u64,
    owner: InternedId,
    stock: i64,
    capacity: i64,
    overflow: i64,
    frames_per_load: u16,
    powered: bool,
    signal: FuelFlow,
}

impl Refinery {
    fn refine(&mut self, wells: u8) {
        self.overflow = 0;
        if !self.powered {
            self.signal = FuelFlow::Offline;
            return;
        }
        let rate = 2 + i64::from(wells.min(2));
        let produced = FULL * i64::from(INTERVAL) * rate / (2 * i64::from(self.frames_per_load));
        self.overflow = (self.stock + produced - self.capacity).max(0);
        self.stock += produced - self.overflow;
        self.signal = if self.stock == self.capacity {
            FuelFlow::Idle
        } else {
            match wells {
                0 => FuelFlow::Filling,
                1 => FuelFlow::OneWell,
                _ => FuelFlow::TwoWells,
            }
        };
    }

    // Resolve this interval's production and deliveries first. Only a genuine
    // surplus can enter storage, and a shortfall draws from the bunker once.
    fn balance(&mut self, store: &mut Reserve) {
        let net = self.stock + self.overflow - self.capacity;
        let transfer = net.clamp(-store.stock, store.capacity - store.stock);
        store.stock += transfer;
        self.stock = (self.capacity + net - transfer).min(self.capacity);
        self.overflow = (net - transfer).max(0);
        store.signal = if transfer < 0 {
            FuelFlow::Supplying
        } else if transfer > 0 {
            if self.signal == FuelFlow::Idle {
                self.signal = FuelFlow::Supplying;
            }
            FuelFlow::Filling
        } else {
            FuelFlow::Linked
        };
    }
}

// Use the closest powered refinery of the same owner. Centres and the link
// distance use half cells, so an even foundation never rounds toward a neighbour.
fn balance_reserves(stores: &mut [Reserve], sites: &mut [Refinery]) {
    if stores.is_empty() {
        return;
    }
    const REACH: i32 = 8 * 2;
    let mut grid = BTreeMap::new();
    for (i, site) in sites.iter().enumerate().filter(|(_, site)| site.powered) {
        let [x, y] = site.center;
        grid.entry((site.owner, x / REACH, y / REACH))
            .or_insert_with(Vec::new)
            .push(i);
    }
    // Stable IDs settle both distance ties and competition for the last load.
    stores.sort_unstable_by_key(|store| store.id);
    for store in stores {
        let [x, y] = store.center.map(|value| value / REACH);
        let mut nearest = None;
        for bx in x - 1..=x + 1 {
            for by in y - 1..=y + 1 {
                let Some(indices) = grid.get(&(store.owner, bx, by)) else {
                    continue;
                };
                for &i in indices {
                    let site = &sites[i];
                    let d = distance2(store.center, site.center);
                    let candidate = (d, site.id, i);
                    if d <= i64::from(REACH).pow(2) && nearest.is_none_or(|old| candidate < old) {
                        nearest = Some(candidate);
                    }
                }
            }
        }
        if let Some((_, _, i)) = nearest {
            sites[i].balance(store);
        } else {
            store.signal = FuelFlow::Offline;
        }
    }
}

struct Vehicle {
    id: u64,
    owner: InternedId,
    xy: [i32; 2],
    on_bridge: bool,
    old_position: i64,
    old_used: i64,
    old_signal: i64,
    used: i64,
    signal: FuelFlow,
    capacity: i64,
    cargo: bool,
    slowed: bool,
}

struct Pump {
    xy: [i32; 2],
    reach2: i64,
    truck: Option<usize>,
}

type Grid = BTreeMap<(InternedId, i64, i64), Vec<Pump>>;

fn sector(owner: InternedId, [x, y]: [i32; 2]) -> (InternedId, i64, i64) {
    (
        owner,
        i64::from(x).div_euclid(BUCKET),
        i64::from(y).div_euclid(BUCKET),
    )
}

// Fixed base services are for ordinary vehicles only. A parked truck has
// one hose and can serve just one adjacent vehicle in a service interval.
fn source(grid: &Grid, vehicles: &[Vehicle], v: &Vehicle) -> Option<Option<usize>> {
    let (owner, x, y) = sector(v.owner, v.xy);
    let mut nearest = None;
    for bx in x - 1..=x + 1 {
        for by in y - 1..=y + 1 {
            let Some(pumps) = grid.get(&(owner, bx, by)) else {
                continue;
            };
            for pump in pumps {
                let d = distance2(pump.xy, v.xy);
                let Some(i) = pump.truck else {
                    if d <= pump.reach2 {
                        return Some(None);
                    }
                    continue;
                };
                let truck = &vehicles[i];
                if truck.signal != FuelFlow::Supplying
                    && truck.on_bridge == v.on_bridge
                    && truck.used < truck.capacity
                    && alongside(cell(truck.xy), cell(v.xy))
                {
                    nearest = Some(nearest.map_or((d, i), |p: (i64, usize)| p.min((d, i))));
                }
            }
        }
    }
    nearest.map(|(_, i)| Some(i))
}

fn distribute(grid: &Grid, vehicles: &mut [Vehicle]) {
    if grid.is_empty() {
        return;
    }
    // Ignore the idle burn immediately after a refill. Otherwise a full
    // vehicle would keep recapturing the hose and pin its truck forever.
    // Finish a connected vehicle first, then prefer the emptiest tank.
    // Stable IDs break ties between equally urgent vehicles.
    let mut waiting: Vec<_> = (0..vehicles.len())
        .filter(|&i| {
            let v = &vehicles[i];
            !v.cargo
                && v.used > 0
                && (v.used >= TOP_UP
                    || v.old_position != location(v.xy)
                    || (v.old_used > 0 && v.old_signal == FuelFlow::Filling as i64))
        })
        .collect();
    waiting.sort_unstable_by_key(|&i| {
        let v = &vehicles[i];
        (
            v.old_signal != FuelFlow::Filling as i64,
            std::cmp::Reverse(v.used),
            v.id,
        )
    });
    for i in waiting {
        let v = &vehicles[i];
        let Some(truck) = source(grid, vehicles, v) else {
            continue;
        };
        let transfer = if let Some(t) = truck {
            // A short stop also lets a moving column take fuel as it passes.
            let burst = if v.old_position == location(v.xy) {
                (FULL + 2) / 3
            } else {
                FULL / 2
            };
            let transfer = v.used.min(burst);
            let sender = &mut vehicles[t];
            let transfer = transfer.min(sender.capacity - sender.used);
            sender.used += transfer;
            sender.signal = FuelFlow::Supplying;
            transfer
        } else {
            v.used.min(FULL / 24)
        };
        let receiver = &mut vehicles[i];
        receiver.used -= transfer;
        receiver.signal = FuelFlow::Filling;
    }
}

// Match the actual stopped vehicle to a refinery's exterior cell. The
// pathfinder may reserve a cell before a moving vehicle has arrived.
// Overlapping stops draw from a single powered site belonging to the truck.
fn load_at_refineries(sites: &mut [Refinery], units: &mut [Vehicle]) {
    let mut parked = BTreeMap::new();
    for (i, site) in sites.iter().enumerate() {
        for stop in site.stops.into_iter().flatten() {
            let rank = (!site.powered, std::cmp::Reverse(site.stock), i);
            let slot = parked.entry((site.owner, stop)).or_insert(rank);
            *slot = rank.min(*slot);
        }
    }
    if parked.is_empty() {
        return;
    }
    for v in units {
        if !v.cargo || v.on_bridge || v.old_position != location(v.xy) {
            continue;
        }
        let Some(&(_, _, index)) = parked.get(&(v.owner, cell(v.xy))) else {
            continue;
        };
        let site = &mut sites[index];
        if !site.powered {
            v.signal = FuelFlow::Offline;
            continue;
        }
        let transfer = (FULL / 2).min(v.used).min(site.stock);
        site.stock -= transfer;
        v.used -= transfer;
        v.signal = if v.used == 0 {
            FuelFlow::Docked
        } else {
            FuelFlow::Loading
        };
        if site.signal != FuelFlow::Loading {
            site.signal = v.signal;
        }
    }
}

/// Current activity of a vehicle's pump or a refinery's production line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i64)]
pub enum FuelFlow {
    Idle,
    Filling,
    Supplying,
    Offline,
    Outbound,
    OneWell,
    TwoWells,
    Parked,
    Loading,
    Docked,
    Returning,
    Holding,
    /// A reserve has a powered refinery but no fuel moved this interval.
    Linked,
}

impl FuelFlow {
    fn from_var(value: i64) -> Self {
        match value {
            1 => Self::Filling,
            2 => Self::Supplying,
            3 => Self::Offline,
            4 => Self::Outbound,
            5 => Self::OneWell,
            6 => Self::TwoWells,
            7 => Self::Parked,
            8 => Self::Loading,
            9 => Self::Docked,
            10 => Self::Returning,
            11 => Self::Holding,
            12 => Self::Linked,
            _ => Self::Idle,
        }
    }
}

#[derive(Clone, Copy)]
pub struct FuelGauge {
    /// Thousandths of the tank or storage capacity.
    pub level: u16,
    /// Whole cells of travel or, for cargo, tenths of a full load.
    pub remaining: u16,
    pub cargo: bool,
    pub signal: FuelFlow,
}

pub struct FuelReadings<'a> {
    vars: &'a VarStore,
    keys: Keys,
    bounds: Option<(i32, i32)>,
}

impl FuelReadings<'_> {
    pub fn read(&self, id: u64, ty: &ObjectType) -> Option<FuelGauge> {
        if ty.fuel_range == 0 && ty.fuel_cargo == 0 {
            return None;
        }
        let read = |key| self.vars.read(key, Some(Holder::Object(id))).0;
        let cap = capacity(ty);
        let amount = if ty.fuel_production != 0 || ty.is_fuel_reserve() {
            read(self.keys.stock?).clamp(0, cap)
        } else {
            let initial = if read(self.keys.position) == 0 {
                initial_usage(ty)
            } else {
                0
            };
            cap - (read(self.keys.used).clamp(0, cap) + initial).min(cap)
        };
        let cargo = ty.fuel_cargo > 0;
        let remaining = if cargo {
            amount * 10 / FULL
        } else {
            (amount * i64::from(scaled_range(ty.fuel_range, self.bounds)) + FULL - 1) / FULL
        };
        Some(FuelGauge {
            level: ((amount * 1000 + cap - 1) / cap) as u16,
            remaining: remaining as u16,
            cargo,
            signal: FuelFlow::from_var(read(self.keys.pumping)),
        })
    }
}

impl Simulation {
    fn refinery_stops(&self, ty: &ObjectType, x: u16, y: u16) -> [Option<(u16, u16)>; 2] {
        let stops = loading_stops(ty, x, y);
        let Some(grid) = self.path_grid() else {
            return stops;
        };
        let level = grid.cell(x, y).map(|cell| cell.ground_level);
        stops.map(|stop| {
            stop.filter(|&(rx, ry)| {
                grid.cell(rx, ry).is_some_and(|cell| {
                    cell.ground_walkable
                        && !cell.bridge_structural
                        && Some(cell.ground_level) == level
                })
            })
        })
    }

    pub(super) fn fuel_dock_action(
        &self,
        control: &super::ControlProjection<'_>,
        actor_id: u64,
        target_id: u64,
        rules: &RuleSet,
    ) -> Option<super::EntryClickAction> {
        use super::EntryClickAction;
        let entities = &self.substrate.entities;
        let (target, hot) = entities.get_with_hot(target_id)?;
        if !target.category().is_structure() {
            return None;
        }
        let ty = self.interner.object_type(target.type_ref(), rules)?;
        if ty.fuel_production == 0 || ty.fuel_cargo == 0 {
            return None;
        }
        let actor = entities.get(actor_id)?;
        if !actor.category().is_unit()
            || actor.owner() != target.owner()
            || !control.can_order(actor.owner())
            || self
                .interner
                .object_type(actor.type_ref(), rules)?
                .fuel_cargo
                == 0
        {
            return None;
        }
        self.fuel_readings()?.keys.stock?;
        let (_, status) = entities.get_with_status(target_id)?;
        if status.is_warped_out()
            || status.is_offline()
            || target.is_warping_in()
            || target.in_construction_bstate()
            || hot.mission().is_constructing_or_selling()
        {
            return Some(EntryClickAction::NoEnter);
        }
        let mut stops = self.refinery_stops(ty, target.position.rx(), target.position.ry());
        let distance = |cell: &Option<(u16, u16)>| {
            cell.map_or(i64::MAX, |(x, y)| {
                let dx = i64::from(actor.position.rx()) - i64::from(x);
                let dy = i64::from(actor.position.ry()) - i64::from(y);
                dx * dx + dy * dy
            })
        };
        if distance(&stops[1]) < distance(&stops[0]) {
            stops.swap(0, 1);
        }
        let mut available = stops.into_iter().flatten().filter(|&(x, y)| {
            self.substrate
                .occupancy
                .is_empty_on_layer(x, y, MovementLayer::Ground)
                && self.cell_move_action_with(
                    control,
                    actor.owner(),
                    actor_id,
                    (x, y),
                    super::CellActionQuery {
                        mouse_over: false,
                        shift: false,
                    },
                    rules,
                ) == Ok(super::MoveAction::Move)
        });
        Some(match available.next() {
            Some(preferred) => EntryClickAction::FuelDock {
                preferred,
                alternate: available.next(),
            },
            None => EntryClickAction::NoEnter,
        })
    }

    /// Restore the derived speed flag before the first movement after load.
    pub(crate) fn restore_fuel_speed(&mut self) {
        let vars = self.ext_modules.vars();
        let Some(keys) = Keys::bind(vars) else { return };
        for unit in self.substrate.entities.values_mut() {
            let dry = vars
                .read(keys.slow, Some(Holder::Object(unit.stable_id())))
                .0
                != 0;
            unit.apply_fuel_speed_limit(dry);
        }
    }

    /// Resolve variable names once per selection, even on a mixed army.
    pub fn fuel_readings(&self) -> Option<FuelReadings<'_>> {
        let vars = self.ext_modules.vars();
        Some(FuelReadings {
            vars,
            keys: Keys::bind(vars)?,
            bounds: self.map_size_diamond(),
        })
    }

    pub(super) fn service_fuel(&mut self, rules: &RuleSet, effects: &mut super::FrameEffects<'_>) {
        let frame = self.session.binary_frame();
        if self.ext_modules.is_empty() || !frame.is_multiple_of(INTERVAL) {
            return;
        }
        let vars = self.ext_modules.vars();
        let Some(keys) = Keys::bind(vars) else { return };
        let bounds = self.map_size_diamond();
        let mut grid = Grid::new();
        let mut sites = Vec::new();
        let mut stores = Vec::new();
        let mut wells = BTreeMap::<InternedId, u8>::new();
        let mut vehicles = Vec::new();
        let mut suspended = Vec::new();
        for (id, e, hot) in self.substrate.entities.iter_with_core() {
            let building = e.category().is_structure();
            if !building && !e.category().is_unit() {
                continue;
            }
            let Some(ty) = self.interner.object_type(e.type_ref(), rules) else {
                continue;
            };
            let cargo = ty.fuel_cargo > 0;
            let refinery = building && ty.fuel_production > 0 && cargo;
            let reserve = building && ty.is_fuel_reserve();
            if (building && ty.fuel_radius == 0 && !refinery && !reserve && !ty.fuel_well)
                || (!building && !cargo && ty.fuel_range == 0 && !e.fuel_starved())
            {
                continue;
            }
            let owner = e.owner();
            let status = hot.status();
            let read = |key| vars.read(key, Some(Holder::Object(id))).0;
            if !status.reachable_in_cell_list(hot.is_alive())
                || status.is_offline()
                || status.is_warped_out()
                || self
                    .substrate
                    .entities
                    .passenger_role(id)
                    .is_inside_transport()
            {
                if !building && (read(keys.position) > 0 || read(keys.pumping) != 0) {
                    suspended.push(id);
                }
                continue;
            }
            let xy = position_world_xy(&e.position);
            let old_position = if building { 0 } else { read(keys.position) };
            if building
                && (e.in_construction_bstate()
                    || self
                        .substrate
                        .entities
                        .get_with_hot(id)
                        .is_none_or(|(_, h)| h.mission().is_constructing_or_selling()))
            {
                continue;
            }
            if building {
                let powered = crate::sim::power_system::is_building_powered(
                    self.power_states.as_map(),
                    rules,
                    e,
                    &self.interner,
                );
                if ty.fuel_well && powered {
                    let count = wells.entry(owner).or_default();
                    *count = count.saturating_add(1);
                }
                if reserve && let Some(stock) = keys.stock {
                    stores.push(Reserve {
                        center: building_center(ty, e.position.rx(), e.position.ry()),
                        id,
                        owner,
                        stock: read(stock).clamp(0, capacity(ty)),
                        capacity: capacity(ty),
                        signal: FuelFlow::Idle,
                    });
                }
                if refinery && let Some(stock) = keys.stock {
                    sites.push(Refinery {
                        center: building_center(ty, e.position.rx(), e.position.ry()),
                        stops: self.refinery_stops(ty, e.position.rx(), e.position.ry()),
                        id,
                        owner,
                        stock: read(stock).clamp(0, capacity(ty)),
                        capacity: capacity(ty),
                        overflow: 0,
                        frames_per_load: ty.fuel_production,
                        powered,
                        signal: FuelFlow::Idle,
                    });
                }
                if !powered {
                    continue;
                }
            }
            // Park to open a field pump. Passing clients pick up fuel without
            // dropping their move, attack, formation, or waypoint orders.
            if ty.fuel_radius > 0 && (building || (cargo && old_position == location(xy))) {
                grid.entry(sector(owner, xy)).or_default().push(Pump {
                    xy,
                    reach2: (i64::from(ty.fuel_radius) * CELL).pow(2),
                    truck: (!building).then_some(vehicles.len()),
                });
            }
            if building {
                continue;
            }
            let old_used = read(keys.used);
            let cap = capacity(ty);
            let debit = if old_position == 0 {
                initial_usage(ty)
            } else if cargo {
                0
            } else {
                fuel_cost(
                    old_position,
                    xy,
                    scaled_range(ty.fuel_range, bounds),
                    ty.speed,
                    ty.locomotor,
                    frame,
                )
            };
            vehicles.push(Vehicle {
                id,
                owner,
                xy,
                on_bridge: status.on_bridge(),
                old_position,
                old_used,
                old_signal: read(keys.pumping),
                used: if !cargo && ty.fuel_range == 0 {
                    0
                } else {
                    (old_used.clamp(0, cap) + debit).min(cap)
                },
                signal: if cargo && old_position == location(xy) {
                    FuelFlow::Parked
                } else {
                    FuelFlow::Idle
                },
                capacity: cap,
                cargo,
                slowed: e.fuel_starved(),
            });
        }
        for id in suspended {
            // A suspended vehicle has already received its initial fill.
            self.set_module_var(keys.position, Holder::Object(id), -1);
            self.set_module_var(keys.pumping, Holder::Object(id), 0);
        }
        distribute(&grid, &mut vehicles);
        for site in &mut sites {
            site.refine(*wells.get(&site.owner).unwrap_or(&0));
        }
        load_at_refineries(&mut sites, &mut vehicles);
        balance_reserves(&mut stores, &mut sites);
        self.dispatch_fuel(&mut vehicles, &sites, rules, effects);
        if let Some(stock) = keys.stock {
            for (id, amount, signal) in sites
                .into_iter()
                .map(|s| (s.id, s.stock, s.signal))
                .chain(stores.into_iter().map(|s| (s.id, s.stock, s.signal)))
            {
                let holder = Holder::Object(id);
                if self.ext_modules.vars().read(stock, Some(holder)).0 != amount {
                    self.set_module_var(stock, holder, amount);
                }
                if self.ext_modules.vars().read(keys.pumping, Some(holder)).0 != signal as i64 {
                    self.set_module_var(keys.pumping, holder, signal as i64);
                }
            }
        }
        for v in vehicles {
            self.commit_fuel(keys, v);
        }
    }

    fn commit_fuel(&mut self, keys: Keys, v: Vehicle) {
        let holder = Holder::Object(v.id);
        if v.old_position != location(v.xy) {
            self.set_module_var(keys.position, holder, location(v.xy));
        }
        if v.old_used != v.used {
            self.set_module_var(keys.used, holder, v.used);
        }
        if v.old_signal != v.signal as i64 {
            self.set_module_var(keys.pumping, holder, v.signal as i64);
        }
        let dry = !v.cargo && v.used == FULL;
        if dry != v.slowed {
            self.set_module_var(keys.slow, holder, i64::from(dry));
            if let Some(entity) = self.substrate.entities.get_mut(v.id) {
                entity.apply_fuel_speed_limit(dry);
            }
        }
    }
}

#[cfg(all(test, tests_sim_world_c_o))]
mod tests;
