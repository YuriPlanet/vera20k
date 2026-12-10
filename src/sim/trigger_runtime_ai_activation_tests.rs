//! Trigger controls through the shared House activation and ordinary team owners.
use super::*;
use crate::sim::house_state::HouseAiActivationLatches;
use crate::sim::world::reconstruct_cellclass_dummy_for_map_resize;
use crate::sim::world::rng_state;

// Steam gamemd: Execute30/50C210's 21 caller controls and 15
// Execute76 controls, including 14 original due-selector/RNG histories.
// Recalc 5054B0 and ComputerParanoid are declared sinks in the 30 controls;
// production planner/retail checks below are Rust integration regressions.
fn house_control_action(
    sim: &mut Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    owner: Option<crate::sim::intern::InternedId>,
    kind: i32,
    raw: &str,
) -> bool {
    let ini = crate::rules::ini_parser::IniFile::from_str(&format!(
        "[Actions]\nCONTROL=1,{kind},0,{raw},0,0,0,0,A\n"
    ));
    let entry = crate::map::actions::parse_actions(&ini)
        .remove("CONTROL")
        .unwrap()
        .entries()[0]
        .clone();
    let action = RuntimeDefinitions::default().resolve_action(entry, None, None, None);
    sim.apply_live_trigger_action(
        &action,
        TriggerActionContext {
            live_index: None,
            incoming_house: owner,
            input: TagEventInput::default(),
        },
        &mut Vec::new(),
        rules,
        None,
        &mut FrameEffects::default(),
    )
}

fn house_base_control_rules() -> crate::rules::ruleset::RuleSet {
    use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
    RuleSet::from_ini(&IniFile::from_str(
        "[General]\nHarvesterUnit=HARV\nAIExtraRefineries=0,0,0\nAISlaveMinerNumber=1,1,1\nAlliedBaseDefenseCounts=0,0,0\nSovietBaseDefenseCounts=0,0,0\nThirdBaseDefenseCounts=0,0,0\n\
         [AI]\nBuildConst=CON\nBuildPower=POW\nBuildRefinery=REF\nBuildBarracks=BAR\nBuildWeapons=WEAP\nBuildRadar=RAD\nBuildTech=TECH\n\
         [Countries]\n0=Americans\n[Sides]\nAllied=Americans\n[Americans]\nSide=Allied\n\
         [VehicleTypes]\n0=HARV\n[HARV]\nOwner=Americans\nStrength=1\n\
         [BuildingTypes]\n0=CON\n1=POW\n2=REF\n3=BAR\n4=WEAP\n5=RAD\n6=TECH\n\
         [CON]\nOwner=Americans\nStrength=500\nConstructionYard=yes\nFactory=BuildingType\nAIBuildThis=yes\nTechLevel=1\n\
         [POW]\nOwner=Americans\nStrength=100\nAIBuildThis=yes\nTechLevel=1\n\
         [REF]\nOwner=Americans\nStrength=100\nAIBuildThis=yes\nTechLevel=1\n\
         [BAR]\nOwner=Americans\nStrength=100\nAIBuildThis=yes\nTechLevel=1\n\
         [WEAP]\nOwner=Americans\nStrength=100\nAIBuildThis=yes\nTechLevel=1\n\
         [RAD]\nOwner=Americans\nStrength=100\nAIBuildThis=no\n\
         [TECH]\nOwner=Americans\nStrength=100\nAIBuildThis=no\n\
         [Clear]\nBuildable=yes\nFoot=100%\nTrack=100%\nWheel=100%\n"
    )).unwrap()
}

fn house_base_control_scene(
    rules: &crate::rules::ruleset::RuleSet,
    yard_type: &str,
    yards: bool,
) -> (Simulation, crate::sim::intern::InternedId) {
    let mut sim = Simulation::with_seed(31);
    crate::sim::arena_fixture::flat_ground(&mut sim, rules);
    sim.map.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(32, 32));
    let owner = sim.interner.intern("AIHouse");
    let country = sim.interner.intern("Americans");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            owner,
            0,
            Some(country),
            false,
            10000,
            10,
        ));
    if yards {
        for (x, y) in [(12, 17), (19, 21)] {
            sim.spawn_object(yard_type, "AIHouse", x, y, 0, rules)
                .expect("control yard Unlimbo");
        }
        assert_eq!(sim.houses[&owner].build_const_order().len(), 2);
    }
    let house = sim.houses.get_mut(&owner).unwrap();
    house.set_base_center((3, 4));
    house.set_base_plan_center_for_test((5, 6));
    house.base_plan_mut().nodes_mut_for_test().clear();
    house.base_plan_mut().set_percent_built_for_test(37);
    house.set_ai_activation_for_test(HouseAiActivationLatches {
        production: true,
        autocreate_allowed: true,
        ai_triggers_active: true,
        auto_base_building: true,
    });
    (sim, owner)
}

#[test]
fn house_trigger_base_low_byte_controls_keep_other_latches_and_restore_nested_scope() {
    let rules = house_base_control_rules();
    for (raw, enabled) in [
        ("0", false),
        ("1", true),
        ("2", true),
        ("255", true),
        ("256", false),
        ("257", true),
        ("-1", true),
        ("-256", false),
        ("-257", true),
        ("-2147483648", false),
        ("2147483647", true),
        (".2", false),
        ("257suffix", true),
    ] {
        let (mut sim, owner) = house_base_control_scene(&rules, "CON", true);
        let rng = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
        let timer = sim.houses[&owner].team_creation().timer();
        sim.with_object_placement_scope(|sim| {
            sim.with_object_placement_scope(|sim| {
                sim.with_object_placement_scope(|sim| {
                    assert!(
                        house_control_action(sim, &rules, Some(owner), 30, raw),
                        "{raw}"
                    );
                    assert!(
                        sim.object_placement_scope_active(),
                        "50C311 restores its caller's scope"
                    );
                })
            })
        });
        assert!(!sim.object_placement_scope_active());
        let house = &sim.houses[&owner];
        assert_eq!(
            house.ai_activation(),
            HouseAiActivationLatches {
                production: true,
                autocreate_allowed: true,
                ai_triggers_active: true,
                auto_base_building: enabled,
            },
            "{raw}"
        );
        assert_eq!(house.team_creation().timer(), timer);
        assert_eq!(house.base_plan().percent_built(), 37);
        if enabled {
            // Native caller controls choose first(12,17), then the reverse
            // general Building list chooses(19,21). The plan generator itself
            // is a sink there; this checks its existing production integration.
            assert_eq!(house.base_center(), Some((19, 21)));
            assert_eq!(house.base_plan_center(), (19, 21));
            assert_eq!(
                crate::sim::base_plan::unpack_base_plan_cell(
                    house.base_plan().nodes()[0].packed_cell
                ),
                (19, 21)
            );
        } else {
            assert_eq!(house.base_center(), Some((3, 4)));
            assert_eq!(house.base_plan_center(), (5, 6));
            assert!(house.base_plan().nodes().is_empty());
            assert_eq!(
                rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
                rng
            );
        }
    }
}

#[test]
fn house_trigger_retail_base_plan_gate_and_anchor_survive_production_snapshot_restore() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = retail.rules;
    let registry = crate::rules::overlay_types::OverlayTypeRegistry::from_ini(
        &retail.processed_rules,
        Some(&retail.fixed_art),
    );
    let (mut sim, owner) = house_base_control_scene(&rules, "GACNST", true);
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .set_ai_activation_for_test(HouseAiActivationLatches::default());
    assert!(house_control_action(&mut sim, &rules, Some(owner), 30, "1"));
    let house = &sim.houses[&owner];
    assert!(house.ai_activation().auto_base_building);
    assert!(
        !house.ai_activation().production
            && !house.ai_activation().autocreate_allowed
            && !house.ai_activation().ai_triggers_active
    );
    assert_eq!(house.base_center(), Some((19, 21)));
    assert_eq!(house.base_plan_center(), (19, 21));
    assert_eq!(
        house.base_plan().nodes()[0].type_or_control,
        rules.building_type_index("GACNST").unwrap()
    );
    assert_eq!(
        crate::sim::base_plan::unpack_base_plan_cell(house.base_plan().nodes()[0].packed_cell),
        (19, 21)
    );
    // The existing early House update consumes the latch even at low IQ;
    // TAction30 itself does not co-enable its three sibling activation bytes.
    sim.houses.get_mut(&owner).unwrap().update_ai_activation(
        crate::rules::rule_policy::RulePolicy::stock_campaign(),
        i32::MAX,
    );
    assert!(sim.houses[&owner].ai_activation().production);
    assert!(sim.houses[&owner].ai_activation().autocreate_allowed);
    assert!(!sim.houses[&owner].ai_activation().ai_triggers_active);
    let plan = sim.houses[&owner].base_plan().clone();
    let rng = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
    assert!(house_control_action(
        &mut sim,
        &rules,
        Some(owner),
        30,
        "256"
    ));
    assert!(!sim.houses[&owner].ai_activation().auto_base_building);
    assert_eq!(*sim.houses[&owner].base_plan(), plan);
    assert_eq!(
        rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
        rng
    );
    let saved = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "Disabled base", 0);
    let mut loaded = crate::sim::snapshot::GameSnapshot::load(&saved)
        .unwrap()
        .sim;
    loaded.bind_shared_cell_dummy(crate::map::resolved_terrain::SharedCellDummy::fresh());
    reconstruct_cellclass_dummy_for_map_resize(
        &mut loaded.substrate.raw_cell_occupation,
        &mut loaded.substrate.base_reservations,
        loaded.map.resolved_terrain.as_ref(),
        &loaded.map.shared_cell_dummy,
        &mut loaded.trigger_runtime,
    );
    loaded.restore_after_snapshot_load().unwrap();
    loaded.rebuild_caches_after_load(
        sim.map.resolved_terrain.as_ref().unwrap().clone(),
        crate::sim::pathfinding::terrain_speed::TerrainSpeedConfig::default(),
        &rules,
    );
    loaded
        .restore_map_authority_after_snapshot_load(&rules, &registry, None)
        .unwrap();
    loaded.resolve_type_handles(&rules);
    assert!(!loaded.houses[&owner].ai_activation().auto_base_building);
    assert_eq!(*loaded.houses[&owner].base_plan(), plan);
    assert_eq!(loaded.houses[&owner].base_center(), Some((19, 21)));
    assert_eq!(loaded.houses[&owner].base_plan_center(), (19, 21));
    let rng = rng_state(&loaded.scenario_rng, &loaded.main_rng, &loaded.mapgen_rng);
    assert!(house_control_action(
        &mut loaded,
        &rules,
        Some(owner),
        30,
        "257"
    ));
    assert_eq!(loaded.houses[&owner].base_center(), Some((12, 17)));
    assert_eq!(loaded.houses[&owner].base_plan_center(), (12, 17));
    assert_eq!(
        *loaded.houses[&owner].base_plan(),
        plan,
        "an existing plan is not regenerated or reanchored"
    );
    assert_eq!(
        rng_state(&loaded.scenario_rng, &loaded.main_rng, &loaded.mapgen_rng),
        rng,
        "the existing-plan path makes no draw"
    );
}

#[test]
fn house_team_controls_signed_reader_hash_and_null_house_keep_other_state() {
    let rules = house_base_control_rules();
    for (kind, index) in [(77, 0), (78, 1), (79, 2)] {
        for (raw, expected) in [
            ("75", 75),
            ("-2147483648", i32::MIN),
            ("2147483647", i32::MAX),
            ("257suffix", 257),
            (".2", 0),
        ] {
            let mut sim = Simulation::new();
            let owner = sim.interner.intern("House");
            sim.houses
                .register(crate::sim::house_state::HouseState::new(
                    owner, 0, None, false, 0, 10,
                ));
            let before_hash = sim.state_hash();
            let before = serde_json::to_value(&sim.houses[&owner]).unwrap();
            let rng = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
            assert!(house_control_action(
                &mut sim,
                &rules,
                Some(owner),
                kind,
                raw
            ));
            let mut wanted = [75; 3];
            wanted[index] = expected;
            assert_eq!(sim.houses[&owner].scenario_team_ratios(), wanted);
            assert_eq!(sim.state_hash() == before_hash, expected == 75);
            let mut after = serde_json::to_value(&sim.houses[&owner]).unwrap();
            after["scenario_parameters"] = before["scenario_parameters"].clone();
            assert_eq!(after, before, "only the retained category ratio changes");
            let hash = sim.state_hash();
            assert!(house_control_action(&mut sim, &rules, None, kind, "99"));
            assert_eq!(
                sim.state_hash(),
                hash,
                "native null-House action succeeds without writes"
            );
            assert_eq!(
                rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
                rng
            );
        }
    }
    // The shared 13 selector requires a live Trigger even for a valid Country.
    let mut sim = Simulation::new();
    assert!(!house_control_action(&mut sim, &rules, None, 13, "0"));
}
