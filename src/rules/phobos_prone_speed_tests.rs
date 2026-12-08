//! Phobos `ProneSpeed` resolution: the two `[General]` defaults, the
//! InfantryType key, and the `Crawls=` selection between them.
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;

fn rules(global: &str, techno: &str) -> RuleSet {
    let ini = format!("[General]\n{global}[InfantryTypes]\n0=TEST\n[TEST]\nStrength=100\n{techno}");
    RuleSet::from_ini(&IniFile::from_str(&ini)).expect("rules read")
}

/// `Crawls=` is an ARTMD key, so the type only takes the art's value when the
/// art registry projects it. `from_ini_with_fixed_art_for_test` merges the art
/// for the read side; the projection into `ObjectType::crawls` happens in
/// `install_art_data`, as it does in production. Without the key a type keeps
/// the constructor's true (`0x00523788`).
fn rules_with_crawls(global: &str, techno: &str, crawls: bool) -> RuleSet {
    let ini = format!("[General]\n{global}[InfantryTypes]\n0=TEST\n[TEST]\nStrength=100\n{techno}");
    let art = IniFile::from_str(&format!(
        "[TEST]\nCrawls={}\n",
        if crawls { "yes" } else { "no" }
    ));
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&IniFile::from_str(&ini), &art)
        .expect("rules with art read");
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
    rules
}

#[test]
fn prone_speed_follows_the_general_defaults_and_the_crawls_flag() {
    // Untouched rules: Phobos's own defaults, 0.67 crawling and 1.5 not.
    let plain = rules_with_crawls("", "", false);
    let ty = plain.object("TEST").expect("TEST type");
    assert!(!ty.crawls);
    assert_eq!(plain.prone_speed_for(ty), 1.5);

    let bare = rules("", "");
    let ty = bare.object("TEST").expect("TEST type");
    assert!(ty.crawls, "no art keeps the constructor's Crawls");
    assert_eq!(bare.prone_speed_for(ty), 0.67);

    let crawling = rules_with_crawls("", "", true);
    let ty = crawling.object("TEST").expect("TEST type");
    assert!(ty.crawls, "art Crawls=yes reaches the type");
    assert_eq!(crawling.prone_speed_for(ty), 0.67);
}
