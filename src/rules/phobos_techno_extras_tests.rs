//! Phobos `VoiceCreated` (`Ext/TechnoType/Body.cpp:853`) and
//! `[AudioVisual] IsVoiceCreatedGlobal` (`Ext/Rules/Body.cpp:306`) readers and
//! rules-digest controls.

use crate::rules::ini_parser::IniFile;
use crate::rules::phobos_globals::PhobosGlobals;
use crate::rules::ruleset::RuleSet;

#[test]
fn voice_created_reads_named_and_treats_blank_or_none_as_unset() {
    let ini = IniFile::from_str(
        "[General]\nPhobos=yes\n[VehicleTypes]\n0=ABSENT\n1=BLANK\n2=NAMED\n3=UNSET\n\
         [ABSENT]\nStrength=1\n[BLANK]\nVoiceCreated=\n\
         [NAMED]\nVoiceCreated=VoiceUnitCreated\n[UNSET]\nVoiceCreated=none\n",
    );
    let rules = RuleSet::from_ini(&ini).unwrap();
    assert!(rules.phobos());
    assert_eq!(
        rules
            .object("ABSENT")
            .unwrap()
            .phobos_techno_extras
            .voice_created,
        None
    );
    assert_eq!(
        rules
            .object("BLANK")
            .unwrap()
            .phobos_techno_extras
            .voice_created,
        None,
        "the text parser drops `VoiceCreated=`, which is inaudible like unset"
    );
    assert_eq!(
        rules
            .object("UNSET")
            .unwrap()
            .phobos_techno_extras
            .voice_created,
        None
    );
    assert_eq!(
        rules
            .object("NAMED")
            .unwrap()
            .phobos_techno_extras
            .voice_created,
        Some("VoiceUnitCreated".to_owned())
    );
}

#[test]
fn voice_created_alone_turns_phobos_on_and_names_the_digest_values() {
    let plain = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=UNIT\n[UNIT]\nStrength=1\n",
    ))
    .unwrap();
    assert!(!plain.phobos());
    assert_eq!(
        plain
            .object("UNIT")
            .unwrap()
            .phobos_techno_extras
            .voice_created,
        None
    );

    let named = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=UNIT\n[UNIT]\nStrength=1\nVoiceCreated=VoiceUnitCreated\n",
    ))
    .unwrap();
    assert!(named.phobos(), "the Phobos key enables Phobos on its own");
    assert_eq!(
        named
            .object("UNIT")
            .unwrap()
            .phobos_techno_extras
            .voice_created,
        Some("VoiceUnitCreated".to_owned())
    );

    let other = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=UNIT\n[UNIT]\nStrength=1\nVoiceCreated=VoiceOtherCreated\n",
    ))
    .unwrap();
    assert_ne!(
        named.simulation_config_hash(),
        other.simulation_config_hash(),
        "a different created cue enters the rules digest"
    );
    assert_ne!(
        named.simulation_config_hash(),
        plain.simulation_config_hash()
    );
}

#[test]
fn is_voice_created_global_reads_audio_visual_and_enters_the_digest() {
    assert!(!PhobosGlobals::default().is_voice_created_global);

    let off = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=yes\n[VehicleTypes]\n0=UNIT\n[UNIT]\nStrength=1\n",
    ))
    .unwrap();
    let on = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=yes\n[AudioVisual]\nIsVoiceCreatedGlobal=yes\n\
         [VehicleTypes]\n0=UNIT\n[UNIT]\nStrength=1\n",
    ))
    .unwrap();
    assert!(!off.phobos_globals.is_voice_created_global);
    assert!(on.phobos_globals.is_voice_created_global);
    assert_ne!(
        off.simulation_config_hash(),
        on.simulation_config_hash(),
        "the global switch enters the rules digest"
    );

    let key_only = RuleSet::from_ini(&IniFile::from_str(
        "[AudioVisual]\nIsVoiceCreatedGlobal=yes\n[VehicleTypes]\n0=UNIT\n[UNIT]\nStrength=1\n",
    ))
    .unwrap();
    assert!(
        key_only.phobos(),
        "the Phobos AudioVisual key enables Phobos on its own"
    );
    assert!(key_only.phobos_globals.is_voice_created_global);

    let invalid = PhobosGlobals::from_ini(&IniFile::from_str(
        "[AudioVisual]\nIsVoiceCreatedGlobal=maybe\n",
    ));
    assert!(
        !invalid.is_voice_created_global,
        "invalid text keeps the constructor default `no`"
    );
}

#[test]
fn the_phobos_master_switch_off_clears_voice_created_and_global() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=no\n[AudioVisual]\nIsVoiceCreatedGlobal=yes\n\
         [VehicleTypes]\n0=UNIT\n[UNIT]\nStrength=1\nVoiceCreated=VoiceUnitCreated\n",
    ))
    .unwrap();
    assert!(!rules.phobos());
    assert!(!rules.phobos_globals.is_voice_created_global);
    assert_eq!(
        rules
            .object("UNIT")
            .unwrap()
            .phobos_techno_extras
            .voice_created,
        None
    );
}
