//! The tests of `rules::gattling_type` that run against the engine (moved from
//! its inline `tests` module, which the rules crate cannot build).

use crate::rules::gattling_type::GattlingStages;
use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::{ProcessedRulesLayers, RulesLayerKind, RulesLayerStack};
use crate::rules::ruleset::RuleSet;

fn read(text: &str, is_gattling: bool) -> GattlingStages {
    let ini = IniFile::from_str(&format!(
        "[VehicleTypes]\n0=T\n{text}IsGattling={}\n",
        if is_gattling { "yes" } else { "no" },
    ));
    RuleSet::from_ini(&ini)
        .unwrap()
        .object("T")
        .unwrap()
        .gattling_stages
}

#[test]
fn gattling_pass_gate_rejects_disabled_thresholds_in_the_live_consumer() {
    use crate::sim::combat::fire_error::FireError;
    use crate::sim::combat::gattling::{GattlingState, UnitFireOutcome};
    use crate::sim::world::{FrameEffects, Simulation};

    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[VehicleTypes]\n0=GTNK\n[GTNK]\nStrength=300\nIsGattling=yes\n\
         TurretCount=1\nWeaponCount=4\nWeapon1=W\nWeapon3=W\n\
         WeaponStages=2\nStage1=7\nStage2=10\nRateUp=1\n[W]\nDamage=25\n",
    ));
    layers.push(
        RulesLayerKind::GameMode,
        IniFile::from_str("[GTNK]\nIsGattling=no\nStage1=100\nStage2=200\n"),
    );
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[GTNK]\nIsGattling=yes\n"),
    );
    let rules = RuleSet::from_rules_layers(&layers).unwrap();
    let mut sim = Simulation::new();
    let id = sim
        .spawn_object("GTNK", "Americans", 10, 10, 0, &rules)
        .unwrap();
    *sim.entity_mut_for_test(id).unwrap().gattling_mut() = GattlingState::from_fields(0, 7, false);
    sim.unit_fire_update_tail(
        id,
        UnitFireOutcome::Code(FireError::Rearm),
        &rules,
        &mut FrameEffects::default(),
    );
    let state = *sim.entities().get(id).unwrap().gattling();
    assert_eq!((state.stage(), state.value()), (1, 8));
}

#[test]
fn gattling_pass_overlap_survives_save_and_resets_with_type_destruction() {
    use crate::util::save_codec;

    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[VehicleTypes]\n0=T\n[T]\nIsGattling=yes\nWeaponStages=7\n\
         RateUp=9\nEliteStage1=100\nStage7=700\nEliteStage7=77\n",
    ));
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[T]\nWeaponStages=3\n"),
    );
    let processed = layers.process().unwrap();
    let rules = RuleSet::from_processed_rules(&processed).unwrap();
    let table = rules.object("T").unwrap().gattling_stages;
    assert_eq!((table.threshold(1, true), table.rate_up()), (700, 77));
    let restored: ProcessedRulesLayers =
        save_codec::deserialize(&save_codec::serialize(&processed).unwrap()).unwrap();
    let (_, trace) = restored.into_ini_and_native_type_construction_trace();
    let state = trace.into_registry_state_discarding_events();
    let next_source = IniFile::from_str("[VehicleTypes]\n0=T\n[T]\nStrength=100\n");
    let fresh = RuleSet::from_ini(&next_source).unwrap();
    let next = RulesLayerStack::new(next_source.clone())
        .process_with_fixed_art_and_registry_state(&IniFile::empty(), state)
        .unwrap();
    let retained = RuleSet::from_processed_rules(&next).unwrap();
    assert!(retained.object("T").unwrap().is_gattling);
    assert_eq!(retained.object("T").unwrap().gattling_stages, table);
    assert_eq!(retained.source_ini_hash(), fresh.source_ini_hash());
    assert_ne!(
        retained.simulation_config_hash(),
        fresh.simulation_config_hash()
    );
    let (_, trace) = next.into_ini_and_native_type_construction_trace();
    let reset = trace
        .into_registry_state_discarding_events()
        .destructive_reset();
    let rebuilt = RulesLayerStack::new(next_source)
        .process_with_fixed_art_and_registry_state(&IniFile::empty(), reset)
        .unwrap();
    let rules = RuleSet::from_processed_rules(&rebuilt).unwrap();
    assert!(!rules.object("T").unwrap().is_gattling);
    assert_eq!(
        rules.object("T").unwrap().gattling_stages,
        GattlingStages::default()
    );
}

/// The Stage loop runs only for a gattling type with more than one stage,
/// and reads one entry past the last reachable stage (the cap).
#[test]
fn stage_loop_is_gated_and_reads_the_cap() {
    let text = "[T]\nWeaponStages=2\nStage1=10\nStage2=20\nStage3=30\n\
                EliteStage1=5\nEliteStage2=6\nRateUp=3\nRateDown=4\n";
    let stages = read(text, true);
    assert_eq!(stages.weapon_stages(), 2);
    assert_eq!((stages.rate_up(), stages.rate_down()), (3, 4));
    assert_eq!(
        [1, 2, 3].map(|k| stages.threshold(k, false)),
        [10, 20, 0],
        "Stage3 is past WeaponStages=2"
    );
    assert_eq!([1, 2].map(|k| stages.threshold(k, true)), [5, 6]);
    assert_eq!(stages.threshold(0, false), 2, "k = 0 aliases WeaponStages");
    // Not gattling, or a single stage: only the three scalars are read.
    for stages in [read(text, false), read(&text.replace("=2\n", "=1\n"), true)] {
        assert_eq!(stages.threshold(1, false), 0);
        assert_eq!(stages.rate_up(), 3);
    }
}

/// No clamp: Stage7 lands on EliteStage1 and EliteStage7 on RateUp, in the
/// reader's order (Stage then EliteStage per index, after the rates).
#[test]
fn stage_seven_overlaps_the_elite_table_and_rate_up() {
    let text = "[T]\nWeaponStages=7\nRateUp=9\nEliteStage1=100\nStage7=700\nEliteStage7=77\n";
    let stages = read(text, true);
    assert_eq!(
        stages.threshold(1, true),
        700,
        "Stage7 overwrote EliteStage1"
    );
    assert_eq!(stages.rate_up(), 77, "EliteStage7 overwrote RateUp");
    assert_eq!(stages.threshold(7, false), 700);
}

/// Retail `[YTNK]` and `[YAGGUN]` through the production reader.
#[test]
#[ignore = "slow; CI runs it"]
fn retail_gattling_tables() {
    let Some(rules) = crate::rules::retail_ini_fixture::retail_rulesmd_rules() else {
        return;
    };
    for name in ["YTNK", "YAGGUN"] {
        let object = rules.object(name).unwrap();
        assert!(object.is_gattling, "{name}");
        let stages = &object.gattling_stages;
        assert_eq!(stages.weapon_stages(), 3, "{name}");
        assert_eq!(
            [1, 2, 3].map(|k| stages.threshold(k, false)),
            [200, 400, 600]
        );
        assert_eq!(
            [1, 2, 3].map(|k| stages.threshold(k, true)),
            [100, 200, 300]
        );
        assert_eq!((stages.rate_up(), stages.rate_down()), (1, 50), "{name}");
    }
}
