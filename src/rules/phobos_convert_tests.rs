use crate::rules::ini_parser::IniFile;
use crate::rules::phobos_convert::PhobosConvert;
use crate::rules::ruleset::RuleSet;

fn rules(unit_keys: &str) -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(&format!(
        "[General]\nPhobos=yes\n\
         [VehicleTypes]\n0=UNIT\n1=PLAIN\n\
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
        "Convert.HumanToComputer=none\nConvert.ComputerToHuman=none\n\
         Convert.Health=none\nAmmo.AutoConvertType=none\n",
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
