//! Selected Ares SideExt controls through the retained production Rules owner.
//! Native coverage is initializer/reader-prefix execution, not complete startup.

use super::*;
use crate::rules::ruleset::RuleSet;

fn advance(processed: ProcessedRulesLayers, pass: IniFile) -> ProcessedRulesLayers {
    let (_, trace) = processed.into_ini_and_native_type_construction_trace();
    RulesLayerStack::new(pass)
        .process_with_fixed_art_and_registry_state(
            &IniFile::empty(),
            trace.into_registry_state_discarding_events(),
        )
        .unwrap()
}

#[test]
fn ares_side_sidebar_keys_are_inert_read_the_stock_way() {
    let configured = RulesLayerStack::new(IniFile::from_str(
        "[Sides]\nGDI=UnknownCountry\nNod=UnknownCountry\nThirdSide=UnknownCountry\nFourthSynthetic=UnknownCountry\n\
         [FourthSynthetic]\nSidebar.MixFileIndex=4\nSidebar.YuriFileNames=yes\n",
    ))
    .process()
    .unwrap();
    let rules = RuleSet::from_processed_rules(&advance(configured, IniFile::empty())).unwrap();
    assert_eq!(rules.allocated_sides().count(), 4);
    for (index, _) in rules.allocated_sides() {
        if index.0 < 3 {
            assert_eq!(rules.side_sidebar_mix_file_index(index), None);
            assert_eq!(rules.side_sidebar_yuri_file_names(index), None);
        } else {
            // The fourth Side has the initialized defaults without Ares; the
            // authored Ares keys above stay inert.
            assert_eq!(rules.side_sidebar_mix_file_index(index), Some(1));
            assert_eq!(rules.side_sidebar_yuri_file_names(index), Some(false));
        }
    }
}
