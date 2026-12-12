//! Installed Ares1003EC3C..7C,1002AC23..35 and1003DB30.
use crate::rules::{
    ini_parser::IniFile,
    native_processing::{NativeRulesRegistryState, RulesLayerKind, RulesLayerStack},
    object_type::ObjectCategory,
    ruleset::RuleSet,
};

fn key<'a>(rules: &'a RuleSet, name: &'a str) -> &'a str {
    rules.type_selection_key(ObjectCategory::Infantry, name)
}

#[test]
fn type_selection_group_readers_retain_layers_and_saved_registry() {
    for ares_way in [false, true] {
        let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
        let root = IniFile::from_str(
            "[InfantryTypes]\n0=ALPHA\n1=BETA\n2=RESET\n3=LONG\n\
         [General]\nTypeSelectUseDeploy=no\n\
         [ALPHA]\nGroupAs=COMMON\n[BETA]\nGroupAs=common\n\
         [RESET]\nGroupAs=old\n[LONG]\nGroupAs=ABCDEFGHIJKLMNOPQRSTUVWXYZabcdeTAIL\n",
        );
        let default_rules = RuleSet::from_ini(&IniFile::empty()).unwrap();
        assert!(default_rules.type_select_uses_deploy());
        let mut layers = RulesLayerStack::new(root);
        layers.push(
            RulesLayerKind::Scenario,
            IniFile::from_str(
                "[General]\nTypeSelectUseDeploy=invalid\n\
             [ALPHA]\nGroupAs=\n[RESET]\nGroupAs=<NoNe>\n",
            ),
        );
        let processed = layers.process().unwrap();
        let rules = RuleSet::from_processed_rules(&processed).unwrap();
        if ares_way {
            assert!(!rules.type_select_uses_deploy());
            assert_eq!(key(&rules, "ALPHA"), "COMMON");
            assert_eq!(key(&rules, "BETA"), "common");
            assert_eq!(key(&rules, "LONG"), "ABCDEFGHIJKLMNOPQRSTUVWXYZabcde");
        } else {
            assert!(rules.type_select_uses_deploy());
            assert_eq!(key(&rules, "ALPHA"), "ALPHA");
            assert_eq!(key(&rules, "LONG"), "LONG");
        }
        assert_eq!(key(&rules, "RESET"), "RESET");
        let saved = serde_json::to_vec(processed.native_registry_state()).unwrap();
        let restored: NativeRulesRegistryState = serde_json::from_slice(&saved).unwrap();
        let next = RulesLayerStack::new(IniFile::empty())
            .process_with_fixed_art_and_registry_state(&IniFile::empty(), restored)
            .unwrap();
        let next = RuleSet::from_processed_rules(&next).unwrap();
        assert_eq!(key(&next, "ALPHA"), key(&rules, "ALPHA"));
        assert_eq!(
            next.type_select_uses_deploy(),
            rules.type_select_uses_deploy()
        );
    }
}

#[test]
fn ifv_weapon_group_as_is_one_based_and_rebinds_from_the_saved_body() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let ini = IniFile::from_str(
        "[VehicleTypes]\n0=IFV\n1=EMPTY\n\
         [General]\nPhobos=yes\nTypeSelectUseIFVMode=yes\n\
         [IFV]\nGunner=yes\nWeaponCount=4\nGroupAs=ALL_IFV\n\
         WeaponGroupAs1=RED\nWeaponGroupAs2=BLUE\nWeaponGroupAs4= \n\
         [EMPTY]\nGunner=yes\nWeaponCount=1\nWeaponGroupAs1=\n",
    );
    let processed = RulesLayerStack::new(ini).process().unwrap();
    let rules = RuleSet::from_processed_rules(&processed).unwrap();
    let group = |rules: &RuleSet, type_id: &str, mode: i32, client: bool| {
        rules
            .ifv_selection_group(ObjectCategory::Vehicle, type_id, mode, client)
            .map(|group| group.into_owned())
    };

    assert_eq!(group(&rules, "IFV", 0, true).as_deref(), Some("RED"));
    assert_eq!(group(&rules, "IFV", 1, true).as_deref(), Some("BLUE"));
    assert_eq!(group(&rules, "IFV", 2, true).as_deref(), Some("3"));
    assert_eq!(group(&rules, "IFV", 3, true).as_deref(), Some("4"));
    assert_eq!(group(&rules, "IFV", 2, false).as_deref(), Some("0"));
    assert_eq!(group(&rules, "IFV", 1, false).as_deref(), Some("BLUE"));
    assert_eq!(group(&rules, "IFV", -1, true).as_deref(), Some("0"));
    assert_eq!(group(&rules, "EMPTY", 0, true).as_deref(), Some("1"));

    let saved = serde_json::to_vec(processed.native_registry_state()).unwrap();
    let restored: NativeRulesRegistryState = serde_json::from_slice(&saved).unwrap();
    let next = RulesLayerStack::new(IniFile::from_str("[General]\nPhobos=yes\n"))
        .process_with_fixed_art_and_registry_state(&IniFile::empty(), restored)
        .unwrap();
    let next = RuleSet::from_processed_rules(&next).unwrap();
    assert_eq!(group(&next, "IFV", 0, true).as_deref(), Some("RED"));
    assert_eq!(group(&next, "IFV", 1, true).as_deref(), Some("BLUE"));
    assert_eq!(
        next.type_selection_key(ObjectCategory::Vehicle, "IFV"),
        "ALL_IFV"
    );
}

#[test]
fn ifv_weapon_group_as_off_merges_unlabelled_modes_and_keeps_labels() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let ini = IniFile::from_str(
        "[VehicleTypes]\n0=IFV\n\
         [General]\nTypeSelectUseIFVMode=no\n\
         [IFV]\nGunner=yes\nWeaponCount=2\nWeaponGroupAs1=LABEL\n",
    );
    let rules =
        RuleSet::from_processed_rules(&RulesLayerStack::new(ini).process().unwrap()).unwrap();
    let group = |mode: i32| {
        rules
            .ifv_selection_group(ObjectCategory::Vehicle, "IFV", mode, true)
            .map(|group| group.into_owned())
    };
    assert_eq!(group(0).as_deref(), Some("LABEL"));
    assert_eq!(group(1).as_deref(), Some("0"));
}

#[test]
fn ifv_weapon_group_as_truncates_at_31_bytes() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let label = "A".repeat(32);
    let ini = IniFile::from_str(&format!(
        "[VehicleTypes]\n0=IFV\n\
         [General]\nPhobos=yes\n\
         [IFV]\nGunner=yes\nWeaponCount=1\nWeaponGroupAs1={label}\n"
    ));
    let rules =
        RuleSet::from_processed_rules(&RulesLayerStack::new(ini).process().unwrap()).unwrap();
    let group = rules
        .ifv_selection_group(ObjectCategory::Vehicle, "IFV", 0, true)
        .map(|group| group.into_owned());
    let expected = "A".repeat(31);
    assert_eq!(group.as_deref(), Some(expected.as_str()));
}

#[test]
fn ifv_type_select_mode_is_not_in_the_simulation_rules_hash() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let off = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=IFV\n\
         [General]\nPhobos=yes\n\
         [IFV]\nGunner=yes\nWeaponCount=1\n",
    ))
    .unwrap();
    let mut on = off.clone();
    on.phobos_globals.type_select_use_ifv_mode = true;
    assert_eq!(
        off.simulation_config_hash(),
        on.simulation_config_hash(),
        "the client-only type-selection switch stays out of the rules digest"
    );
}

#[test]
fn ifv_type_select_mode_does_not_change_a_nontrivial_globals_digest() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let off = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=IFV\n\
         [General]\nPhobos=yes\nAllowBeaconHotKeyInSinglePlayer=yes\n\
         [IFV]\nGunner=yes\nWeaponCount=1\n",
    ))
    .unwrap();
    let mut on = off.clone();
    on.phobos_globals.type_select_use_ifv_mode = true;
    assert_eq!(
        off.simulation_config_hash(),
        on.simulation_config_hash(),
        "the type-selection switch leaves the other globals' digest untouched"
    );
}

#[test]
fn ifv_weapon_group_as_stays_off_when_the_phobos_master_switch_is_no() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let ini = IniFile::from_str(
        "[VehicleTypes]\n0=IFV\n\
         [General]\nPhobos=no\nTypeSelectUseIFVMode=yes\n\
         [IFV]\nGunner=yes\nWeaponCount=2\nWeaponGroupAs1=LABEL\n",
    );
    let rules =
        RuleSet::from_processed_rules(&RulesLayerStack::new(ini).process().unwrap()).unwrap();
    assert!(!rules.phobos(), "the data master switch stays off");
    assert!(
        rules
            .ifv_selection_group(ObjectCategory::Vehicle, "IFV", 0, true)
            .is_none(),
        "a disabled Phobos game keeps retail type selection"
    );
}
