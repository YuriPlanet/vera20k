//! Phobos targeting cadence keys: `[General]` and TechnoType
//! `AINormalTargetingDelay=`, `PlayerNormalTargetingDelay=`,
//! `AIGuardAreaTargetingDelay=`, `PlayerGuardAreaTargetingDelay=`,
//! `AIAttackMoveTargetingDelay=` and `PlayerAttackMoveTargetingDelay=`, and
//! `DistributeTargetingFrame=` with its `.AIOnly=` gate
//! (`src/Ext/Rules/Body.cpp`, `src/Ext/TechnoType/Body.cpp`).
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::rules::targeting_delay::{TargetingDelayGlobals, TargetingDelayKind};

fn parsed(global: &str, building: &str) -> RuleSet {
    let ini = IniFile::from_str(&format!(
        "[General]\nNormalTargetingDelay=27\nGuardAreaTargetingDelay=36\n{global}\
         [BuildingTypes]\n0=TEST\n[TEST]\nStrength=100\nFoundation=1x1\n{building}"
    ));
    RuleSet::from_ini_with_fixed_art_for_test(&ini, &IniFile::from_str(""))
        .expect("rules with the targeting keys read")
}

fn building(rules: &RuleSet) -> &crate::rules::object_type::ObjectType {
    rules.object("TEST").expect("TEST building")
}

#[test]
fn every_targeting_delay_key_starts_unset_and_distribution_is_off() {
    let rules = parsed("", "");
    let delays = rules.general.targeting_delays;
    assert_eq!(delays, TargetingDelayGlobals::default());
    assert!(!delays.distribute_targeting_frame);
    assert!(
        delays.distribute_targeting_frame_ai_only,
        "AIOnly defaults on"
    );
    assert_eq!(building(&rules).targeting_delays, Default::default());
    assert!(!rules.phobos(), "no Phobos key was read");
}

#[test]
fn the_general_keys_override_the_stock_delays_by_kind_and_side() {
    let rules = parsed(
        "AINormalTargetingDelay=11\nPlayerNormalTargetingDelay=12\n\
         AIGuardAreaTargetingDelay=13\nPlayerGuardAreaTargetingDelay=14\n\
         AIAttackMoveTargetingDelay=15\nPlayerAttackMoveTargetingDelay=16\n",
        "",
    );
    let general = &rules.general;
    for (kind, ai, player) in [
        (TargetingDelayKind::Normal, 11, 12),
        (TargetingDelayKind::GuardArea, 13, 14),
        (TargetingDelayKind::AttackMove, 15, 16),
    ] {
        assert_eq!(general.targeting_delay(kind, false), ai);
        assert_eq!(general.targeting_delay(kind, true), player);
    }
    assert!(rules.phobos(), "the keys are Phobos inputs");
}

#[test]
fn an_unset_key_falls_back_to_the_stock_delay_of_its_kind() {
    let rules = parsed("Phobos=yes\nAINormalTargetingDelay=11\n", "");
    let general = &rules.general;
    assert_eq!(
        general.targeting_delay(TargetingDelayKind::Normal, false),
        11
    );
    assert_eq!(
        general.targeting_delay(TargetingDelayKind::Normal, true),
        27,
        "the stock NormalTargetingDelay"
    );
    assert_eq!(
        general.targeting_delay(TargetingDelayKind::GuardArea, false),
        36,
        "the stock GuardAreaTargetingDelay"
    );
    assert_eq!(
        general.targeting_delay(TargetingDelayKind::AttackMove, true),
        27,
        "attack move falls back to NormalTargetingDelay, not GuardArea"
    );
}

#[test]
fn a_default_marker_leaves_the_key_unset() {
    let rules = parsed(
        "AINormalTargetingDelay=<default>\nPlayerNormalTargetingDelay=\n",
        "",
    );
    assert!(
        !rules.general.targeting_delays.delays.any_set(),
        "`<default>` and a blank value are the unset state"
    );
    assert_eq!(
        rules
            .general
            .targeting_delay(TargetingDelayKind::Normal, false),
        27
    );
}

#[test]
fn a_techno_types_attack_move_key_overrides_the_general_one() {
    let rules = parsed(
        "Phobos=yes\nAIAttackMoveTargetingDelay=15\nPlayerAttackMoveTargetingDelay=16\n",
        "AIAttackMoveTargetingDelay=75\n",
    );
    let object = building(&rules);
    assert_eq!(
        object.targeting_delay(TargetingDelayKind::AttackMove, false),
        Some(75)
    );
    assert_eq!(
        object.targeting_delay(TargetingDelayKind::AttackMove, true),
        None,
        "an unset type key inherits [General]"
    );
    assert_eq!(
        rules
            .general
            .targeting_delay(TargetingDelayKind::AttackMove, false),
        15
    );
    assert_eq!(
        rules
            .general
            .targeting_delay(TargetingDelayKind::AttackMove, true),
        16
    );
}

#[test]
fn the_keys_enter_the_simulation_config_hash() {
    let base = parsed("Phobos=yes\n", "");
    assert!(base.phobos());
    let before = base.simulation_config_hash();

    let mut global = base.clone();
    global.general.targeting_delays.delays.ai_normal = Some(11);
    assert_ne!(
        before,
        global.simulation_config_hash(),
        "a global delay is part of the digest"
    );

    let mut distribution = base.clone();
    distribution.general.targeting_delays.distribute_targeting_frame = true;
    assert_ne!(
        before,
        distribution.simulation_config_hash(),
        "the distribution switch is part of the digest"
    );

    let mut own = base.clone();
    let object = own
        .object_list
        .iter_mut()
        .find(|object| object.id.eq_ignore_ascii_case("TEST"))
        .expect("TEST building");
    object.targeting_delays.delays.player_normal = Some(12);
    assert_ne!(
        before,
        own.simulation_config_hash(),
        "a type key is part of the digest"
    );
}

#[test]
fn a_techno_type_overrides_the_general_keys_and_its_own_distribution() {
    let rules = parsed(
        "Phobos=yes\nAINormalTargetingDelay=11\n",
        "AINormalTargetingDelay=70\nPlayerGuardAreaTargetingDelay=71\n\
         DistributeTargetingFrame=no\n",
    );
    let object = building(&rules);
    assert_eq!(
        object.targeting_delay(TargetingDelayKind::Normal, false),
        Some(70)
    );
    assert_eq!(
        object.targeting_delay(TargetingDelayKind::Normal, true),
        None,
        "an unset type key inherits [General]"
    );
    assert_eq!(
        object.targeting_delay(TargetingDelayKind::GuardArea, true),
        Some(71)
    );
    assert_eq!(object.distribute_targeting_frame(), Some(false));
    assert!(rules.phobos(), "the type keys are Phobos inputs");
}
