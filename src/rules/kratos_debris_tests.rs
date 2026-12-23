use crate::rules::art_data::ArtRegistry;
use crate::rules::effect_asset_catalog::anim_class_roots;
use crate::rules::ini_parser::IniFile;
use crate::rules::kratos_debris::KratosDebrisRules;
use crate::rules::ruleset::RuleSet;

#[test]
fn kratos_debris_keys_read_defaults_and_turn_kratos_on_alone() {
    let plain = RuleSet::from_ini(&IniFile::from_str("")).unwrap();
    assert!(!plain.kratos(), "the absent keys leave Kratos off in Auto");
    assert_eq!(plain.kratos_debris, KratosDebrisRules::default());
    assert!(plain.combat_damage.allow_damage_if_debris_hit_water);
    assert!(plain.combat_damage.allow_anim_damage_take_over_by_kratos);
    assert!(plain.kratos_debris.allow_make_voxel_debris_by_kratos);

    let water = RuleSet::from_ini(&IniFile::from_str(
        "[CombatDamage]\nAllowDamageIfDebrisHitWater=no\n",
    ))
    .unwrap();
    assert!(water.kratos(), "the water key alone turns Kratos on");
    assert!(!water.combat_damage.allow_damage_if_debris_hit_water);
    assert!(water.combat_damage.allow_anim_damage_take_over_by_kratos);
    assert!(water.kratos_debris.allow_make_voxel_debris_by_kratos);

    let takeover = RuleSet::from_ini(&IniFile::from_str(
        "[CombatDamage]\nAllowAnimDamageTakeOverByKratos=no\n",
    ))
    .unwrap();
    assert!(
        takeover.kratos(),
        "the anim damage takeover key alone turns Kratos on"
    );
    assert!(!takeover.combat_damage.allow_anim_damage_take_over_by_kratos);
    assert!(takeover.combat_damage.allow_damage_if_debris_hit_water);

    let voxel = RuleSet::from_ini(&IniFile::from_str(
        "[AudioVisual]\nAllowMakeVoxelDebrisByKratos=no\n",
    ))
    .unwrap();
    assert!(voxel.kratos(), "the voxel key alone turns Kratos on");
    assert!(!voxel.kratos_debris.allow_make_voxel_debris_by_kratos);
    assert!(voxel.combat_damage.allow_damage_if_debris_hit_water);
    assert!(voxel.combat_damage.allow_anim_damage_take_over_by_kratos);

    let defaults = KratosDebrisRules::default();
    assert!(defaults.voxel_debris_enabled(true));
    assert!(!defaults.voxel_debris_enabled(false));
}

#[test]
fn art_only_water_anim_keys_turn_kratos_on_and_read_none_as_absent() {
    let rules_ini = IniFile::from_str("[Animations]\n0=MET\n[Clear]\nBuildable=yes\n");
    let art_text = "[MET]\nStart=0\nBouncer=yes\nWakeAnimOnWater=CUSTOM_WAKE\n\
                    ExpireAnimOnWater=CUSTOM_SPLASH\n";
    let art = IniFile::from_str(art_text);
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art).unwrap();
    assert!(!rules.kratos(), "the key is not a Rules-layer key");
    assert!(
        rules.kratos_with_art_ini(&art),
        "the startup ART scan matches the registry decision"
    );
    let registry = ArtRegistry::from_ini(&art);
    assert_eq!(
        registry.kratos_anim_damage_key(&rules.anim_type_names),
        Some(("MET", "WakeAnimOnWater"))
    );
    rules.install_art_data(registry);
    assert!(rules.kratos(), "the ART-only key turns Kratos on");
    let config = rules.art().anim_runtime_config("MET").unwrap();
    assert_eq!(
        config.kratos_wake_anim_on_water.as_deref(),
        Some("CUSTOM_WAKE")
    );
    assert_eq!(
        config.kratos_expire_anim_on_water.as_deref(),
        Some("CUSTOM_SPLASH")
    );

    let art_none = IniFile::from_str("[MET]\nStart=0\nWakeAnimOnWater=none\nExpireAnimOnWater=\n");
    let mut rules_none = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_none).unwrap();
    assert!(rules_none.kratos_with_art_ini(&art_none));
    let registry = ArtRegistry::from_ini(&art_none);
    rules_none.install_art_data(registry);
    assert!(
        rules_none.kratos(),
        "a present Kratos key selects Kratos even when its value is none"
    );
    let config = rules_none.art().anim_runtime_config("MET").unwrap();
    assert_eq!(config.kratos_wake_anim_on_water, None);
    assert_eq!(config.kratos_expire_anim_on_water, None);
}

#[test]
fn custom_kratos_water_anims_enter_the_anim_asset_roots_only_when_kratos_is_on() {
    let rules_ini = IniFile::from_str(
        "[Animations]\n0=MET\n1=DEATH_FALLBACK\n2=CUSTOM_WAKE\n3=CUSTOM_SPLASH\n",
    );
    let art_text = "[MET]\nStart=0\nBouncer=yes\nWakeAnimOnWater=CUSTOM_WAKE\n\
                    ExpireAnimOnWater=CUSTOM_SPLASH\n";
    let art = IniFile::from_str(art_text);

    let mut auto = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art).unwrap();
    assert!(
        auto.kratos_with_art_ini(&art),
        "the ART keys select Kratos in Auto"
    );
    let auto_registry = ArtRegistry::from_ini(&art);
    auto.install_art_data(auto_registry);
    assert!(auto.kratos());
    let roots = anim_class_roots(&auto);
    for name in ["CUSTOM_WAKE", "CUSTOM_SPLASH"] {
        assert!(
            roots.iter().any(|root| root == name),
            "{name} missing from Kratos roots: {roots:?}"
        );
    }

    let forced_off_ini = IniFile::from_str(
        "[Animations]\n0=MET\n1=DEATH_FALLBACK\n2=CUSTOM_WAKE\n3=CUSTOM_SPLASH\n\
         [General]\nKratos=no\n",
    );
    let mut off = RuleSet::from_ini_with_fixed_art_for_test(&forced_off_ini, &art).unwrap();
    assert!(!off.kratos());
    let off_registry = ArtRegistry::from_ini(&art);
    off.install_art_fixture(off_registry);
    let off_roots = anim_class_roots(&off);
    for name in ["CUSTOM_WAKE", "CUSTOM_SPLASH"] {
        assert!(
            !off_roots.iter().any(|root| root == name),
            "{name} must stay unbound while Kratos is off: {off_roots:?}"
        );
    }
}

#[test]
fn kratos_anim_damage_keys_read_without_selecting_kratos_through_shared_keys() {
    let rules_ini = IniFile::from_str("[Animations]\n0=MET\n");
    let shared_art = IniFile::from_str("[MET]\nStart=0\nWeapon=MY_WEAPON\nDamage.Delay=3\n");
    let shared = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &shared_art).unwrap();
    assert!(
        !shared.kratos(),
        "ART Weapon=/Damage.Delay= are shared with Ares and must not select Kratos alone"
    );

    let kratos_art = IniFile::from_str(
        "[MET]\nStart=0\nWeapon=MY_WEAPON\nWeapon.AllowDamage=yes\n\
         Warhead.PlayAnim=yes\n",
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &kratos_art).unwrap();
    assert!(!rules.kratos(), "the keys are not Rules-layer keys");
    assert!(rules.kratos_with_art_ini(&kratos_art));
    let registry = ArtRegistry::from_ini(&kratos_art);
    rules.install_art_data(registry);
    assert!(
        rules.kratos(),
        "ART-only Weapon.AllowDamage=/Warhead.PlayAnim= select Kratos in Auto"
    );
    let config = rules.art().anim_runtime_config("MET").unwrap();
    assert_eq!(config.kratos_weapon.as_deref(), Some("MY_WEAPON"));
    assert!(config.kratos_weapon_allow_damage);
    assert!(config.kratos_warhead_play_anim);
}
