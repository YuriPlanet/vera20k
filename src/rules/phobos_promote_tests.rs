use crate::rules::ini_parser::IniFile;
use crate::rules::phobos_promote::PhobosPromoteGlobals;
use crate::rules::ruleset::RuleSet;

#[test]
fn promote_globals_and_type_keys_read_with_defaults() {
    let plain = PhobosPromoteGlobals::from_ini(&IniFile::from_str("[General]\n[AudioVisual]\n"));
    assert_eq!(plain, PhobosPromoteGlobals::default());
    assert!(!plain.include_spawns);
    assert!(plain.veteran_animation.is_empty());
    assert!(plain.elite_animation.is_empty());

    let globals = PhobosPromoteGlobals::from_ini(&IniFile::from_str(
        "[General]\nPromote.IncludeSpawns=yes\n\
         [AudioVisual]\nPromote.VeteranAnimation=VA,VB\n\
         Promote.EliteAnimation=EA\n",
    ));
    assert!(globals.include_spawns);
    assert_eq!(globals.veteran_animation, ["VA", "VB"]);
    assert_eq!(globals.elite_animation, ["EA"]);

    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPromote.IncludeSpawns=yes\n\
         [AudioVisual]\nPromote.VeteranAnimation=GLOBAL_VET\n\
         Promote.EliteAnimation=GLOBAL_ELITE\n\
         [VehicleTypes]\n0=UNIT\n1=PLAIN\n\
         [UNIT]\nPromote.IncludeSpawns=no\n\
         Promote.VeteranAnimation=TV\nPromote.EliteAnimation=TE\n\
         [PLAIN]\nStrength=100\n",
    ))
    .expect("rules");
    assert!(rules.phobos());
    assert!(rules.phobos_promote_globals.include_spawns);
    let unit = rules.object("UNIT").expect("UNIT");
    assert_eq!(unit.phobos_promote_include_spawns, Some(false));
    assert_eq!(unit.phobos_promote_veteran_animation, ["TV"]);
    assert_eq!(unit.phobos_promote_elite_animation, ["TE"]);
    let plain = rules.object("PLAIN").expect("PLAIN");
    assert_eq!(plain.phobos_promote_include_spawns, None);
    assert!(plain.phobos_promote_veteran_animation.is_empty());
    assert!(plain.phobos_promote_elite_animation.is_empty());

    // Both the global and per-type animation lists enter the rules digest.
    let other = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPromote.IncludeSpawns=yes\n\
         [AudioVisual]\nPromote.VeteranAnimation=GLOBAL_VET\n\
         Promote.EliteAnimation=GLOBAL_ELITE_2\n\
         [VehicleTypes]\n0=UNIT\n1=PLAIN\n\
         [UNIT]\nPromote.IncludeSpawns=no\n\
         Promote.VeteranAnimation=TV\nPromote.EliteAnimation=TE\n\
         [PLAIN]\nStrength=100\n",
    ))
    .expect("rules");
    assert_ne!(
        rules.simulation_config_hash(),
        other.simulation_config_hash()
    );
}
