//! Native kernel/index execution plus production lifecycle integration.
//! Lifecycle fixtures supply accepted type and physical-position prestates;
//! they do not claim a full native scenario run. Arithmetic expectations come
//! from original56BC50/4FA2E0 execution, never from this Rust kernel.
use super::*;
use crate::sim::house_state::HouseState;
use crate::sim::world::PlacementEvidence;
use crate::sim::world::path_grid_snapshot;

fn packet() -> &'static serde_json::Value {
    crate::test_fixture::json("tools/spatial_oracle/astar_threat_inputs.json")
}

fn signed(value: &serde_json::Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}

/// Stock only: Ares 3.0 ThreatPosedEstimates_GetIndex `1005D4A0` (hook
/// `0x0056BC54`) moves the kernel these native rows centre on.
#[test]
fn original_signed_indices_and_all_nine_slot_adjustments() {
    let packet = packet();
    assert!(packet["code_unchanged"].as_bool().unwrap());
    let spatial = &packet["spatial"];
    let indices = spatial["indices"].as_array().unwrap();
    assert_eq!(indices.len(), 13);
    for row in indices {
        let cell = (
            signed(&row["coord"][0]) as i16,
            signed(&row["coord"][1]) as i16,
        );
        assert_eq!(
            HouseSpatialThreat::index(cell),
            signed(&row["index"]),
            "{row}"
        );
    }
    let cell = (75, 75);
    let center = indices
        .iter()
        .find(|row| row["coord"] == serde_json::json!([75, 75]))
        .unwrap();
    let center = signed(&center["index"]);
    let cases = spatial["adjustments"].as_array().unwrap();
    assert_eq!(cases.len(), 42);
    for row in cases {
        assert!(row["canaries_intact"].as_bool().unwrap());
        let initial = signed(&row["initial"]);
        let mut grid = HouseSpatialThreat::default();
        grid.0.fill(initial);
        grid.adjust(cell, signed(&row["amount"]), false);
        let offsets = row["offsets"].as_array().unwrap();
        for (index, actual) in grid.values().iter().enumerate() {
            let native_slot = offsets
                .iter()
                .position(|offset| center + signed(offset) == index as i32);
            let expected = native_slot.map_or(initial, |slot| signed(&row["after"][slot]));
            assert_eq!(
                *actual, expected,
                "native adjustment {row}, padded index {index}"
            );
        }
    }
}

fn fixture(
    threat: i32,
) -> (
    Simulation,
    RuleSet,
    crate::rules::overlay_types::OverlayTypeRegistry,
) {
    fixture_with_additions(threat, "", &crate::rules::ini_parser::IniFile::from_str(""))
}

fn fixture_with_additions(
    threat: i32,
    additions: &str,
    art: &crate::rules::ini_parser::IniFile,
) -> (
    Simulation,
    RuleSet,
    crate::rules::overlay_types::OverlayTypeRegistry,
) {
    let mut extra = format!(
        "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=400\nSpeed=6\nSpeedType=Track\nMovementZone=Normal\nThreatPosed={threat}\nThreatAvoidanceCoefficient=0.5\nLocomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\n[CABHUT]\nThreatPosed=7\n"
    );
    extra.push_str(additions);
    let (mut sim, rules, registry) =
        crate::sim::world::entry_test_fixture::fixture_with_rules_and_fixed_art(&extra, art);
    let owners: Vec<_> = ["Americans", "Russians", "Other"]
        .into_iter()
        .map(|name| {
            let owner = sim.interner.intern(name);
            sim.houses
                .register(HouseState::new(owner, 0, None, true, 0, 10));
            owner
        })
        .collect();
    sim.houses.reorder_for_test(&owners);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    (sim, rules, registry)
}

fn actor(sim: &mut Simulation, rules: &RuleSet, cell: (u16, u16)) -> u64 {
    sim.spawn_object("MTNK", "Americans", cell.0, cell.1, 0, rules)
        .unwrap()
}

#[test]
fn off_grid_kernels_are_skipped_before_mutation() {
    let mut grid = HouseSpatialThreat::default();
    grid.adjust((75, 75), 7, false);
    let before = grid.values().to_vec();
    for cell in [(i16::MIN, i16::MIN), (i16::MAX, i16::MAX), (0, -8)] {
        // Ares 3.0 HouseClass_SetThreat_Bounds 1005CC10 (hook 0x004FA2E0)
        // skips the -1 index 1005D4A0 gives these cells; every game skips
        // the stock index's off-grid kernel too.
        for ares in [false, true] {
            grid.adjust(cell, 7, ares);
            assert_eq!(grid.values(), before);
        }
    }
    assert!(grid.at_padded_index(-1).is_err());
    assert!(grid.at_padded_index(LENGTH as i32).is_err());
    let (mut sim, rules, _) = fixture(7);
    actor(&mut sim, &rules, (13, 15));
    let map = sim.map.resolved_terrain.take();
    let before = sim.state_hash();
    assert!(
        house_threat_at_cell(
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.interner.get("Russians").unwrap(),
            (13, 15)
        )
        .is_err()
    );
    assert_eq!(sim.state_hash(), before);
    sim.map.resolved_terrain = map;
}

#[test]
fn retained_grid_and_initialized_zero_both_affect_simulation_hash() {
    let (mut sim, rules, _) = fixture(7);
    let id = sim
        .construct_object_limbo_at_height(
            "MTNK",
            "Americans",
            13,
            15,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let initial = sim.state_hash();
    sim.substrate
        .entities
        .cached_spatial_threat_mut_for_test(id)
        .unwrap()
        .withdraw();
    let initialized = sim.state_hash();
    assert_ne!(
        initial, initialized,
        "Some0 changes the future required-read domain"
    );
    let russian = sim.interner.get("Russians").unwrap();
    sim.houses
        .get_mut(&russian)
        .unwrap()
        .adjust_spatial_threat((13, 15), 7, rules.ares_form());
    assert_ne!(
        sim.state_hash(),
        initialized,
        "House grid is gameplay authority"
    );
}

#[test]
fn foot_coefficient_is_copied_only_after_admitted_unlimbo() {
    use crate::util::native_x87::NativeF64Bits;
    let (mut sim, rules, _) = fixture(7);
    let id = sim
        .construct_object_limbo_at_height(
            "MTNK",
            "Americans",
            13,
            15,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    assert_eq!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .navigation
            .path_threat_coefficient(),
        NativeF64Bits::POSITIVE_ZERO
    );
    // Retained test prestate uses a value in the saved native getter controls.
    let retained = NativeF64Bits::from_bits(0x3ff0000000000000);
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .navigation
        .retain_threat_avoidance_after_unlimbo(retained);
    for placement in [
        PlacementEvidence::RejectedEarly,
        PlacementEvidence::MarkFailed,
    ] {
        assert_eq!(
            sim.reveal_constructed_object_at_height(
                id,
                13,
                15,
                0,
                0,
                placement,
                &rules,
                &mut crate::sim::world::FrameEffects::default()
            ),
            None
        );
        assert_eq!(
            sim.substrate
                .entities
                .get(id)
                .unwrap()
                .navigation
                .path_threat_coefficient(),
            retained
        );
    }
    assert_eq!(
        sim.reveal_constructed_object_at_height(
            id,
            13,
            15,
            0,
            0,
            PlacementEvidence::EvaluateMark,
            &rules,
            &mut crate::sim::world::FrameEffects::default()
        ),
        Some(id)
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .navigation
            .path_threat_coefficient(),
        rules.object("MTNK").unwrap().threat_avoidance_coefficient
    );
}

#[test]
fn real_garrison_append_and_complete_ejection_refresh_the_existing_building_cache() {
    let art = crate::rules::ini_parser::IniFile::from_str("[GARR]\nFoundation=1x1\n");
    let (mut sim, rules, registry) = fixture_with_additions(
        7,
        "[General]\nThreatPerOccupant=10\n[InfantryTypes]\n2=E1\n[BuildingTypes]\n1=GARR\n[E1]\nStrength=100\nSpeed=4\nSpeedType=Foot\nMovementZone=Normal\nOccupier=yes\nThreatPosed=7\nThreatAvoidanceCoefficient=0.5\nLocomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n[GARR]\nStrength=400\nCanBeOccupied=yes\nMaxNumberOccupants=5\nThreatPosed=7\n",
        &art,
    );
    let building = sim
        .spawn_object("GARR", "Americans", 16, 15, 0, &rules)
        .unwrap();
    let passenger = sim
        .spawn_object("E1", "Americans", 15, 15, 0, &rules)
        .unwrap();
    assert_eq!(
        sim.substrate.entities.cached_spatial_threat(building),
        Some(7)
    );
    assert!(
        (sim.apply_command_with_overlays(
            crate::sim::command::CommandSender::Player(None),
            "Americans",
            &crate::sim::command::Command::CaptureBuilding {
                engineer_id: passenger,
                target_building_id: building,
            },
            &rules,
            Some(&registry),
            &mut crate::sim::world::FrameEffects::default(),
        ))
        .is_ok()
    );
    let grid = path_grid_snapshot(&sim.map.path_grid).unwrap();
    for _ in 0..64 {
        sim.advance_tick(&[], Some(&rules), Some(&grid), Some(&registry), 67);
        if sim
            .substrate
            .entities
            .get(passenger)
            .unwrap()
            .passenger_role()
            .is_inside_transport()
        {
            break;
        }
    }
    assert_eq!(
        sim.substrate
            .entities
            .get(building)
            .unwrap()
            .passenger_role()
            .occupants()
            .count(),
        1
    );
    assert_eq!(
        sim.substrate.entities.cached_spatial_threat(passenger),
        Some(0),
        "passenger Limbo removes its retained contribution before append"
    );
    assert_eq!(
        sim.substrate.entities.cached_spatial_threat(building),
        Some(rules.general.threat_per_occupant)
    );
    // Saved Foot+530 can differ from its type. The nested ejection Unlimbo
    // must copy the type anew; a barrel-only fallback cannot satisfy this.
    sim.substrate
        .entities
        .get_mut(passenger)
        .unwrap()
        .navigation
        .retain_threat_avoidance_after_unlimbo(crate::util::native_x87::NativeF64Bits::ONE);
    crate::sim::passenger::garrison_eject::sell_building_occupants(
        &mut sim,
        &rules,
        building,
        crate::sim::passenger::garrison_eject::GarrisonEjectMode::Release,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(
        sim.substrate.entities.cached_spatial_threat(passenger),
        Some(7),
        "nested admitted Unlimbo republishes passenger threat before Scatter"
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(passenger)
            .unwrap()
            .navigation
            .path_threat_coefficient(),
        rules.object("E1").unwrap().threat_avoidance_coefficient,
        "nested Foot Unlimbo executes the coefficient copy through the shared owner"
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(building)
            .unwrap()
            .passenger_role()
            .occupants()
            .count(),
        0
    );
    assert_eq!(
        sim.substrate.entities.cached_spatial_threat(building),
        Some(7),
        "ejection tail refreshes after the complete occupant mutation"
    );
}

/// Stock only: Ares 3.0 ThreatPosedEstimates_GetIndex `1005D4A0` (hook
/// `0x0056BC54`) writes row 559 away from the cell read back here.
#[test]
fn large_map_house_threat_keeps_high_coordinate_kernel_and_cleanup() {
    let mut grid = HouseSpatialThreat::default();
    grid.configure(crate::map::cell_index::CellGrid::Extended);
    grid.adjust((642, 559), 100, false);
    assert!(grid.at((642, 559)).unwrap() > 0);
    assert_eq!(grid.at((130, 560)).unwrap(), 0, "no old-stride alias");
    grid.adjust((642, 559), -100, false);
    assert!(grid.values().iter().all(|value| *value == 0));
    grid.adjust((1023, 1023), 100, false);
    assert!(grid.at((1023, 1023)).unwrap() > 0);
    let before = grid.values().to_vec();
    grid.adjust((1024, 1024), 100, false);
    assert_eq!(grid.values(), before, "off the grid: skipped");
    let bytes = crate::util::save_codec::serialize(&grid).unwrap();
    let restored: HouseSpatialThreat = crate::util::save_codec::deserialize(&bytes).unwrap();
    assert_eq!(restored.values(), grid.values());

    let mut interner = StringInterner::default();
    let owner = interner.intern("Large");
    let mut houses = Houses::default();
    houses.configure_cell_grid(crate::map::cell_index::CellGrid::Extended);
    houses.register(HouseState::new(owner, 0, None, false, 0, 10));
    houses
        .get_mut(&owner)
        .unwrap()
        .adjust_spatial_threat((642, 559), 100, false);
    let saved = crate::util::save_codec::serialize(&houses).unwrap();
    let mut loaded: Houses = crate::util::save_codec::deserialize(&saved).unwrap();
    loaded.configure_cell_grid(crate::map::cell_index::CellGrid::Extended);
    assert!(loaded[&owner].spatial_threat_at((642, 559)).unwrap() > 0);
    let late = interner.intern("Late");
    loaded.register(HouseState::new(late, 0, None, false, 0, 10));
    assert_eq!(loaded[&late].spatial_threat_at((642, 559)).unwrap(), 0);
}

/// Cell481870's receivers ask their own masks, one way
/// (the index overload `HouseClass::IsAlliedWith @ 0x004F9A10`, called at
/// `0x004818B7`), as the graph answers by name:
/// Russians counts Americans an ally but not the reverse, no mask names
/// Other, and Late counts Russians an ally but is interned after the ally
/// matrix is built. Each grid holds exactly the kernels of the sources its
/// House does not count allies.
#[test]
fn threat_receivers_ask_their_own_ally_masks() {
    let mut interner = StringInterner::default();
    let [americans, russians, other] =
        ["Americans", "Russians", "Other"].map(|name| interner.intern(name));
    let mut houses = Houses::default();
    for owner in [americans, russians, other] {
        houses.register(HouseState::new(owner, 0, None, false, 0, 10));
    }
    let alliances = HouseAlliances::new(crate::map::houses::HouseAllianceMap::from([
        ("RUSSIANS".to_string(), ["AMERICANS".to_string()].into()),
        ("LATE".to_string(), ["RUSSIANS".to_string()].into()),
    ]));
    let (west, east) = ((13, 15), (21, 15));
    Simulation::cell_update_spatial_threat(
        &interner,
        &alliances,
        &mut houses,
        americans,
        west,
        7,
        false,
    );
    let late = interner.intern("Late");
    houses.register(HouseState::new(late, 0, None, false, 0, 10));
    Simulation::cell_update_spatial_threat(
        &interner,
        &alliances,
        &mut houses,
        russians,
        east,
        7,
        false,
    );
    let kernels = |cells: &[(i16, i16)]| {
        let mut grid = HouseSpatialThreat::default();
        for &cell in cells {
            grid.adjust(cell, 7, false);
        }
        grid
    };
    for (owner, sources) in [
        (americans, &[east][..]),
        (russians, &[]),
        (other, &[west, east]),
        (late, &[]),
    ] {
        assert_eq!(
            houses[&owner].spatial_threat_values(),
            kernels(sources).values(),
            "{}",
            interner.resolve(owner)
        );
    }
}

/// The presentation copy keeps every House body under its key, in the
/// registration order a draw reads (`Houses::order`), even though the bodies
/// clone on the worker pool.
#[test]
fn the_presentation_copy_carries_every_house_in_registration_order() {
    let mut sim = Simulation::new();
    let allied = sim.interner.intern("Americans");
    let soviet = sim.interner.intern("Russians");
    // Register in the opposite order to the interned keys.
    sim.houses
        .register(HouseState::new(soviet, 1, None, false, 0, 20));
    sim.houses
        .register(HouseState::new(allied, 0, None, true, 0, 10));

    let copy = sim.presentation_copy(None, None);

    assert_eq!(copy.houses.order(), &[soviet, allied]);
    assert_eq!(copy.houses.get(&allied).unwrap().side_index(), 0);
    assert!(copy.houses.get(&allied).unwrap().is_human());
    assert_eq!(copy.houses.get(&soviet).unwrap().side_index(), 1);
    assert!(!copy.houses.get(&soviet).unwrap().is_human());
}

/// The presentation copy of the world holds no House threat grid, and the
/// live world keeps its own as it was.
#[test]
fn the_presentation_copy_leaves_the_threat_grids_with_the_live_world() {
    let mut sim = Simulation::new();
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(owner, 0, None, true, 0, 10));
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .adjust_spatial_threat((10, 10), 7, false);
    let writes = sim.houses.writes();
    let hash = sim.state_hash();
    let grid = sim
        .houses
        .get(&owner)
        .unwrap()
        .spatial_threat_values()
        .to_vec();
    assert!(grid.iter().any(|&value| value != 0));

    let first = sim.presentation_copy(None, None);
    assert_eq!(sim.houses.writes(), writes);
    let copy = sim.presentation_copy(None, Some(first));
    assert_eq!(sim.houses.writes(), writes);
    assert_eq!(sim.state_hash(), hash);

    let copied = copy.houses.get(&owner).unwrap();
    assert!(copied.spatial_threat_values().is_empty());
    assert_eq!(
        sim.houses.get(&owner).unwrap().spatial_threat_values(),
        grid
    );
}

#[test]
fn presentation_skips_enemy_intel_but_keeps_the_commander_and_house_policy() {
    use crate::rules::vera_ai::AiProfile;
    use crate::sim::commander_state::{Memory, Remembered};
    use crate::sim::house_state::HouseDifficulty;

    let mut sim = Simulation::new();
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini("")).unwrap();
    let ai = sim.interner.intern("Russians");
    let player = sim.interner.intern("Americans");
    let unit = sim.interner.intern("MTNK");
    let mut house = HouseState::new(ai, 1, None, false, 0, 10);
    house.set_difficulty_for_test(HouseDifficulty::Hard);
    house.play_ai_profile(AiProfile::Adaptive, &rules, 1, 0);
    let commander = house.vera_commander_mut().unwrap();
    commander.memory.seen_starts.push((7, 9));
    commander.memory.objects.insert(
        77,
        Remembered {
            owner: player,
            type_id: unit,
            cell: (8, 10),
            hp: 300,
            seen: 1,
            building: false,
            lost: false,
            cargo: Vec::new(),
        },
    );
    let expected = commander.clone();
    sim.houses.register(house);
    sim.houses
        .register(HouseState::new(player, 0, None, true, 0, 10));
    let before = crate::util::save_codec::serialize(&sim.houses).unwrap();
    let mut prior = None;
    for _ in 0..2 {
        let picture = sim.presentation_copy(Some(player), prior);
        let house = &picture.houses[&ai];
        assert_eq!(house.ai_profile(), AiProfile::Adaptive);
        assert!(house.plays_commander());
        assert_eq!(house.vera_commander().unwrap().memory, Memory::default());
        assert_eq!(
            house.vera_commander().unwrap().next_think,
            expected.next_think
        );
        assert!(picture.houses[&player].vera_commander().is_none());
        assert_eq!(sim.houses[&ai].vera_commander(), Some(&expected));
        assert_eq!(
            crate::util::save_codec::serialize(&sim.houses).unwrap(),
            before
        );
        prior = Some(picture);
    }
}

/// The copy holds no base reservations either (CellClass `+0xDC`, read only
/// by the AI's base planning): a city map's buildings reserve tens of
/// thousands of cells, which cloned took most of the copy. The live world
/// keeps its own.
#[test]
fn the_presentation_copy_leaves_the_base_reservations_with_the_live_world() {
    let mut sim = Simulation::new();
    sim.base_reservations_mut_for_test().reserve(None, 3, 4, 2);
    let reserved = sim.base_reservations().raw_mask(None, 3, 4);
    assert_ne!(reserved, 0);

    let copy = sim.presentation_copy(None, None);

    assert_eq!(copy.base_reservations().entries().len(), 0);
    assert_eq!(sim.base_reservations().raw_mask(None, 3, 4), reserved);
}

/// Foot+55C, the cell a Foot's threat sits in, as a save holds it.
fn set_threat_cell(sim: &mut Simulation, id: u64, cell: (i16, i16)) {
    let state = serde_json::from_value(serde_json::json!({ "cell": [cell.0, cell.1] })).unwrap();
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .navigation
        .set_neighbor_state_for_test(state);
}

/// Every House's threat grid, by House.
fn all_grids(sim: &Simulation) -> Vec<Vec<i32>> {
    sim.houses
        .order()
        .iter()
        .map(|owner| sim.houses[owner].spatial_threat_values().to_vec())
        .collect()
}

/// Cells whose nine-slot kernel leaves the retail grid, with the stock
/// index and with Ares's.
const OFF_GRID: [(i16, i16); 5] = [
    (i16::MIN, i16::MIN),
    (i16::MAX, i16::MAX),
    (0, -8),
    (-8, 0),
    (0, 600),
];

/// Both writers of `0x004FA2E0`'s kernel skip an off-grid cell: Cell
/// UpdateThreat (`0x00481870`, Unlimbo, Limbo, PerCell, owner change) and
/// the diplomacy rebuild (`0x00509400`). No grid changes and nothing
/// panics, with or without Ares.
#[test]
fn off_grid_cells_through_both_threat_writers_change_no_grid() {
    let (mut sim, rules, _) = fixture(7);
    let tank = actor(&mut sim, &rules, (13, 15));
    let [americans, russians] =
        ["Americans", "Russians"].map(|name| sim.interner.get(name).unwrap());
    let before = all_grids(&sim);
    let russian = sim.houses[&russians].spatial_threat_values().to_vec();
    assert!(
        russian.iter().any(|value| *value != 0),
        "the tank's Unlimbo wrote its kernel"
    );
    for cell in OFF_GRID {
        for ares in [false, true] {
            for delta in [7, -7] {
                Simulation::cell_update_spatial_threat(
                    &sim.interner,
                    &sim.house_alliances,
                    &mut sim.houses,
                    americans,
                    cell,
                    delta,
                    ares,
                );
                assert_eq!(all_grids(&sim), before, "Cell UpdateThreat at {cell:?}");
            }
        }
    }
    // The rebuild reads the tank's Foot+55C. On the grid it rebuilds the
    // tank's kernel; off it, an empty grid.
    let rebuild = |sim: &mut Simulation| {
        rebuild_house_spatial_threat(
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.house_alliances,
            &mut sim.houses,
            sim.map.resolved_terrain.as_ref(),
            russians,
            &rules,
        );
        sim.houses[&russians].spatial_threat_values().to_vec()
    };
    assert_eq!(rebuild(&mut sim), russian);
    for cell in OFF_GRID {
        set_threat_cell(&mut sim, tank, cell);
        assert!(
            rebuild(&mut sim).iter().all(|value| *value == 0),
            "rebuild at {cell:?}"
        );
    }
}

/// A game with a tank whose threat cell is off the grid plays on. No
/// normal game makes one: an object's cell never goes below 0
/// (`put_world_xy` clamps it), objects stay on the map or at its edge
/// (aircraft past it are removed there), and every map cell lies on the
/// grid. A save holds Foot+55C as written, so a damaged one can; here the
/// tank's Foot+55C is set as such a save would hold it. The tank then meets
/// the game's own threat writers: an alliance (the rebuild) and a mind
/// control (owner change: a removal for its old enemies and an add for its
/// new ones, both at the saved cell). No off-grid write lands anywhere, the
/// next frame runs, and the next rebuild finds the tank at its own cell.
#[test]
fn a_tank_whose_threat_cell_is_off_the_grid_plays_on() {
    // Without a Civilian side every House's type matches the missing side
    // (`house_type_is_civilian`), and Make_Ally refuses a civilian.
    let (mut sim, rules, registry) = fixture_with_additions(
        7,
        "[Sides]\nCivilian=Neutral\n",
        &crate::rules::ini_parser::IniFile::from_str(""),
    );
    let [americans, russians, other] =
        ["Americans", "Russians", "Other"].map(|name| sim.interner.get(name).unwrap());
    // A Russian tank, so the Americans' grid has a kernel to keep.
    sim.spawn_object("MTNK", "Russians", 20, 20, 0, &rules)
        .unwrap();
    actor(&mut sim, &rules, (13, 15));
    let stray = actor(&mut sim, &rules, (16, 15));
    set_threat_cell(&mut sim, stray, (0, 600));
    let mut effects = crate::sim::world::FrameEffects::default();
    sim.make_ally(
        russians,
        other,
        &rules,
        Some(&registry),
        &mut effects,
        false,
    );
    let mut kernel = HouseSpatialThreat::default();
    kernel.adjust((13, 15), 7, rules.ares_form());
    assert_eq!(
        sim.houses[&russians].spatial_threat_values(),
        kernel.values(),
        "the rebuild skips the stray tank"
    );
    let before = all_grids(&sim);
    assert!(
        sim.houses[&americans]
            .spatial_threat_values()
            .iter()
            .any(|value| *value != 0)
    );
    sim.change_owner_by_mind_control(stray, russians, &rules, Some(&registry), &mut effects);
    assert_eq!(sim.substrate.entities.get(stray).unwrap().owner(), russians);
    assert_eq!(all_grids(&sim), before, "the owner change writes nowhere");
    // Foot ChangeOwner then stores the tank's own cell in Foot+55C, with no
    // threat write, so the tank's threat now sits on no grid.
    let threat_cell = |sim: &Simulation| {
        sim.substrate
            .entities
            .get(stray)
            .unwrap()
            .navigation
            .neighbor_state()
            .cell()
    };
    assert_eq!(threat_cell(&sim), (16, 15));
    // The game plays on. A standing tank has no cell process (PerCell), so
    // the next frame writes no threat either.
    let grid = path_grid_snapshot(&sim.map.path_grid).unwrap();
    let commands = sim.take_due_commands();
    sim.advance_tick(&commands, Some(&rules), Some(&grid), Some(&registry), 67);
    assert_eq!(threat_cell(&sim), (16, 15));
    assert_eq!(all_grids(&sim), before, "the frame writes nowhere");
    // The next rebuild finds the tank at its own cell: the Americans' grid
    // gains its kernel, and the Russians' grid is the one the game kept.
    let mut americans_grid = HouseSpatialThreat::default();
    for cell in [(20, 20), (16, 15)] {
        americans_grid.adjust(cell, 7, rules.ares_form());
    }
    for (owner, expected) in [
        (americans, americans_grid.values().to_vec()),
        (russians, kernel.values().to_vec()),
    ] {
        rebuild_house_spatial_threat(
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.house_alliances,
            &mut sim.houses,
            sim.map.resolved_terrain.as_ref(),
            owner,
            &rules,
        );
        assert_eq!(
            sim.houses[&owner].spatial_threat_values(),
            expected,
            "{}",
            sim.interner.resolve(owner)
        );
    }
}
