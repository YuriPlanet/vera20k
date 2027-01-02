//! Phobos `EVA.Sold` (`Ext/TechnoType/Body.cpp:844`) reader, fixed-catalog
//! binding and rules-digest controls.

use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::rules::sound_ini::EvaRegistry;

const CATALOG: &str = "[DialogList]\n0=EVA_UnitSold\n1=EVA_StructureSold\n2=EVA_CustomSold\n";

#[test]
fn eva_sold_reads_named_and_treats_a_blank_key_as_absent() {
    let ini = IniFile::from_str(&format!(
        "{CATALOG}[General]\nPhobos=yes\n[VehicleTypes]\n0=ABSENT\n1=BLANK\n2=NAMED\n\
         [ABSENT]\nStrength=1\n[BLANK]\nEVA.Sold=\n\
         [NAMED]\nEVA.Sold=EVA_CustomSold\n"
    ));
    let rules = RuleSet::from_ini(&ini).unwrap();
    assert!(rules.phobos());
    assert_eq!(
        rules.object("ABSENT").unwrap().phobos_eva_sold(),
        None,
        "an absent key keeps the stock sale line"
    );
    assert_eq!(
        rules.object("BLANK").unwrap().phobos_eva_sold(),
        None,
        "the text parser drops `EVA.Sold=`, matching gamemd's parser shape"
    );
    assert_eq!(
        rules.object("NAMED").unwrap().phobos_eva_sold(),
        Some(Some("EVA_CustomSold"))
    );
}

#[test]
fn the_key_alone_turns_phobos_on_and_names_the_digest_values() {
    let plain = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=UNIT\n[UNIT]\nStrength=1\n",
    ))
    .unwrap();
    assert!(!plain.phobos());
    assert_eq!(plain.object("UNIT").unwrap().phobos_eva_sold(), None);

    let named = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=UNIT\n[UNIT]\nStrength=1\nEVA.Sold=EVA_StructureSold\n",
    ))
    .unwrap();
    assert!(named.phobos(), "the Phobos key enables Phobos on its own");
    assert_eq!(
        named.object("UNIT").unwrap().phobos_eva_sold(),
        Some(Some("EVA_StructureSold"))
    );

    let other = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=UNIT\n[UNIT]\nStrength=1\nEVA.Sold=EVA_UnitSold\n",
    ))
    .unwrap();
    assert_ne!(
        named.simulation_config_hash(),
        other.simulation_config_hash(),
        "the replacement cue enters the rules digest"
    );
    assert_ne!(
        named.simulation_config_hash(),
        plain.simulation_config_hash()
    );
}

#[test]
fn the_phobos_master_switch_off_clears_eva_sold() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=no\n[VehicleTypes]\n0=UNIT\n[UNIT]\n\
         Strength=1\nEVA.Sold=EVA_StructureSold\n",
    ))
    .unwrap();
    assert!(!rules.phobos());
    assert_eq!(rules.object("UNIT").unwrap().phobos_eva_sold(), None);
}

#[test]
fn the_fixed_catalog_binds_names_case_insensitively_and_rejects_unknowns() {
    let ini = IniFile::from_str(&format!(
        "{CATALOG}[General]\nPhobos=yes\n[VehicleTypes]\n0=NAMED\n1=UNKNOWN\n2=PLAIN\n\
         [NAMED]\nEVA.Sold=eva_customsold\n\
         [UNKNOWN]\nEVA.Sold=EVA_NoSuchEvent\n[PLAIN]\nStrength=1\n"
    ));
    let eva = EvaRegistry::from_ini(&ini);
    let mut rules = RuleSet::from_ini(&ini).unwrap();
    assert_eq!(
        rules.object("NAMED").unwrap().phobos_eva_sold(),
        Some(Some("eva_customsold"))
    );
    rules.bind_type_eva_references(&ini, &eva);
    assert_eq!(
        rules.object("NAMED").unwrap().phobos_eva_sold(),
        Some(Some("EVA_CustomSold")),
        "the binder stores the catalog's spelling"
    );
    assert_eq!(
        rules.object("UNKNOWN").unwrap().phobos_eva_sold(),
        None,
        "an unknown name leaves the field unset, so the stock line plays"
    );
    assert_eq!(rules.object("PLAIN").unwrap().phobos_eva_sold(), None);
}

/// `NullableIdx<VoxClass>::Read`: `VoxClass::FindIndex` first, then
/// `INIClass::IsBlank` (`none`/`<none>`) stores native `-1` silence.
#[test]
fn the_none_sentinels_store_explicit_silence_but_a_registered_name_wins() {
    let ini = IniFile::from_str(
        "[DialogList]\n0=EVA_UnitSold\n1=EVA_StructureSold\n2=EVA_CustomSold\n3=none\n\
         [General]\nPhobos=yes\n[VehicleTypes]\n0=LITERAL_NONE\n\
         1=ANGLE_NONE\n2=CUSTOM_NONE\n\
         [LITERAL_NONE]\nEVA.Sold=none\n\
         [ANGLE_NONE]\nEVA.Sold=<none>\n\
         [CUSTOM_NONE]\nEVA.Sold=EVA_CustomSold\n",
    );
    let eva = EvaRegistry::from_ini(&ini);
    let mut rules = RuleSet::from_ini(&ini).unwrap();
    rules.bind_type_eva_references(&ini, &eva);
    assert_eq!(
        rules.object("LITERAL_NONE").unwrap().phobos_eva_sold(),
        Some(Some("none")),
        "FindIndex finds a registered `[DialogList]` entry named none first"
    );
    assert_eq!(
        rules.object("ANGLE_NONE").unwrap().phobos_eva_sold(),
        Some(None),
        "IsBlank(<none>) stores -1 and silences the stock line"
    );
    assert_eq!(
        rules.object("CUSTOM_NONE").unwrap().phobos_eva_sold(),
        Some(Some("EVA_CustomSold"))
    );
}

/// Each projected rules pass is its own `NullableIdx::Read`: a later unknown
/// name logs a parse failure and keeps the previous pass's valid state.
#[test]
fn a_later_passes_unknown_name_keeps_the_previous_passes_sale_cue() {
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};

    let root = IniFile::from_str(&format!(
        "{CATALOG}[General]\nPhobos=yes\n[VehicleTypes]\n0=UNIT\n\
         [UNIT]\nStrength=1\nEVA.Sold=EVA_CustomSold\n"
    ));
    let mut layers = RulesLayerStack::new(root);
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[UNIT]\nEVA.Sold=EVA_NoSuchEvent\n"),
    );
    let processed = layers.process().unwrap();
    let eva = EvaRegistry::from_ini(processed.ini());
    let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
    rules.bind_type_eva_references(processed.ini(), &eva);
    assert_eq!(
        rules.object("UNIT").unwrap().phobos_eva_sold(),
        Some(Some("EVA_CustomSold")),
        "the later unknown name retains the earlier registered cue"
    );
}
