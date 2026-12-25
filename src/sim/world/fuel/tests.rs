use super::*;
use crate::rules::ini_parser::IniFile;

pub(super) fn vehicle(id: u64, x: i32, cargo: bool, used: i64) -> Vehicle {
    let xy = [x * 256, 256];
    Vehicle {
        id,
        owner: InternedId::from_index(1),
        xy,
        on_bridge: false,
        old_position: location(xy),
        old_used: used,
        old_signal: 0,
        used,
        signal: FuelFlow::Idle,
        capacity: if cargo { 6 * FULL } else { FULL },
        cargo,
        slowed: false,
    }
}

fn setup() -> Refinery {
    Refinery {
        center: [0, 0],
        stops: [None; 2],
        id: 51,
        owner: InternedId::from_index(1),
        stock: 0,
        capacity: 6 * FULL,
        overflow: 0,
        frames_per_load: 480,
        powered: true,
        signal: FuelFlow::Idle,
    }
}

#[test]
fn extended_map_scale_matches_the_installed_vehicle_rules() {
    let ini = IniFile::from_str(crate::test_fixture::text("data/Mods/BullionVault/fuel.ini"));
    let store = ini.section("VFBUNK").unwrap();
    assert_eq!(store.read_int("Fuel.Cargo", 0), 6);
    assert_eq!(store.read_int("Fuel.Production", 0), 0);
    assert_eq!(store.read_int("Fuel.Radius", 0), 0);
    let cells = |ty| ini.section(ty).unwrap().read_int("Fuel.Range", 0) as u16;
    assert_eq!(scaled_range(cells("MTNK"), None), 200);
    assert_eq!(scaled_range(cells("MTNK"), Some((96, 100))), 200);
    assert_eq!(scaled_range(cells("MTNK"), Some((180, 500))), 360);
    assert_eq!(scaled_range(cells("APOC"), Some((500, 500))), 243);
    assert_eq!(scaled_range(cells("MTNK"), Some((i32::MAX, 1))), 450);
    assert_eq!(
        ini.section("VFOIL").unwrap().read_int("Fuel.Production", 0),
        240
    );
}

#[test]
fn distance_includes_subcells_and_diagonals_but_excludes_jumps() {
    let prev = location([256, 256]);
    let fuel_cost = |previous, xy, range| {
        super::fuel_cost(previous, xy, range, 7, LocomotorKind::Drive, INTERVAL)
    };
    assert_eq!(fuel_cost(prev, [384, 256], 200), 2500);
    assert_eq!(fuel_cost(prev, [512, 256], 200), 5000);
    assert_eq!(fuel_cost(prev, [512, 512], 200), 7070);
    assert_eq!(fuel_cost(prev, [256, 4000], 200), 0);
    assert_eq!(fuel_cost(-1, [256, 256], 200), 0);
    assert_eq!(fuel_cost(0, [256, 256], 200), 0);
}

#[test]
fn idling_costs_three_tenths_of_cruising_across_types_and_map_sizes() {
    let xy = [256, 256];
    let parked = location(xy);
    // A full budget of 163 per cell moves a Speed=7 tank 17 cells in
    // 163 frames. Six such runs line up exactly with the service cadence.
    for (speed, budget, range) in [(7, 17, 200), (6, 15, 180), (4, 10, 243), (7, 17, 360)] {
        let cost: i64 = (1..=163)
            .map(|i| fuel_cost(parked, xy, range, speed, LocomotorKind::Drive, i * INTERVAL))
            .sum();
        let driving = i64::from(budget) * i64::from(INTERVAL) * FULL;
        assert_eq!(cost, 3 * driving / (10 * i64::from(range)));
    }
    for (previous, range, speed) in [(0, 200, 7), (-1, 200, 7), (parked, 0, 7), (parked, 200, 0)] {
        assert_eq!(
            fuel_cost(previous, xy, range, speed, LocomotorKind::Drive, INTERVAL),
            0
        );
    }
    assert_eq!(fuel_cost(parked, xy, 200, 7, LocomotorKind::Drive, 0), 0);
    assert!(fuel_cost(parked, xy, 1, 100, LocomotorKind::Drive, u32::MAX) > 0);
}

#[test]
fn an_idling_tank_releases_the_hose_for_the_next_customer() {
    let mut units = [
        vehicle(1, 15, true, 0),
        vehicle(2, 16, false, FULL / 3 + 10),
        vehicle(3, 14, false, TOP_UP),
    ];
    let mut grid = Grid::new();
    let xy = units[0].xy;
    grid.insert(
        sector(units[0].owner, xy),
        vec![Pump {
            xy,
            reach2: CELL * CELL,
            truck: Some(0),
        }],
    );
    for i in 1..=4 {
        for v in &mut units {
            v.old_signal = v.signal as i64;
            v.old_used = v.used;
            v.signal = FuelFlow::Idle;
            if !v.cargo {
                v.used += fuel_cost(
                    v.old_position,
                    v.xy,
                    200,
                    7,
                    LocomotorKind::Drive,
                    i * INTERVAL,
                );
            }
        }
        distribute(&grid, &mut units);
        match i {
            1 => assert!(units[1].used > 0 && units[1].used < TOP_UP),
            2 => assert_eq!(units[1].used, 0),
            3 => assert_eq!(units[2].used, 0),
            _ => assert_eq!(units[0].signal, FuelFlow::Idle),
        }
    }
    assert!(units[1].used > 0 && units[2].used > 0);
}

#[test]
fn output_is_bounded_by_power_storage_and_two_captured_wells() {
    let mut site = setup();
    site.frames_per_load = 240;
    site.powered = false;
    site.refine(2);
    assert_eq!(site.stock, 0);
    site.powered = true;
    for (n, expected) in [(0, FULL), (1, FULL * 3 / 2), (2, FULL * 2), (50, FULL * 2)] {
        site.stock = 0;
        for _ in 0..u32::from(site.frames_per_load) / INTERVAL {
            site.refine(n);
        }
        assert_eq!(site.stock, expected);
    }
    for _ in 0..1000 {
        site.refine(2);
    }
    assert_eq!(site.stock, site.capacity);
}

fn reserve(id: u64, center: [i32; 2], stock: i64) -> Reserve {
    Reserve {
        center,
        id,
        owner: InternedId::from_index(1),
        stock,
        capacity: 6 * FULL,
        signal: FuelFlow::Idle,
    }
}

#[test]
fn reserve_stores_only_spare_production_and_loads_only_at_the_pumps() {
    let mut sites = [setup()];
    let mut stores = [reserve(8, [3, 9], 0)];
    sites[0].frames_per_load = 240;
    sites[0].stops = [Some((3, 1)), Some((5, 1))];
    for _ in 0..120 {
        sites[0].refine(2);
        balance_reserves(&mut stores, &mut sites);
    }
    assert_eq!(sites[0].stock, 6 * FULL);
    assert_eq!(stores[0].stock, 0);
    sites[0].refine(2);
    balance_reserves(&mut stores, &mut sites);
    assert_eq!(stores[0].stock, FULL / 20);
    assert_eq!(stores[0].signal, FuelFlow::Filling);
    assert_eq!(sites[0].signal, FuelFlow::Supplying);
    for _ in 0..150 {
        sites[0].refine(2);
        balance_reserves(&mut stores, &mut sites);
    }
    assert_eq!(stores[0].stock, 6 * FULL);
    let mut trucks = [
        vehicle(1, 3, true, FULL),
        vehicle(2, 5, true, FULL),
        vehicle(3, 4, true, FULL),
    ];
    sites[0].refine(2);
    load_at_refineries(&mut sites, &mut trucks);
    balance_reserves(&mut stores, &mut sites);
    assert_eq!(sites[0].stock, sites[0].capacity);
    assert_eq!(sites[0].signal, FuelFlow::Loading);
    assert_eq!(stores[0].signal, FuelFlow::Supplying);
    assert_eq!(stores[0].stock, 5 * FULL + FULL / 20);
    assert_eq!(trucks.map(|t| t.used), [FULL / 2, FULL / 2, FULL]);
}

#[test]
fn a_quiet_link_is_distinct_from_an_unchecked_reserve() {
    let mut sites = [setup()];
    let mut stores = [reserve(7, [5, 5], 0)];
    assert_eq!(FuelFlow::from_var(0), FuelFlow::Idle);
    balance_reserves(&mut stores, &mut sites);
    assert_eq!(
        FuelFlow::from_var(stores[0].signal as i64),
        FuelFlow::Linked
    );
    sites[0].powered = false;
    balance_reserves(&mut stores, &mut sites);
    assert_eq!(stores[0].signal, FuelFlow::Offline);
}

#[test]
fn a_reserve_relinks_on_power_loss_capture_and_destruction() {
    let mut sites = [setup(), setup(), setup()];
    let enemy = InternedId::from_index(2);
    sites[0].id = 12;
    sites[0].center = [1, 17];
    sites[1].id = 11;
    sites[1].center = [33, 17];
    sites[2].owner = enemy;
    sites[2].center = [18, 17];
    let mut stores = [reserve(9, [17, 17], FULL)];
    balance_reserves(&mut stores, &mut sites);
    // Both friendly sites are exactly eight cells away. The smaller ID wins.
    assert_eq!(sites[1].stock, FULL);
    assert_eq!(sites[2].stock, 0);
    stores[0].stock = 22;
    sites[1].powered = false;
    balance_reserves(&mut stores, &mut sites);
    assert_eq!(sites[0].stock, 22);
    stores[0].stock = 37;
    stores[0].center[1] += 1;
    balance_reserves(&mut stores, &mut sites);
    assert_eq!(stores[0].signal, FuelFlow::Offline);
    assert_eq!(stores[0].stock, 37);
    stores[0].owner = enemy;
    balance_reserves(&mut stores, &mut sites);
    assert_eq!(sites[2].stock, 37);
    assert_eq!(stores[0].stock, 0);
    stores[0].stock = FULL;
    balance_reserves(&mut stores, &mut []);
    assert_eq!(stores[0].signal, FuelFlow::Offline);
    assert_eq!(stores[0].stock, FULL);
}

#[test]
fn bunker_order_cannot_duplicate_stock_or_lose_fractional_loads() {
    let mut sites = [setup()];
    let mut stores = [reserve(5, [12, 3], 0), reserve(3, [7, 3], 6 * FULL - 1)];
    sites[0].stock = sites[0].capacity;
    sites[0].refine(0);
    let made = sites[0].overflow;
    balance_reserves(&mut stores, &mut sites);
    assert_eq!((stores[0].id, stores[0].stock), (3, 6 * FULL));
    assert_eq!(stores[1].stock, made - 1);
    stores.reverse();
    sites[0].stock = 0;
    balance_reserves(&mut stores, &mut sites);
    assert_eq!(sites[0].stock, 6 * FULL);
    assert_eq!(stores[0].stock, 0);
    assert_eq!(stores[1].stock, made - 1);
    // Removing the stores also removes their contents from the supply network.
    sites[0].stock = 0;
    balance_reserves(&mut [], &mut sites);
    assert_eq!(sites[0].stock, 0);
}

#[test]
fn only_parked_friendly_trucks_at_the_refinery_can_take_stock() {
    let mut site = setup();
    site.stops = [Some((3, 1)), Some((5, 1))];
    site.stock = 2 * FULL;
    let mut convoy = vec![
        vehicle(1, 3, true, FULL),
        vehicle(2, 5, true, FULL),
        vehicle(3, 4, true, 6 * FULL),
        vehicle(4, 5, true, 6 * FULL),
    ];
    convoy[1].owner = InternedId::from_index(2);
    convoy[3].on_bridge = true;
    load_at_refineries(std::slice::from_mut(&mut site), &mut convoy);
    assert_eq!(site.stock, FULL * 3 / 2);
    assert_eq!(convoy[0].used, FULL / 2);
    assert_eq!(convoy[1].used, FULL);
    assert_eq!(convoy[2].used, 6 * FULL);
    assert_eq!(convoy[3].used, 6 * FULL);
    convoy[0].old_position = 0;
    load_at_refineries(std::slice::from_mut(&mut site), &mut convoy);
    assert_eq!(site.stock, FULL * 3 / 2);
    convoy[0].old_position = location(convoy[0].xy);
    site.powered = false;
    load_at_refineries(std::slice::from_mut(&mut site), &mut convoy);
    assert_eq!(site.stock, FULL * 3 / 2);
    assert_eq!(convoy[0].signal, FuelFlow::Offline);
}

#[test]
fn refueling_is_local_owner_scoped_and_conserves_the_last_litre() {
    let mut troops = vec![
        vehicle(1, 15, true, 6 * FULL - 700),
        vehicle(2, 16, false, FULL / 2),
        vehicle(3, 14, false, FULL),
        vehicle(4, 15, false, FULL),
        vehicle(5, 17, false, FULL),
    ];
    troops[3].owner = InternedId::from_index(2);
    let mut grid = Grid::new();
    let xy = troops[0].xy;
    let pumps = grid.entry(sector(troops[0].owner, xy)).or_default();
    pumps.push(Pump {
        xy,
        reach2: (6 * CELL).pow(2),
        truck: Some(0),
    });
    distribute(&grid, &mut troops);
    assert_eq!(troops[0].used, 6 * FULL);
    assert_eq!(troops[2].used, FULL - 700);
    for i in [1, 3, 4] {
        assert_eq!(troops[i].used, troops[i].old_used);
    }
    grid.clear();
    let before = troops[2].used;
    distribute(&grid, &mut troops);
    assert_eq!(troops[2].used, before);
}

#[test]
fn a_truck_has_a_single_hose_and_has_to_drive_to_its_next_client() {
    let mut trucks = vec![
        vehicle(1, 15, true, 0),
        vehicle(2, 16, false, FULL),
        vehicle(3, 14, false, FULL),
        vehicle(4, 17, false, FULL),
        vehicle(5, 16, false, FULL),
    ];
    trucks[4].on_bridge = true;
    let mut grid = Grid::new();
    let xy = trucks[0].xy;
    grid.insert(
        sector(trucks[0].owner, xy),
        vec![Pump {
            xy,
            reach2: (10 * CELL).pow(2),
            truck: Some(0),
        }],
    );
    for step in 1..=6 {
        for v in &mut trucks {
            v.old_signal = v.signal as i64;
            v.signal = FuelFlow::Idle;
        }
        distribute(&grid, &mut trucks);
        assert_eq!(
            trucks
                .iter()
                .filter(|v| v.signal == FuelFlow::Filling)
                .count(),
            1
        );
        if step <= 3 {
            assert_eq!(trucks[2].used, FULL);
        }
        assert_eq!(trucks[3].used, FULL);
        assert_eq!(trucks[4].used, FULL);
        assert_eq!(trucks[0].used + trucks[1].used + trucks[2].used, 2 * FULL);
    }
    assert_eq!(trucks[0].used, 2 * FULL);
    // Moving into the diagonal cell allows service.
    trucks[0].xy = [16 * 256, 2 * 256];
    trucks[0].signal = FuelFlow::Parked;
    grid.clear();
    grid.insert(
        sector(trucks[0].owner, trucks[0].xy),
        vec![Pump {
            xy: trucks[0].xy,
            reach2: CELL * CELL,
            truck: Some(0),
        }],
    );
    distribute(&grid, &mut trucks);
    assert!(trucks[3].used < FULL);
    assert_eq!(trucks[4].used, FULL);
}

#[test]
fn cargo_cannot_be_obtained_from_a_base_pump_or_another_truck() {
    let mut units = vec![vehicle(1, 15, true, 0), vehicle(2, 16, true, 6 * FULL)];
    let xy = units[0].xy;
    let mut grid = Grid::new();
    grid.insert(
        sector(units[0].owner, xy),
        [None, Some(0)]
            .map(|truck| Pump {
                xy,
                reach2: (10 * CELL).pow(2),
                truck,
            })
            .into_iter()
            .collect(),
    );
    distribute(&grid, &mut units);
    assert_eq!(units[0].used, 0);
    assert_eq!(units[1].used, 6 * FULL);
    assert_eq!(units[1].signal, FuelFlow::Idle);
}

#[test]
fn a_large_station_serves_thousands_once_per_interval_even_when_overlapping() {
    let v = vehicle(1, 10, false, FULL);
    let mut grid = Grid::new();
    let pumps = grid.entry(sector(v.owner, v.xy)).or_default();
    for _ in 0..2 {
        pumps.push(Pump {
            xy: v.xy,
            reach2: (8 * CELL).pow(2),
            truck: None,
        });
    }
    let mut convoy: Vec<_> = (1..=5000).map(|id| vehicle(id, 10, false, FULL)).collect();
    distribute(&grid, &mut convoy);
    assert!(convoy.iter().all(|v| v.used == FULL - FULL / 24));
}

#[test]
fn a_new_truck_shows_empty_cargo_before_the_first_fuel_pass() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
    use vera20k_wasm_ext_abi::{VarDecl, Visibility};
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[VehicleTypes]\n0=TRUCK\n[TRUCK]\nStrength=240\nSpeed=10\nFuel.Cargo=6\nFuel.Initial=0\n",
    ))
    .unwrap();
    let mut sim = rival_arena(&rules, 42);
    let id = sim
        .spawn_object("TRUCK", "Americans", 12, 12, 0, &rules)
        .unwrap();
    let ty = sim
        .object_type(sim.entities().get(id).unwrap().type_ref(), &rules)
        .unwrap();
    let vars = ["FuelUsed", "FuelPosition", "FuelPumping", "FuelSlow"].map(|name| VarDecl {
        name: name.into(),
        scope: VarScope::Object,
        visibility: Visibility::Private,
        default: 0,
    });
    sim.ext_modules_mut()
        .declare_vars(std::iter::once((ModuleSource::Mod, vars.as_slice())));
    let gauge = |sim: &Simulation| sim.fuel_readings().unwrap().read(id, ty).unwrap();
    assert_eq!((gauge(&sim).level, gauge(&sim).remaining), (0, 0));
    let mut truck = vehicle(id, 12, true, 5 * FULL);
    truck.old_position = 0;
    truck.old_used = 0;
    sim.commit_fuel(Keys::bind(sim.ext_modules.vars()).unwrap(), truck);
    assert_eq!(gauge(&sim).remaining, 10);
}

#[test]
fn speed_cache_tracks_dry_and_refueled_vehicles_after_load_and_stays_off_in_stock_play() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
    use vera20k_wasm_ext_abi::{VarDecl, Visibility};
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[VehicleTypes]\n0=SCOUT\n[SCOUT]\nStrength=300\nSpeed=6\nFuel.Range=200\n",
    ))
    .unwrap();
    let mut sim = rival_arena(&rules, 42);
    let id = sim
        .spawn_object("SCOUT", "Americans", 12, 12, 0, &rules)
        .unwrap();
    let owner = sim.intern("Americans");
    assert!(sim.fuel_readings().is_none());
    let speed = |sim: &Simulation| sim.entities().get(id).unwrap().effect_speed_multiplier();
    assert_eq!(speed(&sim), 1.0);
    let vars = [
        "FuelUsed",
        "FuelPosition",
        "FuelPumping",
        "FuelSlow",
        "OilStock",
    ]
    .map(|name| VarDecl {
        name: name.into(),
        scope: VarScope::Object,
        visibility: Visibility::Private,
        default: 0,
    });
    sim.ext_modules_mut()
        .declare_vars(std::iter::once((ModuleSource::Mod, vars.as_slice())));
    let keys = Keys::bind(sim.ext_modules.vars()).unwrap();
    let mut v = vehicle(id, 12, false, FULL);
    v.owner = owner;
    v.old_used = 0;
    sim.commit_fuel(keys, v);
    assert_eq!(speed(&sim), 0.25);
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .apply_fuel_speed_limit(false);
    sim.restore_fuel_speed();
    assert_eq!(speed(&sim), 0.25);
    let mut v = vehicle(id, 12, false, FULL);
    v.owner = owner;
    v.slowed = true;
    sim.commit_fuel(keys, v);
    assert_eq!(speed(&sim), 0.25);
    let mut v = vehicle(id, 12, false, FULL);
    v.owner = owner;
    v.slowed = true;
    let mut grid = Grid::new();
    grid.insert(
        sector(owner, v.xy),
        vec![Pump {
            xy: v.xy,
            reach2: CELL * CELL,
            truck: None,
        }],
    );
    distribute(&grid, std::slice::from_mut(&mut v));
    sim.commit_fuel(keys, v);
    assert_eq!(speed(&sim), 1.0);
    assert_eq!(
        sim.ext_modules
            .vars()
            .read(keys.used, Some(Holder::Object(id)))
            .0,
        FULL - FULL / 24
    );
    sim.restore_fuel_speed();
    assert_eq!(speed(&sim), 1.0);
}
