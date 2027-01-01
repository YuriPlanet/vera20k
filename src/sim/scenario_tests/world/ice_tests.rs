//! Firestorm ice on a synthetic snow grid (docs/en/ts-ice.md).

use super::*;
use crate::map::resolved_terrain::IceTiles;
use crate::rules::ini_parser::IniFile;
use crate::rules::terrain_rules::LandType;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::movement::ground_pose::position_world_coord;
use crate::sim::occupancy::CellListInsertion;
use crate::sim::vision_fixtures::FogStateFixtures;
use crate::sim::world::ice::*;

/// Ice1/2/3Set, WaterSet and ShorePieces, apart so no window overlaps.
const TILES: IceTiles = IceTiles {
    ice: [100, 200, 300],
    water: 20,
    shore: 400,
};

fn rules() -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(
        "[General]\nIceCrackingWeight=2\nIceBreakingWeight=4\n\
         [AudioVisual]\nIceGrowthRate=1\nIceSolidifyFrameTime=500\n\
         [VehicleTypes]\n0=LIGHT\n1=HEAVY\n\
         [LIGHT]\nStrength=100\nWeight=2\n[HEAVY]\nStrength=100\nWeight=4\n",
    ))
    .unwrap()
}

/// A 12x12 grid of Ice1's solid tile, running ice when `ice` is set.
fn snow(ice: bool) -> Simulation {
    let mut sim = Simulation::new();
    crate::sim::world::lifecycle_tests::install_common_raw_terrain(&mut sim, 12, 12, 0, None);
    let terrain = sim.test_parts_mut().map.resolved_terrain.as_mut().unwrap();
    if ice {
        terrain.test_install_ice_catalog(TILES);
    }
    for y in 0..12 {
        for x in 0..12 {
            terrain.set_ice_tile((x, y), TILES.ice[0], true);
            terrain.recalc_ice_cell((x, y));
        }
    }
    let owner = sim.test_parts_mut().interner.intern("Americans");
    sim.test_parts_mut()
        .houses
        .register(HouseState::new(owner, 0, None, false, 0, 10));
    sim.test_parts_mut().session.set_ice_growth(1);
    sim.test_parts_mut().session.set_binary_frame_for_test(10);
    sim
}

/// A unit of `kind` facing north on the ground of `cell`.
fn place(sim: &mut Simulation, id: u64, kind: &str, cell: (u16, u16)) {
    let owner = sim.test_parts_mut().interner.intern("Americans");
    let mut entity = GameEntity::test_default(id, kind, "Americans", cell.0, cell.1);
    entity.set_type_ref_for_test(sim.test_parts_mut().interner.intern(kind));
    entity.set_owner_for_test(owner);
    sim.test_parts_mut().substrate.entities.insert(entity);
    let status = sim
        .test_parts_mut()
        .substrate
        .entities
        .status_mut_for_test(id)
        .unwrap();
    status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
    status
        .lifecycle_mut_for_test()
        .set_object_alive_for_test(true);
    sim.test_parts_mut().substrate.occupancy.add(
        cell.0,
        cell.1,
        id,
        MovementLayer::Ground,
        None,
        CellListInsertion::PrependNonBuilding,
    );
}

fn tile(sim: &Simulation, cell: (u16, u16)) -> (i32, u8) {
    let cell = sim
        .test_parts()
        .map
        .resolved_terrain
        .as_ref()
        .unwrap()
        .cell(cell.0, cell.1)
        .unwrap();
    (cell.final_tile_index, cell.land_type)
}

fn arrive(sim: &mut Simulation, rules: &RuleSet, id: u64) {
    sim.unit_arrival_ice(id, rules, None, &mut FrameEffects::default());
}

fn set_patch(sim: &mut Simulation, rules: &RuleSet, weak: bool) {
    for width in 12..512 {
        sim.test_parts_mut().session.set_map_width_for_test(width);
        let seed = sim.session().ice_layout_seed();
        if rules
            .general
            .ice
            .strength_pattern(seed)
            .unwrap()
            .is_weak(5, 5)
            == weak
        {
            return;
        }
    }
    panic!("no suitable ice patch");
}

#[test]
fn the_breaking_weight_opens_only_the_occupied_ice_at_a_bank_on_risk_maps() {
    for variable in [false, true] {
        let mut rules = rules();
        rules.general.ice.variable_strength = variable;
        let mut sim = snow(true);
        let terrain = sim.test_parts_mut().map.resolved_terrain.as_mut().unwrap();
        terrain.set_ice_tile((5, 4), TILES.shore, true);
        place(&mut sim, 1, "HEAVY", (5, 5));
        arrive(&mut sim, &rules, 1);
        assert_eq!(sim.entities().get(1).unwrap().sinking().is_ice(), variable);
        assert_eq!(tile(&sim, (5, 5)).1 == LandType::Water.as_index(), variable);
        assert_eq!(tile(&sim, (5, 4)).0, TILES.shore);
        assert_eq!(tile(&sim, (6, 5)).1, LandType::Ice.as_index());
    }
}

#[test]
fn weak_patches_survive_a_cold_or_live_player_load_with_a_different_seed() {
    use crate::sim::rng::MainRng;
    use crate::sim::snapshot::GameSnapshot;
    use crate::sim::world::SnapshotProcessState;

    let rules = staged_ice();
    let mut sim = snow(true);
    sim.test_parts_mut()
        .session
        .set_map_name_for_test("ICE.MAP".to_owned());
    sim.test_parts_mut().session.set_seed_for_test(93);
    set_patch(&mut sim, &rules, true);
    let layout = sim.session().ice_layout_seed();
    let bytes = GameSnapshot::save_validated(&sim, 17, 18, "ice", 0);
    let live = Simulation::with_seed(23);
    let cold = MainRng::new(79);
    for (process, seed) in [
        (SnapshotProcessState::Cold(&cold), 0),
        (SnapshotProcessState::Live(&live), 23),
    ] {
        let mut loaded = GameSnapshot::load_validated(&bytes, 17, 18, "ICE.MAP")
            .unwrap()
            .sim;
        // Player loads bind the map separately from the saved simulation.
        *loaded.resolved_terrain_mut_for_test() = sim.resolved_terrain().cloned();
        loaded.retain_player_load_process_for_test(process);
        loaded.restore_after_snapshot_load().unwrap();
        assert_eq!(loaded.session().seed(), seed);
        if seed == 0 {
            loaded.initialize_random_number_system(31);
        }
        assert_eq!(loaded.session().ice_layout_seed(), layout);
        place(&mut loaded, 1, "MTNK", (5, 5));
        // A 1.5% draw only sinks the Grizzly on a weak patch.
        let draw = 3 * crate::util::fixed_math::SimFixed::ONE.to_bits() as u32;
        *loaded.test_parts_mut().scenario_rng =
            crate::sim::rng::SimRng::with_next_draws_for_test(&[draw]);
        arrive(&mut loaded, &rules, 1);
        assert!(loaded.entities().get(1).unwrap().sinking().is_ice());
    }
}

#[test]
fn variable_ice_collapse_uses_vehicle_weight_and_doubles_on_weak_or_cracked_ice() {
    use crate::sim::rng::SimRng;
    use crate::util::fixed_math::SimFixed;

    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nVeraIceRisk=yes\nIceCrackingWeight=2\nIceBreakingWeight=6\n\
         [VehicleTypes]\n0=MTNK\n1=HTNK\n2=APOC\n3=CUSTOM\n\
         [MTNK]\nWeight=2\n[HTNK]\nWeight=4\n[APOC]\nWeight=5\n[CUSTOM]\nWeight=3.5\n",
    ))
    .unwrap();
    let cell = (5, 5);
    let roll_range = 200 * SimFixed::ONE.to_bits() as u32;
    for (weak, cracked) in [(false, false), (true, false), (false, true), (true, true)] {
        for (kind, normal_percent) in [
            ("MTNK", 1.0),
            ("HTNK", 2.0),
            ("APOC", 2.5),
            ("CUSTOM", 1.75),
        ] {
            let percent = if weak || cracked {
                2.0 * normal_percent
            } else {
                normal_percent
            };
            let limit = (f64::from(roll_range) * percent / 100.0) as u32;
            for (draw, sinks) in [(limit - 1, true), (limit, false)] {
                let mut sim = snow(true);
                set_patch(&mut sim, &rules, weak);
                if cracked {
                    let terrain = sim.test_parts_mut().map.resolved_terrain.as_mut().unwrap();
                    terrain.set_ice_tile((5, 5), TILES.ice[0] + 16, true);
                    terrain.recalc_ice_cell((5, 5));
                }
                place(&mut sim, 1, kind, cell);
                // The upper bound must be rejected, then the boundary draw decides.
                *sim.test_parts_mut().scenario_rng =
                    SimRng::with_next_draws_for_test(&[roll_range, draw]);
                arrive(&mut sim, &rules, 1);
                let unit = sim.entities().get(1).unwrap();
                assert_eq!(
                    unit.sinking().is_ice(),
                    sinks,
                    "{kind} {weak} {cracked} {draw}"
                );
                assert_eq!(tile(&sim, cell).1 == LandType::Water.as_index(), sinks);
                assert_eq!(
                    TILES.is_cracked(tile(&sim, cell).0),
                    !sinks && (weak || cracked)
                );
            }
        }
    }
}

#[test]
fn heavy_ships_cut_slowly_and_a_channel_only_refreezes_after_the_ship_leaves() {
    use crate::rules::locomotor_type::SpeedType;
    use crate::util::fixed_math::SimFixed;

    let mut ini = String::from(
        "[General]\nVeraIceRisk=yes\n[AudioVisual]\nIceGrowthRate=4\n\
         [Ice]\nFloat=0%\n[Water]\nFloat=100%\n[Beach]\nFloat=0%\nFloatBeach=100%\n\
         [VehicleTypes]\n0=DEST\n1=HYD\n2=DLPH\n3=CARRIER\n",
    );
    for (kind, weight) in [("DEST", 3), ("HYD", 2), ("DLPH", 1), ("CARRIER", 5)] {
        ini.push_str(&format!(
            "[{kind}]\nWeight={weight}\nNaval=yes\nStrength=100\nSpeedType=Float\n\
             MovementZone=Water\nLocomotor={{2BEA74E1-7CCA-11d3-BE14-00104B62A16C}}\n"
        ));
    }
    let rules = RuleSet::from_ini(&IniFile::from_str(&ini)).unwrap();
    for (kind, cuts) in [
        ("DEST", true),
        ("HYD", false),
        ("DLPH", false),
        ("CARRIER", true),
    ] {
        let speed = rules.object(kind).unwrap().speed_type;
        assert_eq!(
            rules
                .general
                .ice
                .naval_production_speed(rules.object(kind).unwrap()),
            SpeedType::Float
        );
        let cost = |land| {
            rules
                .terrain_rules
                .row(land)
                .speed_costs
                .speed_multiplier_for(speed)
        };
        assert_eq!(cost(LandType::Water), SimFixed::ONE);
        assert_eq!(cost(LandType::Beach), SimFixed::ZERO);
        assert_eq!(speed == SpeedType::Float, !cuts);
        let ice_speed = cost(LandType::Ice);
        assert_eq!(
            ice_speed,
            if cuts {
                SimFixed::from_num(0.4)
            } else {
                SimFixed::ZERO
            }
        );

        let mut sim = snow(true);
        let grid = sim.test_parts_mut().map.resolved_terrain.as_mut().unwrap();
        grid.cell_mut_for_test(5, 5).unwrap().legacy_ice_byte = 1;
        place(&mut sim, 1, kind, (5, 5));
        sim.cut_ship_channel(1, (5, 6), &rules, None, &mut FrameEffects::default());
        assert_eq!(tile(&sim, (4, 5)).1, LandType::Ice.as_index());
        assert_eq!(tile(&sim, (6, 5)).1, LandType::Ice.as_index());
        arrive(&mut sim, &rules, 1);
        assert!(!sim.entities().get(1).unwrap().sinking().is_active());
        assert_eq!(tile(&sim, (5, 5)).1 == LandType::Water.as_index(), cuts);
        assert_eq!(tile(&sim, (5, 4)).1, LandType::Ice.as_index());
        if !cuts {
            assert!(sim.map_for_test().ice_cracks_for_test().is_empty());
            continue;
        }
        assert_eq!(
            sim.map_for_test().ice_cracks_for_test(),
            [CrackedIce::new_for_test((5, 5), 3610)]
        );
        sim.tick_ice_growth_for_test(&rules);
        sim.test_parts_mut().session.set_binary_frame_for_test(3611);
        sim.solidify_ice_for_test(&rules);
        assert_eq!(tile(&sim, (5, 5)).1, LandType::Water.as_index());
        sim.test_parts_mut().substrate.occupancy.remove(5, 5, 1);
        sim.test_parts_mut().session.set_binary_frame_for_test(3702);
        sim.solidify_ice_for_test(&rules);
        assert_eq!(tile(&sim, (5, 5)).1, LandType::Ice.as_index());
        assert!(sim.map_for_test().ice_cracks_for_test().is_empty());

        // A bend crosses cells that never get a full arrival callback.
        // One elbow keeps a diagonal connected without widening it.
        let mut bend = snow(true);
        place(&mut bend, 1, kind, (6, 5));
        bend.cut_ship_channel(1, (5, 6), &rules, None, &mut FrameEffects::default());
        for cell in [(6, 5), (5, 5)] {
            assert_eq!(tile(&bend, cell).1, LandType::Water.as_index());
        }
        assert_eq!(tile(&bend, (6, 6)).1, LandType::Ice.as_index());
        assert_eq!(tile(&bend, (7, 4)).1, LandType::Ice.as_index());
    }
}

fn icebreaker_rules(timing: &str) -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(&format!(
        "[General]\nVeraIceRisk=yes\nIceCrackingWeight=2\nIceBreakingWeight=6\n\
         [AudioVisual]\nIceSolidifyFrameTime=832\n{timing}\n\
         [VehicleTypes]\n0=DEST\n1=MTNK\n2=HTNK\n3=APOC\n\
         [DEST]\nWeight=3\nNaval=yes\nStrength=100\nSpeedType=Float\n\
         MovementZone=Water\nLocomotor={{2BEA74E1-7CCA-11d3-BE14-00104B62A16C}}\n\
         [MTNK]\nWeight=2\n[HTNK]\nWeight=4\n[APOC]\nWeight=5\n"
    )))
    .unwrap()
}

fn staged_ice() -> RuleSet {
    icebreaker_rules("IceGrowthRate=2.0825\nVeraThinIceFrames=625")
}

fn recover_at(sim: &mut Simulation, rules: &RuleSet, frame: u32) {
    sim.test_parts_mut()
        .session
        .set_binary_frame_for_test(frame);
    sim.solidify_ice_for_test(rules);
}

fn cut_crossing(sim: &mut Simulation, rules: &RuleSet) {
    let grid = sim.test_parts_mut().map.resolved_terrain.as_mut().unwrap();
    grid.cell_mut_for_test(5, 5).unwrap().legacy_ice_byte = 1;
    place(sim, 1, "DEST", (5, 5));
    sim.cut_ship_channel(1, (5, 6), rules, None, &mut FrameEffects::default());
    sim.test_parts_mut().substrate.occupancy.remove(5, 5, 1);
}

#[test]
fn new_ice_uses_the_last_part_of_the_opening_timer_and_restarts_if_broken() {
    let rules = staged_ice();
    let mut sim = snow(true);
    cut_crossing(&mut sim, &rules);
    let cell = (5, 5);
    recover_at(&mut sim, &rules, 1259);
    assert_eq!(tile(&sim, cell).1, LandType::Water.as_index());
    recover_at(&mut sim, &rules, 1260);
    assert_eq!(
        tile(&sim, cell),
        (TILES.thin_ice_tile(), LandType::Ice.as_index())
    );
    recover_at(&mut sim, &rules, 1884);
    assert_eq!(tile(&sim, cell).0, TILES.thin_ice_tile());

    // The ship returns just before the tile would have hardened.
    sim.cut_ship_channel(1, (5, 6), &rules, None, &mut FrameEffects::default());
    assert_eq!(sim.map_for_test().ice_cracks_for_test().len(), 1);
    for frame in [1885, 3133] {
        recover_at(&mut sim, &rules, frame);
        assert_eq!(tile(&sim, cell).1, LandType::Water.as_index());
    }
    for frame in [3134, 3758] {
        recover_at(&mut sim, &rules, frame);
        assert_eq!(tile(&sim, cell).0, TILES.thin_ice_tile());
    }
    recover_at(&mut sim, &rules, 3759);
    assert!(TILES.is_base(tile(&sim, cell).0));
    assert!(sim.map_for_test().ice_cracks_for_test().is_empty());
}

#[test]
fn a_parked_ship_defers_both_phases_without_shortening_the_thin_stage() {
    let rules = staged_ice();
    let mut sim = snow(true);
    let cell = (5, 5);
    sim.test_parts_mut()
        .map
        .resolved_terrain
        .as_mut()
        .unwrap()
        .cell_mut_for_test(5, 5)
        .unwrap()
        .legacy_ice_byte = 1;
    place(&mut sim, 1, "DEST", cell);
    sim.cut_ship_channel(1, (5, 6), &rules, None, &mut FrameEffects::default());
    recover_at(&mut sim, &rules, 1260);
    assert_eq!(tile(&sim, cell).1, LandType::Water.as_index());
    sim.test_parts_mut().substrate.occupancy.remove(5, 5, 1);
    recover_at(&mut sim, &rules, 1351);
    assert_eq!(tile(&sim, cell).0, TILES.thin_ice_tile());
    recover_at(&mut sim, &rules, 1975);
    assert_eq!(tile(&sim, cell).0, TILES.thin_ice_tile());
    recover_at(&mut sim, &rules, 1976);
    assert!(TILES.is_base(tile(&sim, cell).0));
}

#[test]
fn only_ground_reservations_hold_a_channel_open_before_a_ship_arrives() {
    use crate::sim::occupancy::VEHICLE_OCCUPATION_BIT;

    let rules = staged_ice();
    let mut sim = snow(true);
    cut_crossing(&mut sim, &rules);
    let raw = sim.test_parts_mut().substrate.raw_cell_occupation;
    raw.mark_ground(5, 5, VEHICLE_OCCUPATION_BIT);
    recover_at(&mut sim, &rules, 1260);
    assert_eq!(tile(&sim, (5, 5)).1, LandType::Water.as_index());
    let raw = sim.test_parts_mut().substrate.raw_cell_occupation;
    raw.clear_ground(5, 5, VEHICLE_OCCUPATION_BIT);
    raw.mark_deck(5, 5, VEHICLE_OCCUPATION_BIT);
    recover_at(&mut sim, &rules, 1351);
    assert_eq!(tile(&sim, (5, 5)).0, TILES.thin_ice_tile());
}

#[test]
fn new_ice_checks_weight_once_without_stacking_weak_terrain_or_resetting_on_survival() {
    use crate::sim::rng::SimRng;
    use crate::util::fixed_math::SimFixed;

    let rules = staged_ice();
    for weak in [false, true] {
        for (kind, percent) in [("MTNK", 4), ("HTNK", 8), ("APOC", 10)] {
            let limit = (200 * SimFixed::ONE.to_bits() as u32) / 100 * percent;
            for (draw, falls) in [(limit - 1, true), (limit, false)] {
                let mut sim = snow(true);
                set_patch(&mut sim, &rules, weak);
                cut_crossing(&mut sim, &rules);
                recover_at(&mut sim, &rules, 1260);
                place(&mut sim, 2, kind, (5, 5));
                *sim.test_parts_mut().scenario_rng = SimRng::with_next_draws_for_test(&[draw]);
                arrive(&mut sim, &rules, 2);
                assert_eq!(
                    sim.entities().get(2).unwrap().sinking().is_ice(),
                    falls,
                    "{kind} weak={weak} draw={draw}"
                );
                assert_eq!(tile(&sim, (5, 5)).1 == LandType::Water.as_index(), falls);
                if !falls {
                    assert_eq!(tile(&sim, (5, 5)).0, TILES.thin_ice_tile());
                    recover_at(&mut sim, &rules, 1885);
                    assert!(TILES.is_base(tile(&sim, (5, 5)).0));
                }
            }
        }
    }
}

#[test]
fn a_diagonal_ship_step_into_water_still_cuts_one_connecting_tile() {
    let rules = staged_ice();
    let mut sim = snow(true);
    let terrain = sim.test_parts_mut().map.resolved_terrain.as_mut().unwrap();
    for pos in [(4, 4), (5, 5)] {
        terrain.set_ice_tile(pos, TILES.ice[0] + 63, true);
        terrain.recalc_ice_cell(pos);
    }
    assert!(terrain.ship_step_touches_ice((4, 4), (5, 5)));
    place(&mut sim, 1, "DEST", (5, 5));
    place(&mut sim, 2, "MTNK", (4, 5));
    sim.cut_ship_channel(1, (4, 4), &rules, None, &mut FrameEffects::default());
    assert_eq!(tile(&sim, (4, 5)).1, LandType::Ice.as_index());
    assert_eq!(tile(&sim, (5, 4)).1, LandType::Water.as_index());
    assert!(!sim.entities().get(2).unwrap().sinking().is_ice());
    // Repeating the turn uses the existing channel.
    sim.cut_ship_channel(1, (4, 4), &rules, None, &mut FrameEffects::default());
    assert_eq!(tile(&sim, (4, 5)).1, LandType::Ice.as_index());
    assert!(sim.map_for_test().ice_cracks_for_test().is_empty());
}

#[test]
fn a_map_using_floatbeach_keeps_its_own_ships_and_costs() {
    use crate::rules::locomotor_type::SpeedType;
    use crate::util::fixed_math::SimFixed;
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nVeraIceRisk=yes\n[Beach]\nFloat=0%\nFloatBeach=75%\n\
         [VehicleTypes]\n0=DEST\n1=LANDER\n\
         [DEST]\nWeight=3\nNaval=yes\nSpeedType=Float\nMovementZone=Water\n\
         Locomotor={2BEA74E1-7CCA-11d3-BE14-00104B62A16C}\n\
         [LANDER]\nWeight=1\nNaval=yes\nSpeedType=FloatBeach\nMovementZone=Amphibious\n\
         Locomotor={2BEA74E1-7CCA-11d3-BE14-00104B62A16C}\n",
    ))
    .unwrap();
    assert!(!rules.general.ice.ship_channels);
    assert_eq!(rules.object("DEST").unwrap().speed_type, SpeedType::Float);
    assert_eq!(
        rules
            .general
            .ice
            .naval_production_speed(rules.object("LANDER").unwrap()),
        SpeedType::FloatBeach
    );
    assert_eq!(
        rules
            .terrain_rules
            .row(LandType::Beach)
            .speed_costs
            .speed_multiplier_for(SpeedType::FloatBeach),
        SimFixed::from_num(0.75)
    );
    let mut sim = snow(true);
    place(&mut sim, 1, "LANDER", (5, 5));
    sim.cut_ship_channel(1, (5, 6), &rules, None, &mut FrameEffects::default());
    assert!(TILES.is_base(tile(&sim, (5, 5)).0));
}

#[test]
fn an_isolated_or_shoreline_tile_can_fully_harden_again() {
    let rules = staged_ice();
    for shore in [false, true] {
        let mut sim = snow(true);
        let terrain = sim.test_parts_mut().map.resolved_terrain.as_mut().unwrap();
        for p in [(4, 5), (5, 4), (6, 5), (5, 6)] {
            let id = if shore && p == (4, 5) {
                TILES.shore
            } else {
                TILES.ice[0] + 63
            };
            terrain.set_ice_tile(p, id, true);
        }
        cut_crossing(&mut sim, &rules);
        recover_at(&mut sim, &rules, 1260);
        assert_eq!(tile(&sim, (5, 5)).0, TILES.thin_ice_tile());
        recover_at(&mut sim, &rules, 1885);
        let (id, land) = tile(&sim, (5, 5));
        assert!(TILES.is_crackable(id) && id != TILES.thin_ice_tile());
        assert_eq!(land, LandType::Ice.as_index());
        assert!(sim.map_for_test().ice_cracks_for_test().is_empty());
    }
}

#[test]
fn staged_recovery_bounds_the_thin_duration_and_leaves_permanent_water_open() {
    for (rate, frames, expected) in [(0, 20, 0), (1, -1, 0), (1, 999, 900)] {
        let rules = icebreaker_rules(&format!("IceGrowthRate={rate}\nVeraThinIceFrames={frames}"));
        assert_eq!(rules.general.ice.thin_ice_frames, expected);
    }
    let mut sim = snow(true);
    let rules = staged_ice();
    place(&mut sim, 1, "DEST", (5, 5));
    sim.cut_ship_channel(1, (5, 6), &rules, None, &mut FrameEffects::default());
    recover_at(&mut sim, &rules, 4000);
    assert_eq!(tile(&sim, (5, 5)).1, LandType::Water.as_index());
    assert!(sim.map_for_test().ice_cracks_for_test().is_empty());
}

#[test]
fn heavy_units_crack_then_break_the_ice_and_what_stood_there_sinks() {
    let rules = rules();
    // A snow map without the ice sets: no draw, no tile write, no list.
    let mut sim = snow(false);
    place(&mut sim, 1, "HEAVY", (5, 5));
    let rng = sim.test_parts().scenario_rng.native_state_hex();
    arrive(&mut sim, &rules, 1);
    assert_eq!(sim.test_parts().scenario_rng.native_state_hex(), rng);
    assert_eq!(tile(&sim, (5, 5)).0, TILES.ice[0]);
    assert!(sim.map_mut_for_test().ice_cracks_for_test().is_empty());
    assert!(
        !sim.test_parts_mut()
            .substrate
            .entities
            .get(1)
            .unwrap()
            .sinking()
            .is_active()
    );

    let mut sim = snow(true);
    place(&mut sim, 1, "LIGHT", (5, 5));
    arrive(&mut sim, &rules, 1);
    assert!(TILES.is_cracked(tile(&sim, (5, 5)).0));
    assert_eq!(
        sim.map_for_test().ice_cracks_for_test(),
        [CrackedIce::new_for_test((5, 5), 510)]
    );
    assert!(
        !sim.test_parts_mut()
            .substrate
            .entities
            .get(1)
            .unwrap()
            .sinking()
            .is_active()
    );

    // Facing north breaks the 2x2 footprint stepping north-east.
    place(&mut sim, 2, "HEAVY", (5, 5));
    let before = position_world_coord(
        &sim.test_parts_mut()
            .substrate
            .entities
            .get(2)
            .unwrap()
            .position,
    );
    arrive(&mut sim, &rules, 2);
    for cell in [(5, 5), (5, 4), (6, 5), (6, 4)] {
        let (tile, land) = tile(&sim, cell);
        assert!(TILES.is_edge_piece(tile), "{cell:?} {tile}");
        assert_eq!(land, LandType::Water.as_index(), "{cell:?}");
    }
    assert_eq!(tile(&sim, (4, 5)).1, LandType::Ice.as_index());
    for id in [1, 2] {
        let sinking = sim
            .test_parts_mut()
            .substrate
            .entities
            .get(id)
            .unwrap()
            .sinking();
        assert!(sinking.is_active() && sinking.is_ice(), "{id}");
    }

    // The hull drifts three leptons north and nine down per frame.
    assert!(!sim.tick_ship_sinking(2, &rules, None, &mut FrameEffects::default()));
    let after = position_world_coord(
        &sim.test_parts_mut()
            .substrate
            .entities
            .get(2)
            .unwrap()
            .position,
    );
    assert_eq!(
        (after.x, after.y, after.z),
        (before.x, before.y - 3, before.z - 9)
    );
}

#[test]
fn bundled_ice_slows_the_whole_sink_without_extending_the_drift() {
    let rules = rules();
    // Entry can happen on any frame of the five-step motion.
    for start in 10..15 {
        let mut sim = snow(true);
        sim.resolved_terrain_mut_for_test()
            .as_mut()
            .unwrap()
            .test_install_bundled_ice_catalog(TILES);
        sim.test_parts_mut()
            .session
            .set_binary_frame_for_test(start);
        place(&mut sim, 1, "HEAVY", (5, 5));
        arrive(&mut sim, &rules, 1);
        assert!(sim.entities().get(1).unwrap().sinking().is_ice());
        let coord =
            |sim: &Simulation| position_world_coord(&sim.entities().get(1).unwrap().position);
        let before = coord(&sim);
        let mut previous = before;
        for elapsed in 1..=112 {
            sim.test_parts_mut()
                .session
                .set_binary_frame_for_test(start + elapsed - 1);
            let gone = sim.tick_ship_sinking(1, &rules, None, &mut FrameEffects::default());
            assert_eq!(gone, elapsed == 112, "start {start}, step {elapsed}");
            assert_eq!(sim.entities().is_object_alive(1), !gone);
            if gone {
                // The turn queues the dead hull for end-of-frame removal.
                assert!(
                    sim.test_parts()
                        .substrate
                        .pending_delete
                        .contains_object(&1)
                );
                break;
            }
            let now = coord(&sim);
            assert!(now.z < previous.z && now.y < previous.y);
            if elapsed % 5 == 0 {
                let steps = (elapsed / 5) as i32;
                assert_eq!(now.x, before.x);
                assert_eq!(now.y, before.y - 6 * steps);
                assert_eq!(now.z, before.z - 18 * steps);
            }
            previous = now;
        }
    }
}

/// VERA deviation (docs/en/ts-ice.md): a heavy hull on open water breaks
/// nothing, though the water and the ice beside it make a breakable
/// footprint.
#[test]
fn a_heavy_unit_on_open_water_breaks_no_ice() {
    let rules = rules();
    let mut sim = snow(true);
    sim.test_parts_mut()
        .map
        .resolved_terrain
        .as_mut()
        .unwrap()
        .set_ice_tile((5, 5), TILES.water, true);
    place(&mut sim, 1, "HEAVY", (5, 5));
    let rng = sim.test_parts().scenario_rng.native_state_hex();
    arrive(&mut sim, &rules, 1);
    assert_eq!(sim.test_parts().scenario_rng.native_state_hex(), rng);
    assert_eq!(tile(&sim, (5, 5)).0, TILES.water);
    assert_eq!(tile(&sim, (6, 4)).0, TILES.ice[0]);
    assert!(
        !sim.test_parts_mut()
            .substrate
            .entities
            .get(1)
            .unwrap()
            .sinking()
            .is_active()
    );
}

#[test]
fn cracked_ice_freezes_once_its_solidify_frame_has_passed() {
    let rules = rules();
    let mut sim = snow(true);
    place(&mut sim, 1, "LIGHT", (5, 5));
    arrive(&mut sim, &rules, 1);
    assert_eq!(sim.map_mut_for_test().ice_cracks_for_test().len(), 1);

    sim.test_parts_mut().session.set_binary_frame_for_test(510);
    sim.solidify_ice_for_test(&rules);
    assert!(TILES.is_cracked(tile(&sim, (5, 5)).0));
    assert_eq!(sim.map_mut_for_test().ice_cracks_for_test().len(), 1);

    sim.test_parts_mut().session.set_binary_frame_for_test(511);
    sim.solidify_ice_for_test(&rules);
    let (frozen, land) = tile(&sim, (5, 5));
    assert!(TILES.is_crackable(frozen), "{frozen}");
    assert_eq!(land, LandType::Ice.as_index());
    assert!(sim.map_for_test().ice_cracks_for_test().is_empty());
}

#[test]
fn growth_refreezes_ice_water_each_time_its_timer_runs_out() {
    let rules = rules();
    let mut sim = snow(true);
    // An ice/water edge piece on a cell the map lets grow ice.
    let open = TILES.ice[0] + 0x20;
    let thaw = |sim: &mut Simulation| {
        let terrain = sim.test_parts_mut().map.resolved_terrain.as_mut().unwrap();
        terrain.set_ice_tile((5, 5), open, true);
        terrain.recalc_ice_cell((5, 5));
        terrain.cell_mut_for_test(5, 5).unwrap().legacy_ice_byte = 1;
    };
    thaw(&mut sim);
    assert_eq!(tile(&sim, (5, 5)).1, LandType::Water.as_index());

    // The constructor's timer has run out: grow now, then every 900 frames.
    sim.tick_ice_growth_for_test(&rules);
    assert_eq!(tile(&sim, (5, 5)).1, LandType::Ice.as_index());

    thaw(&mut sim);
    sim.test_parts_mut().session.set_binary_frame_for_test(909);
    sim.tick_ice_growth_for_test(&rules);
    assert_eq!(tile(&sim, (5, 5)).0, open);

    sim.test_parts_mut().session.set_binary_frame_for_test(910);
    sim.tick_ice_growth_for_test(&rules);
    assert!(TILES.is_crackable(tile(&sim, (5, 5)).0));
}

#[test]
#[ignore = "slow; CI runs it"]
fn ice_lake_grizzly_cracks_the_crossing_and_rhino_sinks() {
    use crate::headless_scenario::{battle_session, load_session};
    use crate::sim::command::Command;
    use crate::skirmish_launch::{AiDifficulty, LaunchCountry};

    let Some((root, _)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let map = "vera-ice-lake.map";
    let launch = battle_session(map, &[(LaunchCountry::Russia, AiDifficulty::Easy)]);
    let mut scene = load_session(&root, map, 17, launch).expect("ordinary bundled skirmish");
    let player = scene.sim().test_parts().session.current_house().unwrap();
    let owner = scene.sim().resolve(player).to_owned();
    let mut drive = |kind, from: (u16, u16), to: (u16, u16)| {
        let runtime = &mut scene.runtime;
        let id = runtime
            .simulation
            .spawn_object(
                kind,
                owner.as_str(),
                from.0,
                from.1,
                0,
                &runtime.resources.rules,
            )
            .unwrap();
        assert!(runtime.apply_command_for_test(
            &owner,
            &Command::Move {
                entity_id: id,
                target_rx: to.0,
                target_ry: to.1,
            }
        ));
        id
    };

    // Start on opposite dry banks so one tank's damage cannot affect the other.
    let crossing = (56, 72);
    let grizzly = drive("MTNK", (55, 72), crossing);
    let rhino = drive("HTNK", (74, 53), (63, 63));
    for _ in 0..180 {
        scene.tick();
        if !scene.sim().map_for_test().ice_cracks_for_test().is_empty()
            && scene
                .sim()
                .entities()
                .get(rhino)
                .is_some_and(|unit| unit.sinking().is_ice())
        {
            break;
        }
    }

    let sim = scene.sim();
    assert!(
        ice_tiles(sim.test_parts().map.resolved_terrain.as_ref())
            .unwrap()
            .is_cracked(tile(sim, crossing).0)
    );
    assert!(!sim.entities().get(grizzly).unwrap().sinking().is_active());
    let rhino = sim.entities().get(rhino).expect("Rhino entering the water");
    assert!(rhino.sinking().is_ice());
    assert_eq!(
        tile(sim, (rhino.position.rx(), rhino.position.ry())).1,
        LandType::Water.as_index()
    );
}

#[test]
#[ignore = "requires the installed Yuri's Revenge assets"]
fn ivan_can_plant_on_ice_leave_and_reload_before_the_crossing_opens() {
    use crate::headless_scenario::{HeadlessScenario, battle_session, load_session};
    use crate::sim::command::Command;
    use crate::sim::snapshot::{GameSnapshot, PlayerSaveCells};
    use crate::sim::world::SnapshotProcessState;
    use crate::skirmish_launch::{AiDifficulty, LaunchCountry};

    let Some((root, _)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let map = "vera-ice-lake.map";
    let launch = battle_session(map, &[(LaunchCountry::Russia, AiDifficulty::Easy)]);
    let mut scene = load_session(&root, map, 17, launch).unwrap();
    let sim = scene.sim();
    let owner = sim
        .resolve(sim.session().current_house().unwrap())
        .to_owned();
    let template = sim.resolved_terrain().unwrap().clone();
    let target = (63, 63);
    let rt = &mut scene.runtime;
    let rules = &rt.resources.rules;
    let ivan = rt
        .simulation
        .spawn_object("IVAN", &owner, 62, 63, 0, rules)
        .unwrap();
    let tank = rt
        .simulation
        .spawn_object("MTNK", &owner, 65, 63, 0, rules)
        .unwrap();
    assert!(!rt.simulation.ivan_ice_target(tank, target, rules));
    assert!(!rt.simulation.ivan_ice_target(ivan, (55, 72), rules));
    assert!(!rt.simulation.ivan_ice_target(ivan, (u16::MAX, 0), rules));
    assert!(rt.simulation.ivan_ice_target(ivan, target, rules));
    let delay = rules.combat_damage.ivan_timed_delay as u32;
    assert!(rt.apply_command_for_test(
        &owner,
        &Command::ForceAttackCell {
            attacker_id: ivan,
            target_rx: target.0,
            target_ry: target.1,
        }
    ));
    for _ in 0..150 {
        scene.tick();
        if scene.sim().sees_ice_charge(target) {
            break;
        }
    }
    assert!(scene.sim().sees_ice_charge(target));
    let planted = scene.sim().session().binary_frame();
    assert!(scene.runtime.apply_command_for_test(
        &owner,
        &Command::Move {
            entity_id: ivan,
            target_rx: 58,
            target_ry: 63,
        }
    ));
    for _ in 0..(delay / 2) {
        scene.tick();
    }

    // Load with the normal map rebinding path. The charge must stay on the
    // sheet when the planter leaves and must keep its original deadline.
    let reload = |scene: &HeadlessScenario| {
        let sim = scene.sim();
        let rules = &scene.runtime.resources.rules;
        let map_hash = scene.map.ini.content_hash();
        let rules_hash = rules.simulation_config_hash();
        let bytes = GameSnapshot::save_validated(sim, map_hash, rules_hash, "ice crossing", 0);
        let snapshot =
            GameSnapshot::load_validated(&bytes, map_hash, rules_hash, sim.session().map_name())
                .unwrap();
        let land = template
            .capture_user_saved_template(sim.resolved_terrain().unwrap())
            .unwrap()
            .user_load_land_values()
            .unwrap();
        let (restored, _) = snapshot
            .restore_player_world(
                SnapshotProcessState::Live(sim),
                rules,
                template.clone(),
                sim.terrain_speed_config().clone(),
                PlayerSaveCells::Saved {
                    land,
                    prepare_assets: &mut |_, _, _| Ok(()),
                },
            )
            .unwrap();
        restored
    };
    let restored = reload(&scene);
    let sim = scene.sim();
    let rules = &scene.runtime.resources.rules;
    assert!(restored.sees_ice_charge(target));
    assert_eq!(
        restored.ice_charge_clocks(rules).collect::<Vec<_>>(),
        sim.ice_charge_clocks(rules).collect::<Vec<_>>()
    );
    scene.runtime.simulation = restored;
    for _ in 0..=delay {
        if scene.sim().session().binary_frame() >= planted + delay {
            break;
        }
        scene.tick();
    }
    assert!(scene.sim().sees_ice_charge(target));
    assert_ne!(tile(scene.sim(), target).1, LandType::Water.as_index());
    scene.tick();
    let sim = scene.sim();
    assert!(!sim.sees_ice_charge(target));
    assert!(!sim.ivan_ice_target(ivan, target, &scene.runtime.resources.rules));
    assert!(sim.entities().is_object_alive(ivan));
    assert!(sim.entities().get(tank).unwrap().sinking().is_ice());
    for y in 59u16..=67 {
        for x in 59u16..=67 {
            let in_blast = x.abs_diff(63).pow(2) + y.abs_diff(63).pow(2) <= 9;
            assert_eq!(
                tile(sim, (x, y)).1 == LandType::Water.as_index(),
                in_blast,
                "{x},{y}"
            );
        }
    }

    // Reload between steps of the five-frame drift. The descent and
    // removal tick must match an uninterrupted crossing.
    for _ in 0..37 {
        scene.tick();
    }
    let sinking = reload(&scene);
    let remaining = |scene: &mut HeadlessScenario| {
        let mut path = Vec::new();
        for _ in 0..112 {
            let sim = scene.sim();
            if !sim.entities().is_object_alive(tank) {
                return path;
            }
            let unit = sim.entities().get(tank).unwrap();
            assert!(unit.sinking().is_ice());
            path.push((
                sim.session().binary_frame(),
                position_world_coord(&unit.position),
            ));
            scene.tick();
        }
        panic!("tank stayed in the water past the end of its descent");
    };
    let expected = remaining(&mut scene);
    assert!(!expected.is_empty());
    scene.runtime.simulation = sinking;
    assert_eq!(remaining(&mut scene), expected);
}

fn naval_ice_rules() -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(
        "[General]\nIceCrackingWeight=2\nIceBreakingWeight=4\n\
         [AudioVisual]\nIceGrowthRate=1\nIceSolidifyFrameTime=500\n\
         [Water]\nFloat=100%\n\
         [Ice]\nTrack=100%\nWheel=100%\nFloat=0%\n\
         [VehicleTypes]\n0=HEAVY\n1=BSUB\n\
         [HEAVY]\nStrength=100\nWeight=4\nSpeedType=Track\nMovementZone=Normal\n\
         [BSUB]\nStrength=100\nWeight=4\nNaval=yes\nSpeedType=Float\nMovementZone=Water\n\
         Speed=4\nLocomotor={2BEA74E1-7CCA-11d3-BE14-00104B62A16C}\n",
    ))
    .unwrap()
}

fn finalize_ice_navigation(sim: &mut Simulation, rules: &RuleSet) {
    let rebuild = sim.take_navigation_requests_land_for_test();
    let mut frame_overlay_removals = Vec::new();
    let _ = {
        let __h_0_playfield_bounds = sim.playfield_bounds();
        let __tp = sim.test_parts_mut();
        crate::sim::world::sim_navigation_rebuild::finalize_frame_overlays_and_navigation(
            __h_0_playfield_bounds,
            &*__tp.substrate.entities,
            &*__tp.interner,
            &mut frame_overlay_removals,
            __tp.map.zone_grid,
            __tp.map.path_grid,
            __tp.map.structure_navigation_cells,
            __tp.map.resolved_terrain,
            __tp.map.bridge_state.as_ref(),
            __tp.map.overlay_grid,
            rules,
            None,
            rebuild,
        )
    };
}

/// Regression test for post-save-load full zone rebuilds (e.g. ice breaking
/// after loading a saved skirmish on Arctic Circle Ice Passages):
/// `restore_user_loaded_land` clears `Cell+0x4C` (`zone_type`) to `GROUND` on
/// every cell to mirror native `CellClass::Load` (`0x00483A12`), leaving
/// `ZoneGrid`'s retained `Map+0x68` plane as the authoritative movement-class
/// owner for untouched cells. A later dynamic zone rebuild must consume those
/// retained classes rather than re-reading zeroed `Cell+0x4C` bytes, or else
/// untouched water becomes `GROUND` and ships inside newly broken ice are
/// trapped in an isolated puddle.
#[test]
fn post_user_load_ice_break_preserves_ocean_water_zones_and_naval_routing() {
    use crate::map::resolved_terrain::zone_class;

    let rules = naval_ice_rules();
    let mut sim = Simulation::new();
    crate::sim::world::lifecycle_tests::install_common_raw_terrain(&mut sim, 12, 12, 0, None);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let span = 12_i32;
    sim.set_playfield_bounds_for_test(Some(crate::map::playfield::PlayfieldBounds {
        base: span,
        off_fc: -span,
        off_100: -span,
        off_104: span * 2,
        off_108: span * 2,
    }));
    sim.set_playfield_size_height_for_test(Some(span));
    let owner = sim.test_parts_mut().interner.intern("Americans");
    sim.test_parts_mut()
        .houses
        .register(HouseState::new(owner, 0, None, true, 0, 10));
    sim.test_parts_mut().session.set_ice_growth(1);
    sim.test_parts_mut().session.set_binary_frame_for_test(10);
    sim.test_parts_mut()
        .session
        .set_current_house_for_test(Some(owner));
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(12, 12);
    sim.fog_mut_for_test().reveal_all_for_owner(owner);

    // Open water across (2..10, 2..10), with a 2x2 ice patch at (5..7, 4..6).
    let open_water = TILES.ice[0] + 0x3f;
    {
        let terrain = sim.test_parts_mut().map.resolved_terrain.as_mut().unwrap();
        terrain.set_land_speed_rules_for_test(&rules.terrain_rules);
        terrain.test_install_ice_catalog(TILES);
        for y in 0..12 {
            for x in 0..12 {
                let is_open_water = (2..10).contains(&x)
                    && (2..10).contains(&y)
                    && !((5..=6).contains(&x) && (4..=5).contains(&y));
                let tile_id = if is_open_water {
                    open_water
                } else {
                    TILES.ice[0]
                };
                terrain.set_ice_tile((x, y), tile_id, true);
                assert!(terrain.recalc_ice_cell((x, y)).is_some());
            }
        }
        assert_eq!(
            terrain.cell(3, 5).unwrap().zone_type,
            zone_class::WATER,
            "initial ocean cell must classify as WATER before save"
        );
    }
    assert!(sim.rebuild_dynamic_navigation(&rules));

    // Simulate a user save/load: ZoneGrid round-trips through its retained
    // Map+0x68 serialization (entering pending_native_load), and
    // restore_user_loaded_land clears Cell+0x4C (`zone_type`) to GROUND.
    let saved_land = {
        let terrain = sim.test_parts().map.resolved_terrain.as_ref().unwrap();
        terrain
            .capture_user_saved_template(terrain)
            .expect("capture saved template")
            .user_load_land_values()
            .expect("saved land values")
    };
    let saved_zones = serde_json::to_string(sim.test_parts_mut().map.zone_grid.as_ref().unwrap())
        .expect("serialize ZoneGrid");
    *sim.test_parts_mut().map.zone_grid =
        Some(serde_json::from_str(&saved_zones).expect("deserialize ZoneGrid"));
    let mut rebuilt = sim
        .test_parts()
        .map
        .resolved_terrain
        .as_ref()
        .unwrap()
        .clone();
    sim.test_parts_mut()
        .map
        .resolved_terrain
        .as_mut()
        .unwrap()
        .restore_user_loaded_land(&saved_land)
        .expect("restore user loaded land");
    // A replay of the loaded match rebuilds its terrain from the map.
    let loaded = sim.test_parts().map.resolved_terrain.as_ref().unwrap();
    assert_ne!(rebuilt.cells().to_vec(), loaded.cells().to_vec());
    assert!(rebuilt.resume_replay_cells(&loaded.replay_cells()));
    assert_eq!(rebuilt.cells().to_vec(), loaded.cells().to_vec());
    assert!(rebuilt.zone_types_cleared_by_user_load());
    assert_eq!(
        sim.test_parts()
            .map
            .resolved_terrain
            .as_ref()
            .unwrap()
            .cell(3, 5)
            .unwrap()
            .zone_type,
        zone_class::GROUND,
        "CellClass::Load clears Cell+0x4C to GROUND"
    );
    assert!(sim.rebuild_dynamic_navigation(&rules));

    // Break the 2x2 ice patch at (5,5) -> (5,5), (5,4), (6,5), (6,4) become Water.
    place(&mut sim, 1, "HEAVY", (5, 5));
    arrive(&mut sim, &rules, 1);
    assert!(sim.navigation_requests_land_for_test());
    finalize_ice_navigation(&mut sim, &rules);

    // Untouched ocean cells must STILL have zone_class::WATER and share a Water
    // zone with the newly broken ice cell (5,5).
    let zones = sim.test_parts().map.zone_grid.as_ref().unwrap();
    assert_eq!(
        zones.base_movement_class_at(3, 5),
        Some(zone_class::WATER),
        "untouched ocean must not revert to GROUND after post-load rebuild"
    );
    assert_eq!(
        zones.base_movement_class_at(8, 5),
        Some(zone_class::WATER),
        "untouched ocean on far side must remain WATER"
    );
    assert_eq!(
        zones.base_movement_class_at(0, 0),
        Some(zone_class::GROUND),
        "untouched ice border remains GROUND"
    );
    assert_eq!(
        zones.base_movement_class_at(5, 5),
        Some(zone_class::WATER),
        "broken ice cell became WATER"
    );
    assert!(
        zones.can_reach(
            MovementZone::Water,
            (5, 5),
            MovementLayer::Ground,
            (3, 5),
            MovementLayer::Ground,
        ),
        "broken ice cell must connect to untouched west ocean"
    );
    assert!(
        zones.can_reach(
            MovementZone::Water,
            (5, 5),
            MovementLayer::Ground,
            (8, 5),
            MovementLayer::Ground,
        ),
        "broken ice cell must connect to untouched east ocean"
    );
    assert_eq!(
        zones.get_zone_id_nonbridge_native((5, 5), MovementZone::Water),
        zones.get_zone_id_nonbridge_native((3, 5), MovementZone::Water),
        "native Water zone IDs must match across broken ice and ocean"
    );

    // A Boomer Submarine standing on the broken ice cell clicking open water at
    // (3, 5) must route directly to (3, 5) rather than clamping to the puddle rim.
    sim.test_parts_mut().substrate.occupancy.remove(5, 5, 1);
    sim.test_parts_mut().substrate.entities.remove(1);
    let bsub = sim
        .spawn_object("BSUB", "Americans", 5, 5, 0, &rules)
        .expect("spawn BSUB on broken ice water");
    let dest = sim
        .cell_click_destination(owner, bsub, (3, 5), false, &rules)
        .expect("naval click resolves");
    assert_eq!(
        dest,
        Some((3, 5)),
        "naval unit on broken ice must navigate into untouched ocean"
    );
}

/// Regression test for fresh-game ice breakage: `publish_ice_run` calls
/// `publish_recalculated_cells` (which updates both `PathGrid` and
/// `ZoneGrid.base_topology.movement_classes`) before `navigation.land_changed()`.
/// At frame end, `NavigationCaches::rebuild_zones` must not early-return on the
/// reuse check when `base_topology.movement_classes` was mutated without yet
/// rebuilding `zone_ids`, `maps`, and `hierarchy`.
#[test]
fn fresh_game_ice_break_merges_separated_water_zones() {
    let rules = naval_ice_rules();
    let mut sim = snow(true);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);

    // West ocean (2..5, 2..10) and east ocean (7..10, 2..10) separated by a
    // 2-column vertical ice barrier at x=5..=6.
    let open_water = TILES.ice[0] + 0x3f;
    {
        let terrain = sim.test_parts_mut().map.resolved_terrain.as_mut().unwrap();
        for y in 2..10 {
            for x in 2..10 {
                let tile_id = if (5..=6).contains(&x) {
                    TILES.ice[0]
                } else {
                    open_water
                };
                terrain.set_ice_tile((x, y), tile_id, true);
                assert!(terrain.recalc_ice_cell((x, y)).is_some());
            }
        }
    }
    assert!(sim.rebuild_dynamic_navigation(&rules));
    assert!(
        !sim.test_parts_mut()
            .map
            .zone_grid
            .as_ref()
            .unwrap()
            .can_reach(
                MovementZone::Water,
                (3, 5),
                MovementLayer::Ground,
                (8, 5),
                MovementLayer::Ground,
            ),
        "ice barrier separates west and east water zones initially"
    );

    // Breaking ice at (5,5) opens (5,5), (5,4), (6,5), (6,4) across the barrier.
    place(&mut sim, 1, "HEAVY", (5, 5));
    arrive(&mut sim, &rules, 1);
    assert!(sim.navigation_requests_land_for_test());
    finalize_ice_navigation(&mut sim, &rules);

    assert!(
        sim.test_parts_mut()
            .map
            .zone_grid
            .as_ref()
            .unwrap()
            .can_reach(
                MovementZone::Water,
                (3, 5),
                MovementLayer::Ground,
                (8, 5),
                MovementLayer::Ground,
            ),
        "breaking the ice channel must rebuild Water zones and connect west/east oceans"
    );
}

#[test]
fn post_user_load_action_40_recalc_clears_user_load_flag_and_expands_zones() {
    use crate::map::playfield::PlayfieldBounds;
    use crate::map::resolved_terrain::zone_class;

    let rules = naval_ice_rules();
    let mut sim = Simulation::new();
    crate::sim::world::lifecycle_tests::install_common_raw_terrain(&mut sim, 12, 12, 0, None);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let initial_bounds = PlayfieldBounds {
        base: 12,
        off_fc: -12,
        off_100: -12,
        off_104: 24,
        off_108: 24,
    };
    sim.set_playfield_bounds_for_test(Some(initial_bounds));
    {
        let terrain = sim.test_parts_mut().map.resolved_terrain.as_mut().unwrap();
        terrain.set_land_speed_rules_for_test(&rules.terrain_rules);
        // Mark cell (9, 9) initially outside playfield in retained ZoneGrid,
        // on Ice (`Wheel=100%` in `naval_ice_rules`) so Action 40 admits it as GROUND.
        let ice_land = crate::sim::pathfinding::passability::LandType::Ice.as_index();
        let ice_costs = terrain.land_speed_costs(i32::from(ice_land));
        let cell = terrain.cell_mut_for_test(9, 9).unwrap();
        cell.land_type = ice_land;
        cell.speed_costs = ice_costs;
        cell.outside_playfield = true;
        cell.zone_type = zone_class::OUTSIDE;
    }
    assert!(sim.rebuild_dynamic_navigation(&rules));
    assert_eq!(
        sim.test_parts()
            .map
            .zone_grid
            .as_ref()
            .unwrap()
            .base_movement_class_at(9, 9),
        Some(zone_class::OUTSIDE)
    );

    // Simulate user save load clearing Cell+0x4C to GROUND.
    let saved_land = {
        let terrain = sim.test_parts().map.resolved_terrain.as_ref().unwrap();
        terrain
            .capture_user_saved_template(terrain)
            .expect("capture saved template")
            .user_load_land_values()
            .expect("saved land values")
    };
    sim.test_parts_mut()
        .map
        .resolved_terrain
        .as_mut()
        .unwrap()
        .restore_user_loaded_land(&saved_land)
        .unwrap();
    assert!(
        sim.test_parts()
            .map
            .resolved_terrain
            .as_ref()
            .unwrap()
            .zone_types_cleared_by_user_load()
    );

    // Action 40 recalculates playfield attributes for every cell, clearing the
    // user-load flag so the subsequent full zone rebuild reads recomputed cells
    // rather than leaving newly admitted cells stuck OUTSIDE.
    sim.test_parts_mut()
        .map
        .resolved_terrain
        .as_mut()
        .unwrap()
        .recalc_playfield_attributes(initial_bounds);
    assert!(
        !sim.test_parts()
            .map
            .resolved_terrain
            .as_ref()
            .unwrap()
            .zone_types_cleared_by_user_load()
    );
    let path_grid = sim.test_parts().map.path_grid.clone().unwrap();
    {
        let __h_0_playfield_bounds = sim.playfield_bounds();
        let __tp = sim.test_parts_mut();
        crate::sim::world::sim_navigation_rebuild::rebuild_zone_grid_full(
            __h_0_playfield_bounds,
            __tp.map.zone_grid,
            __tp.map.path_grid,
            __tp.map.resolved_terrain.as_ref(),
            __tp.map.bridge_state.as_ref(),
            __tp.map.overlay_grid.as_ref(),
            path_grid,
        )
    };
    assert_eq!(
        sim.test_parts()
            .map
            .zone_grid
            .as_ref()
            .unwrap()
            .base_movement_class_at(9, 9),
        Some(zone_class::GROUND),
        "Action 40 playfield recalc after user load must admit newly inside cells"
    );
}

#[test]
fn non_land_frame_finalization_preserves_incremental_zone_reuse() {
    let rules = naval_ice_rules();
    let mut sim = snow(true);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    assert!(sim.rebuild_dynamic_navigation(&rules));

    // Refresh a cell attribute without changing PathGrid (mirroring incremental
    // bridge or wall publication), then finalize without a land rebuild.
    {
        let tp = sim.test_parts_mut();
        let terrain = tp.map.resolved_terrain.as_ref().unwrap();
        let zones = tp.map.zone_grid.as_mut().unwrap();
        let _ = zones.refresh_base_cell_attributes_at(terrain, 4, 4);
    }
    let ptr_before = sim
        .test_parts()
        .map
        .zone_grid
        .as_ref()
        .and_then(|z| z.map_for(MovementZone::Normal))
        .unwrap()
        .zone_ids_slice()
        .as_ptr() as usize;

    let mut removals = Vec::new();
    let _ = {
        let __h_0_playfield_bounds = sim.playfield_bounds();
        let __tp = sim.test_parts_mut();
        crate::sim::world::sim_navigation_rebuild::finalize_frame_overlays_and_navigation(
            __h_0_playfield_bounds,
            &*__tp.substrate.entities,
            &*__tp.interner,
            &mut removals,
            __tp.map.zone_grid,
            __tp.map.path_grid,
            __tp.map.structure_navigation_cells,
            __tp.map.resolved_terrain,
            __tp.map.bridge_state.as_ref(),
            __tp.map.overlay_grid,
            &rules,
            None,
            false,
        )
    };
    let ptr_after = sim
        .test_parts()
        .map
        .zone_grid
        .as_ref()
        .and_then(|z| z.map_for(MovementZone::Normal))
        .unwrap()
        .zone_ids_slice()
        .as_ptr() as usize;
    assert_eq!(
        ptr_before, ptr_after,
        "non-land finalization must reuse unchanged ZoneGrid rather than rebuilding"
    );
}
