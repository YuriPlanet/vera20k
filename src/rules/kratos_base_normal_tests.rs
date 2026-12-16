use crate::rules::ini_parser::IniFile;
use crate::rules::kratos_base_normal::KratosBaseNormal;
use crate::rules::native_processing::RulesLayerStack;
use crate::rules::ruleset::RuleSet;
use crate::util::extension_setting::ExtensionSetting::{Auto, Off};

fn types_rules(combat: &str, shock_extra: &str, tank_extra: &str, plane_extra: &str) -> RuleSet {
    let ini = IniFile::from_str(&format!(
        "[Countries]\n0=Americans\n[InfantryTypes]\n0=SHOCK\n[VehicleTypes]\n0=TANK\n\
         [AircraftTypes]\n0=PLANE\n[BuildingTypes]\n0=YARD\n\
         [CombatDamage]\n{combat}\n\
         [SHOCK]\nStrength=100\n{shock_extra}\n\
         [TANK]\nStrength=300\n{tank_extra}\n\
         [PLANE]\nStrength=200\n{plane_extra}\n\
         [YARD]\nStrength=1000\nFoundation=2x2\n"
    ));
    RuleSet::from_ini(&ini).expect("Kratos BaseNormal fixture rules should parse")
}

#[test]
fn base_normal_globals_default_false_and_turn_kratos_on() {
    let plain = RuleSet::from_ini(&IniFile::from_str("")).unwrap();
    assert!(!plain.kratos());
    assert!(!plain.allows_unit_as_base_normal());
    assert!(!plain.allows_jumpjet_as_base_normal());
    assert!(!plain.allows_stand_as_base_normal());

    for (key, unit, jumpjet, stand) in [
        ("AllowUnitAsBaseNormal", true, false, false),
        ("AllowJumpjetAsBaseNormal", false, true, false),
        ("AllowStandAsBaseNormal", false, false, true),
    ] {
        for (value, expected) in [("yes", true), ("no", false)] {
            let rules = types_rules(&format!("{key}={value}"), "", "", "");
            assert!(rules.kratos(), "{key}={value} turns Kratos on");
            assert_eq!(rules.allows_unit_as_base_normal(), unit && expected);
            assert_eq!(rules.allows_jumpjet_as_base_normal(), jumpjet && expected);
            assert_eq!(rules.allows_stand_as_base_normal(), stand && expected);
        }
    }
}

#[test]
fn base_normal_globals_respect_kratos_off() {
    let ini = IniFile::from_str(
        "[VehicleTypes]\n0=TANK\n[TANK]\nStrength=300\nBaseNormal=yes\n\
         [CombatDamage]\nAllowUnitAsBaseNormal=yes\nAllowJumpjetAsBaseNormal=yes\n\
         AllowStandAsBaseNormal=yes\n",
    );
    for (setting, enabled) in [(Auto, true), (Off, false)] {
        let processed = RulesLayerStack::new(ini.clone())
            .with_kratos_setting(setting)
            .process()
            .unwrap();
        let rules = RuleSet::from_processed_rules(&processed).unwrap();
        assert_eq!(rules.allows_unit_as_base_normal(), enabled);
        assert_eq!(rules.allows_jumpjet_as_base_normal(), enabled);
        assert_eq!(rules.allows_stand_as_base_normal(), enabled);
        assert_eq!(rules.has_mobile_base_normal(), enabled);
    }

    let no_provider_type = RuleSet::from_ini(&IniFile::from_str(
        "[CombatDamage]\nAllowUnitAsBaseNormal=yes\n",
    ))
    .unwrap();
    assert!(no_provider_type.allows_unit_as_base_normal());
    assert!(
        !no_provider_type.has_mobile_base_normal(),
        "global switches alone do not scan units when no type enables BaseNormal"
    );
}

#[test]
fn non_building_base_normal_keys_follow_kratos_defaults_and_building_stays_stock() {
    let rules = types_rules(
        "AllowUnitAsBaseNormal=yes",
        "EligibileForAllyBuilding=yes",
        "BaseNormal=yes",
        "BaseNormal=no\nEligibileForAllyBuilding=yes",
    );

    let tank = rules.object("TANK").unwrap();
    assert!(tank.base_normal);
    assert!(!tank.eligibile_for_ally_building);

    let shock = rules.object("SHOCK").unwrap();
    assert!(
        shock.base_normal,
        "EligibileForAllyBuilding=yes defaults BaseNormal to yes"
    );
    assert!(shock.eligibile_for_ally_building);

    let plane = rules.object("PLANE").unwrap();
    assert!(
        !plane.base_normal,
        "explicit BaseNormal=no overrides Eligible"
    );
    assert!(plane.eligibile_for_ally_building);

    let yard = rules.object("YARD").unwrap();
    assert!(
        yard.base_normal,
        "stock buildings still default BaseNormal=yes"
    );
    assert!(!yard.eligibile_for_ally_building);
}

#[test]
fn plain_unit_has_no_base_normal_and_absent_keys_keep_kratos_off() {
    let rules = types_rules("", "", "", "");
    assert!(!rules.kratos());
    let tank = rules.object("TANK").unwrap();
    assert!(!tank.base_normal);
    assert!(!tank.eligibile_for_ally_building);
    let yard = rules.object("YARD").unwrap();
    assert!(yard.base_normal);
    assert!(!yard.eligibile_for_ally_building);
}

#[test]
fn non_building_base_normal_keys_turn_kratos_on_but_building_keys_do_not() {
    for extra in ["BaseNormal=yes", "EligibileForAllyBuilding=yes"] {
        let rules = types_rules("", "", extra, "");
        assert!(rules.kratos(), "TANK {extra} turns Kratos on in Auto");
    }
    let ini = IniFile::from_str(
        "[BuildingTypes]\n0=YARD\n[YARD]\nStrength=1000\nBaseNormal=yes\n\
         EligibileForAllyBuilding=yes\n",
    );
    let rules = RuleSet::from_ini(&ini).unwrap();
    assert!(
        !rules.kratos(),
        "stock BuildingType BaseNormal keys do not turn Kratos on"
    );
}

#[test]
fn kratos_base_normal_any_enabled_reports_each_switch() {
    assert!(!KratosBaseNormal::default().any_enabled());
    for ini in [
        "[CombatDamage]\nAllowUnitAsBaseNormal=yes\n",
        "[CombatDamage]\nAllowJumpjetAsBaseNormal=yes\n",
        "[CombatDamage]\nAllowStandAsBaseNormal=yes\n",
    ] {
        let file = IniFile::from_str(ini);
        let section = file.section("CombatDamage").unwrap();
        let normal = KratosBaseNormal::read(section);
        assert!(normal.any_enabled());
    }
}
