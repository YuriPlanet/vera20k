//! Phobos custom radiation type reads and effective resolution.

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;

#[test]
fn global_detonate_and_owner_flags_reach_from_globals() {
    use crate::rules::native_processing::RulesLayerStack;
    let processed = RulesLayerStack::new(IniFile::from_str(
        "[Radiation]\n\
         RadSiteWarhead=RadSite\n\
         RadSiteWarhead.Detonate=yes\n\
         RadSiteWarhead.Detonate.Full=no\n\
         RadHasOwner=yes\n\
         RadHasInvoker=yes\n",
    ))
    .process()
    .expect("process");
    let rules = RuleSet::from_processed_rules(&processed).expect("project");
    let effective = EffectiveRadiation::from_globals(&rules.radiation);
    assert!(effective.site_warhead_detonate);
    assert!(!effective.site_warhead_detonate_full);
    assert!(effective.has_owner);
    assert!(effective.has_invoker);
}

#[test]
fn a_custom_type_resets_nullables_to_the_global_values() {
    use crate::rules::native_processing::RulesLayerStack;
    let processed = RulesLayerStack::new(IniFile::from_str(
        "[Radiation]\n\
         RadLevelFactor=0.2\n\
         RadColor=0,255,0\n\
         RadSiteWarhead=RadSite\n\
         [RadiationTypes]\n\
         0=Custom\n\
         [Custom]\n\
         RadLevelFactor=<default>\n\
         RadColor=none\n\
         RadSiteWarhead=<default>\n\
         RadSiteWarhead.Detonate=\n\
         RadLevelMax=50\n",
    ))
    .process()
    .expect("process");
    let rules = RuleSet::from_processed_rules(&processed).expect("project");
    let effective = effective_radiation(&rules, Some("Custom"));
    assert!((effective.level_factor - 0.2).abs() < 1e-6);
    assert_eq!(effective.color, (0, 255, 0));
    assert_eq!(effective.site_warhead, "RadSite");
    assert!(!effective.site_warhead_detonate);
    assert_eq!(effective.level_max, 50);
}

#[test]
fn an_unlisted_weapon_type_loads_its_own_section() {
    use crate::rules::native_processing::RulesLayerStack;
    let processed = RulesLayerStack::new(IniFile::from_str(
        "[WeaponTypes]\n\
         0=GUN\n\
         [GUN]\n\
         RadType=Unlisted\n\
         [Unlisted]\n\
         RadLevelFactor=0.75\n\
         RadLevelMax=42\n",
    ))
    .process()
    .expect("process");
    let rules = RuleSet::from_processed_rules(&processed).expect("project");
    let effective = effective_radiation(&rules, Some("Unlisted"));
    assert!((effective.level_factor - 0.75).abs() < 1e-6);
    assert_eq!(effective.level_max, 42);
}

#[test]
fn an_unknown_site_warhead_resolves_to_the_reserved_default() {
    use crate::rules::native_processing::RulesLayerStack;
    let processed = RulesLayerStack::new(IniFile::from_str(
        "[General]\n\
         Phobos=yes\n\
         [RadiationTypes]\n\
         0=Custom\n\
         [Custom]\n\
         RadSiteWarhead=NoSuchWarhead\n",
    ))
    .process()
    .expect("process");
    let rules = RuleSet::from_processed_rules(&processed).expect("project");
    assert!(rules.warhead("NoSuchWarhead").is_none());
    assert!(
        rules
            .warhead(crate::rules::phobos_radiation::DEFAULT_RADIATION_WARHEAD_ID)
            .is_some(),
        "the reserved default gives the receiver a valid handle"
    );
}

#[test]
fn an_unknown_site_warhead_seeds_the_phobos_prevent_scatter_default() {
    use crate::rules::native_processing::RulesLayerStack;
    let processed = RulesLayerStack::new(IniFile::from_str(
        "[General]\n\
         Phobos=yes\n\
         [CombatDamage]\n\
         Warhead.PreventScatter=yes\n\
         [RadiationTypes]\n\
         0=Custom\n\
         [Custom]\n\
         RadSiteWarhead=NoSuchWarhead\n",
    ))
    .process()
    .expect("process");
    let rules = RuleSet::from_processed_rules(&processed).expect("project");
    let reserved = rules
        .warhead(crate::rules::phobos_radiation::DEFAULT_RADIATION_WARHEAD_ID)
        .expect("reserved default warhead");
    assert!(
        reserved
            .ares_rules()
            .is_some_and(|rules| rules.combat().prevent_scatter()),
        "the global default reaches the reserved warhead without Ares"
    );
}

#[test]
fn a_types_own_building_damage_max_count_enters_the_rules_digest() {
    let mut rules = RuleSet::from_ini(&IniFile::from_str("[General]\n")).unwrap();
    rules.set_phobos_for_test(true);
    let unset = rules.simulation_config_hash();
    rules.radiation.radiation_types.types[0].building_damage_max_count = Some(7);
    assert_ne!(
        rules.simulation_config_hash(),
        unset,
        "the key changes play and must enter the rules digest"
    );
}

#[test]
fn the_catalog_survives_a_processed_rules_round_trip() {
    use crate::rules::native_processing::RulesLayerStack;
    let layers = RulesLayerStack::new(IniFile::from_str(
        "[RadiationTypes]\n0=ToxicField\n[ToxicField]\nRadLevelFactor=1.0\n",
    ))
    .process()
    .expect("process");
    let bytes = crate::util::save_codec::serialize(&layers).expect("serialize");
    let restored: crate::rules::native_processing::ProcessedRulesLayers =
        crate::util::save_codec::deserialize(&bytes).expect("deserialize");
    let rules = RuleSet::from_processed_rules(&restored).expect("project");
    assert_eq!(
        effective_radiation(&rules, Some("ToxicField")).level_factor,
        1.0,
        "the retained catalog crosses the save boundary"
    );
}
