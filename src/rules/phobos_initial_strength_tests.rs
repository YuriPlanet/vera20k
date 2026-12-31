//! Phobos TechnoType `InitialStrength` and BuildingType
//! `InitialStrength.Cloning` rules reads.
use crate::rules::ini_parser::IniFile;
use crate::rules::ini_parser::ini_value::PartialDoublePair;
use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
use crate::rules::ruleset::RuleSet;

fn rules(global: &str, infantry: &str, building: &str) -> RuleSet {
    let ini = IniFile::from_str(&format!(
        "[General]\n{global}[InfantryTypes]\n0=INF\n[VehicleTypes]\n0=VEH\n\
         [BuildingTypes]\n0=VAT\n[INF]\nStrength=100\n{infantry}\
         [VEH]\nStrength=200\n[VAT]\nStrength=500\nCloning=yes\n{building}"
    ));
    RuleSet::from_ini(&ini).expect("rules should parse")
}

fn layered_rules(rulesmd: &str, scenario: &str) -> RuleSet {
    let mut layers = RulesLayerStack::new(IniFile::from_str(rulesmd));
    layers.push(RulesLayerKind::Scenario, IniFile::from_str(scenario));
    let processed = layers.process_with_fixed_art(&IniFile::empty()).unwrap();
    RuleSet::from_processed_rules(&processed).unwrap()
}

#[test]
fn initial_strength_keeps_unset_and_clamps_to_strength() {
    let absent = rules("", "", "");
    assert!(!absent.phobos(), "no Phobos key was read");
    assert_eq!(absent.object("INF").unwrap().initial_strength, None);

    for (raw, expected) in [("0", 1), ("-20", 1), ("35", 35), ("100", 100), ("999", 100)] {
        let rules = rules("", &format!("InitialStrength={raw}\n"), "");
        assert!(
            rules.phobos(),
            "InitialStrength is a Phobos input even while clamped"
        );
        assert_eq!(
            rules.object("INF").unwrap().initial_strength,
            Some(expected)
        );
    }
}

#[test]
fn initial_strength_cloning_parses_a_single_or_range_value() {
    let default = rules("Phobos=yes\n", "", "");
    let pair = default.object("VAT").unwrap().initial_strength_cloning;
    assert_eq!(pair, PartialDoublePair::single(1.0));
    assert!(pair.is_single());

    let single = rules("", "", "InitialStrength.Cloning=0.5\n");
    assert!(single.phobos());
    let pair = single.object("VAT").unwrap().initial_strength_cloning;
    assert_eq!(pair, PartialDoublePair::single(0.5));
    assert!(pair.is_single());

    let range = rules("", "", "InitialStrength.Cloning=0.25, 0.75\n");
    let pair = range.object("VAT").unwrap().initial_strength_cloning;
    assert_eq!(
        pair,
        PartialDoublePair {
            low: 0.25,
            high: 0.75,
            values: 2,
        }
    );
    assert!(!pair.is_single());

    let percent = rules("", "", "InitialStrength.Cloning=50%, 75%\n");
    let pair = percent.object("VAT").unwrap().initial_strength_cloning;
    assert_eq!(pair.values, 2);
    assert!((pair.low - 0.5).abs() < 1e-6);
    assert!((pair.high - 0.75).abs() < 1e-6);

    let partial = rules("", "", "InitialStrength.Cloning=0.5, junk\n");
    let pair = partial.object("VAT").unwrap().initial_strength_cloning;
    assert_eq!(pair, PartialDoublePair::single(0.5));
}

#[test]
fn initial_strength_cloning_is_read_only_from_building_sections() {
    let ini = IniFile::from_str(
        "[InfantryTypes]\n0=INF\n[VehicleTypes]\n0=VEH\n[BuildingTypes]\n0=VAT\n\
         [INF]\nStrength=100\n[VEH]\nStrength=200\nInitialStrength.Cloning=0.5\n\
         [VAT]\nStrength=500\nCloning=yes\n",
    );
    let rules = RuleSet::from_ini(&ini).expect("rules should parse");
    assert!(
        !rules.phobos(),
        "a non-building InitialStrength.Cloning is not a Phobos read"
    );
    assert_eq!(
        rules.object("VEH").unwrap().initial_strength_cloning,
        PartialDoublePair::single(1.0)
    );
}

#[test]
fn initial_strength_is_clamped_again_after_every_reached_pass() {
    let rulesmd = "[InfantryTypes]\n0=INF\n[INF]\nStrength=100\nInitialStrength=999\n";
    let raised = layered_rules(rulesmd, "[INF]\nStrength=300\n");
    assert_eq!(
        raised.object("INF").unwrap().initial_strength,
        Some(100),
        "a later pass raising Strength keeps the value clamped on an earlier pass"
    );

    let rulesmd = "[InfantryTypes]\n0=INF\n[INF]\nStrength=300\nInitialStrength=250\n";
    let lowered = layered_rules(rulesmd, "[INF]\nStrength=200\n");
    assert_eq!(
        lowered.object("INF").unwrap().initial_strength,
        Some(200),
        "a later pass lowering Strength clamps the retained value again"
    );

    let rulesmd = "[InfantryTypes]\n0=INF\n[INF]\nStrength=100\n";
    let unset = layered_rules(rulesmd, "[INF]\nStrength=50\n");
    assert_eq!(unset.object("INF").unwrap().initial_strength, None);
}

#[test]
fn partial_vector_parsers_stop_at_128_byte_tokens() {
    let long_127 = "0".repeat(127);
    let long_128 = "0".repeat(128);

    let pair = |raw: &str| {
        rules("", "", &format!("InitialStrength.Cloning={raw}\n"))
            .object("VAT")
            .unwrap()
            .initial_strength_cloning
    };
    let accepted = pair(&format!("0.5,{long_127}"));
    assert_eq!(accepted.values, 2);
    assert_eq!(accepted.low, 0.5);
    let rejected = pair(&format!("0.5,{long_128}"));
    assert_eq!(rejected.values, 1);
    assert_eq!(rejected.low, 0.5);

    let section_raw = |token: &str| {
        let ini = IniFile::from_str(&format!("[INF]\nAmmoPipOffset={token},7\n"));
        ini.section("INF")
            .unwrap()
            .read_phobos_int_pair("AmmoPipOffset", [99, 98])
    };
    assert_eq!(section_raw(&long_127), [0, 7]);
    assert_eq!(section_raw(&long_128), [99, 98]);
}

#[test]
fn phobos_master_off_still_reads_but_runtime_guards_the_answer() {
    let rules = rules(
        "Phobos=no\n",
        "InitialStrength=25\n",
        "InitialStrength.Cloning=0.5\n",
    );
    assert!(!rules.phobos());
    let infantry = rules.object("INF").unwrap();
    assert_eq!(infantry.initial_strength, Some(25));
    assert_eq!(
        rules.object("VAT").unwrap().initial_strength_cloning,
        PartialDoublePair::single(0.5)
    );
}
