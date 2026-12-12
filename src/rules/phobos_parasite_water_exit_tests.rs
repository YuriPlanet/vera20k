//! Phobos `Parasite.AllowWaterExit` (`RulesExt::Parasite_AllowWaterExit` and
//! `TechnoTypeExt::Parasite_AllowWaterExit`).

use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::RulesLayerStack;
use crate::rules::ruleset::RuleSet;

fn rules_with(general: &str, tank_key: &str, ship_key: &str) -> RuleSet {
    let processed = RulesLayerStack::new(IniFile::from_str(&format!(
        "[General]\n{general}\
         [VehicleTypes]\n0=TANK\n1=SHIP\n\
         [TANK]\nStrength=200\nNaval=no\n{tank_key}\n\
         [SHIP]\nStrength=200\nNaval=yes\n{ship_key}\n"
    )))
    .process()
    .unwrap();
    RuleSet::from_processed_rules(&processed).unwrap()
}

fn water_exit(rules: &RuleSet, id: &str) -> Option<bool> {
    rules.object(id).unwrap().parasite_allow_water_exit(rules)
}

#[test]
fn without_the_key_the_original_naval_answer_is_kept() {
    let rules = rules_with("", "", "");
    assert!(!rules.phobos());
    assert_eq!(water_exit(&rules, "TANK"), None);
    assert_eq!(water_exit(&rules, "SHIP"), None);

    let off = rules_with(
        "Phobos=no\nParasite.AllowWaterExit=yes\n",
        "Parasite.AllowWaterExit=yes\n",
        "",
    );
    assert!(!off.phobos(), "[General] Phobos=no wins over the keys");
    assert_eq!(water_exit(&off, "TANK"), None);
}

#[test]
fn the_global_key_supplies_both_answers_and_turns_phobos_on() {
    let yes = rules_with("Parasite.AllowWaterExit=yes\n", "", "");
    assert!(yes.phobos(), "the key alone turns Phobos on");
    assert_eq!(water_exit(&yes, "TANK"), Some(true));
    assert_eq!(water_exit(&yes, "SHIP"), Some(true));

    let no = rules_with("Parasite.AllowWaterExit=no\n", "", "");
    assert_eq!(water_exit(&no, "TANK"), Some(false));
    assert_eq!(water_exit(&no, "SHIP"), Some(false));
}

#[test]
fn a_type_key_alone_turns_phobos_on() {
    let rules = rules_with("", "Parasite.AllowWaterExit=yes\n", "");
    assert!(rules.phobos(), "a per-type key alone turns Phobos on");
    assert_eq!(water_exit(&rules, "TANK"), Some(true));
    assert_eq!(water_exit(&rules, "SHIP"), None);
}

#[test]
fn the_keys_enter_the_simulation_config_hash() {
    let base = rules_with("Phobos=yes\n", "", "");
    assert!(base.phobos());
    let before = base.simulation_config_hash();

    let mut global = base.clone();
    global.general.parasite_allow_water_exit = Some(true);
    assert_ne!(
        before,
        global.simulation_config_hash(),
        "the global value is part of the digest"
    );

    let mut own = base.clone();
    let tank = own
        .object_list
        .iter_mut()
        .find(|object| object.id.eq_ignore_ascii_case("TANK"))
        .unwrap();
    tank.phobos_parasite_allow_water_exit = Some(false);
    assert_ne!(
        before,
        own.simulation_config_hash(),
        "a type's value is part of the digest"
    );
}

#[test]
fn a_type_key_overrides_the_global_answer() {
    let global_yes = rules_with(
        "Phobos=yes\nParasite.AllowWaterExit=yes\n",
        "Parasite.AllowWaterExit=no\n",
        "",
    );
    assert_eq!(water_exit(&global_yes, "TANK"), Some(false));
    assert_eq!(water_exit(&global_yes, "SHIP"), Some(true));

    let global_no = rules_with(
        "Phobos=yes\nParasite.AllowWaterExit=no\n",
        "Parasite.AllowWaterExit=yes\n",
        "",
    );
    assert_eq!(water_exit(&global_no, "TANK"), Some(true));
    assert_eq!(water_exit(&global_no, "SHIP"), Some(false));
}
