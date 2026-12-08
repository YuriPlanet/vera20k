//! The tests of `rules::building_extra_power` that run against the engine (moved from
//! its inline `tests` module, which the rules crate cannot build).

use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
use crate::rules::ruleset::RuleSet;

/// `[GAP]` read by the rules root, then by a map layer.
fn layered(root: &str, map: &str) -> (i32, i32) {
    let mut layers = RulesLayerStack::new(IniFile::from_str(&format!(
        "[BuildingTypes]\n0=GAP\n[GAP]\n{root}"
    )));
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str(&format!("[GAP]\n{map}")),
    );
    let rules = RuleSet::from_processed_rules(&layers.process().unwrap()).unwrap();
    let extra = rules.object("GAP").unwrap().extra_power;
    (extra.output(), extra.drain())
}

/// ReadINI `0x004610A0..0x004610D2` over two reached passes: a later
/// non-negative value keeps the earlier drain; a later negative one
/// replaces it and clears the output; an absent key re-reads the default.
#[test]
fn a_later_non_negative_extra_power_keeps_the_earlier_drain() {
    assert_eq!(layered("ExtraPower=-9000\n", "ExtraPower=0\n"), (0, 9000));
    assert_eq!(
        layered("ExtraPower=-9000\n", "ExtraPower=100\n"),
        (100, 9000)
    );
    assert_eq!(layered("ExtraPower=-9000\n", "Strength=1\n"), (0, 9000));
    assert_eq!(layered("ExtraPower=100\n", "ExtraPower=-50\n"), (0, 50));
    assert_eq!(layered("ExtraPower=100\n", "Strength=1\n"), (100, 0));
    assert_eq!(layered("Strength=1\n", "Strength=1\n"), (0, 0));
}

/// The same through the retail startup/mode/map owner: a map that sets
/// the stock Gap Generator's `ExtraPower=0` leaves its 9000 drain.
#[test]
#[ignore = "slow; CI runs it"]
fn a_retail_map_extra_power_of_zero_keeps_the_gap_generator_drain() {
    let patch = IniFile::from_str("[GAGAP]\nExtraPower=0\n");
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch(&patch)
    else {
        return;
    };
    let extra = retail.rules.object("GAGAP").unwrap().extra_power;
    assert_eq!((extra.output(), extra.drain()), (0, 9000));
}
