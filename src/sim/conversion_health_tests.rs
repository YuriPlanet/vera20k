use super::{ConversionKind, native_health};
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::estimated_health::EstimatedHealth;
use crate::sim::game_entity::EntityStoreFixtures;
use crate::sim::world::Simulation;

#[test]
fn original_conversion_health_corpus() {
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/conversion_health.json",
    ))
    .unwrap();
    for row in corpus["rows"].as_array().unwrap() {
        let kind = match row["kind"].as_str().unwrap() {
            "unit" => ConversionKind::Unit,
            "building" => ConversionKind::Building,
            other => panic!("unknown kind {other}"),
        };
        let value = |key: &str| row[key].as_i64().unwrap() as i32;
        assert_eq!(
            native_health(
                value("current"),
                value("source_strength"),
                value("destination_strength"),
                kind
            ),
            value("actual"),
            "{row}"
        );
        assert_eq!(value("actual"), value("estimated"));
        // Exercise the same capture/application used by all four production
        // callers, with full signed actual storage, including the 26 rows that
        // the former u16 refusal could not represent.
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[VehicleTypes]\n0=SRC\n1=DST\n[SRC]\nStrength={}\n[DST]\nStrength={}\n",
            value("source_strength"),
            value("destination_strength")
        )))
        .unwrap();
        let mut sim = Simulation::with_seed(12);
        let source = sim
            .construct_object_limbo_at_height(
                "SRC",
                "Neutral",
                10,
                10,
                0,
                0,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
        let destination = sim
            .construct_object_limbo_at_height(
                "DST",
                "Neutral",
                10,
                10,
                0,
                0,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
        damage(&mut sim, source, value("current"));
        let captured = super::ConversionHealth::capture(
            sim.substrate.entities.health(source).unwrap(),
            rules.object("SRC").unwrap(),
            rules.object("DST").unwrap(),
            kind,
            false,
        );
        captured.apply_in_store(&mut sim.substrate.entities, destination);
        assert_health(&sim, destination, value("actual"));
    }
}

const CONVERSION_ART: &str = "[YARD]\nFoundation=1x1\n[YAREFN]\nFoundation=1x1\n";

fn rules() -> RuleSet {
    with_buildup(
        RuleSet::from_ini_with_fixed_art_for_test(&IniFile::from_str(
            "[VehicleTypes]\n0=MCV\n1=SMIN\n[BuildingTypes]\n0=YARD\n1=YAREFN\n[InfantryTypes]\n0=SLAV\n\
             [MCV]\nStrength=100\nSpeed=5\nDeploysInto=YARD\n\
             [YARD]\nStrength=1000\nDeployFacing=0\nUndeploysInto=MCV\n\
             [SMIN]\nStrength=100\nSpeed=3\nDeploysInto=YAREFN\nEnslaves=SLAV\nSlavesNumber=1\n\
             [YAREFN]\nStrength=1000\nDeployFacing=0\nUndeploysInto=SMIN\nEnslaves=SLAV\nSlavesNumber=1\n\
             [SLAV]\nStrength=125\nSpeed=3\nStorage=4\n[Clear]\nBuildable=yes\n",
        ), &IniFile::from_str(CONVERSION_ART))
        .unwrap(),
    )
}

/// Buildup SHPs for both buildings: a building without one cannot be sold
/// or undeployed (`Sell_Back @ 0x00447110`).
fn with_buildup(mut rules: RuleSet) -> RuleSet {
    rules.set_buildup_control_for_test("YARD", [0, 31, 1]);
    rules.set_buildup_control_for_test("YAREFN", [0, 17, 3]);
    rules
}

fn damage(sim: &mut Simulation, id: u64, actual: i32) {
    sim.substrate
        .entities
        .health_mut_for_test(id)
        .unwrap()
        .set_for_test(actual);
    *sim.substrate
        .entities
        .estimated_health_mut_for_test(id)
        .unwrap() = EstimatedHealth::from_raw(-73);
}

fn assert_health(sim: &Simulation, id: u64, actual: i32) {
    assert_eq!(sim.substrate.entities.health(id).unwrap().current(), actual);
    assert_eq!(
        sim.substrate.entities.estimated_health(id).unwrap().get(),
        actual
    );
}

#[test]
fn building_conversion_reads_health_when_animation_finishes() {
    let rules = rules();
    let mut sim = Simulation::with_seed(123);
    let source = sim
        .spawn_object_at_height("YARD", "Neutral", 10, 10, 0, 0, &rules)
        .unwrap();
    damage(&mut sim, source, 750);
    assert!(sim.undeploy_building(
        source,
        false,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
    damage(&mut sim, source, 250);
    let (entity, mission) = sim.substrate.entities.get_mut_with_mission(source).unwrap();
    entity.finish_pack_up_for_test(mission);
    sim.advance_tick(&[], Some(&rules), None, None, 22);
    assert!(sim.substrate.entities.get(source).is_none());
    let destination = sim
        .substrate
        .entities
        .values()
        .find(|e| sim.interner.resolve(e.type_ref()) == "MCV")
        .unwrap()
        .stable_id();
    assert_health(&sim, destination, 25);
}

/// UnitClass::Deploy (`deploy_mcv`) of `source`, answering the building it
/// became.
fn deploy(sim: &mut Simulation, rules: &RuleSet, source: u64, into: &str) -> u64 {
    assert!(sim.deploy_mcv(
        source,
        rules,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
    sim.substrate
        .entities
        .values_with_status()
        .find(|(entity, status)| {
            status.is_object_alive() && sim.interner.resolve(entity.type_ref()) == into
        })
        .unwrap()
        .0
        .stable_id()
}

/// The building's undeploy (`undeploy_building`) run to its conversion
/// (the Selling mission's completing visit), answering the unit it became. A just-deployed
/// building is taken as built up, as the undeploy requires.
fn undeploy(sim: &mut Simulation, rules: &RuleSet, building: u64, into: &str) -> u64 {
    sim.substrate
        .entities
        .finish_building_construction_for_test(building);
    assert!(sim.undeploy_building(
        building,
        false,
        rules,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
    let (entity, mission) = sim
        .substrate
        .entities
        .get_mut_with_mission(building)
        .unwrap();
    entity.finish_pack_up_for_test(mission);
    sim.advance_tick(&[], Some(rules), None, None, 22);
    sim.substrate
        .entities
        .values_with_status()
        .find(|(entity, status)| {
            status.is_object_alive() && sim.interner.resolve(entity.type_ref()) == into
        })
        .unwrap()
        .0
        .stable_id()
}

/// `BuildingClass::Mission_Selling @ 0x00449FED..0x0044A002`: the repacked
/// unit's Unlimbo direction is the building type's DeployFacing, 0x80 when
/// the key is missing, as on the retail construction yards.
#[test]
fn undeployed_unit_faces_the_building_types_deploy_facing() {
    for (key, expected) in [("", 0x80), ("DeployFacing=2\n", 0x40)] {
        let rules = with_buildup(
            RuleSet::from_ini_with_fixed_art_for_test(
                &IniFile::from_str(&format!(
                    "[VehicleTypes]\n0=MCV\n[BuildingTypes]\n0=YARD\n1=YAREFN\n\
                     [MCV]\nStrength=100\nSpeed=5\nDeploysInto=YARD\n\
                     [YARD]\nStrength=1000\n{key}UndeploysInto=MCV\n\
                     [YAREFN]\nStrength=1000\n[Clear]\nBuildable=yes\n"
                )),
                &IniFile::from_str(CONVERSION_ART),
            )
            .unwrap(),
        );
        let mut sim = Simulation::with_seed(123);
        let yard = sim
            .spawn_object_at_height("YARD", "Neutral", 10, 10, 0, 0, &rules)
            .unwrap();
        let unit = undeploy(&mut sim, &rules, yard, "MCV");
        let frame = sim.session.binary_frame();
        assert_eq!(
            sim.substrate
                .entities
                .body_facing_byte(unit, frame)
                .unwrap(),
            expected
        );
    }
}

#[test]
fn slave_conversions_reset_master_health_but_preserve_retained_slave_state() {
    let rules = rules();
    let mut sim = Simulation::with_seed(123);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let source = sim
        .spawn_object_at_height("SMIN", "Neutral", 10, 10, 0, 0, &rules)
        .unwrap();
    let pool = |sim: &Simulation, master: u64| -> Vec<u64> {
        sim.substrate
            .slave_managers
            .get(master)
            .map(|manager| manager.slaves().collect())
            .unwrap_or_default()
    };
    let slaves = pool(&sim, source);
    for &slave in &slaves {
        damage(&mut sim, slave, 100);
    }
    damage(&mut sim, source, 25);
    let building = deploy(&mut sim, &rules, source, "YAREFN");
    assert_health(&sim, building, 250);
    assert_eq!(pool(&sim, building), slaves);
    damage(&mut sim, building, 500);
    let unit = undeploy(&mut sim, &rules, building, "SMIN");
    assert_health(&sim, unit, 50);
    assert_eq!(pool(&sim, unit), slaves);
    for slave in slaves {
        assert_eq!(sim.substrate.entities.health(slave).unwrap().current(), 100);
        assert_eq!(
            sim.substrate
                .entities
                .estimated_health(slave)
                .unwrap()
                .get(),
            -73
        );
    }
}

#[test]
fn mcv_building_slots_wait_for_completion_and_use_converted_health() {
    let rules_ini = IniFile::from_str(
        "[VehicleTypes]\n0=MCV\n[BuildingTypes]\n0=YARD\n[Animations]\n0=N\n1=D\n[MCV]\nStrength=100\nSpeed=5\nDeploysInto=YARD\n[YARD]\nStrength=1000\nFoundation=1x1\nDeployFacing=0\n[Clear]\nBuildable=yes\n",
    );
    let art_ini = IniFile::from_str(
        "[YARD]\nIdleAnim=N\nIdleAnimDamaged=D\n[N]\nLoopCount=-1\nRandomRate=900,180\n[D]\nLoopCount=-1\nRandomRate=900,180\n",
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini).unwrap();
    let mut art = crate::rules::art_data::ArtRegistry::from_ini(&art_ini);
    for name in ["N", "D"] {
        art.bind_anim_frame_count_for_test(name, 100);
    }
    rules.install_art_data(art);
    // Native427D00 converts each endpoint through900/rate and clamps the
    // first to the second. Authored1,5 collapses to180,180 and draws nothing;
    // authored900,180 supplies the intended nondegenerate1..5 delay range.
    for name in ["N", "D"] {
        assert_eq!(
            rules
                .art()
                .anim_runtime_config(name)
                .unwrap()
                .random_rate_logic_frames,
            Some((1, 5))
        );
    }
    let mut sim = Simulation::with_seed(123);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let source = sim
        .spawn_object_at_height("MCV", "Neutral", 10, 10, 0, 0, &rules)
        .unwrap();
    damage(&mut sim, source, 25);
    // Original Techno constructor6F3249..6F3259 consumes exactly one
    // Scenario65C780 draw and stores its low word at+3C8. No Anim draws yet.
    let mut expected_rng = sim.scenario_rng.clone();
    let constructor_word = expected_rng.next_u32() as u16;
    let before_rng = expected_rng.state();
    let destination_id = sim.next_stable_object_id();
    assert!(sim.deploy_mcv(
        source,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
    let (destination, destination_hot) = sim.entities().get_with_hot(destination_id).unwrap();
    assert_eq!(destination_hot.health().current(), 250);
    assert_eq!(destination.techno_ctor_random_word(), constructor_word);
    assert!(destination.building_up(destination_hot.mission()));
    assert!(!destination.building_art.actually_placed());
    assert!(
        destination
            .building_art
            .anim_slots()
            .iter()
            .all(Option::is_none)
    );
    assert_eq!(sim.substrate.anims.len(), 0);
    assert_eq!(sim.next_stable_object_id(), destination_id + 1);
    assert_eq!(sim.scenario_rng.state(), before_rng);
    // Drive the actual simulation completion producer.
    for _ in 0..31 {
        sim.advance_tick(&[], Some(&rules), None, None, 67);
    }
    let (destination, destination_hot) = sim.entities().get_with_hot(destination_id).unwrap();
    assert!(!destination.building_up(destination_hot.mission()));
    assert!(destination.building_art.actually_placed());
    let anim = sim
        .anim(destination.building_art.anim_slots()[18].unwrap())
        .unwrap();
    assert_eq!(sim.interner.resolve(anim.type_id()), "D");
    let expected_rate = expected_rng.next_range_u32_inclusive(1, 5) as u16;
    assert_eq!(anim.runtime().rate_reload, expected_rate);
    assert_eq!(
        sim.scenario_rng.logical_state(),
        expected_rng.logical_state()
    );
    assert_ne!(sim.scenario_rng.state(), before_rng);
}

/// Retail's MCVs, Slave Miner and their buildings share one Strength (1000,
/// 2000), yet the native conversion chops the ratio and its product, so a
/// damaged MCV loses a point when it deploys and its yard another when it
/// undeploys. Under Fix Original Gameplay Bugs
/// (`RuleSet::rounds_deploy_health`) both keep it; full Health and other
/// Strengths round to the nearest point.
#[test]
fn fix_original_bugs_keeps_health_through_deploy_and_undeploy() {
    for (current, off, on) in [
        (999, [998, 997], [999, 999]),
        (1, [1, 1], [1, 1]),
        (1000, [1000, 1000], [1000, 1000]),
    ] {
        for fix in [false, true] {
            let mut rules = with_buildup(
                RuleSet::from_ini_with_fixed_art_for_test(
                    &IniFile::from_str(
                        "[VehicleTypes]\n0=MCV\n[BuildingTypes]\n0=YARD\n\
                         [MCV]\nStrength=1000\nSpeed=5\nDeploysInto=YARD\n\
                         [YARD]\nStrength=1000\nDeployFacing=0\nUndeploysInto=MCV\n\
                         [Clear]\nBuildable=yes\n",
                    ),
                    &IniFile::from_str(CONVERSION_ART),
                )
                .unwrap(),
            );
            rules.general.fix_original_bugs = fix;
            let mut sim = Simulation::with_seed(123);
            crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
            let mcv = sim
                .spawn_object_at_height("MCV", "Neutral", 10, 10, 0, 0, &rules)
                .unwrap();
            damage(&mut sim, mcv, current);
            let yard = deploy(&mut sim, &rules, mcv, "YARD");
            let expected = if fix { on } else { off };
            assert_health(&sim, yard, expected[0]);
            let unit = undeploy(&mut sim, &rules, yard, "MCV");
            assert_health(&sim, unit, expected[1]);
        }
    }
    // Phobos also plays the deploy/undeploy health rounding fix without
    // Fix Original Gameplay Bugs.
    let mut phobos_rules = with_buildup(
        RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(
                "[VehicleTypes]\n0=MCV\n[BuildingTypes]\n0=YARD\n\
                 [MCV]\nStrength=1000\nSpeed=5\nDeploysInto=YARD\n\
                 [YARD]\nStrength=1000\nDeployFacing=0\nUndeploysInto=MCV\n\
                 [Clear]\nBuildable=yes\n",
            ),
            &IniFile::from_str(CONVERSION_ART),
        )
        .unwrap(),
    );
    phobos_rules.general.fix_original_bugs = false;
    phobos_rules.set_phobos_for_test(true);
    assert!(phobos_rules.rounds_deploy_health());
    let mut sim = Simulation::with_seed(123);
    crate::sim::arena_fixture::flat_ground(&mut sim, &phobos_rules);
    let mcv = sim
        .spawn_object_at_height("MCV", "Neutral", 10, 10, 0, 0, &phobos_rules)
        .unwrap();
    damage(&mut sim, mcv, 999);
    let yard = deploy(&mut sim, &phobos_rules, mcv, "YARD");
    assert_health(&sim, yard, 999);
    let unit = undeploy(&mut sim, &phobos_rules, yard, "MCV");
    assert_health(&sim, unit, 999);

    // Other Strengths: the nearest point of the share, at least 1.
    use super::{ConversionKind, rounded_health};
    for kind in [ConversionKind::Unit, ConversionKind::Building] {
        assert_eq!(rounded_health(25, 100, 1000, kind), 250);
        assert_eq!(rounded_health(1, 1000, 100, kind), 1);
        assert_eq!(rounded_health(15, 1000, 100, kind), 2);
        assert_eq!(rounded_health(14, 1000, 100, kind), 1);
        assert_eq!(rounded_health(1999, 2000, 2000, kind), 1999);
    }
}
