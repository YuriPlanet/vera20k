use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::RulesLayerStack;
use crate::rules::ruleset::RuleSet;
use crate::util::extension_setting::ExtensionSetting::{Auto, Off};

#[test]
fn allow_ai_attack_friendlies_reads_default_and_turns_kratos_on() {
    let plain = RuleSet::from_ini(&IniFile::from_str("")).unwrap();
    assert!(!plain.kratos(), "the absent key leaves Kratos off in Auto");
    assert!(!plain.allows_ai_attack_friendlies());

    for (value, allowed) in [("yes", true), ("no", false)] {
        let ini = IniFile::from_str(&format!(
            "[CombatDamage]\nAllowAIAttackFriendlies={value}\n"
        ));
        let rules = RuleSet::from_ini(&ini).unwrap();
        assert!(rules.kratos(), "the key turns Kratos on in Auto: {value}");
        assert_eq!(
            rules.allows_ai_attack_friendlies(),
            allowed,
            "AllowAIAttackFriendlies={value}"
        );
    }
}

#[test]
fn kratos_off_keeps_the_stock_allied_target_drop() {
    let ini = IniFile::from_str("[CombatDamage]\nAllowAIAttackFriendlies=yes\n");
    let auto = RuleSet::from_ini(&ini).unwrap();
    assert!(auto.allows_ai_attack_friendlies());

    for (setting, allowed) in [(Auto, true), (Off, false)] {
        let processed = RulesLayerStack::new(ini.clone())
            .with_kratos_setting(setting)
            .process()
            .unwrap();
        let rules = RuleSet::from_processed_rules(&processed).unwrap();
        assert_eq!(
            rules.allows_ai_attack_friendlies(),
            allowed,
            "Kratos setting {setting:?}"
        );
    }
}
