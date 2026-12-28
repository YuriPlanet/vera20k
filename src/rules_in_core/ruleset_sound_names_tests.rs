//! The sound-name table a rules set builds: retail names read back exactly,
//! a name it does not hold still travels by name, and a rebuilt set refuses
//! the ids of the set before it.

use crate::rules::art_data::ArtRegistry;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::rules::ruleset::sound_names::SoundName;

const RULES: &str = "[InfantryTypes]\n0=E1\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
    [E1]\nVoiceSelect=GISelect,GIYes\nDieSound=GIDie\n";

fn fixture() -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(RULES)).expect("fixture rules")
}

/// Every sound name a retail Battle type or weapon reads is held, and its id reads
/// back as the same name, case and all.
#[test]
fn retail_type_and_weapon_sounds_read_back_exactly() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = retail.rules;
    let names = rules.sound_names();
    let e1 = rules.object("E1").expect("retail E1");
    assert!(!e1.voice_select.is_empty(), "retail E1 VoiceSelect");
    let weapon_reports = rules
        .weapon_types
        .iter()
        .flat_map(|weapon| weapon.report.iter())
        .map(String::as_str);
    let mut checked = 0;
    for name in rules
        .object_list
        .iter()
        .flat_map(|object| object.sound_names())
        .chain(weapon_reports)
    {
        let sound = rules.sound_name(name);
        assert!(matches!(sound, SoundName::Listed(_)), "{name} is held");
        assert_eq!(sound.resolve(Some(names)), Some(name));
        checked += 1;
    }
    assert!(checked > 1000, "retail names {checked}");
    // A name differing only in case is another name, as its String was.
    let voice = e1.voice_select[0].as_str();
    let lower = voice.to_ascii_lowercase();
    assert_ne!(voice, lower);
    assert!(!names.holds(&lower));
    assert_eq!(rules.sound_name(&lower).resolve(Some(names)), Some(&*lower));
}

/// A name the table does not hold, such as a field set after the build,
/// still plays by name, against any table or none.
#[test]
fn an_unheld_name_travels_by_name() {
    let mut rules = fixture();
    assert!(!rules.sound_names().holds("WeatherIntroLate"));
    rules.general.storm_sound = Some("WeatherIntroLate".to_string());
    let late = rules.sound_name(rules.general.storm_sound.as_deref().unwrap());
    assert_eq!(late, SoundName::Unlisted("WeatherIntroLate".into()));
    let other = fixture();
    for names in [Some(rules.sound_names()), Some(other.sound_names()), None] {
        assert_eq!(late.resolve(names), Some("WeatherIntroLate"));
    }
}

/// A rebuilt set, and a set's own table rebuilt by a binder, refuse an id of
/// the table before: an event queued across the rebuild reads nothing.
#[test]
fn a_rebuilt_table_refuses_an_old_id() {
    let mut rules = fixture();
    let old = rules.sound_name("GIDie");
    assert!(matches!(old, SoundName::Listed(_)));
    assert_eq!(old.resolve(Some(rules.sound_names())), Some("GIDie"));

    let rebuilt = fixture();
    let new = rebuilt.sound_name("GIDie");
    assert_ne!(old, new);
    assert_eq!(old.resolve(Some(rebuilt.sound_names())), None);
    assert_eq!(new.resolve(Some(rebuilt.sound_names())), Some("GIDie"));
    assert_eq!(new.resolve(Some(rules.sound_names())), None);

    rules.bind_type_sound_references(
        &IniFile::from_str(RULES),
        &crate::rules::sound_ini::SoundRegistry::from_ini(&IniFile::from_str("")),
    );
    assert_eq!(old.resolve(Some(rules.sound_names())), None);
    assert_eq!(
        rules.sound_name("GIDie").resolve(Some(rules.sound_names())),
        Some("GIDie")
    );
}

/// The aircraft aux sounds retail emitters name (takeoff, landing, rocket
/// launch) are held, so they travel as ids too.
#[test]
fn retail_aux_sounds_are_held() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = retail.rules;
    let mut checked = 0;
    for name in rules
        .object_list
        .iter()
        .flat_map(|object| [&object.aux_sound1, &object.aux_sound2])
        .flatten()
    {
        assert!(rules.sound_names().holds(name), "{name} is held");
        checked += 1;
    }
    assert!(checked > 0, "retail AuxSound1/AuxSound2");
}

/// Only what the rules play for a hit, a splash, a wreck, a crash or a bridge
/// is a blast. A coil charging up, a deploying helicopter, a tank starting off
/// or a soldier's cry is not, though all of them play the same way.
#[test]
fn only_explosions_and_wrecks_play_blasts() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = retail.rules;
    let is_blast = |name: &str| rules.sound_names().is_blast(name);
    let anim_sound = |anim: &str| {
        let config = rules.art().anim_runtime_config(anim);
        config.and_then(|config| config.start_sound.as_deref())
    };
    for anim in ["S_CLSN22", "APOCEXP", "TWLT070", "BRRLEXP1", "H2O_EXP1"] {
        assert!(anim_sound(anim).is_some_and(is_blast), "{anim}");
    }
    for anim in ["NATSLA_B", "GAPRIS_A", "SCHPDEPL", "WARPAWAY", "VIRUSD"] {
        assert_eq!(anim_sound(anim).map(is_blast), Some(false), "{anim}");
    }
    let object = |id: &str| rules.object(id).expect("a retail type");
    let mirage = object("MGTK");
    assert!(!mirage.move_sound.is_empty());
    assert!(!mirage.move_sound.iter().any(|name| is_blast(name)));

    for wreck in ["MGTK", "DTRUCK", "SUB", "GAPOWR", "NAPOWR"] {
        let die_sounds = &object(wreck).die_sounds;
        assert!(!die_sounds.is_empty(), "{wreck}");
        assert!(die_sounds.iter().all(|name| is_blast(name)), "{wreck}");
    }
    for alive in ["E1", "DOG", "DLPH", "SQD"] {
        let die_sounds = &object(alive).die_sounds;
        assert!(!die_sounds.is_empty(), "{alive}");
        assert!(!die_sounds.iter().any(|name| is_blast(name)), "{alive}");
    }
    // A big ship's loss is its sinking: it has no `DieSound=`.
    let general = &rules.general;
    for end in [
        &object("CARRIER").sinking_sound,
        &general.sinking_sound,
        &object("ZEP").impact_land_sound,
        &general.impact_water_sound,
        &general.building_die_sound,
    ] {
        assert_eq!(end.as_deref().map(is_blast), Some(true), "{end:?}");
    }
    // The Demolition Truck's own bomb plays as the truck does.
    let bomb = rules.weapon("Demobomb").expect("retail Demobomb");
    assert!(!bomb.report.is_empty());
    assert!(bomb.report.iter().all(|name| is_blast(name)));
}

/// A critical hit's animations are explosions too. Art gives its names in
/// capitals, and a sound is the same one in any case.
#[test]
fn a_blast_is_one_by_what_plays_it() {
    let art =
        IniFile::from_str("[BOOM]\nReport=Blast\n[CRIT]\nReport=Crack\n[COIL]\nReport=Charge\n");
    let mut rules = RuleSet::from_ini_with_fixed_art_and_sounds_for_test(
        &IniFile::from_str(
            "[Animations]\n0=BOOM\n1=CRIT\n2=COIL\n[Warheads]\n0=HE\n\
             [HE]\nAnimList=BOOM\nCrit.AnimList=CRIT\n",
        ),
        &art,
        &["Blast", "Crack", "Charge"],
    )
    .expect("fixture rules");
    rules.install_art_data(ArtRegistry::from_ini(&art));
    let names = rules.sound_names();
    let blasts = ["Blast", "CRACK", "Charge", "Elsewhere"].map(|name| names.is_blast(name));
    assert_eq!(blasts, [true, true, false, false]);
}
