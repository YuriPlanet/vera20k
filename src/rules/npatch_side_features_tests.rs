//! NPatch's own extra-Side keys, separate from Ares' per-Side SideExt keys.
//!
//! These tests pin the remaining NPatch surface: the side-indexed gate lists,
//! the wall-overlay list and the random Country bound. The old `Fourth*`
//! aliases are deliberately absent.

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::rules::npatch_side_features::NpatchSideFeatures;
use crate::util::npatch_launch::NpatchSetting;

#[test]
fn a_generic_side_key_turns_npatch_on() {
    for key in [
        "OverlayWalls=2,26,243,250",
        "PlayableCountries=12",
        "SideGateOne=,,YAGATE,FGATE",
        "SideGateTwo=,,YAGATE,FGATE",
    ] {
        let ini = IniFile::from_str(&format!("[General]\n{key}\n"));
        let features = NpatchSideFeatures::read(&ini);
        assert!(features.has_keys(), "{key}");
        assert!(
            NpatchSideFeatures::applies(NpatchSetting::Auto, [&ini]),
            "{key}"
        );
    }
}

#[test]
fn the_removed_fourth_keys_do_not_turn_npatch_on() {
    for key in [
        "FourthCrew=NCREW",
        "FourthDisguise=NDIS",
        "FourthSurvivorDivisor=100",
        "FourthBaseDefenseCounts=1,2,3",
        "FthParaDropNum=8",
        "FthParaDropInf=APD",
        "FourthGateOne=FGATE",
        "FourthGateTwo=FGATE",
        "_StillUseYuriUI=true",
    ] {
        let ini = IniFile::from_str(&format!("[General]\n{key}\n"));
        let features = NpatchSideFeatures::read(&ini);
        assert!(!features.has_keys(), "{key}");
        assert!(
            !NpatchSideFeatures::applies(NpatchSetting::Auto, [&ini]),
            "{key}"
        );
    }
}

#[test]
fn npatch_off_and_launch_off_keep_the_side_features_off() {
    let ini = IniFile::from_str("[General]\nNPatch=no\nSideGateOne=,,YAGATE\n");
    let features = NpatchSideFeatures::read(&ini);
    assert!(features.has_keys());
    assert!(!NpatchSideFeatures::applies(NpatchSetting::Auto, [&ini]));
    assert!(!NpatchSideFeatures::applies(NpatchSetting::Off, [&ini]));

    let on = IniFile::from_str("[General]\nSideGateOne=,,YAGATE\n");
    assert!(NpatchSideFeatures::applies(NpatchSetting::On, [&on]));
}
