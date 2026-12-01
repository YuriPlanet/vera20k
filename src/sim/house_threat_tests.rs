//! Native kernel/index execution plus production lifecycle integration.
//! Lifecycle fixtures supply accepted type and physical-position prestates;
//! they do not claim a full native scenario run. Arithmetic expectations come
//! from original56BC50/4FA2E0 execution, never from this Rust kernel.
use super::*;
use crate::sim::house_state::HouseState;
use crate::sim::world::PlacementEvidence;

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
        .get_mut(id)
        .unwrap()
        .cached_spatial_threat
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
        .adjust_spatial_threat((13, 15), 7, rules.ares_form())
        .unwrap();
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

/// Stock only: Ares 3.0 ThreatPosedEstimates_GetIndex `1005D4A0` (hook
/// `0x0056BC54`) writes row 559 away from the cell read back here.
#[test]
fn large_map_house_threat_keeps_high_coordinate_kernel_and_cleanup() {
    let mut grid = HouseSpatialThreat::default();
    grid.configure(crate::map::cell_index::CellGrid::Extended);
    grid.adjust((642, 559), 100, false).unwrap();
    assert!(grid.at((642, 559)).unwrap() > 0);
    assert_eq!(grid.at((130, 560)).unwrap(), 0, "no old-stride alias");
    grid.adjust((642, 559), -100, false).unwrap();
    assert!(grid.values().iter().all(|value| *value == 0));
    grid.adjust((1023, 1023), 100, false).unwrap();
    assert!(grid.at((1023, 1023)).unwrap() > 0);
    assert!(grid.adjust((1024, 1024), 100, false).is_err());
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
        .adjust_spatial_threat((642, 559), 100, false)
        .unwrap();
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
            grid.adjust(cell, 7, false).unwrap();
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
    let grid = sim
        .houses
        .get(&owner)
        .unwrap()
        .spatial_threat_values()
        .to_vec();
    assert!(!grid.is_empty());

    let copy = sim.presentation_copy(None, None);

    let copied = copy.houses.get(&owner).unwrap();
    assert!(copied.spatial_threat_values().is_empty());
    assert_eq!(
        sim.houses.get(&owner).unwrap().spatial_threat_values(),
        grid
    );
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
