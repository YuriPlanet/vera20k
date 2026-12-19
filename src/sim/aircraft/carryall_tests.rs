use super::CarryallTote;
use crate::sim::aircraft::carryall::carryall_drawn_cargo;
use crate::sim::aircraft::carryall::carryall_tote_action;
use crate::sim::command::Command;
use crate::sim::radio::{RadioMessage, RadioPayload, RadioResponse};
use crate::sim::world::Simulation;

/// A Carryall (`[HORNET]`'s Fly locomotor with `Carryall=yes`) and two
/// tanks, with `carry` and `tank` added to their sections (an INI's later
/// copy of a section adds nothing).
fn rules(carry: &str, tank: &str) -> String {
    format!(
        "[AircraftTypes]\n0=HORNET\n1=CARRY\n\
         [CARRY]\nCarryall=yes\nLandable=yes\nSpeed=12\nSpeedType=Winged\nStrength=75\n\
         Locomotor={{4A582746-9839-11d1-B709-00A024DDAFD1}}\n{carry}\
         [VehicleTypes]\n0=TANK\n1=BIGTANK\n\
         [TANK]\nStrength=300\nSpeed=4\nSpeedType=Track\nSize=2\n\
         Locomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\n{tank}\
         [BIGTANK]\nStrength=300\nSpeed=4\nSpeedType=Track\nSize=3\n\
         Locomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\n"
    )
}

struct Fixture {
    sim: Simulation,
    rules: crate::rules::ruleset::RuleSet,
    registry: crate::rules::overlay_types::OverlayTypeRegistry,
}

impl Fixture {
    fn new(carry: &str, tank: &str) -> Self {
        let (mut sim, rules, registry) =
            crate::sim::world::entry_test_fixture::fixture_with_rules(&rules(carry, tank));
        let owner = sim.interner.intern("Americans");
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                owner, 0, None, true, 0, 10,
            ));
        sim.session.set_current_house_for_test(Some(owner));
        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
        );
        sim.session.game_options_mut_for_test().short_game = false;
        Self {
            sim,
            rules,
            registry,
        }
    }

    fn spawn(&mut self, name: &str, rx: u16, ry: u16) -> u64 {
        self.sim
            .spawn_object_with_overlay_registry(
                name,
                "Americans",
                rx,
                ry,
                0,
                &self.rules,
                &self.registry,
            )
            .unwrap()
    }

    fn order(&mut self, command: Command) {
        assert!(
            self.sim
                .apply_command("Americans", &command, Some(&self.rules))
        );
    }

    /// Ticks until `done`, at most `frames`; whether it got there.
    fn run_until(&mut self, frames: u32, done: impl Fn(&Simulation) -> bool) -> bool {
        let grid = self.sim.map.path_grid.clone();
        for _ in 0..frames {
            if done(&self.sim) {
                return true;
            }
            self.sim.advance_tick(
                &[],
                Some(&self.rules),
                grid.as_deref(),
                Some(&self.registry),
                67,
            );
        }
        done(&self.sim)
    }
}

fn carried(sim: &Simulation, carryall: u64, unit: u64) -> bool {
    sim.substrate
        .entities
        .get(carryall)
        .and_then(|entity| entity.passenger_role().cargo())
        .is_some_and(|hold| hold.passengers() == [unit])
}

/// The Tote order (Move onto the Unit, `0x00417BD0`) flies the Carryall to
/// the tank, which WANT_RIDE and HOLD_STILL stop; state 3 lands on it and
/// takes it aboard (Limbo, IsOnCarryall, CargoClass). A Move order then
/// flies it away and sets the tank down under it (`0x00416AF0`).
#[test]
fn carryall_totes_an_allied_tank_and_sets_it_down() {
    let mut fx = Fixture::new("", "");
    let carryall = fx.spawn("CARRY", 15, 15);
    let tank = fx.spawn("TANK", 18, 15);
    assert_eq!(
        carryall_tote_action(
            &fx.sim.substrate.occupancy,
            &fx.sim.substrate.entities,
            &fx.sim.interner,
            &fx.sim.session,
            &fx.sim.house_alliances,
            &fx.sim.houses,
            carryall,
            tank,
            &fx.rules
        ),
        Some(CarryallTote::Tote)
    );
    fx.order(Command::MoveToObject {
        entity_id: carryall,
        target_id: tank,
    });
    assert!(
        fx.run_until(1500, |sim| carried(sim, carryall, tank)),
        "the Carryall picks the tank up"
    );
    let (cargo, cargo_status) = fx.sim.substrate.entities.get_with_status(tank).unwrap();
    assert!(cargo_status.in_limbo());
    assert!(cargo.is_on_carryall());
    // `AircraftClass::Draw_It` draws it under the Carryall (`0x0041461D`).
    assert_eq!(
        carryall_drawn_cargo(
            &fx.sim.substrate.entities,
            &fx.sim.interner,
            carryall,
            &fx.rules
        ),
        Some(tank)
    );
    assert_eq!(
        carryall_drawn_cargo(
            &fx.sim.substrate.entities,
            &fx.sim.interner,
            tank,
            &fx.rules
        ),
        None
    );

    fx.order(Command::Move {
        entity_id: carryall,
        target_rx: 21,
        target_ry: 15,
    });
    assert!(
        fx.run_until(1500, |sim| !sim.substrate.entities.in_limbo(tank)),
        "the Carryall sets the tank down"
    );
    let cargo = fx.sim.substrate.entities.get(tank).unwrap();
    assert!(!cargo.is_on_carryall());
    assert_eq!(
        carryall_drawn_cargo(
            &fx.sim.substrate.entities,
            &fx.sim.interner,
            carryall,
            &fx.rules
        ),
        None
    );
    assert!(
        cargo.position.rx().abs_diff(21) <= 1 && cargo.position.ry().abs_diff(15) <= 1,
        "set down at the Move's cell: {:?}",
        cargo.position
    );
    assert_eq!(
        fx.sim
            .substrate
            .entities
            .get(carryall)
            .unwrap()
            .passenger_role()
            .passenger_count(),
        0
    );
}

/// Loaded, the Carryall's Unload (the self-click, ClickedAction case 4)
/// waits only for its locomotor to stop (`0x0041549D`), though it rests at
/// its loaded landing base, then sets the tank down (`0x004154E7`).
#[test]
fn a_loaded_carryall_sets_its_cargo_down_on_unload() {
    let mut fx = Fixture::new("", "");
    let carryall = fx.spawn("CARRY", 15, 15);
    let tank = fx.spawn("TANK", 18, 15);
    fx.order(Command::MoveToObject {
        entity_id: carryall,
        target_id: tank,
    });
    assert!(fx.run_until(1500, |sim| carried(sim, carryall, tank)));
    fx.order(Command::UnloadPassengers {
        transport_id: carryall,
    });
    assert!(
        fx.run_until(600, |sim| !sim.substrate.entities.in_limbo(tank)),
        "the Carryall sets the tank down"
    );
    let cargo = fx.sim.substrate.entities.get(tank).unwrap();
    assert!(!cargo.is_on_carryall());
    assert!(
        cargo.position.rx().abs_diff(18) <= 1 && cargo.position.ry().abs_diff(15) <= 1,
        "set down where it was lifted: {:?}",
        cargo.position
    );
}

/// WANT_RIDE, Unit `0x0073745C`: ROGER from a free Unit, NEGATORY once it
/// is tethered (`+0x418`).
#[test]
fn a_tethered_unit_refuses_want_ride() {
    let mut fx = Fixture::new("", "");
    let carryall = fx.spawn("CARRY", 15, 15);
    let tank = fx.spawn("TANK", 18, 15);
    let want_ride = |fx: &mut Fixture| {
        crate::sim::radio::transmit(
            &mut fx.sim,
            carryall,
            tank,
            RadioMessage::WantRide,
            RadioPayload::default(),
            &fx.rules,
            &mut Default::default(),
        )
    };
    assert_eq!(want_ride(&mut fx), RadioResponse::Roger);
    fx.sim
        .substrate
        .entities
        .get_mut(tank)
        .unwrap()
        .seldom
        .tether
        .set_for_test(Some(carryall));
    assert_eq!(want_ride(&mut fx), RadioResponse::Negatory);
}

/// Ares 3.0 CarryallCanLift (1003D9E0): `Carryall.SizeLimit=2` lifts the
/// `Size=2` tank but not the `Size=3` one, and `Carryall.Allowed=no` on a
/// type refuses it; a refusal keeps the base action (hook 0x417D75).
#[test]
fn ares_carryall_keys_gate_the_tote() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let mut fx = Fixture::new("Carryall.SizeLimit=2\n", "Carryall.Allowed=yes\n");
    let carryall = fx.spawn("CARRY", 15, 15);
    let tank = fx.spawn("TANK", 18, 15);
    let big = fx.spawn("BIGTANK", 18, 17);
    assert_eq!(
        carryall_tote_action(
            &fx.sim.substrate.occupancy,
            &fx.sim.substrate.entities,
            &fx.sim.interner,
            &fx.sim.session,
            &fx.sim.house_alliances,
            &fx.sim.houses,
            carryall,
            tank,
            &fx.rules
        ),
        Some(CarryallTote::Tote)
    );
    assert_eq!(
        carryall_tote_action(
            &fx.sim.substrate.occupancy,
            &fx.sim.substrate.entities,
            &fx.sim.interner,
            &fx.sim.session,
            &fx.sim.house_alliances,
            &fx.sim.houses,
            carryall,
            big,
            &fx.rules
        ),
        Some(CarryallTote::Kept)
    );
    let mut fx = Fixture::new("", "Carryall.Allowed=no\n");
    let carryall = fx.spawn("CARRY", 15, 15);
    let tank = fx.spawn("TANK", 18, 15);
    assert_eq!(
        carryall_tote_action(
            &fx.sim.substrate.occupancy,
            &fx.sim.substrate.entities,
            &fx.sim.interner,
            &fx.sim.session,
            &fx.sim.house_alliances,
            &fx.sim.houses,
            carryall,
            tank,
            &fx.rules
        ),
        Some(CarryallTote::Kept)
    );
}

#[test]
fn stock_aircraft_entry_click_checks_dock_list_on_unit_repair_buildings() {
    let rules = crate::rules::ruleset::RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
        "[AircraftTypes]\n0=ORCA\n\
         [BuildingTypes]\n0=HELIPAD\n1=DEPOT\n\
         [ORCA]\nStrength=150\nSpeed=14\nDock=HELIPAD\nLandable=yes\n\
         Locomotor={4A582746-9839-11D1-B709-00A024DDAFD1}\n\
         [HELIPAD]\nStrength=800\nUnitRepair=yes\nHelipad=yes\nNumberOfDocks=1\n\
         [DEPOT]\nStrength=800\nUnitRepair=yes\nNumberOfDocks=1\n",
    ))
    .unwrap();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 60);
    crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let orca = sim.spawn_object("ORCA", "Americans", 12, 10, 0, &rules).unwrap();
    let helipad = sim
        .spawn_object("HELIPAD", "Americans", 16, 10, 0, &rules)
        .unwrap();
    let depot = sim
        .spawn_object("DEPOT", "Americans", 22, 10, 0, &rules)
        .unwrap();
    let control = sim.control_projection();

    assert_eq!(
        sim.entry_click_action_with(
            &control,
            orca,
            helipad,
            crate::sim::world::EntryBaseAction::Select,
            &rules
        ),
        Some(crate::sim::world::EntryClickAction::Enter),
        "stock aircraft targeting a UnitRepair=yes building in its Dock= list gets Enter"
    );
    assert_eq!(
        sim.entry_click_action_with(
            &control,
            orca,
            depot,
            crate::sim::world::EntryBaseAction::Select,
            &rules
        ),
        Some(crate::sim::world::EntryClickAction::NoEnter),
        "stock aircraft targeting a UnitRepair=yes building outside its Dock= list gets NoEnter"
    );
}

#[test]
fn aircraft_unload_passengers_clears_destination_and_target_like_megamission() {
    let mut fx = Fixture::new("", "");
    let carryall = fx.spawn("CARRY", 15, 15);
    let tank = fx.spawn("TANK", 18, 15);
    fx.order(Command::MoveToObject {
        entity_id: carryall,
        target_id: tank,
    });
    assert!(fx.run_until(1500, |sim| carried(sim, carryall, tank)));
    fx.order(Command::Move {
        entity_id: carryall,
        target_rx: 24,
        target_ry: 15,
    });
    assert!(fx.run_until(5, |sim| {
        sim.substrate
            .entities
            .get(carryall)
            .unwrap()
            .navigation
            .nav_com()
            .is_some()
    }));

    fx.order(Command::UnloadPassengers {
        transport_id: carryall,
    });
    assert!(
        fx.sim
            .substrate
            .entities
            .get(carryall)
            .unwrap()
            .navigation
            .nav_com()
            .is_none(),
        "aircraft UnloadPassengers must clear destination via the megamission path"
    );
    assert!(
        fx.run_until(600, |sim| !sim.substrate.entities.in_limbo(tank)),
        "aircraft UnloadPassengers must promote and unload cargo"
    );
}
