//! Phobos `AutoTargetOwnPosition=` / `AutoTargetOwnPosition.Self=` and
//! `RevengeWeapon=` / `RevengeWeapon.AffectsHouse=` tech keys, legacy
//! `AutoFire*` / `RevengeWeapon.AffectsHouses` aliases, warhead
//! `SuppressRevengeWeapons=` / `.Types=` and their rules digest part.

use crate::rules::ini_parser::IniFile;
use crate::rules::phobos_shields::AffectedHouse;
use crate::rules::ruleset::RuleSet;

fn parsed(phobos: bool, unit_extra: &str, warhead_extra: &str) -> RuleSet {
    let ini_text = format!(
        "[General]\nPhobos={}\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [VehicleTypes]\n0=UNIT\n\
         [WeaponTypes]\n0=W1\n1=W2\n2=W3\n\
         [Projectiles]\n0=P\n[P]\nInviso=yes\n\
         [Warheads]\n0=W\n1=SUPPRESS\n\
         [W]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [SUPPRESS]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         {warhead_extra}\
         [W1]\nDamage=1\nRange=3\nROF=10\nSpeed=100\nProjectile=P\nWarhead=W\n\
         [W2]\nDamage=1\nRange=3\nROF=10\nSpeed=100\nProjectile=P\nWarhead=W\n\
         [W3]\nDamage=1\nRange=3\nROF=10\nSpeed=100\nProjectile=P\nWarhead=W\n\
         [UNIT]\nOwner=Americans\nStrength=100\nArmor=heavy\nSpeed=6\nSight=5\n\
         Primary=W1\n{unit_extra}",
        if phobos { "yes" } else { "no" }
    );
    let mut ini = IniFile::from_str("[Clear]\nBuildable=yes\n");
    ini.merge(&IniFile::from_str(&ini_text));
    RuleSet::from_ini_with_fixed_art_for_test(&ini, &IniFile::from_str(""))
        .expect("autofire/revenge rules")
}

fn unit(rules: &RuleSet) -> &crate::rules::object_type::ObjectType {
    rules.object("UNIT").expect("UNIT")
}

#[test]
fn the_type_keys_default_off_and_unset() {
    let rules = parsed(false, "", "");
    let unit = unit(&rules);
    assert!(!rules.phobos());
    assert!(!unit.auto_target_own_position);
    assert!(!unit.auto_target_own_position_self);
    assert!(!unit.auto_target_own_position_enabled(true));
    assert_eq!(unit.revenge_weapon, None);
    assert_eq!(unit.revenge_weapon_affects_house, AffectedHouse::ALL);
    assert_eq!(unit.revenge_weapon_name(true), None);
    let warhead = rules.warhead("W").expect("W");
    assert!(!warhead.suppress_revenge_weapons);
    assert!(warhead.suppress_revenge_weapon_types.is_empty());
    assert!(!warhead.suppresses_revenge_weapon("W1"));
}

#[test]
fn new_keys_override_legacy_aliases_and_parse_the_house_enum() {
    let rules = parsed(
        true,
        "AutoFire=no\nAutoTargetOwnPosition=yes\n\
         AutoFire.TargetSelf=yes\nAutoTargetOwnPosition.Self=no\n\
         RevengeWeapon=W2\nRevengeWeapon.AffectsHouses=all\n\
         RevengeWeapon.AffectsHouse=team,enemies\n",
        "",
    );
    assert!(rules.phobos(), "the keys turn Phobos on");
    let unit = unit(&rules);
    assert!(unit.auto_target_own_position_enabled(true));
    assert!(!unit.auto_target_own_position_targets_self());
    assert_eq!(unit.revenge_weapon.as_deref(), Some("W2"));
    assert_eq!(unit.revenge_weapon_name(true), Some("W2"));
    assert_eq!(unit.revenge_weapon_name(false), None);
    assert_eq!(
        unit.revenge_weapon_affects_house,
        AffectedHouse::parse("team,enemies").expect("team|enemies"),
        "the new key is read after the legacy key and overrides it"
    );
}

#[test]
fn legacy_aliases_still_feed_the_same_fields() {
    let rules = parsed(
        true,
        "AutoFire=yes\nAutoFire.TargetSelf=yes\n\
         RevengeWeapon=W3\nRevengeWeapon.AffectsHouses=owner\n",
        "",
    );
    let unit = unit(&rules);
    assert!(unit.auto_target_own_position_enabled(true));
    assert!(unit.auto_target_own_position_targets_self());
    assert_eq!(unit.revenge_weapon.as_deref(), Some("W3"));
    assert_eq!(unit.revenge_weapon_affects_house, AffectedHouse::OWNER);
}

#[test]
fn a_later_layer_clears_revenge_weapon_with_none_or_angle_none() {
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};

    for empty in ["none", "<none>"] {
        let mut layers = RulesLayerStack::new(IniFile::from_str(&format!(
            "[General]\nPhobos=yes\n\
             [Countries]\n0=Americans\n1=Russians\n\
             [VehicleTypes]\n0=UNIT\n\
             [WeaponTypes]\n0=W1\n1=W2\n\
             [Projectiles]\n0=P\n[P]\nInviso=yes\n\
             [Warheads]\n0=W\n\
             [W]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [W1]\nDamage=1\nRange=3\nROF=10\nSpeed=100\nProjectile=P\nWarhead=W\n\
             [W2]\nDamage=1\nRange=3\nROF=10\nSpeed=100\nProjectile=P\nWarhead=W\n\
             [UNIT]\nOwner=Americans\nStrength=100\nArmor=heavy\nSpeed=6\nSight=5\n\
             Primary=W1\nRevengeWeapon=W2\n"
        )));
        layers.push(
            RulesLayerKind::Scenario,
            IniFile::from_str(&format!("[UNIT]\nRevengeWeapon={empty}\n")),
        );
        let processed = layers.process().expect("layered rules process");
        let rules = RuleSet::from_processed_rules(&processed).expect("layered revenge rules");
        let unit = unit(&rules);
        assert_eq!(
            unit.revenge_weapon, None,
            "RevengeWeapon={empty} clears the earlier layer's weapon"
        );
        assert_eq!(unit.revenge_weapon_name(true), None);
    }
}

#[test]
fn phobos_master_off_skips_the_per_type_keys() {
    let rules = parsed(
        false,
        "AutoTargetOwnPosition=yes\nAutoTargetOwnPosition.Self=yes\nRevengeWeapon=W2\n",
        "SuppressRevengeWeapons=yes\nSuppressRevengeWeapons.Types=W1\n",
    );
    let unit = unit(&rules);
    assert!(!unit.auto_target_own_position);
    assert!(!unit.auto_target_own_position_self);
    assert_eq!(unit.revenge_weapon, None);
    let warhead = rules.warhead("SUPPRESS").expect("SUPPRESS");
    assert!(!warhead.suppress_revenge_weapons);
    assert!(warhead.suppress_revenge_weapon_types.is_empty());
    assert!(!warhead.suppresses_revenge_weapon("W1"));
}

#[test]
fn warhead_suppression_covers_all_or_named_revenge_weapons() {
    let rules = parsed(
        true,
        "",
        "SuppressRevengeWeapons=yes\nSuppressRevengeWeapons.Types=w1,REV\n",
    );
    let warhead = rules.warhead("SUPPRESS").expect("SUPPRESS");
    assert!(warhead.suppress_revenge_weapons);
    assert!(warhead.suppresses_revenge_weapon("W1"));
    assert!(warhead.suppresses_revenge_weapon("rev"));
    assert!(!warhead.suppresses_revenge_weapon("W3"));

    let rules = parsed(true, "", "SuppressRevengeWeapons=yes\n");
    let all = rules.warhead("SUPPRESS").expect("SUPPRESS");
    assert!(all.suppress_revenge_weapon_types.is_empty());
    assert!(all.suppresses_revenge_weapon("W1"));
    assert!(all.suppresses_revenge_weapon("ANY"));

    let rules = parsed(
        true,
        "",
        "SuppressRevengeWeapons=no\nSuppressRevengeWeapons.Types=W1\n",
    );
    let off = rules.warhead("SUPPRESS").expect("SUPPRESS");
    assert!(!off.suppress_revenge_weapons);
    assert!(!off.suppresses_revenge_weapon("W1"));
}

#[test]
fn the_rules_digest_folds_the_new_type_and_warhead_keys() {
    let base = parsed(true, "", "");
    let baseline = base.simulation_config_hash();
    let auto = parsed(
        true,
        "AutoTargetOwnPosition=yes\nAutoTargetOwnPosition.Self=yes\n",
        "",
    );
    assert_ne!(auto.simulation_config_hash(), baseline);
    let revenge = parsed(
        true,
        "RevengeWeapon=W2\nRevengeWeapon.AffectsHouse=enemies\n",
        "",
    );
    assert_ne!(revenge.simulation_config_hash(), baseline);
    let suppress = parsed(true, "", "SuppressRevengeWeapons=yes\n");
    assert_ne!(suppress.simulation_config_hash(), baseline);
}
