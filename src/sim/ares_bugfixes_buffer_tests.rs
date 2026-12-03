//! Ares 3.0 list-buffer fixes (`ares-src/src/Misc/Bugfixes.Buffer.cpp`)
//! through the production readers. Each test names its hooks.

use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;

/// 130 empty comma tokens: strtok skips them, but they fill the original
/// 128-byte buffer so that a name after them is cut off.
fn past_128() -> String {
    ",".repeat(130)
}

fn rules(source: &str) -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(source)).expect("buffer rules")
}

/// INIClass_ReadHouseTypesList (1005BED0, hook 0x4750EC; strtok 1005BEF0,
/// hook 0x475107): a house named past 128 bytes still enters the mask.
#[test]
fn ares_house_lists_read_past_128_bytes() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = rules(&format!(
        "[Countries]\n0=Americans\n1=Russians\n[VehicleTypes]\n0=TANK\n\
         [TANK]\nStrength=100\nRequiredHouses={},Russians\n",
        past_128()
    ));
    assert_eq!(
        rules.object("TANK").unwrap().required_houses_mask(&rules),
        0b10
    );
}
