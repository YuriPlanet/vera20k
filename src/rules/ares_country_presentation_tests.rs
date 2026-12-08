//! Ares 3.0 CountryExt presentation defaults, reads and ParentCountry copy.

use super::*;
use crate::rules::ruleset::RuleSet;

fn processed(ini: &str) -> RuleSet {
    let processed = RulesLayerStack::new(IniFile::from_str(ini))
        .process()
        .expect("country presentation rules parse");
    RuleSet::from_processed_rules(&processed).expect("country presentation projection")
}

/// `HouseTypeExt::Initialize @ 0x1001C0F0` selects its row by stored ID
/// (`0x1001C107..0x1001C135`), not by registry position.
#[test]
fn ares_country_defaults_match_the_installed_initializer() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = processed("[Countries]\n0=YuriCountry\n1=C1\n2=Americans\n3=Custom\n[Custom]\n");
    assert_eq!(rules.country_flag("Americans"), Some("usai.pcx"));
    assert_eq!(
        rules.country_status_key("Americans"),
        Some("STT:PlayerSideAmerica")
    );
    assert_eq!(
        rules.country_taunt_pattern("Americans"),
        Some("taunts\\tauam%02i.wav")
    );
    assert_eq!(rules.country_flag("YuriCountry"), Some("yrii.pcx"));
    assert_eq!(
        rules.country_status_key("YuriCountry"),
        Some("STT:PlayerSideYuriCountry")
    );
    assert!(rules.country_observer_flag_alt_palette("YuriCountry"));
    // An unlisted ID at a stock position takes the unknown branch.
    assert_eq!(rules.country_flag("C1"), Some("rani.pcx"));
    // The unknown branch at 0x1001C413.
    assert_eq!(rules.country_flag("Custom"), Some("rani.pcx"));
    assert_eq!(rules.country_status_key("Custom"), Some("GUI:Unknown"));
    assert_eq!(
        rules.country_taunt_pattern("Custom"),
        Some("taunts\\tauam%02i.wav")
    );
    assert_eq!(rules.country_list_index("Custom"), 100);
    assert_eq!(rules.country_random_weight("Custom"), 1);
    assert_eq!(rules.country_ai_random_weight("Custom"), 1);
}
