//! Phobos `[ShieldTypes]` reader regressions.

use super::*;
use crate::rules::ini_parser::IniFile;

#[test]
fn idle_anim_damageable_thresholds_and_actions_read() {
    let rules = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(
        "[ShieldTypes]\n0=S\n\n[S]\nStrength=100\n\
         IdleAnim=IDLE\nIdleAnim.ConditionYellow=YELLOW\nIdleAnim.ConditionRed=RED\n\
         IdleAnimDamaged=DIDLE\nIdleAnimDamaged.ConditionYellow=DYELLOW\n\
         IdleAnimDamaged.ConditionRed=DRED\n\
         IdleAnim.OfflineAction=Temporal\nIdleAnim.TemporalAction=PausedTemporal\n",
    ))
    .expect("idle anim rules");
    let ty = rules.shield_type("S").expect("S");
    assert_eq!(ty.idle_anim(1.0, 0.5, 0.25), Some("IDLE"));
    assert_eq!(ty.idle_anim(0.4, 0.5, 0.25), Some("YELLOW"));
    assert_eq!(ty.idle_anim(0.2, 0.5, 0.25), Some("RED"));
    assert_eq!(ty.idle_anim_damaged(1.0, 0.5, 0.25), Some("DIDLE"));
    assert_eq!(ty.idle_anim_damaged(0.4, 0.5, 0.25), Some("DYELLOW"));
    assert_eq!(ty.idle_anim_damaged(0.2, 0.5, 0.25), Some("DRED"));
    let offline = ty.idle_anim_offline_action();
    assert!(offline.temporal() && !offline.hides() && !offline.paused());
    let temporal = ty.idle_anim_temporal_action();
    assert!(temporal.temporal() && temporal.paused() && !temporal.hides());
}

#[test]
fn registry_walk_reads_duplicate_keys_through_name_reader() {
    let stored = "B".repeat(31);
    let incoming = format!("{stored}x");
    let mut catalog = ShieldTypeCatalog::default();
    catalog.apply_pass(&IniFile::from_str(&format!(
        "[ShieldTypes]\nROOT=SHORT\nROOT={incoming}\nSHOW=TAIL\n"
    )));
    assert_eq!(
        catalog.names().collect::<Vec<_>>(),
        [stored.as_str(), stored.as_str(), "TAIL"]
    );
}

#[test]
fn a_shield_catalog_and_binding_are_the_runtime_switch() {
    let stock = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str("[General]\n"))
        .expect("stock rules");
    assert!(!stock.phobos());
    assert!(stock.shield_type("S").is_none());

    let modded = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(
        "[ShieldTypes]\n0=S\n\n[S]\nStrength=100\n\n\
         [VehicleTypes]\n0=TEST\n\n[TEST]\nStrength=200\nShieldType=S\n",
    ))
    .expect("shield rules");
    assert!(modded.phobos());
    assert_eq!(modded.shield_type("S").unwrap().strength, 100);
    assert_eq!(modded.object("TEST").unwrap().shield_type(), Some("S"));
}

/// `[General] Phobos=no` keeps a file with `[ShieldTypes]` and `ShieldType=`
/// from binding or listing any shield, so the data alone is the switch.
#[test]
fn phobos_off_drops_shield_types_and_bindings() {
    let off = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=no\n\
         [ShieldTypes]\n0=S\n\n[S]\nStrength=100\n\n\
         [VehicleTypes]\n0=TEST\n\n[TEST]\nStrength=200\nShieldType=S\n",
    ))
    .expect("shield rules with Phobos off");
    assert!(!off.phobos());
    assert!(off.shield_type("S").is_none());
    assert_eq!(off.shield_type_names().count(), 0);
}
