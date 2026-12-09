//! Phobos `[ShieldTypes]` reader regressions.

use super::*;
use crate::rules::ini_parser::IniFile;

#[test]
fn registry_walk_reads_duplicate_keys_through_name_reader() {
    let stored = "B".repeat(31);
    let incoming = format!("{stored}x");
    let mut catalog = ShieldTypeCatalog::default();
    catalog.apply_pass(&IniFile::from_str(&format!(
        "[ShieldTypes]\nROOT=SHORT\nROOT={incoming}\nSHOW=TAIL\n"
    )));
    assert_eq!(
        catalog.names().collect::<Vec<_>>(),
        [stored.as_str(), stored.as_str(), "TAIL"]
    );
}

#[test]
fn a_shield_catalog_and_binding_are_the_runtime_switch() {
    let stock = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str("[General]\n"))
        .expect("stock rules");
    assert!(!stock.phobos());
    assert!(stock.shield_type("S").is_none());

    let modded = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(
        "[ShieldTypes]\n0=S\n\n[S]\nStrength=100\n\n\
         [VehicleTypes]\n0=TEST\n\n[TEST]\nStrength=200\nShieldType=S\n",
    ))
    .expect("shield rules");
    assert!(modded.phobos());
    assert_eq!(modded.shield_type("S").unwrap().strength, 100);
    assert_eq!(modded.object("TEST").unwrap().shield_type(), Some("S"));
}

/// `[General] Phobos=no` keeps a file with `[ShieldTypes]` and `ShieldType=`
/// from binding or listing any shield, so the data alone is the switch.
#[test]
fn phobos_off_drops_shield_types_and_bindings() {
    let off = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=no\n\
         [ShieldTypes]\n0=S\n\n[S]\nStrength=100\n\n\
         [VehicleTypes]\n0=TEST\n\n[TEST]\nStrength=200\nShieldType=S\n",
    ))
    .expect("shield rules with Phobos off");
    assert!(!off.phobos());
    assert!(off.shield_type("S").is_none());
    assert_eq!(off.shield_type_names().count(), 0);
}
