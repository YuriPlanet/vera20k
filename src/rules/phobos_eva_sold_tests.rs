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
