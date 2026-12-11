//! Phobos `ApproachTarget.PursuitTarget` and `ApproachTarget.StopWhenInRange`
//! resolution through the production readers, including their legacy aliases,
//! the `[General]` fallback and the Phobos switch.
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;

fn rules(global: &str, techno: &str, section: &str) -> RuleSet {
    let ini = format!("[General]\n{global}[{section}]\n0=TEST\n[TEST]\nStrength=100\n{techno}");
    RuleSet::from_ini(&IniFile::from_str(&ini)).expect("rules read")
}

fn vehicle(global: &str, techno: &str) -> RuleSet {
    rules(global, techno, "VehicleTypes")
}

#[test]
fn approach_target_keys_default_off() {
    let rules = vehicle("", "");
    let ty = rules.object("TEST").expect("TEST type");
    assert!(!ty.approach_target_pursuit_target());
    assert_eq!(ty.approach_target_stop_when_in_range(), None);
    assert!(!rules.general.approach_target_stop_when_in_range);
    assert!(!rules.approach_target_pursuit_for(ty));
    assert!(!rules.approach_target_stop_when_in_range_for(ty));
}

#[test]
fn pursuit_reads_its_alias_then_the_canonical_key() {
    for (techno, expected) in [
        ("", false),
        ("AttackMove.PursuitTarget=yes\n", true),
        ("AttackMove.PursuitTarget=no\n", false),
        ("ApproachTarget.PursuitTarget=yes\n", true),
        ("ApproachTarget.PursuitTarget=no\n", false),
        (
            "AttackMove.PursuitTarget=yes\nApproachTarget.PursuitTarget=no\n",
            false,
        ),
        (
            "AttackMove.PursuitTarget=no\nApproachTarget.PursuitTarget=yes\n",
            true,
        ),
    ] {
        let rules = vehicle("", techno);
        let ty = rules.object("TEST").expect("TEST type");
        assert_eq!(
            ty.approach_target_pursuit_target(),
            expected,
            "techno {techno:?}"
        );
    }
}

#[test]
fn stop_when_in_range_reads_its_alias_then_the_type_key() {
    for (global, techno, expected) in [
        ("", "", None),
        ("", "ApproachTarget.StopWhenInRange=yes\n", Some(true)),
        ("ApproachTarget.StopWhenInRange=yes\n", "", None),
        ("", "AttackMove.StopWhenTargetAcquired=yes\n", Some(true)),
        ("", "AttackMove.StopWhenTargetAcquired=no\n", Some(false)),
        (
            "",
            "AttackMove.StopWhenTargetAcquired=yes\nApproachTarget.StopWhenInRange=no\n",
            Some(false),
        ),
        (
            "ApproachTarget.StopWhenInRange=yes\n",
            "ApproachTarget.StopWhenInRange=no\n",
            Some(false),
        ),
        (
            "ApproachTarget.StopWhenInRange=yes\n",
            "AttackMove.StopWhenTargetAcquired=no\n",
            Some(false),
        ),
    ] {
        let rules = vehicle(global, techno);
        let ty = rules.object("TEST").expect("TEST type");
        assert_eq!(
            ty.approach_target_stop_when_in_range(),
            expected,
            "global {global:?} techno {techno:?}"
        );
    }
}

#[test]
fn the_general_stop_key_reads_its_alias_then_the_canonical_key() {
    for (global, expected) in [
        ("", false),
        ("AttackMove.StopWhenTargetAcquired=yes\n", true),
        ("ApproachTarget.StopWhenInRange=yes\n", true),
        (
            "AttackMove.StopWhenTargetAcquired=yes\nApproachTarget.StopWhenInRange=no\n",
            false,
        ),
        (
            "ApproachTarget.StopWhenInRange=yes\nAttackMove.StopWhenTargetAcquired=no\n",
            true,
        ),
    ] {
        let rules = vehicle(global, "");
        assert_eq!(
            rules.general.approach_target_stop_when_in_range, expected,
            "global {global:?}"
        );
    }
    let inherited = vehicle("ApproachTarget.StopWhenInRange=yes\n", "");
    let ty = inherited.object("TEST").unwrap();
    assert!(inherited.approach_target_stop_when_in_range_for(ty));
}

#[test]
fn the_keys_open_the_phobos_switch_and_are_ignored_when_it_is_off() {
    let per_type = vehicle("", "ApproachTarget.PursuitTarget=yes\n");
    assert!(per_type.phobos());
    assert!(
        per_type
            .object("TEST")
            .unwrap()
            .approach_target_pursuit_target()
    );

    let global = vehicle("ApproachTarget.StopWhenInRange=yes\n", "");
    assert!(global.phobos());
    assert!(global.general.approach_target_stop_when_in_range);

    let off = vehicle(
        "Phobos=no\nApproachTarget.StopWhenInRange=yes\n",
        "ApproachTarget.PursuitTarget=yes\nApproachTarget.StopWhenInRange=yes\n",
    );
    let ty = off.object("TEST").unwrap();
    assert!(!off.phobos());
    assert!(ty.approach_target_pursuit_target());
    assert_eq!(ty.approach_target_stop_when_in_range(), Some(true));
    assert!(!off.approach_target_pursuit_for(ty));
    assert!(!off.approach_target_stop_when_in_range_for(ty));
}
