//! Phobos `[General] BuildingStartFacing[.Random]` and a BuildingType's
//! `StartFacing[.Random]`, through the production constructor and its Unlimbo.

use crate::map::resolved_terrain::test_flat_ground_grid;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::house_state::HouseState;
use crate::sim::world::FrameEffects;
use crate::sim::world::PlacementEvidence;
use crate::sim::world::Simulation;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;

fn rules_for(text: &str) -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(text)).expect("facing fixture rules parse")
}

fn sim_with_house() -> Simulation {
    let mut sim = Simulation::with_seed(7);
    let id = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(id, 0, None, false, 0, 10));
    sim
}

/// Build one type in limbo, the path a factory product takes before Unlimbo,
/// and return the direction its constructor gave it.
fn limbo_facing(sim: &mut Simulation, rules: &RuleSet, type_id: &str, facing: u8) -> u8 {
    let object = rules
        .object(type_id)
        .expect("the fixture declares the type");
    let stable_id = sim
        .construct_resolved_object_limbo_at_height(
            object,
            "Americans",
            10,
            10,
            facing,
            0,
            rules,
            &mut FrameEffects::default(),
        )
        .expect("the type constructs in limbo");
    crate::util::direction_tables::round_facing16_to_8(
        sim.substrate
            .entities
            .body_facing_current(stable_id, sim.session.binary_frame())
            .expect("constructed"),
    )
}

const FACING_RULES: &str = "\
[General]
BuildingStartFacing=64
BuildingStartFacing.Random=no
[InfantryTypes]
[VehicleTypes]
0=MTNK
[AircraftTypes]
[BuildingTypes]
0=GAPOWR
1=GAPOWR2
2=LFENCE
[GAPOWR]
Strength=750
Foundation=3x3
[GAPOWR2]
Strength=750
Foundation=3x3
StartFacing=192
StartFacing.Random=no
[LFENCE]
Strength=200
Foundation=1x1
LaserFence=yes
[MTNK]
Strength=300
Speed=6
";

/// The same fixture without a Phobos key: a stock game.
const STOCK_RULES: &str = "\
[InfantryTypes]
[VehicleTypes]
0=MTNK
[AircraftTypes]
[BuildingTypes]
0=GAPOWR
[GAPOWR]
Strength=750
Foundation=3x3
[MTNK]
Strength=300
Speed=6
";

#[test]
fn a_building_starts_facing_where_the_rules_say() {
    let rules = rules_for(FACING_RULES);
    assert!(rules.phobos(), "the facing keys turn Phobos on");
    let mut sim = sim_with_house();

    // `[General] BuildingStartFacing=64` replaces the caller's direction.
    assert_eq!(limbo_facing(&mut sim, &rules, "GAPOWR", 5), 64);
    // A BuildingType's `StartFacing=` overrides the global.
    assert_eq!(limbo_facing(&mut sim, &rules, "GAPOWR2", 5), 192);
    // Phobos reads the value through `BuildingClass`: a vehicle keeps its own.
    assert_eq!(limbo_facing(&mut sim, &rules, "MTNK", 3), 3);
    // A laser fence is excluded, as Phobos' `LaserFence` check does.
    assert_eq!(limbo_facing(&mut sim, &rules, "LFENCE", 9), 9);
}

#[test]
fn a_game_without_the_keys_keeps_the_callers_direction() {
    let rules = rules_for(STOCK_RULES);
    assert!(!rules.phobos(), "no Phobos key plays a stock game");
    let mut sim = sim_with_house();
    assert_eq!(limbo_facing(&mut sim, &rules, "GAPOWR", 5), 5);
}

#[test]
fn a_random_start_facing_draws_and_a_type_can_turn_it_off() {
    let rules = rules_for(&FACING_RULES.replace(
        "BuildingStartFacing=64\nBuildingStartFacing.Random=no\n",
        "BuildingStartFacing=200\nBuildingStartFacing.Random=yes\n",
    ));
    let mut sim = sim_with_house();
    let drawn: Vec<u8> = (0..8)
        .map(|_| limbo_facing(&mut sim, &rules, "GAPOWR", 5))
        .collect();
    assert!(
        drawn.iter().any(|&facing| facing != 200),
        "a random start facing ignores the fixed global: {drawn:?}"
    );

    // `StartFacing.Random=no` with `StartFacing=192` opts this type back out
    // of the global random switch.
    assert_eq!(limbo_facing(&mut sim, &rules, "GAPOWR2", 5), 192);

    // The draws come from the scenario RNG, so a same-seed game repeats them.
    let mut replay = sim_with_house();
    let redrawn: Vec<u8> = (0..8)
        .map(|_| limbo_facing(&mut replay, &rules, "GAPOWR", 5))
        .collect();
    assert_eq!(drawn, redrawn, "same seed, same draws");
}

/// Unlimbo (`0x006F6D9E`) takes the placed building's direction, so a produced
/// building keeps the ruled direction instead of the placement caller's.
#[test]
fn a_placed_building_keeps_its_ruled_direction() {
    let placed = |general: &str| -> u8 {
        let ini = crate::sim::arena_fixture::clear_ground_ini(&format!(
            "{general}[BuildingTypes]\n0=B\n[B]\nStrength=100\nFoundation=1x1\n"
        ));
        let rules = RuleSet::from_ini(&ini).expect("placement fixture rules parse");
        let mut sim = Simulation::new();
        sim.session.set_binary_frame_for_test(0);
        install_resolved_terrain_for_new_map(
            &mut sim.terrain_objects,
            &mut sim.houses,
            &mut sim.movement_pass_cache,
            &mut sim.map.resolved_terrain,
            &mut sim.map.shared_cell_dummy,
            &mut sim.map.real_cell_bridge_flags_0x1180,
            &mut sim.map.dynamic_terrain_cells,
            &mut sim.map.ice_cracks,
            test_flat_ground_grid(16),
        );
        crate::sim::arena_fixture::supply_native_map(&mut sim);
        let id = sim
            .spawn_object_limbo_at_height("B", "Americans", 5, 5, 0, 0, &rules)
            .expect("the building constructs in limbo");
        assert!(
            sim.reveal_constructed_object_at_height(
                id,
                5,
                5,
                // A produced building reaches Unlimbo with the caller's north.
                0,
                0,
                PlacementEvidence::EvaluateMark,
                &rules,
                &mut FrameEffects::default(),
            )
            .is_some(),
            "the flat ground admits the building"
        );
        crate::util::direction_tables::round_facing16_to_8(
            sim.substrate
                .entities
                .body_facing_current(id, sim.session.binary_frame())
                .expect("revealed"),
        )
    };

    assert_eq!(placed("[General]\nBuildingStartFacing=64\n"), 64);
    assert_eq!(placed(""), 0, "a stock game keeps Unlimbo's own direction");
}
