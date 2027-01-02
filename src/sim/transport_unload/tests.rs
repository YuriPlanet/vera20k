//! Transport unload handler tests: cadence, LIFO order, the pre-turn, the
//! IFV keep-one rule, the hover water→land pre-move, Move cancellation, the
//! Unload order's stop, the Is_Moving gate and the landed-only aircraft gate.

use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_rules::SpeedCostProfile;
use crate::sim::command::Command;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::ground_pose::foot_set_location_marked;
use crate::sim::passenger::PassengerRole;
use crate::sim::pathfinding::LandType;
use crate::sim::pathfinding::PathGrid;
use crate::sim::world::effective_shared_cell_dummy;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::install_fixture_path_grid;
use crate::sim::world::retain_process_state_for_load;
use crate::sim::world::{ConcealOutcome, Simulation};

const OWNER: &str = "Americans";
const MAP: u16 = 40;

/// `[SHAD]` is an `[AircraftTypes]` entry here so tests reach the aircraft
/// Unload slot; retail lists it under `[VehicleTypes]`, as `[HIND]` is here.
/// `[FV]` carries retail's `WeaponCount=17`: installed Ares SwitchGunner
/// (`10042480`, hook `0x70DC70`) bounds the mode by WeaponCount (Type+0x80C),
/// where the stock body keeps eighteen slots; without it every mode is 0.
fn rules() -> RuleSet {
    rules_with_patch("")
}

fn rules_with_patch(patch: &str) -> RuleSet {
    let mut ini = IniFile::from_str(
        "[InfantryTypes]\n0=E1\n[VehicleTypes]\n0=BFRT\n1=FV\n2=LCRF\n3=BGGY\n4=HIND\n\
         [AircraftTypes]\n0=SHAD\n\
         [BuildingTypes]\n[Countries]\n0=Americans\n\n\
         [General]\nFixtureOnly=1\n\n\
         [Unload]\nRate=.016\n[Move]\nRate=.016\n[Guard]\nRate=.03\n\n\
         [E1]\nStrength=125\nArmor=none\nSpeed=4\nSize=1\nIFVMode=1\n\
         Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\n\
         [BFRT]\nStrength=600\nArmor=heavy\nSpeed=4\nROT=5\nPassengers=5\nSizeLimit=2\n\
         OpenTopped=yes\nLeaveTransportSound=ExitTransport\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\n\
         [FV]\nStrength=200\nArmor=light\nSpeed=4\nROT=5\nPassengers=3\nSizeLimit=1\nTurret=yes\n\
         TurretCount=4\nWeaponCount=17\nGunner=yes\nNormalTurretWeapon=0\nMachineGunTurretWeapon=1\nMachineGunTurretIndex=2\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\n\
         [BGGY]\nStrength=100\nArmor=light\nSpeed=6\nROT=5\nSize=1\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\n\
         [LCRF]\nStrength=300\nArmor=light\nSpeed=6\nROT=5\nPassengers=12\nSizeLimit=12\nSpeedType=Hover\n\
         MovementZone=Amphibious\nLocomotor={4A582742-9839-11d1-B709-00A024DDAFD1}\n\n\
         [SHAD]\nStrength=200\nArmor=light\nSpeed=14\nROT=5\nPassengers=5\nLandable=yes\n\
         SizeLimit=2\nSpeedType=Hover\nMovementZone=Fly\n\
         Locomotor={92612C46-F71F-11d1-AC9F-006008055BB5}\n\n\
         [HIND]\nStrength=200\nArmor=light\nSpeed=14\nROT=5\nPassengers=5\nSizeLimit=2\n\
         SpeedType=Hover\nMovementZone=Fly\n\
         Locomotor={92612C46-F71F-11d1-AC9F-006008055BB5}\n",
    );
    ini.merge(&IniFile::from_str(patch));
    RuleSet::from_ini(&ini).expect("transport unload test rules parse")
}

/// Stock-shaped `[Clear]` speed row: passable for every land mover, not for
/// pure Float movers.
fn clear_costs() -> SpeedCostProfile {
    SpeedCostProfile {
        foot: Some(crate::util::native_x87::NativeF32Bits::ONE),
        track: Some(crate::util::native_x87::NativeF32Bits::ONE),
        wheel: Some(crate::util::native_x87::NativeF32Bits::ONE),

        float: Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
        amphibious: Some(crate::util::native_x87::NativeF32Bits::ONE),
        float_beach: Some(crate::util::native_x87::NativeF32Bits::ONE),
        hover: Some(crate::util::native_x87::NativeF32Bits::ONE),
        winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
    }
}

fn clear_cell(rx: u16, ry: u16) -> ResolvedTerrainCell {
    ResolvedTerrainCell {
        speed_costs: clear_costs(),
        base_speed_costs: clear_costs(),
        allows_tiberium: true,
        ..crate::map::resolved_terrain::test_loader_clear_cell(rx, ry)
    }
}

fn water_cell(rx: u16, ry: u16) -> ResolvedTerrainCell {
    let mut cell = clear_cell(rx, ry);
    let water = LandType::Water.as_index();
    cell.land_type = water;
    cell.base_land_type = water;
    let costs = SpeedCostProfile {
        foot: Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
        track: Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
        wheel: Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
        float: Some(crate::util::native_x87::NativeF32Bits::ONE),
        amphibious: Some(crate::util::native_x87::NativeF32Bits::ONE),
        float_beach: Some(crate::util::native_x87::NativeF32Bits::ONE),
        hover: Some(crate::util::native_x87::NativeF32Bits::ONE),
        winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
    };
    cell.speed_costs = costs;
    cell.base_speed_costs = costs;
    cell
}

fn flat_terrain(water: impl Fn(u16, u16) -> bool) -> ResolvedTerrainGrid {
    crate::map::resolved_terrain::test_grid(MAP, MAP, |rx, ry| {
        if water(rx, ry) {
            water_cell(rx, ry)
        } else {
            clear_cell(rx, ry)
        }
    })
}

struct Fixture {
    sim: Simulation,
    rules: RuleSet,
    grid: PathGrid,
}

impl Fixture {
    fn new(water: impl Fn(u16, u16) -> bool) -> Self {
        let rules = rules();
        let mut sim = Simulation::new();
        let span = i32::from(MAP);
        sim.set_playfield_bounds_for_test(Some(crate::map::playfield::PlayfieldBounds {
            base: 0,
            off_fc: -span,
            off_100: -span,
            off_104: span * 2,
            off_108: span * 2,
        }));
        sim.install_resolved_terrain_for_new_map(flat_terrain(water));
        let grid = PathGrid::test_all_passable(MAP, MAP);
        install_fixture_path_grid(&mut sim.map.path_grid, Some(&grid));
        // Hover's Find_Path and its zone precheck read the zone topology and
        // the Map Size.
        sim.set_playfield_size_height_for_test(Some(i32::from(MAP)));
        let terrain = sim.map.resolved_terrain.as_ref().expect("fixture terrain");
        sim.map.zone_grid = Some(
            crate::sim::pathfinding::test_support::ZoneGrid::build_with_terrain(
                &grid,
                terrain,
                &[],
                MAP,
                MAP,
            )
            .into(),
        );
        Self { sim, rules, grid }
    }

    fn spawn(&mut self, type_id: &str, rx: u16, ry: u16, facing: u8) -> u64 {
        self.sim
            .spawn_object(type_id, OWNER, rx, ry, facing, &self.rules)
            .unwrap_or_else(|| panic!("spawn {type_id}"))
    }

    /// Board `count` conscripts in spawn order (native `AddPassenger` prepends,
    /// so the last of these sits at the cargo head).
    fn board(&mut self, transport: u64, count: usize) -> Vec<u64> {
        let (trx, try_, open_topped) = {
            let t = self
                .sim
                .substrate
                .entities
                .get(transport)
                .expect("transport");
            let open_topped = self
                .sim
                .interner
                .object_type(t.type_ref(), &self.rules)
                .is_some_and(|object| object.open_topped);
            (t.position.rx(), t.position.ry(), open_topped)
        };
        let mut ids = Vec::new();
        for i in 0..count {
            let cell = (trx + 2 + i as u16, try_ + 2);
            let water = self
                .sim
                .map
                .resolved_terrain
                .as_ref()
                .unwrap()
                .cell(cell.0, cell.1)
                .unwrap()
                .land_type
                == LandType::Water.as_index();
            let pax = if water {
                // Supply already-limbo cargo for the landing-craft prestate.
                // Ordinary Foot Unlimbo correctly refuses this water row;
                // the measured unload starts with passengers already inside.
                self.sim
                    .spawn_object_limbo_at_height("E1", OWNER, cell.0, cell.1, 0, 0, &self.rules)
                    .unwrap()
            } else {
                let pax = self.spawn("E1", cell.0, cell.1, 0);
                assert_eq!(
                    self.sim.techno_limbo_with_rules(pax, &self.rules),
                    ConcealOutcome::Concealed
                );
                pax
            };
            let cargo = self
                .sim
                .substrate
                .entities
                .get_mut(transport)
                .and_then(|t| t.passenger_role_mut_for_test().cargo_mut())
                .expect("transport cargo");
            assert!(cargo.can_accept(1.0), "cargo accepts passenger {i}");
            cargo.board_forced_chain(&[(pax, 1.0)]);
            self.sim
                .substrate
                .entities
                .get_mut(pax)
                .expect("passenger")
                .set_passenger_role_for_test(PassengerRole::boarded_for_test(
                    transport,
                    open_topped,
                ));
            ids.push(pax);
        }
        ids
    }

    fn apply(&mut self, cmd: Command) -> bool {
        self.sim.apply_command(OWNER, &cmd, Some(&self.rules))
    }

    fn tick(&mut self) {
        let _ = self
            .sim
            .advance_tick(&[], Some(&self.rules), Some(&self.grid), None, 66);
    }

    fn frame(&self) -> u32 {
        self.sim.session.binary_frame()
    }

    fn revealed(&self, id: u64) -> bool {
        self.sim
            .substrate
            .entities
            .status(id)
            .is_some_and(|status| !status.in_limbo())
    }

    fn cargo_ids(&self, transport: u64) -> Vec<u64> {
        self.sim
            .substrate
            .entities
            .get(transport)
            .and_then(|t| t.passenger_role().cargo())
            .map(|c| c.passengers().to_vec())
            .unwrap_or_default()
    }

    fn mission(&self, id: u64) -> MissionId {
        self.sim
            .substrate
            .entities
            .mission(id)
            .expect("entity")
            .current()
    }

    fn cell(&self, id: u64) -> (u16, u16) {
        let e = self.sim.substrate.entities.get(id).expect("entity");
        (e.position.rx(), e.position.ry())
    }

    fn run_until_revealed_with_missions(
        &mut self,
        ids: &[u64],
        max_ticks: usize,
    ) -> Vec<(u64, u32, MissionId)> {
        let mut order = Vec::new();
        for _ in 0..max_ticks {
            self.tick();
            for &id in ids {
                if self.revealed(id) && !order.iter().any(|(seen, _, _)| *seen == id) {
                    let mission = self
                        .sim
                        .substrate
                        .entities
                        .mission(id)
                        .expect("passenger")
                        .effective();
                    order.push((id, self.frame(), mission));
                }
            }
            if order.len() == ids.len() {
                break;
            }
        }
        order
    }
}

/// Techno6F6ED2 and Foot4D72F4 are required inside the admitted Unlimbo,
/// before the ejected passenger receives its Move. Native reader712452
/// and nine-slot4FA2E0 arithmetic are saved in astar_threat_inputs.json;
/// astar_mtnk_inputs.json executes the original Foot coefficient-copy body.
/// This checks the real boarding/Limbo/departure consumers at one frame,
/// without claiming native equivalence of the whole transport mission.
/// Stock only: Ares 3.0 ThreatPosedEstimates_GetIndex `1005D4A0` (hook
/// `0x0056BC54`) moves the nine slots this publication writes.
#[test]
fn vehicle_unload_republishes_threat_and_foot_coefficient_before_movement() {
    use crate::sim::house_state::HouseState;
    use crate::util::native_x87::NativeF64Bits;

    let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/astar_threat_inputs.json",
    ))
    .unwrap();
    let reader = native["type_readers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["value"] == "0.5")
        .unwrap();
    let native_coefficient = u64::from_str_radix(reader["after"].as_str().unwrap(), 16)
        .unwrap()
        .swap_bytes();
    let adjustment = native["spatial"]["adjustments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["amount"] == 7 && row["initial"] == 0)
        .unwrap();
    let native_slots: Vec<i32> = adjustment["after"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| i32::try_from(value.as_i64().unwrap()).unwrap())
        .collect();

    let mut fx = Fixture::new(|_, _| false);
    fx.rules = rules_with_patch("[E1]\nThreatPosed=7\nThreatAvoidanceCoefficient=0.5\n");
    assert_eq!(
        fx.rules
            .object("E1")
            .unwrap()
            .threat_avoidance_coefficient
            .bits(),
        native_coefficient,
        "production type reader agrees with original712452"
    );
    let owners: Vec<_> = [OWNER, "Russians"]
        .into_iter()
        .map(|name| {
            let owner = fx.sim.interner.intern(name);
            fx.sim
                .houses
                .register(HouseState::new(owner, 0, None, true, 0, 10));
            owner
        })
        .collect();
    let opposing_house = owners[1];
    fx.sim.houses.reorder_for_test(&owners);
    fx.sim
        .session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));

    // Already facing the exit scorer's selected hull direction: the actual
    // state0 -> state1 -> state3 producer can run without advancing any AI.
    let transport = fx.spawn("BFRT", 20, 20, 0x20);
    let passenger = fx.spawn("E1", 20, 19, 0);
    assert_eq!(
        fx.sim.substrate.entities.cached_spatial_threat(passenger),
        Some(7)
    );
    // This component comparison supplies physical arrival after the native
    // Enter order. Mobile infantry attaches at PerCellProcess519630.
    let arrival = crate::sim::movement::ground_pose::position_world_coord(
        &fx.sim.substrate.entities.get(transport).unwrap().position,
    );
    foot_set_location_marked(
        fx.sim.playfield_bounds(),
        fx.sim.object_placement_scope_depth(),
        &mut fx.sim.substrate,
        &fx.sim.interner,
        &fx.sim.session,
        &fx.sim.fog,
        &mut fx.sim.lifecycle_test_events,
        &mut fx.sim.houses,
        &mut fx.sim.map.zone_grid,
        &mut fx.sim.map.path_grid,
        &fx.sim.map.structure_navigation_cells,
        &mut fx.sim.map.resolved_terrain,
        &mut fx.sim.map.overlay_grid,
        &mut fx.sim.power_states,
        &fx.sim.trigger_runtime,
        passenger,
        arrival,
        &fx.rules,
        None,
    );
    let (entity, mission) = fx
        .sim
        .substrate
        .entities
        .get_mut_with_mission(passenger)
        .unwrap();
    entity
        .navigation
        .set_nav_com_for_test(Some(crate::sim::components::NavTargetRef::object(
            transport,
        )));
    mission.set_current_for_test(MissionId::from_known(MissionType::Enter), 0);
    fx.sim
        .per_cell_process(
            passenger,
            crate::sim::movement::PerCellReason::Arrival,
            &fx.rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    assert_eq!(fx.cargo_ids(transport), vec![passenger]);
    assert!(!fx.revealed(passenger));
    assert_eq!(
        fx.sim.substrate.entities.cached_spatial_threat(passenger),
        Some(0),
        "real transport entry removes the passenger's retained threat"
    );
    assert!(
        fx.sim
            .houses
            .get(&opposing_house)
            .unwrap()
            .spatial_threat_values()
            .iter()
            .all(|value| *value == 0)
    );
    // A retained Foot value may differ from its type; only admitted Unlimbo
    // owns refreshing it. No movement/coarse threat updater runs below.
    fx.sim
        .substrate
        .entities
        .get_mut(passenger)
        .unwrap()
        .navigation
        .retain_threat_avoidance_after_unlimbo(NativeF64Bits::ONE);
    assert!(fx.apply(Command::UnloadPassengers {
        transport_id: transport
    }));
    let frame = fx.frame();
    for _ in 0..3 {
        super::unit_mission_unload(
            &mut fx.sim,
            &fx.rules,
            transport,
            &mut crate::sim::world::FrameEffects::default(),
        );
    }
    assert_eq!(fx.frame(), frame);
    assert!(
        fx.revealed(passenger),
        "real Unload admitted the cargo head"
    );
    assert!(fx.cargo_ids(transport).is_empty());

    let passenger = fx.sim.substrate.entities.get(passenger).unwrap();
    let cell = (
        passenger.position.rx() as i16,
        passenger.position.ry() as i16,
    );
    let center = crate::sim::house_threat::HouseSpatialThreat::index(cell);
    let actual_slots: Vec<_> = adjustment["offsets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|offset| {
            fx.sim
                .houses
                .get(&opposing_house)
                .unwrap()
                .spatial_threat_at_padded_index(
                    center + i32::try_from(offset.as_i64().unwrap()).unwrap(),
                )
                .unwrap()
        })
        .collect();
    assert_eq!(
        (
            passenger.navigation.path_threat_coefficient().bits(),
            fx.sim
                .substrate
                .entities
                .cached_spatial_threat(passenger.stable_id()),
            actual_slots
        ),
        (native_coefficient, Some(7), native_slots),
        "admitted departure must publish Foot+530, cached threat and all nine House slots before movement"
    );
}

/// The water-to-land pre-move pushes no height gate (`0x0073D782`): a bank
/// two levels above the water still answers Find_Nearby_Passable_Cell, so the
/// landing craft is sent to it instead of waiting on the water.
#[test]
fn hover_transport_on_water_is_sent_to_a_raised_bank() {
    let mut fx = Fixture::new(|rx, _| rx < 25);
    let terrain = fx.sim.map.resolved_terrain.as_mut().unwrap();
    for y in 0..MAP {
        for x in 25..MAP {
            terrain.cell_mut_for_test(x, y).unwrap().level = 2;
        }
    }
    let lcrf = fx.spawn("LCRF", 20, 20, 0x40);
    fx.board(lcrf, 2);
    assert!(fx.apply(Command::UnloadPassengers { transport_id: lcrf }));

    let mut sent = None;
    for _ in 0..10 {
        fx.tick();
        sent = fx
            .sim
            .substrate
            .entities
            .get(lcrf)
            .unwrap()
            .navigation
            .nav_com();
        if sent.is_some() {
            break;
        }
    }
    assert!(
        matches!(sent, Some(crate::sim::components::NavTargetRef::Cell { rx, .. }) if rx >= 25),
        "sent to the raised bank: {sent:?}"
    );
}

/// Original73D7B5 ->741970 ->514D90 controls: failed FNPC still passes
/// Map(0,0), and the Unload setter's west-cell lookup may restamp that same
/// Dummy before Foot reads its +4C. These states start stopped with no path.
#[test]
fn hover_unload_failed_shore_search_assigns_the_retained_fallback_cell() {
    use crate::sim::components::{DriveCoord, NavTargetRef};
    use crate::sim::world::FrameEffects;

    let native = crate::test_fixture::json("tools/spatial_oracle/unit_unload_shore.json");
    let coord = |value: &serde_json::Value| DriveCoord {
        x: value[0].as_i64().unwrap() as i32,
        y: value[1].as_i64().unwrap() as i32,
        z: value[2].as_i64().unwrap() as i32,
    };
    for row in native.as_array().unwrap() {
        let input = &row["input"];
        let expected = &row["output"];
        let missing_zero = input["missing_zero"].as_bool().unwrap();
        let missing_west = input["missing_west"].as_bool().unwrap();
        let mut fx = Fixture::new(|_, _| true);
        let lcrf = fx.spawn("LCRF", 10, 10, 0x40);
        let passengers = fx.board(lcrf, 2);
        let allocated: Vec<_> = (0..MAP)
            .flat_map(|y| (0..MAP).map(move |x| (x, y)))
            .filter(|&cell| !(missing_zero && cell == (0, 0) || missing_west && cell == (9, 10)))
            .collect();
        fx.sim
            .map
            .resolved_terrain
            .as_mut()
            .unwrap()
            .test_set_native_allocated_cells(&allocated);
        let frame = fx.frame();
        let (entity, mission) = fx
            .sim
            .substrate
            .entities
            .get_mut_with_mission(lcrf)
            .unwrap();
        mission.set_current_for_test(MissionId::from_known(MissionType::Unload), frame);
        entity
            .position
            .set_exact_z_leptons_for_test(Some(input["height"].as_i64().unwrap() as i32));
        let rng = serde_json::to_value(&fx.sim.scenario_rng).unwrap();
        assert_eq!(
            super::unit_mission_unload(&mut fx.sim, &fx.rules, lcrf, &mut FrameEffects::default()),
            expected["delay"].as_i64().unwrap() as i32
        );
        let entity = fx.sim.substrate.entities.get(lcrf).unwrap();
        assert_eq!(entity.navigation.nav_com(), Some(NavTargetRef::cell(0, 0)));
        let hover = entity.locomotor.as_ref().unwrap().hover_runtime().unwrap();
        assert_eq!(
            serde_json::to_value(hover).unwrap()["destination"],
            serde_json::to_value(coord(&expected["destination"])).unwrap()
        );
        assert_eq!(hover.head(), None);
        assert!(
            entity
                .navigation
                .path_replay()
                .remaining_directions()
                .is_empty()
        );
        assert_eq!(
            entity
                .navigation
                .path_runtime()
                .movement_timer()
                .start_frame(),
            frame as i32
        );
        assert_eq!(
            entity.navigation.path_runtime().movement_timer().duration(),
            expected["movement_timer"][1].as_i64().unwrap() as i32
        );
        assert_eq!(
            fx.sim
                .substrate
                .entities
                .mission(lcrf)
                .unwrap()
                .handler_state(),
            expected["handler_state"].as_u64().unwrap() as u32
        );
        assert_eq!(
            fx.cargo_ids(lcrf),
            passengers.iter().copied().rev().collect::<Vec<_>>()
        );
        assert!(passengers.iter().all(|&id| !fx.revealed(id)));
        assert_eq!(serde_json::to_value(&fx.sim.scenario_rng).unwrap(), rng);

        // Later missing lookups change only a retained Dummy's virtual coord;
        // the already-copied Hover destination stays where MoveTo put it.
        let terrain = fx.sim.map.resolved_terrain.as_ref().unwrap();
        terrain.native_cell_identity((40, 41));
        assert_eq!(
            crate::sim::movement::nav_target_coordinate(
                NavTargetRef::cell(0, 0),
                Some(lcrf),
                &fx.sim.substrate.entities,
                &fx.sim.substrate.voxel_anims,
                &fx.sim.terrain_objects,
                Some(terrain),
                Some((&fx.rules, &fx.sim.interner)),
            )
            .unwrap(),
            coord(&expected["later_coordinate"])
        );
        assert_eq!(
            serde_json::to_value(
                fx.sim
                    .substrate
                    .entities
                    .get(lcrf)
                    .unwrap()
                    .locomotor
                    .as_ref()
                    .unwrap()
                    .hover_runtime()
                    .unwrap()
            )
            .unwrap()["destination"],
            serde_json::to_value(coord(&expected["destination_after_later_lookup"])).unwrap()
        );
    }
}

#[test]
fn retail_hover_transport_fallback_assignment_survives_save_and_continues() {
    use crate::sim::components::NavTargetRef;
    use crate::sim::world::FrameEffects;

    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    for kind in ["LCRF", "SAPC", "YHVR"] {
        let mut fx = Fixture::new(|_, _| true);
        fx.rules = retail.rules.clone();
        let carrier = fx.spawn(kind, 20, 20, 0);
        let passengers = fx.board(carrier, 2);
        let allocated: Vec<_> = (0..MAP)
            .flat_map(|y| (0..MAP).map(move |x| (x, y)))
            .filter(|&cell| cell != (0, 0))
            .collect();
        fx.sim
            .map
            .resolved_terrain
            .as_mut()
            .unwrap()
            .test_set_native_allocated_cells(&allocated);
        assert!(fx.apply(Command::UnloadPassengers {
            transport_id: carrier
        }));
        // Observe an ordinary Unload frame first. Hover's same-frame path
        // precheck rejects destination cell(0,0), clearing this assignment.
        for _ in 0..120 {
            let result = fx
                .sim
                .advance_tick(&[], Some(&fx.rules), Some(&fx.grid), None, 66);
            assert!(result.frame_committed, "{kind}: {result:?}");
            if fx
                .sim
                .substrate
                .entities
                .mission(carrier)
                .unwrap()
                .current()
                == MissionId::from_known(MissionType::Unload)
            {
                break;
            }
        }
        let entity = fx.sim.substrate.entities.get(carrier).unwrap();
        let carrier_mission = fx.sim.substrate.entities.mission(carrier).unwrap();
        assert_eq!(
            carrier_mission.current(),
            MissionId::from_known(MissionType::Unload)
        );
        assert_eq!(entity.navigation.nav_com(), None, "{kind}: completed frame");
        assert_eq!(carrier_mission.handler_state(), super::STATE_PICK_EXIT);
        assert!(passengers.iter().all(|&id| !fx.revealed(id)));
        // Supply the next handler dispatch boundary explicitly to save the
        // nonnull handoff BEFORE Hover Process consumes it. This is not an
        // assertion that the target survives a completed ordinary frame.
        assert_eq!(
            super::unit_mission_unload(
                &mut fx.sim,
                &fx.rules,
                carrier,
                &mut FrameEffects::default(),
            ),
            10
        );
        assert_eq!(
            fx.sim
                .substrate
                .entities
                .get(carrier)
                .unwrap()
                .navigation
                .nav_com(),
            Some(NavTargetRef::cell(0, 0)),
            "{kind}: handler handoff"
        );
        let bytes = crate::sim::snapshot::GameSnapshot::save_validated(&fx.sim, 17, 23, "shore", 0);
        let mut restored = crate::sim::snapshot::GameSnapshot::load_validated(&bytes, 17, 23, "")
            .unwrap()
            .sim;
        retain_process_state_for_load(
            &mut restored.substrate.raw_cell_occupation,
            &mut restored.session,
            &mut restored.main_rng,
            &mut restored.mapgen_rng,
            &mut restored.map.resolved_terrain,
            &mut restored.map.shared_cell_dummy,
            crate::sim::world::SnapshotProcessState::Live(&fx.sim),
        );
        restored.map.resolved_terrain = fx.sim.map.resolved_terrain.clone();
        restored.restore_after_snapshot_load().unwrap();
        restored.rebuild_caches_after_load(
            fx.sim.map.resolved_terrain.as_ref().unwrap().clone(),
            fx.sim.terrain_speed_config().clone(),
            &fx.rules,
        );
        assert!(restored.rebuild_dynamic_navigation(&fx.rules));
        // Two continuation controls need independent mutable Dummy cells;
        // cloning terrain and retaining Live process state alone aliases it.
        let control_dummy = effective_shared_cell_dummy(
            fx.sim.map.resolved_terrain.as_ref(),
            &fx.sim.map.shared_cell_dummy,
        );
        restored.bind_shared_cell_dummy(control_dummy.fork_query_identity());
        assert!(
            !effective_shared_cell_dummy(
                restored.map.resolved_terrain.as_ref(),
                &restored.map.shared_cell_dummy
            )
            .same_identity(&control_dummy)
        );
        fx.sim.scenario_rng = crate::sim::rng::SimRng::new(0);
        // Player load clears planning tokens (6370B0 / 70BF79).
        fx.sim.reset_planning_after_player_load();
        for id in fx.sim.substrate.entities.keys_sorted() {
            fx.sim.substrate.restore_move_sound_state_after_load(id);
        }
        assert_eq!(
            restored.state_hash(),
            fx.sim.state_hash(),
            "{kind}: restored assignment"
        );
        for sim in [&mut fx.sim, &mut restored] {
            sim.map
                .resolved_terrain
                .as_ref()
                .unwrap()
                .native_cell_identity((40, 41));
            assert_eq!(
                crate::sim::movement::nav_target_coordinate(
                    NavTargetRef::cell(0, 0),
                    Some(carrier),
                    &sim.substrate.entities,
                    &sim.substrate.voxel_anims,
                    &sim.terrain_objects,
                    sim.map.resolved_terrain.as_ref(),
                    Some((&fx.rules, &sim.interner))
                )
                .unwrap()
                .x,
                40 * 256 + 128
            );
            // The current handler waits on the existing Hover destination;
            // it does not search again or drop cargo into the water.
            assert_eq!(
                super::unit_mission_unload(sim, &fx.rules, carrier, &mut FrameEffects::default()),
                10
            );
        }
        for _ in 0..8 {
            for sim in [&mut fx.sim, &mut restored] {
                let result = sim.advance_tick(&[], Some(&fx.rules), Some(&fx.grid), None, 66);
                assert!(result.frame_committed, "{kind}: {result:?}");
            }
            assert_eq!(
                restored.state_hash(),
                fx.sim.state_hash(),
                "{kind}: continued fallback"
            );
        }
        assert!(passengers.iter().all(|&id| !fx.revealed(id)));
        assert_eq!(
            fx.sim
                .substrate
                .entities
                .get(carrier)
                .unwrap()
                .navigation
                .nav_com(),
            None,
            "{kind}: Hover rejected cell(0,0) on continuation"
        );
    }
}

/// Aircraft Mission_Unload (`0x004151E0`, KickOutUnit `0x00415B10`) never
/// clears Transporter (`+0x11C`): a soldier who boarded through the
/// transport arm (`0x0051A463`) keeps it after a landed aircraft sets him
/// down, so trigger action 128 (`0x0050D6D0`) still skips him, until the
/// aircraft's removal clears it (PointerExpired `0x007078D5`). Dormant in
/// retail: no `[AircraftTypes]` entry has `Passengers=` (the fixture's SHAD
/// is retail's jumpjet `[VehicleTypes]` entry, whose Unit Mission_Unload
/// clears the field at `0x0073DBD1`). Ares 3.0 clears it as the soldier
/// leaves (AircraftClass_Mi_Unload_Blocked 10048B30, hook 0x415544).
#[test]
fn aircraft_unload_keeps_the_transporter_until_the_aircraft_goes() {
    use crate::sim::passenger::{BoardingArm, board_passenger};
    use crate::sim::world::{FrameEffects, UninitContext};
    let mut fx = Fixture::new(|_, _| false);
    let shad = fx.spawn("SHAD", 20, 20, 0);
    let soldier = fx.spawn("E1", 22, 22, 0);
    assert!(board_passenger(
        &mut fx.sim,
        &fx.rules,
        soldier,
        shad,
        BoardingArm::InfantryTransport,
        None,
        &mut FrameEffects::default(),
    ));
    let transporter = |fx: &Fixture| {
        let soldier = fx.sim.substrate.entities.get(soldier).unwrap();
        soldier.passenger_role().transporter()
    };
    assert_eq!(transporter(&fx), Some(shad), "boarding sets it");
    Simulation::set_object_height_unmarked(
        &mut fx.sim.substrate,
        &fx.sim.map.resolved_terrain,
        shad,
        0,
    );
    assert!(fx.apply(Command::UnloadPassengers { transport_id: shad }));
    for _ in 0..60 {
        if fx.revealed(soldier) {
            break;
        }
        fx.tick();
    }
    assert!(fx.revealed(soldier), "the soldier left the aircraft");
    if fx.rules.ares_form() {
        assert_eq!(transporter(&fx), None, "Ares clears it on the way out");
        return;
    }
    assert_eq!(transporter(&fx), Some(shad), "the aircraft unload keeps it");
    // UnInit's Limbo announcement finds the aircraft still alive; its class
    // destructor (`0x00414125`) announces the removal on the next tick.
    fx.sim
        .uninit_with_context(shad, UninitContext::new(&fx.rules));
    assert_eq!(transporter(&fx), Some(shad), "a live hull's Limbo keeps it");
    fx.tick();
    assert_eq!(transporter(&fx), None, "the aircraft's removal clears it");
}

/// The vehicle passenger's Find_Nearby_Passable_Cell (`0x0073DA96..0x0073DADD`)
/// runs the playfield anchor gate with no height gate. The passenger never
/// entered the playfield (`+0x3D5` clear, as a reinforcement's cargo), so its
/// `Can_Enter_Cell` does not refuse cells outside it (`0x0073F34C`), and the
/// strict pass takes octant 5, exit (19, 21), which lies outside this playfield
/// diamond (`y - x < 2`). Ring 0 fails and ring 1 answers. Its only in-diamond
/// cells besides the transport's own are (19, 20) and (20, 21), raised two
/// levels.
#[test]
fn vehicle_passenger_off_the_playfield_exit_lands_on_raised_in_playfield_ground() {
    let mut fx = Fixture::new(|_, _| false);
    fx.sim
        .set_playfield_bounds_for_test(Some(crate::map::playfield::PlayfieldBounds {
            base: 0,
            off_fc: -1,
            off_100: -100,
            off_104: 100,
            off_108: 200,
        }));
    let terrain = fx.sim.map.resolved_terrain.as_mut().unwrap();
    for (x, y) in [(19, 20), (20, 21)] {
        terrain.cell_mut_for_test(x, y).unwrap().level = 2;
    }
    let bfrt = fx.spawn("BFRT", 20, 20, 0);
    let bggy = fx.spawn("BGGY", 24, 24, 0);
    assert_eq!(
        fx.sim.techno_limbo_with_rules(bggy, &fx.rules),
        ConcealOutcome::Concealed
    );
    let cargo = fx
        .sim
        .substrate
        .entities
        .get_mut(bfrt)
        .and_then(|t| t.passenger_role_mut_for_test().cargo_mut())
        .expect("transport cargo");
    assert!(cargo.can_accept(1.0), "cargo accepts the vehicle");
    cargo.board_forced_chain(&[(bggy, 1.0)]);
    fx.sim
        .substrate
        .entities
        .get_mut(bggy)
        .expect("passenger")
        .set_passenger_role_for_test(PassengerRole::inside_for_test(bfrt, true));
    fx.sim
        .substrate
        .entities
        .status_mut_for_test(bggy)
        .expect("passenger")
        .set_in_playfield_for_test(false);
    assert!(fx.apply(Command::UnloadPassengers { transport_id: bfrt }));

    let order = fx.run_until_revealed_with_missions(&[bggy], 200);
    assert_eq!(order.len(), 1, "the vehicle left: {order:?}");
    let cell = fx.cell(bggy);
    assert!(
        [(19, 20), (20, 21)].contains(&cell),
        "placed on raised in-playfield ground, not the exit: {cell:?}"
    );
}

/// Original 73D630/736990 controls: state 1 reads Unit+6AF, independently
/// of whether the body FacingClass is still rotating. The latch here is the
/// supplied result of that separate Facing_Update owner.
#[test]
fn turning_unload_uses_the_turret_latch_and_native_cadence() {
    use crate::sim::movement::FacingClass;
    let native = crate::test_fixture::json("tools/spatial_oracle/transport_unload_gate.json");
    for row in native.as_array().unwrap() {
        let turret_latch = row["latch"].as_bool().unwrap();
        let hull_turning = row["hull_rotating"].as_bool().unwrap();
        let kind = if row["turret"].as_bool().unwrap() {
            "FV"
        } else {
            "BFRT"
        };
        let state = row["state"].as_u64().unwrap() as u32;
        let mut fx = Fixture::new(|_, _| false);
        let carrier = fx.spawn(kind, 20, 20, 0);
        fx.board(carrier, 2);
        fx.sim.session.set_binary_frame_for_test(100);
        fx.sim
            .substrate
            .mission_assign_exact(carrier, MissionId::from_known(MissionType::Unload), 100)
            .unwrap();
        let (_, mut hot) = fx
            .sim
            .substrate
            .entities
            .hot_slot_mut_for_test(carrier)
            .unwrap();
        *hot.body_facing_mut() = FacingClass::new(0, 5);
        if hull_turning {
            hot.body_facing_mut().set(0x2000, 100);
        }
        hot.mission_mut().set_handler_state(super::STATE_TURNING);
        fx.sim
            .substrate
            .entities
            .turret_rotation_latch_mut_for_test(carrier)
            .unwrap()
            .set_for_test(turret_latch);
        fx.sim.session.set_binary_frame_for_test(101);
        assert_eq!(
            fx.sim
                .substrate
                .entities
                .body_facing(carrier)
                .unwrap()
                .is_rotating(101),
            hull_turning
        );
        fx.sim.scenario_rng = crate::sim::rng::SimRng::from_native_state_hex_for_test(
            row["rng_before"].as_str().unwrap(),
        );
        let delay = super::unit_mission_unload(
            &mut fx.sim,
            &fx.rules,
            carrier,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(
            fx.sim
                .substrate
                .entities
                .mission(carrier)
                .unwrap()
                .handler_state(),
            state,
            "{kind}: hull_turning={hull_turning}, turret_latch={turret_latch}"
        );
        assert_eq!(delay, row["delay"].as_i64().unwrap() as i32);
        assert_eq!(
            fx.sim.scenario_rng.native_state_hex(),
            row["rng_after"].as_str().unwrap(),
            "one epilogue draw only while waiting on the turret"
        );
    }
}

/// Stock BFRT/E1 rules and ART, through the player command and ordinary
/// object turns. A turretless carrier must eject before its hull settles.
#[test]
fn retail_bfrt_ejects_while_turning_and_resumes_after_save() {
    let native = crate::test_fixture::json("tools/spatial_oracle/transport_unload_retail.json");
    let native = &native["bfrt_turn"];
    let ejection = native["calls"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row.get("ejection_heading").is_some())
        .unwrap();
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let mut fx = Fixture::new(|_, _| false);
    fx.rules = retail.rules;
    fx.sim.session.set_binary_frame_for_test(100);
    fx.sim.scenario_rng = crate::sim::rng::SimRng::new(1);
    let carrier = fx.spawn("BFRT", 20, 20, 0);
    let passengers = fx.board(carrier, 5);
    assert!(
        fx.sim
            .substrate
            .entities
            .get(carrier)
            .unwrap()
            .barrel_facing
            .is_none()
    );
    assert!(fx.apply(Command::UnloadPassengers {
        transport_id: carrier
    }));

    for _ in 0..10 {
        fx.tick();
        if fx
            .sim
            .substrate
            .entities
            .mission(carrier)
            .unwrap()
            .handler_state()
            == super::STATE_TURNING
        {
            break;
        }
    }
    assert_eq!(
        fx.sim
            .substrate
            .entities
            .mission(carrier)
            .unwrap()
            .handler_state(),
        super::STATE_TURNING
    );
    assert!(
        fx.sim
            .substrate
            .entities
            .body_facing(carrier)
            .unwrap()
            .is_rotating(fx.frame())
    );
    let bytes = crate::sim::snapshot::GameSnapshot::save_validated(&fx.sim, 17, 23, "unload", 0);
    let mut restored = crate::sim::snapshot::GameSnapshot::load_validated(&bytes, 17, 23, "")
        .unwrap()
        .sim;
    retain_process_state_for_load(
        &mut restored.substrate.raw_cell_occupation,
        &mut restored.session,
        &mut restored.main_rng,
        &mut restored.mapgen_rng,
        &mut restored.map.resolved_terrain,
        &mut restored.map.shared_cell_dummy,
        crate::sim::world::SnapshotProcessState::Live(&fx.sim),
    );
    restored.map.resolved_terrain = fx.sim.map.resolved_terrain.clone();
    restored.restore_after_snapshot_load().unwrap();
    restored.rebuild_caches_after_load(
        fx.sim.map.resolved_terrain.as_ref().unwrap().clone(),
        fx.sim.terrain_speed_config().clone(),
        &fx.rules,
    );
    assert!(restored.rebuild_dynamic_navigation(&fx.rules));
    // Native ScenarioLoad resets the Scenario RNG to Seed(0), and player load
    // clears planning tokens (6370B0 / 70BF79). Apply that same load prior to
    // the uninterrupted control before comparing futures.
    fx.sim.scenario_rng = crate::sim::rng::SimRng::new(0);
    fx.sim.reset_planning_after_player_load();
    // Foot Load also clears the move-sound countdown, including idle Feet.
    for id in fx.sim.substrate.entities.keys_sorted() {
        fx.sim.substrate.restore_move_sound_state_after_load(id);
    }
    assert_eq!(
        restored.state_hash(),
        fx.sim.state_hash(),
        "restored {:?}; uninterrupted {:?}",
        restored.hash_owner_diagnostics_for_test(),
        fx.sim.hash_owner_diagnostics_for_test()
    );

    let mut order = Vec::new();
    for _ in 0..160 {
        fx.tick();
        restored.advance_tick(&[], Some(&fx.rules), Some(&fx.grid), None, 66);
        assert_eq!(
            restored.state_hash(),
            fx.sim.state_hash(),
            "frame {}",
            fx.frame()
        );
        for &passenger in &passengers {
            if fx.revealed(passenger) && !order.iter().any(|&(id, _)| id == passenger) {
                if order.is_empty() {
                    let entity = fx.sim.substrate.entities.get(carrier).unwrap();
                    assert!(
                        fx.sim
                            .substrate
                            .entities
                            .body_facing(carrier)
                            .unwrap()
                            .is_rotating(fx.frame()),
                        "turretless BFRT must eject at its mid-turn heading (frame {})",
                        fx.frame()
                    );
                    assert!(
                        !fx.sim
                            .substrate
                            .entities
                            .turret_rotation_latch(entity.stable_id())
                            .unwrap()
                            .is_set()
                    );
                    // advance_tick has advanced the public clock. Compare
                    // the heading actually consumed during the object turn.
                    assert_eq!(
                        u64::from(
                            fx.sim
                                .substrate
                                .entities
                                .body_facing_current(carrier, fx.frame() - 1)
                                .unwrap()
                        ),
                        ejection["ejection_heading"].as_u64().unwrap()
                    );
                    let position = ejection["passenger_position"].as_array().unwrap();
                    let source = native["source_position"].as_array().unwrap();
                    let offset = |axis: usize| {
                        position[axis].as_i64().unwrap() / 256
                            - source[axis].as_i64().unwrap() / 256
                    };
                    assert_eq!(
                        fx.cell(passenger),
                        ((20 + offset(0)) as u16, (20 + offset(1)) as u16),
                        "native mid-turn exit cell relative to the carrier"
                    );
                    assert_eq!(
                        fx.sim
                            .substrate
                            .entities
                            .get(passenger)
                            .unwrap()
                            .passenger_role()
                            .transporter()
                            .is_none(),
                        ejection["transporter_cleared"].as_bool().unwrap(),
                        "departure clears the native Transporter (0x0073DBD1)"
                    );
                }
                assert_eq!(
                    fx.mission(passenger),
                    MissionId::from_known(MissionType::Move)
                );
                order.push((passenger, fx.frame()));
            }
        }
        if order.len() == passengers.len()
            && fx.mission(carrier) == MissionId::from_known(MissionType::Guard)
        {
            break;
        }
    }
    assert_eq!(
        order.iter().map(|&(id, _)| id).collect::<Vec<_>>(),
        passengers.iter().rev().copied().collect::<Vec<_>>()
    );
    for pair in order.windows(2) {
        assert!((14..=16).contains(&(pair[1].1 - pair[0].1)));
    }
    assert!(fx.cargo_ids(carrier).is_empty());
    assert_eq!(
        fx.mission(carrier),
        MissionId::from_known(MissionType::Guard)
    );
}

/// Aligned hull controls: real Facing_Update must hold the IFV and Flak
/// Track for their turret arcs, while the turretless BFRT can proceed.
#[test]
fn retail_aligned_transports_wait_only_for_their_turrets() {
    let native = crate::test_fixture::json("tools/spatial_oracle/transport_unload_retail.json");
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    for case in ["bfrt_aligned", "fv_turret", "htk_turret"] {
        let control = &native[case];
        let kind = control["kind"].as_str().unwrap();
        let native_waited = control["calls"].as_array().unwrap().iter().any(|row| {
            row["state_before"] == 1 && row["state"] == 1 && row["latch_before"].as_bool().unwrap()
        });
        let mut fx = Fixture::new(|_, _| false);
        fx.rules = retail.rules.clone();
        fx.sim.session.set_binary_frame_for_test(100);
        let carrier = fx.spawn(
            kind,
            20,
            20,
            (control["initial_facing"].as_u64().unwrap() >> 8) as u8,
        );
        let passenger = fx.board(carrier, 1)[0];
        let entity = fx.sim.substrate.entities.get_mut(carrier).unwrap();
        if let Some(barrel) = entity.barrel_facing.as_mut() {
            barrel.set(0x6000, 100);
        }
        assert!(fx.apply(Command::UnloadPassengers {
            transport_id: carrier
        }));
        let mut waited_on_turret = false;
        for _ in 0..80 {
            fx.tick();
            let entity = fx.sim.substrate.entities.get(carrier).unwrap();
            assert!(
                !fx.sim
                    .substrate
                    .entities
                    .body_facing(carrier)
                    .unwrap()
                    .is_rotating(fx.frame()),
                "{kind}: aligned hull"
            );
            if fx
                .sim
                .substrate
                .entities
                .mission(carrier)
                .unwrap()
                .handler_state()
                == super::STATE_TURNING
                && fx
                    .sim
                    .substrate
                    .entities
                    .turret_rotation_latch(entity.stable_id())
                    .unwrap()
                    .is_set()
            {
                waited_on_turret = true;
                assert!(
                    !fx.revealed(passenger),
                    "{kind}: rotating turret holds passenger"
                );
            }
            if fx.revealed(passenger) {
                break;
            }
        }
        assert_eq!(waited_on_turret, native_waited, "{kind}");
        assert!(fx.revealed(passenger), "{kind}: eventually ejects");
        assert!(fx.cargo_ids(carrier).is_empty(), "{kind}: clears cargo");
        assert_eq!(
            fx.mission(passenger),
            MissionId::from_known(MissionType::Move)
        );
    }
}

fn phobos_no_queue_rules(patch: &str) -> RuleSet {
    rules_with_patch(&format!(
        "[General]\nPhobos=yes\nNoQueueUpToEnter=yes\nNoQueueUpToUnload=yes\n{patch}"
    ))
}

fn set_land_rules(fx: &mut Fixture) {
    fx.sim
        .map
        .resolved_terrain
        .as_mut()
        .unwrap()
        .set_land_speed_rules_for_test(&fx.rules.terrain_rules);
}

fn set_eject_state(fx: &mut Fixture, carrier: u64) {
    fx.sim.session.set_binary_frame_for_test(100);
    fx.sim
        .substrate
        .mission_assign_exact(carrier, MissionId::from_known(MissionType::Unload), 100)
        .unwrap();
    let (_, mut hot) = fx
        .sim
        .substrate
        .entities
        .hot_slot_mut_for_test(carrier)
        .unwrap();
    hot.mission_mut().set_handler_state(super::STATE_EJECT);
}

#[test]
fn no_queue_unload_ejects_every_passenger_in_one_dispatch() {
    let mut fx = Fixture::new(|_, _| false);
    fx.rules = phobos_no_queue_rules("");
    let carrier = fx.spawn("BFRT", 20, 20, 0);
    let passengers = fx.board(carrier, 3);
    set_eject_state(&mut fx, carrier);
    let _ = super::unit_mission_unload(
        &mut fx.sim,
        &fx.rules,
        carrier,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert!(
        passengers.iter().all(|&id| fx.revealed(id)),
        "NoQueueUpToUnload ejects all passengers in the same dispatch"
    );
    assert!(fx.cargo_ids(carrier).is_empty());
    assert_eq!(
        fx.sim
            .substrate
            .entities
            .mission(carrier)
            .unwrap()
            .handler_state(),
        super::STATE_EJECT,
        "the last passenger leaves the handler in EJECT; the next dispatch sets DONE"
    );
    let _ = super::unit_mission_unload(
        &mut fx.sim,
        &fx.rules,
        carrier,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(
        fx.sim
            .substrate
            .entities
            .mission(carrier)
            .unwrap()
            .handler_state(),
        super::STATE_DONE
    );
}

#[test]
fn no_queue_unload_first_failed_ejection_uses_the_break_path_instead_of_retrying() {
    let mut fx = Fixture::new(|_, _| true);
    fx.rules = phobos_no_queue_rules("");
    let carrier = fx.spawn("LCRF", 20, 20, 0);
    let passengers = fx.board(carrier, 2);
    set_eject_state(&mut fx, carrier);
    let delay = super::unit_mission_unload(
        &mut fx.sim,
        &fx.rules,
        carrier,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert!(
        delay > 1,
        "a failed first ejection takes the 0x73DC9C break path to the epilogue, not NoUnloadReturn"
    );
    assert_eq!(
        fx.sim
            .substrate
            .entities
            .mission(carrier)
            .unwrap()
            .handler_state(),
        super::STATE_EJECT,
        "the break path does not reset the handler to pick-exit"
    );
    assert!(passengers.iter().all(|&id| !fx.revealed(id)));
    assert_eq!(fx.cargo_ids(carrier).len(), 2);
}

#[test]
fn no_queue_unload_on_water_ejects_one_passenger_before_retrying_from_pick_exit() {
    let mut fx = Fixture::new(|x, y| x == 20 && y == 20);
    fx.rules = phobos_no_queue_rules("");
    let carrier = fx.spawn("LCRF", 20, 20, 0);
    let passengers = fx.board(carrier, 2);
    set_eject_state(&mut fx, carrier);
    let delay = super::unit_mission_unload(
        &mut fx.sim,
        &fx.rules,
        carrier,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(delay, 1, "native NoUnloadReturn 0x73D8AA returns 1");
    assert_eq!(
        fx.sim
            .substrate
            .entities
            .mission(carrier)
            .unwrap()
            .handler_state(),
        super::STATE_PICK_EXIT
    );
    assert_eq!(
        passengers.iter().filter(|&&id| fx.revealed(id)).count(),
        1,
        "native state 3 ejects the first passenger before 0x73DC1E checks the water"
    );
    assert_eq!(fx.cargo_ids(carrier).len(), 1);
}

fn arm_enter_passenger_to_transport(fx: &mut Fixture, passenger: u64, transport: u64) {
    let frame = fx.frame();
    let (_, mut hot) = fx
        .sim
        .substrate
        .entities
        .hot_slot_mut_for_test(passenger)
        .unwrap();
    hot.mission_mut()
        .set_current_for_test(MissionId::from_known(MissionType::Enter), frame);
    let entity = fx.sim.substrate.entities.get_mut(passenger).unwrap();
    entity.seldom.radio_contacts.set_capacity(1);
    entity.seldom.radio_contacts.set_slot(0, transport);
}

fn arm_priority_link(fx: &mut Fixture, link: u64, transport: u64) {
    let frame = fx.frame();
    {
        let entity = fx.sim.substrate.entities.get_mut(link).unwrap();
        entity
            .navigation
            .set_nav_com_for_test(Some(crate::sim::components::NavTargetRef::object(
                transport,
            )));
        entity.seldom.radio_contacts.set_capacity(1);
        entity.seldom.radio_contacts.set_slot(0, transport);
    }
    {
        let transport_entity = fx.sim.substrate.entities.get_mut(transport).unwrap();
        transport_entity.seldom.radio_contacts.set_capacity(1);
        transport_entity.seldom.radio_contacts.set_slot(0, link);
    }
    let (_, mut hot) = fx
        .sim
        .substrate
        .entities
        .hot_slot_mut_for_test(link)
        .unwrap();
    hot.mission_mut()
        .set_current_for_test(MissionId::from_known(MissionType::Enter), frame);
}

#[test]
fn no_queue_enter_boards_a_nearby_passenger_in_the_same_dispatch() {
    let mut fx = Fixture::new(|_, _| false);
    fx.rules = phobos_no_queue_rules("");
    let transport = fx.spawn("BFRT", 20, 20, 0);
    let passenger = fx.spawn("E1", 21, 21, 0);
    arm_enter_passenger_to_transport(&mut fx, passenger, transport);
    assert!(fx.sim.no_queue_after_locomotor_enter(
        passenger,
        &fx.rules,
        &mut crate::sim::world::FrameEffects::default(),
    ));
    assert_eq!(fx.cargo_ids(transport), vec![passenger]);
    assert!(fx.sim.substrate.entities.in_limbo(passenger));
}

#[test]
fn no_queue_enter_close_priority_link_still_boards_the_caller() {
    let mut fx = Fixture::new(|_, _| false);
    fx.rules = phobos_no_queue_rules("");
    let transport = fx.spawn("BFRT", 20, 20, 0);
    let link = fx.spawn("E1", 21, 20, 0);
    let passenger = fx.spawn("E1", 20, 21, 0);
    // The transport's first radio link is another foot already on its way in.
    {
        let link_entity = fx.sim.substrate.entities.get_mut(link).unwrap();
        link_entity.navigation.set_nav_com_for_test(Some(
            crate::sim::components::NavTargetRef::object(transport),
        ));
        let transport_entity = fx.sim.substrate.entities.get_mut(transport).unwrap();
        transport_entity.seldom.radio_contacts.set_capacity(1);
        transport_entity.seldom.radio_contacts.set_slot(0, link);
    }
    arm_enter_passenger_to_transport(&mut fx, passenger, transport);
    assert!(fx.sim.no_queue_after_locomotor_enter(
        passenger,
        &fx.rules,
        &mut crate::sim::world::FrameEffects::default(),
    ));
    assert_eq!(
        fx.cargo_ids(transport),
        vec![passenger],
        "CanEnterNow's close-priority-link answer still runs DoEnterNow"
    );
}

#[test]
fn no_queue_enter_negative_board_distance_never_boards() {
    let mut fx = Fixture::new(|_, _| false);
    fx.rules = phobos_no_queue_rules("[BFRT]\nNoQueueUpToEnter.BoardDistance=-1\n");
    let transport = fx.spawn("BFRT", 20, 20, 0);
    let passenger = fx.spawn("E1", 21, 21, 0);
    arm_enter_passenger_to_transport(&mut fx, passenger, transport);
    assert!(!fx.sim.no_queue_after_locomotor_enter(
        passenger,
        &fx.rules,
        &mut crate::sim::world::FrameEffects::default(),
    ));
    assert!(fx.cargo_ids(transport).is_empty());
}

#[test]
fn no_queue_enter_z_band_uses_native_cell_height_208() {
    let mut fx = Fixture::new(|_, _| false);
    fx.rules = phobos_no_queue_rules("");
    let transport = fx.spawn("BFRT", 20, 20, 0);
    let passenger = fx.spawn("E1", 21, 21, 0);
    fx.sim.foot_set_location_marked(
        passenger,
        crate::sim::components::DriveCoord::cell(21, 21, 150),
        &fx.rules,
        None,
    );
    arm_enter_passenger_to_transport(&mut fx, passenger, transport);
    assert!(fx.sim.no_queue_after_locomotor_enter(
        passenger,
        &fx.rules,
        &mut crate::sim::world::FrameEffects::default(),
    ));
    assert_eq!(
        fx.cargo_ids(transport),
        vec![passenger],
        "Z=150 is inside native CellHeight=208"
    );

    let mut fx = Fixture::new(|_, _| false);
    fx.rules = phobos_no_queue_rules("");
    let transport = fx.spawn("BFRT", 20, 20, 0);
    let passenger = fx.spawn("E1", 21, 21, 0);
    fx.sim.foot_set_location_marked(
        passenger,
        crate::sim::components::DriveCoord::cell(21, 21, 220),
        &fx.rules,
        None,
    );
    arm_enter_passenger_to_transport(&mut fx, passenger, transport);
    assert!(!fx.sim.no_queue_after_locomotor_enter(
        passenger,
        &fx.rules,
        &mut crate::sim::world::FrameEffects::default(),
    ));
    assert!(
        fx.cargo_ids(transport).is_empty(),
        "Z=220 is outside native CellHeight=208"
    );
}

#[test]
fn no_queue_enter_aircraft_far_from_transport_takes_nearby_location_branch() {
    let mut fx = Fixture::new(|_, _| false);
    fx.rules = phobos_no_queue_rules("");
    let transport = fx.spawn("BFRT", 20, 20, 0);
    let aircraft = fx.spawn("SHAD", 25, 20, 0);
    fx.sim
        .substrate
        .entities
        .get_mut(aircraft)
        .unwrap()
        .set_pending_entry(Some(transport));
    assert!(!fx.sim.no_queue_after_locomotor_enter(
        aircraft,
        &fx.rules,
        &mut crate::sim::world::FrameEffects::default(),
    ));
    assert_eq!(
        fx.mission(aircraft),
        MissionId::from_known(MissionType::Move),
        "Phobos 0x4DA8A0 restricts Infantry/Unit only in the close branch"
    );
    assert!(matches!(
        fx.sim
            .substrate
            .entities
            .get(aircraft)
            .unwrap()
            .navigation
            .nav_com(),
        Some(crate::sim::components::NavTargetRef::Cell { .. })
    ));
}

#[test]
fn no_queue_enter_cancels_distant_priority_link_and_unlinks_it() {
    let mut fx = Fixture::new(|_, _| false);
    fx.rules = phobos_no_queue_rules("");
    let transport = fx.spawn("BFRT", 20, 20, 0);
    let boarded = fx.board(transport, 4);
    let link = fx.spawn("E1", 24, 20, 0);
    let passenger = fx.spawn("E1", 20, 21, 0);
    arm_priority_link(&mut fx, link, transport);
    arm_enter_passenger_to_transport(&mut fx, passenger, transport);
    assert!(fx.sim.no_queue_after_locomotor_enter(
        passenger,
        &fx.rules,
        &mut crate::sim::world::FrameEffects::default(),
    ));
    let cargo = fx.cargo_ids(transport);
    assert!(boarded.iter().all(|id| cargo.contains(id)));
    assert!(
        cargo.contains(&passenger),
        "the caller boards once the competing priority link is cancelled"
    );
    assert!(
        !fx.sim
            .substrate
            .entities
            .get(transport)
            .unwrap()
            .has_live_contact_with(link),
        "transport's priority radio contact is removed"
    );
    let link_entity = fx.sim.substrate.entities.get(link).unwrap();
    assert!(!link_entity.has_live_contact_with(transport));
    assert_eq!(
        fx.mission(link),
        MissionId::from_known(MissionType::Enter),
        "NotifyUnlink's 0x6F4C50 hook sees the cleared destination and does not queue Move"
    );
    assert_eq!(
        link_entity.navigation.nav_com(),
        None,
        "SetDestination(nullptr, true) cleared the former priority link's destination"
    );
    assert!(!fx.sim.substrate.entities.in_limbo(link));
}

#[test]
fn no_queue_enter_keeps_destination_with_active_planning_path() {
    let mut fx = Fixture::new(|_, _| false);
    fx.rules = phobos_no_queue_rules("[BFRT]\nOpenTopped=no\n");
    let transport = fx.spawn("BFRT", 20, 20, 0);
    let passenger = fx.spawn("BGGY", 20, 21, 0);
    let planned = Some(crate::sim::components::NavTargetRef::cell(30, 30));
    {
        let entity = fx.sim.substrate.entities.get_mut(passenger).unwrap();
        entity.seldom.setter_force_reassign.raise();
        entity.navigation.set_nav_com_for_test(planned);
    }
    fx.sim.start_planning_path_with_node_for_test(passenger, 1);
    arm_enter_passenger_to_transport(&mut fx, passenger, transport);
    assert!(fx.sim.no_queue_after_locomotor_enter(
        passenger,
        &fx.rules,
        &mut crate::sim::world::FrameEffects::default(),
    ));
    assert!(
        fx.sim
            .substrate
            .entities
            .get(passenger)
            .unwrap()
            .seldom
            .setter_force_reassign
            .is_raised(),
        "Phobos DoEnterNow skips SetDestination(nullptr, true) while planning nodes remain"
    );
    assert_eq!(fx.cargo_ids(transport), vec![passenger]);
}

#[test]
fn no_queue_enter_empty_transport_cancels_oversize_priority_link_by_type_capacity() {
    let mut fx = Fixture::new(|_, _| false);
    fx.rules = phobos_no_queue_rules("[BFRT]\nSizeLimit=10\nPassengers.BySize=yes\n[FV]\nSize=6\n");
    let transport = fx.spawn("BFRT", 20, 20, 0);
    let link = fx.spawn("E1", 24, 20, 0);
    let passenger = fx.spawn("FV", 20, 21, 0);
    arm_priority_link(&mut fx, link, transport);
    arm_enter_passenger_to_transport(&mut fx, passenger, transport);
    assert!(!fx.sim.no_queue_after_locomotor_enter(
        passenger,
        &fx.rules,
        &mut crate::sim::world::FrameEffects::default(),
    ));
    assert!(fx.cargo_ids(transport).is_empty());
    assert!(
        !fx.sim
            .substrate
            .entities
            .get(transport)
            .unwrap()
            .has_live_contact_with(link),
        "an empty transport's type capacity still cancels the priority link"
    );
    let link_entity = fx.sim.substrate.entities.get(link).unwrap();
    assert!(!link_entity.has_live_contact_with(transport));
    assert_eq!(fx.mission(link), MissionId::from_known(MissionType::Enter));
    assert_eq!(
        link_entity.navigation.nav_com(),
        None,
        "the type-capacity cancellation also clears before NotifyUnlink's hook checks Destination"
    );
}

#[test]
fn no_queue_enter_do_enter_now_limbos_before_clearing_contacts() {
    let mut fx = Fixture::new(|_, _| false);
    fx.rules = phobos_no_queue_rules("");
    let transport = fx.spawn("BFRT", 20, 20, 0);
    let passenger = fx.spawn("E1", 21, 21, 0);
    arm_enter_passenger_to_transport(&mut fx, passenger, transport);
    fx.sim.clear_lifecycle_test_events_for_test();
    assert!(fx.sim.no_queue_after_locomotor_enter(
        passenger,
        &fx.rules,
        &mut crate::sim::world::FrameEffects::default(),
    ));
    assert!(
        fx.sim
            .lifecycle_test_events_for_test()
            .iter()
            .any(|event| matches!(
                event,
                crate::sim::world::LifecycleTestEvent::BreakReceiverClassEffect { target }
                    if *target == transport
            )),
        "Phobos DoEnterNow Limboes before SetDestination/contact cleanup, so Limbo broadcasts BREAK"
    );
}

#[test]
fn phobos_unload_without_no_queue_on_water_plays_sound_and_returns_to_pick_exit() {
    let mut fx = Fixture::new(|x, y| x == 20 && y == 20);
    fx.rules =
        phobos_no_queue_rules("NoQueueUpToUnload=no\n[LCRF]\nLeaveTransportSound=ExitTransport\n");
    let carrier = fx.spawn("LCRF", 20, 20, 0);
    let passengers = fx.board(carrier, 2);
    set_eject_state(&mut fx, carrier);
    fx.sim.take_sound_events_for_test();
    let delay = super::unit_mission_unload(
        &mut fx.sim,
        &fx.rules,
        carrier,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(
        delay, 1,
        "Phobos 0x73DC1E with NoQueueUpToUnload=no and a passenger left on water returns 1"
    );
    assert_eq!(
        fx.sim
            .substrate
            .entities
            .mission(carrier)
            .unwrap()
            .handler_state(),
        super::STATE_PICK_EXIT
    );
    assert_eq!(
        passengers.iter().filter(|&&id| fx.revealed(id)).count(),
        1,
        "the ordinary hook does not loop; it ejects one passenger per dispatch"
    );
    assert_eq!(fx.cargo_ids(carrier).len(), 1);
    let exit_sounds = fx
        .sim
        .take_sound_events_for_test()
        .into_iter()
        .filter(|event| {
            matches!(
                event,
                crate::sim::world::SimSoundEvent::VocAtCoord { sound_id, .. }
                    if sound_id.name_in(&fx.rules) == "ExitTransport"
            )
        })
        .count();
    assert_eq!(
        exit_sounds, 1,
        "Phobos 0x73DC1E still plays LeaveTransportSound once without NoQueueUpToUnload"
    );
}

#[test]
fn phobos_unload_failed_ejection_without_no_queue_clears_discovery() {
    let mut fx = Fixture::new(|_, _| true);
    fx.rules = phobos_no_queue_rules("NoQueueUpToUnload=no\n");
    let owner = fx.sim.intern(OWNER);
    fx.sim
        .houses_mut_for_test()
        .register(crate::sim::house_state::HouseState::new(
            owner, 0, None, false, 0, 10,
        ));
    let carrier = fx.spawn("LCRF", 20, 20, 0);
    let passengers = fx.board(carrier, 2);
    for &id in &passengers {
        fx.sim
            .substrate
            .entities
            .get_mut(id)
            .unwrap()
            .seldom
            .discovery
            .set_discovered_by_current_house_for_test(true);
    }
    set_eject_state(&mut fx, carrier);
    let delay = super::unit_mission_unload(
        &mut fx.sim,
        &fx.rules,
        carrier,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert!(delay > 1);
    assert_eq!(fx.cargo_ids(carrier).len(), 2);
    let head = fx.cargo_ids(carrier)[0];
    assert!(
        !fx.sim
            .substrate
            .entities
            .get(head)
            .unwrap()
            .seldom
            .discovery
            .discovered_by_current_house(),
        "Phobos 0x73DC9C Undiscover runs on failed ejection even with NoQueueUpToUnload=no"
    );
}

/// Turning to unload: stock Do_Turn (`0x0054B6E0`) snaps a landed Jumpjet's
/// body and leaves the locomotor's heading; Phobos (vtable slot `0x7ECDB4`)
/// turns both at their own rates.
#[test]
fn a_landed_jumpjet_turns_both_headings_to_unload_with_phobos() {
    use crate::sim::movement::FacingClass;
    for phobos in [false, true] {
        let mut fx = Fixture::new(|_, _| false);
        fx.rules.set_phobos_for_test(phobos);
        let id = fx.spawn("HIND", 20, 20, 0);
        fx.board(id, 1);
        fx.sim.session.set_binary_frame_for_test(100);
        fx.sim
            .substrate
            .mission_assign_exact(id, MissionId::from_known(MissionType::Unload), 100)
            .unwrap();
        let start = 0x9000;
        *fx.sim
            .substrate
            .entities
            .body_facing_mut_for_test(id)
            .unwrap() = FacingClass::new(start, 5);
        fx.sim
            .with_jumpjet_process(id, |jet, _| {
                let mut flight = jet.flight();
                *flight.facing_mut() = FacingClass::new(start, 4);
                *jet = jet.clone().with_flight_for_test(flight);
            })
            .unwrap();
        let answer =
            super::unit_mission_unload(&mut fx.sim, &fx.rules, id, &mut Default::default());
        assert_eq!(answer, 1);
        let body = fx.sim.substrate.entities.body_facing(id).unwrap();
        let entity = fx.sim.substrate.entities.get(id).unwrap();
        let jet = entity.locomotor.as_ref().unwrap().jumpjet_runtime();
        let flight = *jet.unwrap().flight().facing();
        let exit = body.destination();
        assert_ne!(exit, start, "the fixture's exit needs a turn");
        assert_eq!(body.current(100) == exit, !phobos, "Phobos={phobos}: body");
        assert_eq!(
            flight.destination(),
            if phobos { exit } else { start },
            "Phobos={phobos}: the locomotor's heading"
        );
        assert_ne!(flight.current(100), exit);
    }
}

#[test]
fn amphibious_unload_ejects_on_open_water_with_passenger_speed_cost() {
    let mut fx = Fixture::new(|_, _| true);
    fx.rules = rules_with_patch(
        "[General]\nPhobos=yes\nAmphibiousUnload=yes\n\
             [Water]\nFoot=0%\nTrack=0%\nWheel=0%\nFloat=100%\n\
             Amphibious=100%\nFloatBeach=100%\nHover=100%\n\
             [E1]\nSpeedType=Amphibious\nMovementZone=Amphibious\n",
    );
    set_land_rules(&mut fx);
    let carrier = fx.spawn("LCRF", 20, 20, 0);
    let passengers = fx.board(carrier, 1);
    fx.sim.session.set_binary_frame_for_test(100);
    fx.sim
        .substrate
        .mission_assign_exact(carrier, MissionId::from_known(MissionType::Unload), 100)
        .unwrap();
    let mut first_delay = None;
    for _ in 0..12 {
        let delay = super::unit_mission_unload(
            &mut fx.sim,
            &fx.rules,
            carrier,
            &mut crate::sim::world::FrameEffects::default(),
        );
        first_delay.get_or_insert(delay);
        if fx.revealed(passengers[0]) {
            break;
        }
    }
    assert_eq!(
        first_delay,
        Some(1),
        "a valid AmphibiousUnload passenger skips the move-to-land branch"
    );
    assert!(
        fx.revealed(passengers[0]),
        "the passenger actually leaves on a pure-water map"
    );
}

#[test]
fn amphibious_unload_checks_the_first_passenger_speed_type() {
    let mut fx = Fixture::new(|_, _| true);
    fx.rules = rules_with_patch(
        "[General]\nPhobos=yes\nAmphibiousUnload=yes\n\
             [Water]\nFoot=0%\nTrack=0%\nWheel=0%\nFloat=100%\n\
             Amphibious=100%\nFloatBeach=100%\nHover=100%\n",
    );
    set_land_rules(&mut fx);
    let carrier = fx.spawn("LCRF", 20, 20, 0);
    let passengers = fx.board(carrier, 1);
    assert!(
        !super::transport_can_unload_now(
            &fx.sim.substrate.entities,
            &fx.sim.interner,
            &fx.rules,
            &fx.sim.map,
            carrier,
            Some(passengers[0]),
        ),
        "a Foot passenger has zero Water ground cost"
    );
    fx.sim.session.set_binary_frame_for_test(100);
    fx.sim
        .substrate
        .mission_assign_exact(carrier, MissionId::from_known(MissionType::Unload), 100)
        .unwrap();
    let delay = super::unit_mission_unload(
        &mut fx.sim,
        &fx.rules,
        carrier,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_ne!(
        delay,
        super::WAIT_MOVING_FRAMES,
        "an all-water failed shore search takes the Phobos CannotUnload tail"
    );
    assert!(!fx.revealed(passengers[0]));
}

#[test]
fn phobos_empty_transport_on_water_skips_move_to_land() {
    let mut fx = Fixture::new(|x, y| x == 20 && y == 20);
    fx.rules = rules_with_patch("[General]\nPhobos=yes\n");
    let carrier = fx.spawn("LCRF", 20, 20, 0);
    fx.sim.session.set_binary_frame_for_test(100);
    fx.sim
        .substrate
        .mission_assign_exact(carrier, MissionId::from_known(MissionType::Unload), 100)
        .unwrap();
    let delay = super::unit_mission_unload(
        &mut fx.sim,
        &fx.rules,
        carrier,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_ne!(
        delay,
        super::WAIT_MOVING_FRAMES,
        "Phobos 0x73D769 skips MoveToLand when there is no passenger"
    );
    assert!(
        fx.sim
            .substrate
            .entities
            .get(carrier)
            .unwrap()
            .navigation
            .nav_com()
            .is_none(),
        "an empty transport is not sent toward the shore"
    );
}

#[test]
fn no_queue_amphibious_unload_empties_on_open_water() {
    let mut fx = Fixture::new(|_, _| true);
    fx.rules = rules_with_patch(
        "[General]\nPhobos=yes\nNoQueueUpToEnter=yes\nNoQueueUpToUnload=yes\n\
             AmphibiousUnload=yes\n\
             [Water]\nFoot=0%\nTrack=0%\nWheel=0%\nFloat=100%\n\
             Amphibious=100%\nFloatBeach=100%\nHover=100%\n\
             [E1]\nSpeedType=Amphibious\nMovementZone=Amphibious\n",
    );
    set_land_rules(&mut fx);
    let carrier = fx.spawn("LCRF", 20, 20, 0);
    let passengers = fx.board(carrier, 2);
    set_eject_state(&mut fx, carrier);
    let delay = super::unit_mission_unload(
        &mut fx.sim,
        &fx.rules,
        carrier,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_ne!(delay, super::WAIT_MOVING_FRAMES);
    assert!(
        passengers.iter().all(|&id| fx.revealed(id)),
        "each next passenger is rechecked and may leave on the same water cell"
    );
    assert!(fx.cargo_ids(carrier).is_empty());
}
