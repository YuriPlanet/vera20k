//! Phobos `Ammo.AddOnDeploy` through the production rules reader: only a
//! VehicleType reads it, its constructor default is 0, and the Phobos switch
//! gates the effective accessor without discarding the raw value.
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;

fn rule_set(section: &str, techno: &str, global: &str) -> RuleSet {
    let ini = format!("[General]\n{global}[{section}]\n0=TEST\n[TEST]\nStrength=100\n{techno}");
    RuleSet::from_ini(&IniFile::from_str(&ini)).expect("rules read")
}

fn vehicle(techno: &str, global: &str) -> RuleSet {
    rule_set("VehicleTypes", techno, global)
}

#[test]
fn ammo_add_on_deploy_defaults_to_zero() {
    let rules = vehicle("", "");
    let ty = rules.object("TEST").expect("TEST type");
    assert_eq!(ty.ammo_add_on_deploy, 0);
    assert_eq!(rules.ammo_add_on_deploy_for(ty), 0);
    assert!(!rules.phobos());
}

#[test]
fn only_a_vehicle_type_reads_the_key() {
    let rules = vehicle("Ammo.AddOnDeploy=3\n", "");
    let ty = rules.object("TEST").expect("TEST type");
    assert_eq!(ty.ammo_add_on_deploy, 3);
    assert!(rules.phobos());
    assert_eq!(rules.ammo_add_on_deploy_for(ty), 3);

    let infantry = rule_set("InfantryTypes", "Ammo.AddOnDeploy=3\n", "");
    let ty = infantry.object("TEST").expect("TEST type");
    assert_eq!(ty.ammo_add_on_deploy, 0);
    assert!(!infantry.phobos());
    assert_eq!(infantry.ammo_add_on_deploy_for(ty), 0);
}

#[test]
fn the_key_retains_its_signed_value() {
    for value in [-5, 0, 7] {
        let rules = vehicle(&format!("Ammo.AddOnDeploy={value}\n"), "");
        let ty = rules.object("TEST").expect("TEST type");
        assert_eq!(ty.ammo_add_on_deploy, value, "value {value}");
        assert_eq!(rules.ammo_add_on_deploy_for(ty), value, "value {value}");
    }
}

#[test]
fn the_key_opens_the_switch_and_is_ignored_when_it_is_off() {
    let on = vehicle("Ammo.AddOnDeploy=3\n", "");
    assert!(on.phobos());
    let ty = on.object("TEST").expect("TEST type");
    assert_eq!(on.ammo_add_on_deploy_for(ty), 3);

    let off = vehicle("Ammo.AddOnDeploy=3\n", "Phobos=no\n");
    let ty = off.object("TEST").expect("TEST type");
    assert!(!off.phobos());
    assert_eq!(ty.ammo_add_on_deploy, 3);
    assert_eq!(off.ammo_add_on_deploy_for(ty), 0);
}

#[test]
fn the_digest_covers_the_effective_vehicle_value() {
    let on = vehicle("Ammo.AddOnDeploy=3\n", "");
    let mut zero = on.clone();
    zero.object_list[0].ammo_add_on_deploy = 0;
    assert_ne!(
        on.simulation_config_hash(),
        zero.simulation_config_hash(),
        "an authored non-zero value changes the digest"
    );

    let mut off = on.clone();
    off.set_phobos_for_test(false);
    let mut off_zero = off.clone();
    off_zero.object_list[0].ammo_add_on_deploy = 0;
    assert_eq!(
        off.simulation_config_hash(),
        off_zero.simulation_config_hash(),
        "an ignored value does not change the digest while Phobos is off"
    );
}
