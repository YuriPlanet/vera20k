//! Runtime Phobos InitialStrength and InitialStrength.Cloning paths.
use super::*;
use crate::rules::ini_parser::IniFile;
use crate::rules::object_type::{ObjectCategory, clamp_initial_strength};
use crate::rules::ruleset::RuleSet;
use crate::sim::world::{FrameEffects, Simulation};

fn make_rules(
    global: &str,
    infantry: &str,
    vehicle: &str,
    building: &str,
    cloning: bool,
) -> RuleSet {
    let clones = if cloning { "Cloning=yes\n" } else { "" };
    let ini = crate::sim::arena_fixture::clear_ground_ini(&format!(
        "[General]\n{global}[Countries]\n0=Americans\n\
         [InfantryTypes]\n0=E1\n[VehicleTypes]\n0=TANK\n\
         [BuildingTypes]\n0=GAPILE\n1=VAT\n\
         [E1]\nStrength=100\nCost=200\nSpeed=4\nSight=5\nTechLevel=1\nOwner=Americans\n\
         Locomotor={{4A582744-9839-11d1-B709-00A024DDAFD1}}\n{infantry}\
         [TANK]\nStrength=300\nCost=700\nSpeed=6\nSight=6\nTechLevel=1\nOwner=Americans\n\
         Locomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\n{vehicle}\
         [GAPILE]\nStrength=1000\nOwner=Americans\nFactory=InfantryType\n\
         Foundation=1x1\n\
         [VAT]\nStrength=1000\nOwner=Americans\nFoundation=1x1\n{clones}{building}"
    ));
    RuleSet::from_ini(&ini).expect("initial strength fixture rules")
}

fn spawn(rules: &RuleSet, name: &str) -> (Simulation, u64) {
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 0x51a7);
    let id = sim
        .spawn_object(name, "Americans", 12, 12, 0, rules)
        .unwrap_or_else(|| panic!("spawn {name}"));
    (sim, id)
}

fn limbo_infantry(sim: &mut Simulation, rules: &RuleSet) -> u64 {
    let infantry = rules
        .object_in_category(ObjectCategory::Infantry, "E1")
        .expect("E1 type");
    sim.construct_resolved_object_limbo_at_height(
        infantry,
        "Americans",
        0,
        0,
        0,
        0,
        rules,
        &mut FrameEffects::default(),
    )
    .expect("limbo E1")
}

fn health(sim: &mut Simulation, id: u64) -> (i32, i32) {
    let current = sim
        .entities()
        .get_with_core(id)
        .expect("entity")
        .1
        .health()
        .current();
    let estimated = sim
        .substrate
        .entities
        .estimated_health_mut(id)
        .expect("estimated health")
        .get();
    (current, estimated)
}

#[test]
fn initial_strength_replaces_runtime_constructor_health() {
    for (global, body, expected) in [
        ("", "InitialStrength=35\n", 35),
        ("Phobos=yes\n", "", 100),
        ("Phobos=no\n", "InitialStrength=35\n", 100),
    ] {
        let fixture_rules = make_rules(global, body, "", "", false);
        let mut sim = crate::sim::arena_fixture::rival_arena(&fixture_rules, 0x51a7);
        let id = sim
            .spawn_object("E1", "Americans", 12, 12, 0, &fixture_rules)
            .expect("spawn E1");
        assert_eq!(health(&mut sim, id), (expected, expected));
    }

    let fixture_rules = make_rules("", "", "InitialStrength=25\n", "", false);
    assert!(fixture_rules.phobos());
    let (mut sim, id) = spawn(&fixture_rules, "TANK");
    assert_eq!(health(&mut sim, id), (25, 25));
}

#[test]
fn cloning_initial_strength_applies_a_single_percentage_and_clamps() {
    for (fraction, expected) in [("0", 1), ("0.5", 50), ("0.75", 75), ("1.5", 100)] {
        let fixture_rules = make_rules(
            "",
            "",
            "",
            &format!("InitialStrength.Cloning={fraction}\n"),
            true,
        );
        assert!(fixture_rules.phobos(), "the key alone opens Phobos");
        let (mut sim, vat) = spawn(&fixture_rules, "VAT");
        let clone = limbo_infantry(&mut sim, &fixture_rules);
        assert_eq!(health(&mut sim, clone), (100, 100));
        let outcome = exit_produced_object(
            &mut sim,
            &fixture_rules,
            vat,
            clone,
            (0, 0),
            None,
            &mut FrameEffects::default(),
        );
        assert_ne!(outcome, crate::sim::ai_base_building::BuildingExit::Failed);
        assert_eq!(health(&mut sim, clone), (expected, expected));
    }
}

#[test]
fn cloning_initial_strength_range_draws_before_the_exit_and_uses_hundredths() {
    let fixture_rules = make_rules("", "", "", "InitialStrength.Cloning=0.5, 1.0\n", true);
    assert!(fixture_rules.phobos());
    let (mut sim, vat) = spawn(&fixture_rules, "VAT");
    let clone = limbo_infantry(&mut sim, &fixture_rules);
    let mut expected_rng = sim.scenario_rng.clone();
    let draw = expected_rng.next_range_i32_inclusive(50, 100);
    let expected = clamp_initial_strength((100.0 * (f64::from(draw) / 100.0)) as i32, 100);
    let outcome = exit_produced_object(
        &mut sim,
        &fixture_rules,
        vat,
        clone,
        (0, 0),
        None,
        &mut FrameEffects::default(),
    );
    assert_ne!(outcome, crate::sim::ai_base_building::BuildingExit::Failed);
    assert_eq!(health(&mut sim, clone), (expected, expected));
}

#[test]
fn cloning_initial_strength_needs_phobos_cloning_and_infantry_targets() {
    // Phobos master off: the key is read but no health write or draw happens.
    let fixture_rules = make_rules("Phobos=no\n", "", "", "InitialStrength.Cloning=0.5\n", true);
    assert!(!fixture_rules.phobos());
    let (mut sim, vat) = spawn(&fixture_rules, "VAT");
    let clone = limbo_infantry(&mut sim, &fixture_rules);
    let outcome = exit_produced_object(
        &mut sim,
        &fixture_rules,
        vat,
        clone,
        (0, 0),
        None,
        &mut FrameEffects::default(),
    );
    assert_ne!(outcome, crate::sim::ai_base_building::BuildingExit::Failed);
    assert_eq!(health(&mut sim, clone), (100, 100));

    // A building without Cloning=yes ignores its percentage.
    let fixture_rules = make_rules("", "", "", "InitialStrength.Cloning=0.5\n", false);
    let (mut sim, producer) = spawn(&fixture_rules, "GAPILE");
    let clone = limbo_infantry(&mut sim, &fixture_rules);
    let _ = exit_produced_object(
        &mut sim,
        &fixture_rules,
        producer,
        clone,
        (0, 0),
        None,
        &mut FrameEffects::default(),
    );
    assert_eq!(health(&mut sim, clone), (100, 100));

    // Only InfantryClass products are rewritten, not cloned vehicles.
    let fixture_rules = make_rules("", "", "", "InitialStrength.Cloning=0.5\n", true);
    let (mut sim, vat) = spawn(&fixture_rules, "VAT");
    let tank_type = fixture_rules
        .object_in_category(ObjectCategory::Vehicle, "TANK")
        .expect("TANK type");
    let tank = sim
        .construct_resolved_object_limbo_at_height(
            tank_type,
            "Americans",
            0,
            0,
            0,
            0,
            &fixture_rules,
            &mut FrameEffects::default(),
        )
        .expect("limbo TANK");
    let _ = exit_produced_object(
        &mut sim,
        &fixture_rules,
        vat,
        tank,
        (0, 0),
        None,
        &mut FrameEffects::default(),
    );
    assert_eq!(health(&mut sim, tank), (300, 300));
}
