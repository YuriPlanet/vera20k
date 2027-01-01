//! Kratos `AttachEffectTypes` rule-reader hardening tests.

use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;

fn rules_with(extra: &str) -> RuleSet {
    let ini = IniFile::from_str(&format!(
        "[VehicleTypes]\n0=TANK\n[TANK]\nStrength=300\n{extra}\n"
    ));
    RuleSet::from_ini(&ini).expect("rules fixture should parse")
}

#[test]
fn non_ascii_section_key_does_not_panic_kratos_rules_discovery() {
    let key = "éééééééé";
    let rules = rules_with(&format!("[{key}]\n{key}=1\n"));
    let _ = rules;
}

#[test]
fn non_ascii_key_in_ae_section_does_not_panic_vector_prefix_check() {
    let rules = rules_with("[Buff]\nDuration=-1\nStatus.FirepowerMultiplier=2\nAnim.xé=1\n");
    let buff = rules
        .kratos_attach_effect_types()
        .entry("Buff")
        .expect("Buff AE type");
    assert_eq!(buff.status.firepower_multiplier, 2.0);
}

#[test]
fn kratos_integer_tokens_use_native_parser_prefix_rules() {
    let rules =
        rules_with("[Buff]\nDuration=-1\nDestroySelf=10abc\nStatus.FirepowerMultiplier=2\n");
    let buff = rules
        .kratos_attach_effect_types()
        .entry("Buff")
        .expect("Buff AE type");
    assert_eq!(buff.destroy_self.delay, 10);
}
