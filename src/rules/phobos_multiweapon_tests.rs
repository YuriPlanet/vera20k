//! Phobos MultiWeapon, multi-weapon attack voices, and WarpIn/WarpOut weapons
//! through the production rules reader. With `[General] Phobos=` absent the
//! keys select Phobos on their own; `[General] Phobos=no` keeps the stock
//! loader and leaves every field at its constructor value.
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;

fn weapons() -> &'static str {
    "[WeaponTypes]\n0=W0\n1=W1\n2=W2\n\
     [W0]\nDamage=10\nWarhead=WH\nProjectile=P\n\
     [W1]\nDamage=20\nWarhead=WH\nProjectile=P\n\
     [W2]\nDamage=30\nWarhead=WH\nProjectile=P\n\
     [WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
     [P]\nAG=yes\nAA=no\n"
}

fn vehicle(global: &str, techno: &str) -> RuleSet {
    let ini = format!(
        "[General]\n{global}[VehicleTypes]\n0=MW\n[MW]\nStrength=100\n{techno}{}",
        weapons()
    );
    RuleSet::from_ini(&IniFile::from_str(&ini)).expect("rules read")
}

#[test]
fn multi_weapon_keys_read_three_slots_and_select_phobos() {
    let auto = vehicle(
        "",
        "MultiWeapon=yes\nWeaponCount=3\nMultiWeapon.SelectCount=3\n\
         MultiWeapon.IsSecondary=2\nWeapon1=W0\nWeapon2=W1\nWeapon3=W2\n",
    );
    assert!(auto.phobos(), "MultiWeapon selects Phobos on its own");
    let obj = auto.object("MW").expect("MW type");
    assert!(obj.multi_weapon_active(&auto));
    assert_eq!(obj.weapon_count, 3);
    assert_eq!(obj.multi_weapon_select_count, 3);
    assert!(obj.weapon_at(2).is_some(), "Weapon3 is read");
    assert!(!obj.is_secondary_weapon(&auto, 0));
    assert!(!obj.is_secondary_weapon(&auto, 1));
    assert!(
        obj.is_secondary_weapon(&auto, 2),
        "IsSecondary=2 marks slot 2"
    );

    let default_order = vehicle(
        "Phobos=yes\n",
        "MultiWeapon=yes\nWeaponCount=3\nWeapon1=W0\nWeapon2=W1\nWeapon3=W2\n",
    );
    let obj = default_order.object("MW").expect("MW type");
    assert_eq!(obj.multi_weapon_select_count, 2, "constructor default");
    assert!(!obj.is_secondary_weapon(&default_order, 0));
    assert!(
        obj.is_secondary_weapon(&default_order, 1),
        "default index != 0"
    );
}

#[test]
fn master_switch_no_keeps_the_stock_weapon_loader() {
    let off = vehicle(
        "Phobos=no\n",
        "MultiWeapon=yes\nWeaponCount=3\nMultiWeapon.SelectCount=3\n\
         MultiWeapon.IsSecondary=2\nWeapon1=W0\nWeapon2=W1\nWeapon3=W2\n\
         Primary=W0\nSecondary=W1\n",
    );
    assert!(!off.phobos());
    let obj = off.object("MW").expect("MW type");
    assert!(!obj.multi_weapon_active(&off));
    assert!(!obj.multi_weapon);
    assert_eq!(obj.multi_weapon_select_count, 2);
    assert!(obj.multi_weapon_secondary_flags().is_empty());
    assert!(obj.weapon_at(0).is_some());
    assert!(obj.weapon_at(1).is_some());
    assert!(
        obj.weapon_at(2).is_none(),
        "stock loader does not read Weapon3"
    );
    assert!(
        obj.is_secondary_weapon(&off, 2),
        "stock IsSecondary is index != 0"
    );
}

#[test]
fn voice_weapon_attack_binds_per_slot_and_elite_inherits_normal() {
    let ini = IniFile::from_str(&format!(
        "[General]\nPhobos=yes\n[VehicleTypes]\n0=MW\n[MW]\nStrength=100\n\
         MultiWeapon=yes\nWeaponCount=3\nWeapon1=W0\nWeapon2=W1\nWeapon3=W2\n\
         VoiceWeapon1Attack=VOICE_W1\nVoiceEliteWeapon1Attack=VOICE_E1\n\
         VoiceWeapon2Attack=VOICE_W2\n\
         VoiceWeapon3Attack=VOICE_W3\nVoiceEliteWeapon3Attack=<none>\n{}",
        weapons()
    ));
    let rules = RuleSet::from_ini_with_sounds_for_test(
        &ini,
        &["VOICE_W1", "VOICE_E1", "VOICE_W2", "VOICE_W3"],
    )
    .expect("rules read with sounds");
    let obj = rules.object("MW").expect("MW type");
    assert_eq!(obj.voice_weapon_attack(0, false), Some("VOICE_W1"));
    assert_eq!(obj.voice_weapon_attack(0, true), Some("VOICE_E1"));
    assert_eq!(obj.voice_weapon_attack(1, false), Some("VOICE_W2"));
    assert_eq!(
        obj.voice_weapon_attack(1, true),
        Some("VOICE_W2"),
        "absent elite key inherits VoiceWeaponNAttack"
    );
    assert_eq!(obj.voice_weapon_attack(2, false), Some("VOICE_W3"));
    assert_eq!(
        obj.voice_weapon_attack(2, true),
        None,
        "explicit <none> suppresses elite inheritance"
    );
    let none_ini = IniFile::from_str(&format!(
        "[General]\nPhobos=yes\n[VehicleTypes]\n0=MW\n[MW]\nStrength=100\n\
         MultiWeapon=yes\nWeaponCount=3\nWeapon1=W0\nWeapon2=W1\nWeapon3=W2\n\
         VoiceWeapon2Attack=VOICE_W2\nVoiceEliteWeapon2Attack=none\n{}",
        weapons()
    ));
    let none_rules = RuleSet::from_ini_with_sounds_for_test(&none_ini, &["VOICE_W2"])
        .expect("rules read with sounds");
    assert_eq!(
        none_rules
            .object("MW")
            .unwrap()
            .voice_weapon_attack(1, true),
        None,
        "explicit none suppresses elite inheritance"
    );

    let off_ini = IniFile::from_str(&format!(
        "[General]\nPhobos=no\n[VehicleTypes]\n0=MW\n[MW]\nStrength=100\n\
         MultiWeapon=yes\nWeaponCount=3\nWeapon1=W0\nWeapon2=W1\nWeapon3=W2\n\
         VoiceWeapon1Attack=VOICE_W1\n{}",
        weapons()
    ));
    let off = RuleSet::from_ini_with_sounds_for_test(&off_ini, &["VOICE_W1"])
        .expect("rules read with sounds");
    let obj = off.object("MW").expect("MW type");
    assert_eq!(obj.voice_weapon_attack(0, false), None);
}

#[test]
fn warp_weapons_read_under_phobos_only() {
    let on = vehicle(
        "Phobos=yes\n",
        "WarpInWeapon=W0\nWarpInMinRangeWeapon=W1\nWarpOutWeapon=W2\n\
         WarpInWeapon.UseDistanceAsDamage=yes\n",
    );
    let obj = on.object("MW").expect("MW type");
    assert_eq!(obj.warp_in_weapon.as_deref(), Some("W0"));
    assert_eq!(obj.warp_in_min_range_weapon.as_deref(), Some("W1"));
    assert_eq!(obj.warp_out_weapon.as_deref(), Some("W2"));
    assert!(obj.warp_in_weapon_use_distance_as_damage);

    let key_only = vehicle(
        "",
        "WarpInWeapon=W0\nWarpInMinRangeWeapon=W1\nWarpOutWeapon=W2\n\
         WarpInWeapon.UseDistanceAsDamage=yes\n",
    );
    assert!(key_only.phobos(), "a warp key selects Phobos on its own");

    let off = vehicle(
        "Phobos=no\n",
        "WarpInWeapon=W0\nWarpInMinRangeWeapon=W1\nWarpOutWeapon=W2\n\
         WarpInWeapon.UseDistanceAsDamage=yes\n",
    );
    let obj = off.object("MW").expect("MW type");
    assert!(obj.warp_in_weapon.is_none());
    assert!(obj.warp_in_min_range_weapon.is_none());
    assert!(obj.warp_out_weapon.is_none());
    assert!(!obj.warp_in_weapon_use_distance_as_damage);
}

#[test]
fn digest_covers_multi_weapon_and_warp_values_only_with_phobos_on() {
    let on = vehicle(
        "Phobos=yes\n",
        "MultiWeapon=yes\nWeaponCount=3\nMultiWeapon.SelectCount=3\n\
         Weapon1=W0\nWeapon2=W1\nWeapon3=W2\nWarpInWeapon=W0\n",
    );
    let mut changed = on.clone();
    changed.object_list[0].multi_weapon_select_count = 4;
    assert_ne!(
        on.simulation_config_hash(),
        changed.simulation_config_hash()
    );
    let mut changed_warp = on.clone();
    changed_warp.object_list[0].warp_in_weapon = Some("W1".to_owned());
    assert_ne!(
        on.simulation_config_hash(),
        changed_warp.simulation_config_hash()
    );

    let mut off = on.clone();
    off.set_phobos_for_test(false);
    let mut off_changed = off.clone();
    off_changed.object_list[0].multi_weapon_select_count = 4;
    off_changed.object_list[0].warp_in_weapon = Some("W1".to_owned());
    assert_eq!(
        off.simulation_config_hash(),
        off_changed.simulation_config_hash(),
        "the fields are ignored while Phobos is off"
    );
}

fn layered(root: &str, layer: &str) -> RuleSet {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    let mut stack = RulesLayerStack::new(IniFile::from_str(root));
    stack.push(RulesLayerKind::Scenario, IniFile::from_str(layer));
    RuleSet::from_processed_rules(&stack.process().unwrap()).unwrap()
}

#[test]
fn a_scenario_merges_the_secondary_slot_list() {
    let root = format!(
        "[General]\nPhobos=yes\n[VehicleTypes]\n0=MW\n[MW]\nStrength=100\n\
         MultiWeapon=yes\nWeaponCount=3\nMultiWeapon.IsSecondary=1\n\
         Weapon1=W0\nWeapon2=W1\nWeapon3=W2\n{}",
        weapons()
    );
    let rules = layered(&root, "[MW]\nMultiWeapon.IsSecondary=2\n");
    let unit = rules.object("MW").unwrap();
    assert!(
        unit.is_secondary_weapon(&rules, 1),
        "the earlier secondary slot stays flagged"
    );
    assert!(
        unit.is_secondary_weapon(&rules, 2),
        "the later layer's flag is merged into the resized vector"
    );
}

fn layered_with_sounds(root: &str, layer: &str, sound_names: &[&str]) -> RuleSet {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    use crate::rules::sound_ini::SoundRegistry;
    let mut sound_text = String::from("[SoundList]\n");
    for (index, name) in sound_names.iter().enumerate() {
        sound_text.push_str(&format!("{index}={name}\n"));
    }
    for name in sound_names {
        sound_text.push_str(&format!("[{name}]\n"));
    }
    let sounds = SoundRegistry::from_ini(&IniFile::from_str(&sound_text));
    let mut stack = RulesLayerStack::new(IniFile::from_str(root));
    stack.push(RulesLayerKind::Scenario, IniFile::from_str(layer));
    let processed = stack
        .process_with_fixed_art_and_sounds(&IniFile::empty(), &sounds)
        .unwrap();
    RuleSet::from_processed_rules(&processed).unwrap()
}

#[test]
fn warp_valueable_weapons_treat_default_as_a_type_name() {
    // Phobos `Valueable<WeaponTypeClass*>::Read<true>` for WarpInWeapon and
    // WarpOutWeapon: only `INIClass::IsBlank` (`none`/`<none>`) stores null;
    // `<default>` goes through `FindOrAllocate`. WarpInMinRangeWeapon is
    // `Nullable` and resets on `<default>` and `none`.
    let root = "[General]\nPhobos=yes\n[VehicleTypes]\n0=MW\n\
        [MW]\nStrength=100\nWarpInWeapon=W0\nWarpInMinRangeWeapon=W1\nWarpOutWeapon=W2\n\
        [WeaponTypes]\n0=W0\n1=W1\n2=W2\n\
        [W0]\nDamage=10\nWarhead=WH\n\
        [W1]\nDamage=20\nWarhead=WH\n\
        [W2]\nDamage=30\nWarhead=WH\n\
        [WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n";
    let layer = "[MW]\nWarpInWeapon=<default>\nWarpInMinRangeWeapon=none\n\
        WarpOutWeapon=<default>\n";
    let rules = layered(root, layer);
    let obj = rules.object("MW").unwrap();
    assert_eq!(
        obj.warp_in_weapon.as_deref(),
        Some("<default>"),
        "Valueable WarpInWeapon allocates <default> instead of clearing"
    );
    assert_eq!(
        obj.warp_in_min_range_weapon, None,
        "none resets Nullable WarpInMinRangeWeapon instead of falling back to the old layer"
    );
    assert_eq!(
        obj.warp_out_weapon.as_deref(),
        Some("<default>"),
        "Valueable WarpOutWeapon allocates <default> instead of clearing"
    );
    let clear = layered(
        root,
        "[MW]\nWarpInWeapon=none\nWarpInMinRangeWeapon=<default>\nWarpOutWeapon=<none>\n",
    );
    let obj = clear.object("MW").unwrap();
    assert_eq!(
        obj.warp_in_weapon, None,
        "Valueable WarpInWeapon clears on none"
    );
    assert_eq!(
        obj.warp_in_min_range_weapon, None,
        "Nullable WarpInMinRangeWeapon resets on <default>"
    );
    assert_eq!(
        obj.warp_out_weapon, None,
        "Valueable WarpOutWeapon clears on <none>"
    );
}

#[test]
fn voice_weapon_attacks_keep_elite_inheritance_across_layers() {
    let root = "[General]\nPhobos=yes\n[VehicleTypes]\n0=MW\n\
        [MW]\nStrength=100\nMultiWeapon=yes\nWeaponCount=2\nMultiWeapon.SelectCount=2\n\
        Weapon1=W0\nWeapon2=W1\n\
        VoiceWeapon1Attack=VOICE_A\nVoiceWeapon2Attack=VOICE_A\n\
        VoiceEliteWeapon2Attack=none\n\
        [WeaponTypes]\n0=W0\n1=W1\n\
        [W0]\nDamage=10\nWarhead=WH\n\
        [W1]\nDamage=20\nWarhead=WH\n\
        [WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n";
    let layer = "[MW]\nVoiceWeapon1Attack=VOICE_B\nVoiceWeapon2Attack=VOICE_B\n";
    let rules = layered_with_sounds(root, layer, &["VOICE_A", "VOICE_B"]);
    let obj = rules.object("MW").unwrap();
    assert_eq!(
        obj.voice_weapon_attacks(),
        &[Some("VOICE_B".to_owned()), Some("VOICE_B".to_owned())]
    );
    assert_eq!(
        obj.voice_elite_weapon_attacks(),
        &[Some("VOICE_A".to_owned()), None],
        "slot 1 elite keeps the earlier normal A instead of following B; slot 2 explicit none stays none"
    );
    assert_eq!(obj.voice_elite_weapon_attack_suppressed(), &[false, true]);
}

#[test]
fn voice_ifv_repair_key_is_read_per_type_and_turns_phobos_on() {
    let ini = IniFile::from_str(
        "[General]\n[VehicleTypes]\n0=MTNK\n\
         [MTNK]\nStrength=100\nPrimary=W0\nVoiceIFVRepair=VOICE_REPAIR\n\
         [WeaponTypes]\n0=W0\n\
         [W0]\nDamage=10\nWarhead=WH\n\
         [WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    );
    let rules = RuleSet::from_ini_with_sounds_for_test(&ini, &["VOICE_REPAIR"]).unwrap();
    assert!(rules.phobos(), "VoiceIFVRepair selects Phobos on its own");
    assert_eq!(
        rules.object("MTNK").unwrap().phobos_voice_ifv_repair(),
        Some("VOICE_REPAIR")
    );
}

#[test]
fn force_weapon_and_no_secondary_keys_read_under_phobos_only() {
    let selection = "Weapon1=W0\nWeapon2=W1\n\
         ForceWeapon.Cloaked=1\nForceWeapon.Naval.Decloaked=0\nForceWeapon.InRange=0,1\n\
         ForceWeapon.InRange.Overrides=2.5,4\nForceWeapon.InRange.TechnoOnly=no\n\
         ForceWeapon.InRange.ApplyRangeModifiers=yes\nForceAAWeapon.Units=1\n\
         NoSecondaryWeaponFallback=yes\nNoSecondaryWeaponFallback.AllowAA=yes\n";
    let on = vehicle("Phobos=yes\n", selection);
    let obj = on.object("MW").expect("MW type");
    let keys = &obj.phobos_weapon_selection;
    assert_eq!(keys.force_weapon_cloaked, 1);
    assert_eq!(keys.force_weapon_naval_decloaked, 0);
    assert_eq!(keys.force_weapon_in_range, vec![0, 1]);
    assert_eq!(keys.force_weapon_in_range_overrides, vec![2.5, 4.0]);
    assert_eq!(keys.force_weapon_in_range_techno_only, Some(false));
    assert_eq!(keys.force_weapon_in_range_apply_range_modifiers, Some(true));
    assert_eq!(keys.force_aa_weapon_units, 1);
    assert!(keys.no_secondary_weapon_fallback);
    assert!(keys.no_secondary_weapon_fallback_allow_aa);
    assert!(keys.has_force_weapon());
    assert!(keys.is_non_default());

    let mut changed = on.clone();
    changed.object_list[0]
        .phobos_weapon_selection
        .force_weapon_units = 1;
    assert_ne!(
        on.simulation_config_hash(),
        changed.simulation_config_hash(),
        "ForceWeapon keys enter the rules digest"
    );

    let off = vehicle("Phobos=no\n", selection);
    let keys = &off.object("MW").expect("MW type").phobos_weapon_selection;
    assert_eq!(keys.force_weapon_cloaked, -1);
    assert!(keys.force_weapon_in_range.is_empty());
    assert!(!keys.no_secondary_weapon_fallback);
    assert!(!keys.is_non_default());
}
