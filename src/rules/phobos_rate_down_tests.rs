//! Phobos `RateDown.*` TechnoType rules (`Ext/TechnoType/Body.cpp`).

use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::RulesLayerStack;
use crate::rules::phobos_rate_down::PhobosRateDown;
use crate::rules::ruleset::RuleSet;

fn rules_with(general: &str, vehicle: &str) -> RuleSet {
    let processed = RulesLayerStack::new(IniFile::from_str(&format!(
        "[General]\n{general}\
         [VehicleTypes]\n0=UNIT\n\
         [UNIT]\nStrength=100\n{vehicle}\n"
    )))
    .process()
    .unwrap();
    RuleSet::from_processed_rules(&processed).unwrap()
}

#[test]
fn rate_down_keys_select_phobos_and_read_their_defaults_and_values() {
    let default = PhobosRateDown::default();
    assert_eq!(
        default,
        PhobosRateDown {
            delay: 0,
            reset: false,
            cover_value: 0,
            cover_ammo_below: -2,
        }
    );

    let plain = rules_with("", "");
    assert!(!plain.phobos());
    assert_eq!(
        plain.object("UNIT").unwrap().phobos_rate_down,
        PhobosRateDown::default(),
        "an absent key group keeps the Phobos defaults"
    );

    let keyed = rules_with(
        "",
        "RateDown.Delay=12\nRateDown.Reset=yes\n\
         RateDown.Cover.Value=4\nRateDown.Cover.AmmoBelow=3\n",
    );
    assert!(keyed.phobos(), "a RateDown key turns Phobos on");
    let settings = keyed.object("UNIT").unwrap().phobos_rate_down;
    assert_eq!(
        settings,
        PhobosRateDown {
            delay: 12,
            reset: true,
            cover_value: 4,
            cover_ammo_below: 3,
        }
    );
    assert_eq!(settings.rate_down(9, 4), 9, "ammo above the threshold");
    assert_eq!(settings.rate_down(9, 3), 4, "ammo at the threshold");
    assert_eq!(default.rate_down(9, -1), 9, "unlimited ammo keeps stock");
    assert_eq!(default.rate_down(9, -2), 0, "default threshold is -2");

    let off = rules_with(
        "Phobos=no\n",
        "RateDown.Delay=12\nRateDown.Reset=yes\n\
         RateDown.Cover.Value=4\nRateDown.Cover.AmmoBelow=3\n",
    );
    assert!(!off.phobos(), "[General] Phobos=no turns the path off");
    let off_settings = off.object("UNIT").unwrap().phobos_rate_down;
    assert_eq!(off_settings.delay, 12);
    assert_eq!(off_settings.cover_value, 4);
    assert_eq!(off_settings.cover_ammo_below, 3);
}

#[test]
fn non_default_rate_down_values_enter_the_multiplayer_rules_hash() {
    let base = rules_with("Phobos=yes\n", "");
    assert!(base.phobos());
    let before = base.simulation_config_hash();

    let mut custom = base.clone();
    custom
        .object_list
        .iter_mut()
        .find(|object| object.id.eq_ignore_ascii_case("UNIT"))
        .unwrap()
        .phobos_rate_down
        .delay = 5;
    assert_ne!(
        before,
        custom.simulation_config_hash(),
        "a non-default rate-down delay is part of the digest"
    );

    let mut explicit_default = base.clone();
    explicit_default
        .object_list
        .iter_mut()
        .find(|object| object.id.eq_ignore_ascii_case("UNIT"))
        .unwrap()
        .phobos_rate_down = PhobosRateDown::default();
    assert_eq!(
        before,
        explicit_default.simulation_config_hash(),
        "explicit default values keep the old digest"
    );
}
