//! The extension switches' three layers (issue #5361): the launch setting, the
//! game's data master switch and the automatic key detection, for Ares, Kratos
//! and Phobos, decided through the production Rules path.

use crate::rules::ares_switch::{self, AresInputs};
use crate::rules::ini_parser::IniFile;
use crate::rules::kratos_switch::KratosInputs;
use crate::rules::native_processing::RulesLayerStack;
use crate::rules::phobos_switch::{self, PhobosInputs};
use crate::rules::ruleset::RuleSet;
use crate::util::kratos_launch::KratosSetting;
use crate::util::phobos_launch::PhobosSetting;

fn rules_with(ini: &str) -> RuleSet {
    let processed = RulesLayerStack::new(IniFile::from_str(ini))
        .process()
        .unwrap();
    RuleSet::from_processed_rules(&processed).unwrap()
}

fn rules_with_phobos(ini: &str, setting: PhobosSetting) -> RuleSet {
    let processed = RulesLayerStack::new(IniFile::from_str(ini))
        .with_phobos_setting(setting)
        .process()
        .unwrap();
    RuleSet::from_processed_rules(&processed).unwrap()
}

/// `[General] Ares=`, `Kratos=` and `Phobos=` play their extension with its
/// default values even where the game holds no key of theirs, and `no` keeps it
/// off. The key is a plain read: writing it does not make it a detection key.
#[test]
fn each_master_switch_plays_its_extension_without_any_key() {
    let yes = rules_with("[General]\nAres=yes\nKratos=yes\nPhobos=yes\n");
    assert!(yes.ares());
    assert!(yes.kratos());
    assert!(yes.phobos());
    let no = rules_with("[General]\nAres=no\nKratos=no\nPhobos=no\n");
    assert!(!no.ares());
    assert!(!no.kratos());
    assert!(!no.phobos());
    let absent = rules_with("[General]\n");
    assert!(!absent.ares());
    assert!(!absent.kratos());
    assert!(!absent.phobos());
}

/// The data master switch keeps an extension off even where a key only its own
/// readers found is present, whether the passes or the projection read it.
#[test]
fn the_master_switch_keeps_a_key_from_turning_an_extension_on() {
    let tank = IniFile::from_str("[TANK]\nBounty=yes\n");
    let (_, reads) = ares_switch::record(|| {
        let section = tank.section("TANK").unwrap();
        let _ares = ares_switch::ares_reads();
        section.read_name("Bounty", 2048);
    });
    let ares = AresInputs::from_passes(&reads, false, false);
    assert!(ares.decide(None, &reads), "the key alone turns Ares on");
    assert!(
        !ares.decide(Some(false), &reads),
        "[General] Ares=no keeps it off"
    );

    let gi = IniFile::from_str("[GI]\nPrimaryCrawlingFLH=1,2,3\n");
    let (_, reads) = ares_switch::record(|| {
        let section = gi.section("GI").unwrap();
        let _kratos = ares_switch::kratos_reads();
        section.read_name("PrimaryCrawlingFLH", 64);
    });
    let kratos = KratosInputs::from_passes(&reads, KratosSetting::Auto);
    assert!(kratos.decide(None, &reads), "the key alone turns Kratos on");
    assert!(
        !kratos.decide(Some(false), &reads),
        "[General] Kratos=no keeps it off"
    );

    // The image swap is read per Rules pass, before the projection.
    let general = IniFile::from_str("[General]\nArtImageSwap=yes\n");
    let (_, reads) = ares_switch::record(|| {
        let section = general.section("General").unwrap();
        phobos_switch::phobos_read(|| section.read_bool("ArtImageSwap", false));
    });
    let phobos = PhobosInputs::from_passes(&reads, PhobosSetting::Auto);
    assert!(phobos.decide(None, &reads), "the pass key turns Phobos on");
    assert!(
        !phobos.decide(Some(false), &reads),
        "[General] Phobos=no keeps it off"
    );
}

/// The launch setting is the stronger, outer answer: On plays an extension the
/// data keeps off, Off plays none of one the data turns on, and the processed
/// rules carry it into a save, so a loaded game reaches the same answer.
#[test]
fn the_launch_setting_is_the_outer_answer_and_a_save_keeps_it() {
    assert!(rules_with_phobos("[General]\nPhobos=no\n", PhobosSetting::On).phobos());
    assert!(!rules_with_phobos("[General]\nPhobos=yes\n", PhobosSetting::Off).phobos());

    let kratos = RulesLayerStack::new(IniFile::from_str("[General]\nKratos=no\n"))
        .with_kratos_setting(KratosSetting::On)
        .process()
        .unwrap();
    assert!(RuleSet::from_processed_rules(&kratos).unwrap().kratos());

    let ares = RulesLayerStack::new(IniFile::from_str("[General]\nAres=yes\n"))
        .with_ares_keys_off(true)
        .process()
        .unwrap();
    let ares = RuleSet::from_processed_rules(&ares).unwrap();
    assert!(!ares.ares());
    assert!(
        !ares.ares_kept_off(),
        "the data master switch decides, so Auto and Off play the same game"
    );

    let processed = RulesLayerStack::new(IniFile::from_str("[General]\nPhobos=no\n"))
        .with_phobos_setting(PhobosSetting::On)
        .process()
        .unwrap();
    let bytes = crate::util::save_codec::serialize(&processed).unwrap();
    let restored =
        RuleSet::from_processed_rules(&crate::util::save_codec::deserialize(&bytes).unwrap())
            .unwrap();
    assert!(restored.phobos(), "the save carries the launch setting");
}
