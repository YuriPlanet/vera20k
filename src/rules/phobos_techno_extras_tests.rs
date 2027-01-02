//! Phobos `SellSound` (`Ext/TechnoType/Body.cpp:846`),
//! `VoiceCreated` (`:853`), `DropCrate` (`:1446`) and
//! `[AudioVisual] IsVoiceCreatedGlobal` (`Ext/Rules/Body.cpp:306`) readers and
//! rules-digest controls.

use crate::rules::ini_parser::IniFile;
use crate::rules::phobos_globals::PhobosGlobals;
use crate::rules::ruleset::RuleSet;

#[test]
fn sell_sound_reads_named_none_and_treats_a_blank_key_as_absent() {
    let ini = IniFile::from_str(
        "[General]\nPhobos=yes\n[VehicleTypes]\n0=ABSENT\n1=BLANK\n2=NAMED\n\
         3=SILENT\n4=SILENT_ANGLE\n\
         [ABSENT]\nStrength=1\n[BLANK]\nSellSound=\n\
         [NAMED]\nSellSound=SellCue\n[SILENT]\nSellSound=none\n\
         [SILENT_ANGLE]\nSellSound=<none>\n",
    );
    let rules = RuleSet::from_ini(&ini).unwrap();
    assert_eq!(
        rules
            .object("ABSENT")
            .unwrap()
            .phobos_techno_extras
            .sell_sound,
        None
    );
    assert_eq!(
        rules
            .object("BLANK")
            .unwrap()
            .phobos_techno_extras
            .sell_sound,
        None,
        "the text parser drops `SellSound=`, so a blank key is absent"
    );
    assert_eq!(
        rules
            .object("NAMED")
            .unwrap()
            .phobos_techno_extras
            .sell_sound,
        Some(Some("SellCue".to_owned()))
    );
    assert_eq!(
        rules
            .object("SILENT")
            .unwrap()
            .phobos_techno_extras
            .sell_sound,
        Some(None)
    );
    assert_eq!(
        rules
            .object("SILENT_ANGLE")
            .unwrap()
            .phobos_techno_extras
            .sell_sound,
        Some(None)
    );
}

#[test]
fn sell_sound_binds_against_the_sound_catalog_and_keeps_prior_passes() {
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};

    let root = IniFile::from_str(
        "[SoundList]\n0=SellCue\n1=OtherSellCue\n2=none\n\
         [General]\nPhobos=yes\n[VehicleTypes]\n0=NAMED\n1=LITERAL_NONE\n\
         2=ANGLE_NONE\n3=UNKNOWN\n4=PLAIN\n\
         [NAMED]\nSellSound=sellcue\n\
         [LITERAL_NONE]\nSellSound=none\n\
         [ANGLE_NONE]\nSellSound=<none>\n\
         [UNKNOWN]\nSellSound=NoSuchSound\n\
         [PLAIN]\nStrength=1\n",
    );
    let sounds = crate::rules::sound_ini::SoundRegistry::from_ini(&root);
    let mut layers = RulesLayerStack::new(root.clone());
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[NAMED]\nSellSound=AlsoMissing\n[PLAIN]\nSellSound=OtherSellCue\n"),
    );
    let processed = layers.process().unwrap();
    let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
    rules.bind_type_sound_references(processed.ini(), &sounds);
    assert_eq!(
        rules.object("NAMED").unwrap().phobos_sell_sound(),
        Some(Some("SellCue")),
        "the catalog spelling resolves, and a later unknown name keeps it"
    );
    assert_eq!(
        rules.object("LITERAL_NONE").unwrap().phobos_sell_sound(),
        Some(Some("none")),
        "FindIndex finds a registered sound named none before IsBlank"
    );
    assert_eq!(
        rules.object("ANGLE_NONE").unwrap().phobos_sell_sound(),
        Some(None)
    );
    assert_eq!(rules.object("UNKNOWN").unwrap().phobos_sell_sound(), None);
    assert_eq!(
        rules.object("PLAIN").unwrap().phobos_sell_sound(),
        Some(Some("OtherSellCue"))
    );
}

#[test]
fn sell_sound_alone_turns_phobos_on_and_enters_the_digest() {
    let read = |text: &str| RuleSet::from_ini(&IniFile::from_str(text)).unwrap();
    let plain = read("[VehicleTypes]\n0=UNIT\n[UNIT]\nStrength=1\n");
    assert!(!plain.phobos());
    let named = read("[VehicleTypes]\n0=UNIT\n[UNIT]\nStrength=1\nSellSound=SellCue\n");
    let other = read("[VehicleTypes]\n0=UNIT\n[UNIT]\nStrength=1\nSellSound=OtherSellCue\n");
    let silent = read("[VehicleTypes]\n0=UNIT\n[UNIT]\nStrength=1\nSellSound=none\n");
    assert!(named.phobos(), "the Phobos key enables Phobos on its own");
    assert_eq!(
        named.object("UNIT").unwrap().phobos_sell_sound(),
        Some(Some("SellCue"))
    );
    assert_ne!(
        named.simulation_config_hash(),
        plain.simulation_config_hash()
    );
    assert_ne!(
        named.simulation_config_hash(),
        other.simulation_config_hash()
    );
    assert_ne!(
        named.simulation_config_hash(),
        silent.simulation_config_hash()
    );

    let off = read(
        "[General]\nPhobos=no\n[VehicleTypes]\n0=UNIT\n[UNIT]\n\
         Strength=1\nSellSound=SellCue\n",
    );
    assert!(!off.phobos());
    assert_eq!(off.object("UNIT").unwrap().phobos_sell_sound(), None);
}

#[test]
fn voice_created_reads_named_none_and_treats_a_blank_key_as_absent() {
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
        "the text parser drops `VoiceCreated=`, so a blank key is absent"
    );
    assert_eq!(
        rules
            .object("UNSET")
            .unwrap()
            .phobos_techno_extras
            .voice_created,
        Some(None),
        "the none sentinel also stores native -1"
    );
    assert_eq!(
        rules
            .object("NAMED")
            .unwrap()
            .phobos_techno_extras
            .voice_created,
        Some(Some("VoiceUnitCreated".to_owned()))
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
        Some(Some("VoiceUnitCreated".to_owned()))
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

/// `detail::read<Powerup>` (`Utilities/TemplateDef.h:648-676`) is an exact
/// scan of the fixed `[Powerups]` table: an unknown name is a parse failure,
/// and the match is case-insensitive.
#[test]
fn drop_crate_resolves_a_powerup_slot_and_rejects_unknown_names() {
    let drop_crate = |value: &str| {
        let text = format!(
            "[General]\nPhobos=yes\n[VehicleTypes]\n0=GIFT\n[GIFT]\nStrength=1\nDropCrate={value}\n"
        );
        RuleSet::from_ini(&IniFile::from_str(&text))
            .unwrap()
            .object("GIFT")
            .unwrap()
            .phobos_techno_extras
            .drop_crate
    };
    assert_eq!(drop_crate("money"), Some(0));
    assert_eq!(drop_crate("HealBase"), Some(2));
    assert_eq!(drop_crate("Pod"), Some(18));
    assert_eq!(drop_crate("Bogus"), None);
}

#[test]
fn drop_crate_alone_turns_phobos_on_and_names_the_digest_values() {
    let read = |keys: &str| {
        let text = format!("[VehicleTypes]\n0=GIFT\n[GIFT]\nStrength=1\n{keys}\n");
        RuleSet::from_ini(&IniFile::from_str(&text)).unwrap()
    };
    let plain = read("");
    let money = read("DropCrate=Money");
    let heal = read("DropCrate=HealBase");
    assert!(!plain.phobos());
    assert!(money.phobos(), "the Phobos key enables Phobos on its own");
    assert_eq!(
        money
            .object("GIFT")
            .unwrap()
            .phobos_techno_extras
            .drop_crate,
        Some(0)
    );
    assert_eq!(
        heal.object("GIFT").unwrap().phobos_techno_extras.drop_crate,
        Some(2)
    );
    assert_ne!(
        money.simulation_config_hash(),
        heal.simulation_config_hash(),
        "a different powerup slot enters the rules digest"
    );
    assert_ne!(
        money.simulation_config_hash(),
        plain.simulation_config_hash()
    );
}

#[test]
fn the_phobos_master_switch_off_clears_drop_crate() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=no\n[VehicleTypes]\n0=GIFT\n[GIFT]\nStrength=1\nDropCrate=Money\n",
    ))
    .unwrap();
    assert!(!rules.phobos());
    assert_eq!(
        rules
            .object("GIFT")
            .unwrap()
            .phobos_techno_extras
            .drop_crate,
        None
    );
}

#[test]
fn voice_created_binds_names_against_the_fixed_sound_catalog() {
    let ini = IniFile::from_str(
        "[SoundList]\n0=VoiceUnitCreated\n1=VoiceOtherCreated\n\
         [General]\nPhobos=yes\n[VehicleTypes]\n0=NAMED\n1=UNKNOWN\n\
         2=EXPLICIT_NONE\n3=BLANK\n4=PLAIN\n\
         [NAMED]\nVoiceCreated=voiceunitcreated\n\
         [UNKNOWN]\nVoiceCreated=VoiceNotInCatalog\n\
         [EXPLICIT_NONE]\nVoiceCreated=none\n\
         [BLANK]\nVoiceCreated=\n\
         [PLAIN]\nStrength=1\n",
    );
    let sounds = crate::rules::sound_ini::SoundRegistry::from_ini(&ini);
    let mut rules = RuleSet::from_ini(&ini).unwrap();
    rules.bind_type_sound_references(&ini, &sounds);
    assert_eq!(
        rules
            .object("NAMED")
            .unwrap()
            .phobos_techno_extras
            .voice_created,
        Some(Some("VoiceUnitCreated".to_owned())),
        "the binder stores the catalog's spelling"
    );
    assert_eq!(
        rules
            .object("UNKNOWN")
            .unwrap()
            .phobos_techno_extras
            .voice_created,
        None,
        "an unknown name is a parse failure and leaves the field unset"
    );
    assert_eq!(
        rules
            .object("EXPLICIT_NONE")
            .unwrap()
            .phobos_techno_extras
            .voice_created,
        Some(None),
        "none stores native -1"
    );
    assert_eq!(
        rules
            .object("BLANK")
            .unwrap()
            .phobos_techno_extras
            .voice_created,
        None,
        "the text parser drops `VoiceCreated=`, so a blank key is absent"
    );
    assert_eq!(
        rules
            .object("PLAIN")
            .unwrap()
            .phobos_techno_extras
            .voice_created,
        None
    );
}

/// Phobos `HighDeployPriority=` and `DeployForbidTypes=` both join the digest
/// part and bind forbid names against the full type table, dropping unknown,
/// `none` and blank tokens.
#[test]
fn high_deploy_priority_and_forbid_types_bind_and_enter_the_digest() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=yes\n[VehicleTypes]\n0=HIGH\n1=LOW\n2=PLAIN\n\
         [HIGH]\nHighDeployPriority=yes\nDeployForbidTypes=low, Missing, none, \n\
         [LOW]\nLowDeployPriority=yes\n\
         [PLAIN]\nStrength=1\n",
    ))
    .expect("deploy priority rules");
    let high = rules.object("HIGH").unwrap();
    assert!(high.phobos_high_deploy_priority);
    assert_eq!(
        high.phobos_deploy_forbid_types,
        vec!["LOW".to_owned()],
        "forbid names use canonical upper-case IDs and skip unknown/none/blank tokens"
    );

    let baseline = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=yes\n[VehicleTypes]\n0=HIGH\n1=LOW\n2=PLAIN\n\
         [HIGH]\nStrength=1\n[LOW]\nStrength=1\n[PLAIN]\nStrength=1\n",
    ))
    .expect("deploy priority baseline");
    assert_ne!(
        rules.simulation_config_hash(),
        baseline.simulation_config_hash(),
        "non-default HighDeployPriority and DeployForbidTypes change the digest"
    );
}
