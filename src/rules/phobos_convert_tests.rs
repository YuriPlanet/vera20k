use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
use crate::rules::phobos_convert::PhobosConvert;
use crate::rules::ruleset::RuleSet;

fn rules(unit_keys: &str) -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(&format!(
        "[General]\nPhobos=yes\n\
         [VehicleTypes]\n0=UNIT\n1=PLAIN\n2=NEXT\n\
         [UNIT]\nStrength=100\n{unit_keys}\
         [PLAIN]\nStrength=100\n\
         [NEXT]\nStrength=100\n"
    )))
    .expect("rules")
}

#[test]
fn convert_health_and_ammo_keys_read_defaults_without_swapping() {
    let plain = rules("")
        .object("PLAIN")
        .expect("PLAIN")
        .phobos_convert
        .clone();
    assert_eq!(plain, PhobosConvert::default());
    assert!(!plain.health_enabled());

    let parsed = rules(
        "Convert.HumanToComputer=NEXT\nConvert.ComputerToHuman=PLAIN\n\
         Convert.Health=NEXT\n\
         Convert.Health.AbovePercent=75%\nConvert.Health.BelowPercent=25%\n\
         Ammo.AutoConvertType=NEXT\nAmmo.AutoConvertMinimumAmount=2\n\
         Ammo.AutoConvertMaximumAmount=$4\n",
    );
    assert!(parsed.phobos());
    let unit = parsed.object("UNIT").expect("UNIT");
    let convert = &unit.phobos_convert;
    assert_eq!(convert.human_to_computer.as_deref(), Some("NEXT"));
    assert_eq!(convert.computer_to_human.as_deref(), Some("PLAIN"));
    assert_eq!(convert.health.as_deref(), Some("NEXT"));
    assert_eq!(convert.above_percent, 0.75);
    assert_eq!(convert.below_percent, 0.25);
    assert!(convert.health_enabled());
    assert_eq!(convert.ammo_target.as_deref(), Some("NEXT"));
    assert_eq!(convert.ammo_min, 2);
    assert_eq!(convert.ammo_max, 4);

    let none = rules(
        "Convert.HumanToComputer=none\nConvert.ComputerToHuman=<none>\n\
         Convert.Health=<none>\nAmmo.AutoConvertType=none\n",
    );
    let convert = &none.object("UNIT").expect("UNIT").phobos_convert;
    assert!(convert.human_to_computer.is_none());
    assert!(convert.computer_to_human.is_none());
    assert!(convert.health.is_none());
    assert!(!convert.health_enabled());
    assert!(convert.ammo_target.is_none());

    // The parsed targets and bands enter the rules digest.
    let other = rules(
        "Convert.HumanToComputer=NEXT\nConvert.ComputerToHuman=PLAIN\n\
         Convert.Health=NEXT\n\
         Convert.Health.AbovePercent=75%\nConvert.Health.BelowPercent=25%\n\
         Ammo.AutoConvertType=NEXT\nAmmo.AutoConvertMinimumAmount=2\n\
         Ammo.AutoConvertMaximumAmount=5\n",
    );
    assert_ne!(
        parsed.simulation_config_hash(),
        other.simulation_config_hash()
    );
    let owner_other = rules(
        "Convert.HumanToComputer=PLAIN\nConvert.ComputerToHuman=PLAIN\n\
         Convert.Health=NEXT\n\
         Convert.Health.AbovePercent=75%\nConvert.Health.BelowPercent=25%\n\
         Ammo.AutoConvertType=NEXT\nAmmo.AutoConvertMinimumAmount=2\n\
         Ammo.AutoConvertMaximumAmount=$4\n",
    );
    assert_ne!(
        parsed.simulation_config_hash(),
        owner_other.simulation_config_hash()
    );
}

/// `Valueable<TechnoTypeClass*>` keeps its pointer on `<default>` or an
/// unknown name; `Nullable<TechnoTypeClass*>` clears on `<default>` and keeps
/// its pointer on an unknown name.
#[test]
fn convert_targets_retain_or_clear_per_pointer_reader_across_layers() {
    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[General]\nPhobos=yes\n\
         [VehicleTypes]\n0=UNIT\n1=NEXT\n2=PLAIN\n\
         [UNIT]\nStrength=100\n\
         Convert.HumanToComputer=NEXT\nConvert.ComputerToHuman=NEXT\n\
         Convert.Health=NEXT\nAmmo.AutoConvertType=NEXT\n\
         [NEXT]\nStrength=100\n[PLAIN]\nStrength=100\n",
    ));
    layers.push(
        RulesLayerKind::LangRule,
        IniFile::from_str(
            "[UNIT]\nConvert.HumanToComputer=<default>\n\
             Convert.ComputerToHuman=UNKNOWN\n\
             Convert.Health=<default>\n\
             Ammo.AutoConvertType=UNKNOWN\n",
        ),
    );
    let rules = RuleSet::from_rules_layers(&layers).expect("layered rules");
    let convert = &rules.object("UNIT").expect("UNIT").phobos_convert;
    assert_eq!(
        convert.human_to_computer.as_deref(),
        Some("NEXT"),
        "Valueable <default> is a failed lookup and keeps the earlier pointer"
    );
    assert_eq!(
        convert.computer_to_human.as_deref(),
        Some("NEXT"),
        "Valueable unknown names keep the earlier pointer"
    );
    assert!(
        convert.health.is_none(),
        "Nullable <default> resets the pointer"
    );
    assert_eq!(
        convert.ammo_target.as_deref(),
        Some("NEXT"),
        "Nullable unknown names keep the earlier pointer"
    );
}

/// A Phobos pointer resolves only against the type registry of the pass that
/// reads the key; a target registered in a later pass does not revive an
/// earlier failed lookup.
#[test]
fn convert_targets_do_not_resolve_types_registered_only_in_a_later_pass() {
    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[General]\nPhobos=yes\n\
         [VehicleTypes]\n0=UNIT\n\
         [UNIT]\nStrength=100\n\
         Convert.HumanToComputer=LATER\nConvert.ComputerToHuman=LATER\n\
         Convert.Health=LATER\nAmmo.AutoConvertType=LATER\n",
    ));
    layers.push(
        RulesLayerKind::LangRule,
        IniFile::from_str("[VehicleTypes]\n0=LATER\n[LATER]\nStrength=100\n"),
    );
    let rules = RuleSet::from_rules_layers(&layers).expect("layered rules");
    assert!(rules.object("LATER").is_some());
    let convert = &rules.object("UNIT").expect("UNIT").phobos_convert;
    assert!(convert.human_to_computer.is_none());
    assert!(convert.computer_to_human.is_none());
    assert!(convert.health.is_none());
    assert!(convert.ammo_target.is_none());
}
