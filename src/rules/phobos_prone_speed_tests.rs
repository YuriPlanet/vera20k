//! Phobos `ProneSpeed` resolution: the switch, the two `[General]` defaults,
//! the InfantryType key, and the `Crawls=` selection between them.
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;

fn rules_with_crawls(global: &str, techno: &str, crawls: Option<bool>) -> RuleSet {
    let ini = format!("[General]\n{global}[InfantryTypes]\n0=TEST\n[TEST]\nStrength=100\n{techno}");
    let art = IniFile::from_str(&match crawls {
        Some(crawls) => format!("[TEST]\nCrawls={}\n", if crawls { "yes" } else { "no" }),
        None => String::new(),
    });
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&IniFile::from_str(&ini), &art)
        .expect("rules with art read");
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
    rules
}

fn resolved(global: &str, techno: &str, crawls: Option<bool>) -> Option<f64> {
    let rules = rules_with_crawls(global, techno, crawls);
    rules.prone_speed_for(rules.object("TEST").expect("TEST type"))
}

/// With no key at all, the switch stays off and the retail integer arms keep
/// running; Phobos's own defaults only apply once the game turns Phobos on.
#[test]
fn prone_speed_applies_only_under_the_switch() {
    assert_eq!(resolved("", "", Some(true)), None);
    assert_eq!(resolved("Phobos=yes\n", "", Some(true)), Some(0.67));
    assert_eq!(resolved("Phobos=no\n", "", Some(true)), None);
    assert_eq!(
        resolved("Phobos=yes\nProneSpeed.Crawls=0.5\n", "", Some(true)),
        Some(0.5)
    );
    // A lone Phobos key turns the extension on, as for the other ported pieces.
    assert_eq!(
        resolved("ProneSpeed.Crawls=0.5\n", "", Some(true)),
        Some(0.5),
        "the [General] key alone switches Phobos on"
    );
    assert_eq!(
        resolved("", "ProneSpeed=1.25\n", None),
        Some(1.25),
        "an InfantryType key alone switches Phobos on"
    );
    assert_eq!(
        resolved("Phobos=no\n", "ProneSpeed=1.25\n", None),
        None,
        "[General] Phobos=no keeps it off even with the type key"
    );
}

/// `Crawls=` is an ARTMD key, so the type only takes the art's value when the
/// art registry projects it. Without the key a type keeps the constructor's
/// true (`0x00523788`).
#[test]
fn prone_speed_follows_the_general_defaults_and_the_crawls_flag() {
    let plain = rules_with_crawls("Phobos=yes\n", "", Some(false));
    let ty = plain.object("TEST").expect("TEST type");
    assert!(!ty.crawls);
    assert_eq!(plain.prone_speed_for(ty), Some(1.5));

    let bare = rules_with_crawls("Phobos=yes\n", "", None);
    let ty = bare.object("TEST").expect("TEST type");
    assert!(ty.crawls, "no art keeps the constructor's Crawls");
    assert_eq!(bare.prone_speed_for(ty), Some(0.67));

    let crawling = rules_with_crawls("Phobos=yes\n", "", Some(true));
    let ty = crawling.object("TEST").expect("TEST type");
    assert!(ty.crawls, "art Crawls=yes reaches the type");
    assert_eq!(crawling.prone_speed_for(ty), Some(0.67));

    // The type key wins over the flag-selected global.
    let keyed = rules_with_crawls("Phobos=yes\n", "ProneSpeed=1.25\n", Some(false));
    assert_eq!(
        keyed.prone_speed_for(keyed.object("TEST").unwrap()),
        Some(1.25)
    );
}
