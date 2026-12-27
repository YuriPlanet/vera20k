//! `ForceWeapon.*` / `ForceAAWeapon.*` rule parsing and digest coverage.
//!
//! Phobos source: `TechnoTypeExt::LoadFromINIFile` (`Body.cpp:921-958`) and
//! `RulesExt::LoadFromINIFile` (`Body.cpp:233-235`).

use crate::rules::ini_parser::IniFile;
use crate::rules::phobos_force_weapon::ForceWeaponSettings;
use crate::rules::ruleset::RuleSet;

#[test]
fn force_weapon_keys_default_off_and_parse_the_type_block() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=PLAIN\n1=FORCED\n\
         [PLAIN]\nStrength=100\nSpeed=4\n\
         [FORCED]\nStrength=100\nSpeed=4\n\
         ForceWeapon.Naval.Decloaked=1\n\
         ForceWeapon.Cloaked=2\n\
         ForceWeapon.Disguised=3\n\
         ForceWeapon.UnderEMP=4\n\
         ForceWeapon.InRange.TechnoOnly=no\n\
         ForceWeapon.InRange=5,6,-1\n\
         ForceWeapon.InRange.Overrides=1.5,0,-2\n\
         ForceWeapon.InRange.ApplyRangeModifiers=yes\n\
         ForceAAWeapon.InRange=7,8\n\
         ForceAAWeapon.InRange.Overrides=2.5,3\n\
         ForceAAWeapon.InRange.ApplyRangeModifiers=no\n\
         ForceWeapon.Buildings=9\n\
         ForceWeapon.Defenses=10\n\
         ForceWeapon.Infantry=11\n\
         ForceWeapon.Naval.Units=12\n\
         ForceWeapon.Units=13\n\
         ForceWeapon.Aircraft=14\n\
         ForceAAWeapon.Infantry=15\n\
         ForceAAWeapon.Units=16\n\
         ForceAAWeapon.Aircraft=17\n",
    ))
    .unwrap();
    let plain = rules.object("PLAIN").expect("PLAIN");
    assert_eq!(plain.force_weapon, ForceWeaponSettings::default());
    assert!(!plain.force_weapon.is_active());

    let forced = &rules.object("FORCED").expect("FORCED").force_weapon;
    assert!(forced.is_active());
    assert_eq!(forced.naval_decloaked, 1);
    assert_eq!(forced.cloaked, 2);
    assert_eq!(forced.disguised, 3);
    assert_eq!(forced.under_emp, 4);
    assert_eq!(forced.in_range_techno_only, Some(false));
    assert_eq!(forced.in_range, vec![5, 6, -1]);
    assert_eq!(forced.in_range_overrides, vec![1.5, 0.0, -2.0]);
    assert_eq!(forced.in_range_apply_range_modifiers, Some(true));
    assert_eq!(forced.aa_in_range, vec![7, 8]);
    assert_eq!(forced.aa_in_range_overrides, vec![2.5, 3.0]);
    assert_eq!(forced.aa_in_range_apply_range_modifiers, Some(false));
    assert_eq!(forced.buildings, 9);
    assert_eq!(forced.defenses, 10);
    assert_eq!(forced.infantry, 11);
    assert_eq!(forced.naval_units, 12);
    assert_eq!(forced.units, 13);
    assert_eq!(forced.aircraft, 14);
    assert_eq!(forced.aa_infantry, 15);
    assert_eq!(forced.aa_units, 16);
    assert_eq!(forced.aa_aircraft, 17);
}

#[test]
fn force_weapon_globals_default_match_phobos() {
    let defaults = RuleSet::from_ini(&IniFile::from_str("[General]\n")).unwrap();
    assert!(defaults.phobos_globals.force_weapon_in_range_techno_only);
    assert!(
        !defaults
            .phobos_globals
            .force_weapon_in_range_apply_range_modifiers
    );
    assert!(
        !defaults
            .phobos_globals
            .force_aa_weapon_in_range_apply_range_modifiers
    );

    let configured = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nForceWeapon.InRange.TechnoOnly=no\n\
         ForceWeapon.InRange.ApplyRangeModifiers=yes\n\
         ForceAAWeapon.InRange.ApplyRangeModifiers=yes\n",
    ))
    .unwrap();
    assert!(!configured.phobos_globals.force_weapon_in_range_techno_only);
    assert!(
        configured
            .phobos_globals
            .force_weapon_in_range_apply_range_modifiers
    );
    assert!(
        configured
            .phobos_globals
            .force_aa_weapon_in_range_apply_range_modifiers
    );
}

#[test]
fn force_weapon_digest_changes_only_with_phobos_and_authored_inputs() {
    let mut base = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=TEST\n[TEST]\nStrength=100\nSpeed=4\n",
    ))
    .unwrap();
    base.set_phobos_for_test(true);
    let base_hash = base.simulation_config_hash();

    let mut with_type = base.clone();
    with_type
        .object_mut_for_test("TEST")
        .unwrap()
        .force_weapon
        .buildings = 1;
    assert_ne!(base_hash, with_type.simulation_config_hash());

    let mut with_global = base.clone();
    with_global.phobos_globals.force_weapon_in_range_techno_only = false;
    assert_ne!(base_hash, with_global.simulation_config_hash());

    let mut off = base.clone();
    off.set_phobos_for_test(false);
    let off_hash = off.simulation_config_hash();
    let mut off_changed = off.clone();
    off_changed
        .object_mut_for_test("TEST")
        .unwrap()
        .force_weapon
        .buildings = 1;
    assert_eq!(
        off_hash,
        off_changed.simulation_config_hash(),
        "ForceWeapon changes nothing while Phobos is off"
    );
}
