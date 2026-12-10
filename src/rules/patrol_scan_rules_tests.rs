//! The `[AI] PatrolScan=` read through the production Rules pass owner,
//! against the executed native outputs in `tools/team_patrol.json`.

use super::{NativeRulesRegistryState, RulesLayerKind, RulesLayerStack};
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::{GeneralRules, RuleSet};
use crate::util::native_x87::NativeF64Bits;

/// The expected retained bits and periods are executed native outputs, including
/// the decimal-float/percentage distinction. This also exercises the production
/// process reader, rather than independently parsing a scalar for the test.
#[test]
fn patrol_scan_production_reader_and_period_match_original() {
    let native = crate::test_fixture::json("tools/team_patrol.json");
    let default_bits = u64::from_str_radix(native["default_bits"].as_str().unwrap(), 16).unwrap();
    assert_eq!(
        GeneralRules::default().patrol_scan_minutes.bits(),
        default_bits
    );
    for row in native["rules"].as_array().unwrap() {
        // The oracle supplies this prior directly. Its 0.1 bits are not the
        // original ReadDouble("10%") result (which is one ulp lower).
        let initial = NativeF64Bits::from_bits(
            u64::from_str_radix(row["initial_bits"].as_str().unwrap(), 16).unwrap(),
        );
        let registry =
            NativeRulesRegistryState::default().with_patrol_scan_minutes_for_test(initial);
        let mut layers = RulesLayerStack::new(IniFile::empty());
        let pass = row["raw"].as_str().map_or_else(
            || "[AI]\nFixtureOnly=1\n".to_owned(),
            |raw| format!("[AI]\nPatrolScan={raw}\n"),
        );
        layers.push(RulesLayerKind::Scenario, IniFile::from_str(&pass));
        let processed = layers
            .process_with_fixed_art_and_registry_state(&IniFile::empty(), registry)
            .unwrap();
        let rules = RuleSet::from_processed_rules(&processed).unwrap();
        assert_eq!(
            rules.general.patrol_scan_minutes.bits(),
            u64::from_str_radix(row["output_bits"].as_str().unwrap(), 16).unwrap(),
            "{row}"
        );
        assert_eq!(
            i64::from(rules.general.patrol_scan_frames()),
            row["ticks"].as_i64().unwrap(),
            "{row}"
        );
    }
    // A General-only spelling must not enter the independently gated AI read.
    let misplaced = RuleSet::from_ini(&IniFile::from_str("[General]\nPatrolScan=10%\n")).unwrap();
    assert_eq!(misplaced.general.patrol_scan_minutes.bits(), default_bits);
}
