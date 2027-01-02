//! Phobos `TiberiumEaterTypeClass` rules reads: the nullable `TransDelay`
//! create/destroy state machine (`Ext/TechnoType/Body.cpp:1379-1392`) and
//! every field `TiberiumEaterTypeClass::LoadFromINI` reads.
use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
use crate::rules::phobos_shields::AffectedHouse;
use crate::rules::ruleset::RuleSet;

fn rules(infantry_keys: &str) -> RuleSet {
    let ini = IniFile::from_str(&format!(
        "[InfantryTypes]\n0=EATER\n[VehicleTypes]\n0=VEH\n[BuildingTypes]\n0=BLD\n\
         [EATER]\nStrength=100\n{infantry_keys}\
         [VEH]\nStrength=100\n[BLD]\nStrength=500\n"
    ));
    RuleSet::from_ini(&ini).expect("rules should parse")
}

fn layered_rules(rulesmd: &str, scenario: &str) -> RuleSet {
    let mut layers = RulesLayerStack::new(IniFile::from_str(rulesmd));
    layers.push(RulesLayerKind::Scenario, IniFile::from_str(scenario));
    let processed = layers.process_with_fixed_art(&IniFile::empty()).unwrap();
    RuleSet::from_processed_rules(&processed).unwrap()
}

#[test]
fn tiberium_eater_reads_every_field_and_defaults() {
    let rules = rules(
        "TiberiumEater.TransDelay=5\n\
         TiberiumEater.CashMultiplier=1.5\n\
         TiberiumEater.AmountPerCell=3\n\
         TiberiumEater.Cell0=2,3\n\
         TiberiumEater.Cell1=-1,4\n\
         TiberiumEater.Display=no\n\
         TiberiumEater.Display.Houses=owner,enemies\n\
         TiberiumEater.Display.Offset=10,-20\n\
         TiberiumEater.Anims=EAT,SHAKE\n\
         TiberiumEater.Anims.Tiberium1=OREO\n\
         TiberiumEater.AnimMove=no\n\
         TiberiumEater.UnderEMP=yes\n",
    );
    assert!(rules.phobos());
    let eater = rules
        .object("EATER")
        .unwrap()
        .phobos_tiberium_eater
        .as_ref()
        .expect("TransDelay=5 creates the type");
    assert_eq!(eater.trans_delay, 5);
    assert!((eater.cash_multiplier - 1.5).abs() < f32::EPSILON);
    assert_eq!(eater.amount_per_cell, 3);
    assert_eq!(eater.cells, vec![[2 * 256, 3 * 256], [-256, 4 * 256]]);
    assert!(!eater.display);
    assert_eq!(
        eater.display_to_house.bits(),
        AffectedHouse::OWNER.bits() | AffectedHouse::ENEMIES.bits()
    );
    assert_eq!(eater.display_offset, [10, -20]);
    assert_eq!(eater.anims, vec!["EAT", "SHAKE"]);
    assert_eq!(eater.anims_tiberiums[0], None);
    assert_eq!(eater.anims_tiberiums[1], Some(vec!["OREO".to_owned()]));
    assert_eq!(eater.anims_tiberiums[2], None);
    assert!(!eater.anim_move);
    assert!(eater.under_emp);
    assert_eq!(
        rules.object("VEH").unwrap().phobos_tiberium_eater,
        None,
        "a type without TransDelay has no optional object"
    );
    assert_eq!(
        rules.object("BLD").unwrap().phobos_tiberium_eater,
        None,
        "TechnoTypeExt reads the key for every family, but only the section's own type"
    );
}

#[test]
fn trans_delay_creates_and_destroys_the_optional_type() {
    // Only the configured type has a type object; the creation happens from
    // an explicit non-negative TransDelay.
    let created = rules("TiberiumEater.TransDelay=0\n");
    assert!(created.phobos());
    let eater = created
        .object("EATER")
        .unwrap()
        .phobos_tiberium_eater
        .clone()
        .expect("TransDelay=0 creates the type");
    assert_eq!(eater.trans_delay, 0);
    assert_eq!(eater.cash_multiplier, 1.0);
    assert_eq!(eater.cells, vec![[0, 0]]);

    // Absent, <default> and <none> on a fresh type create nothing and do not
    // read the other keys (so a lone Display key is not a Phobos input).
    for raw in [
        "",
        "TiberiumEater.TransDelay=<default>\n",
        "TiberiumEater.TransDelay=<none>\n",
    ] {
        let rules = rules(&format!("{raw}TiberiumEater.Display=no\n"));
        assert_eq!(rules.object("EATER").unwrap().phobos_tiberium_eater, None);
        if raw.is_empty() {
            assert!(!rules.phobos(), "no TiberiumEater key was read");
        }
    }
    // An explicit negative value reads the Phobos key but still creates no
    // object.
    let negative = rules("TiberiumEater.TransDelay=-1\n");
    assert!(negative.phobos());
    assert_eq!(
        negative.object("EATER").unwrap().phobos_tiberium_eater,
        None
    );

    // A later layer's negative value destroys the object; a later positive
    // value recreates it with constructor defaults and applies that layer's
    // remaining keys.
    let base = "[InfantryTypes]\n0=EATER\n[EATER]\nStrength=100\n\
                TiberiumEater.TransDelay=5\nTiberiumEater.CashMultiplier=2\n\
                TiberiumEater.Display=no\n";
    let destroyed = layered_rules(base, "[EATER]\nTiberiumEater.TransDelay=-1\n");
    assert_eq!(
        destroyed.object("EATER").unwrap().phobos_tiberium_eater,
        None
    );

    let recreated = {
        let mut layers = RulesLayerStack::new(IniFile::from_str(
            "[InfantryTypes]\n0=EATER\n[EATER]\nStrength=100\n\
             TiberiumEater.TransDelay=5\nTiberiumEater.CashMultiplier=2\n\
             TiberiumEater.Display=no\n",
        ));
        layers.push(
            RulesLayerKind::Scenario,
            IniFile::from_str("[EATER]\nTiberiumEater.TransDelay=-1\n"),
        );
        layers.push(
            RulesLayerKind::Scenario,
            IniFile::from_str("[EATER]\nTiberiumEater.TransDelay=4\n"),
        );
        RuleSet::from_processed_rules(&layers.process_with_fixed_art(&IniFile::empty()).unwrap())
            .unwrap()
    };
    let eater = recreated
        .object("EATER")
        .unwrap()
        .phobos_tiberium_eater
        .as_ref()
        .expect("type object");
    assert_eq!(eater.trans_delay, 4);
    assert_eq!(
        eater.cash_multiplier, 1.0,
        "recreation starts from defaults"
    );
    assert!(eater.display, "the destroyed object's Display is gone");
}

#[test]
fn later_layers_update_or_keep_fields_without_changing_creation() {
    let base = "[InfantryTypes]\n0=EATER\n[EATER]\nStrength=100\n\
                TiberiumEater.TransDelay=5\nTiberiumEater.CashMultiplier=2\n\
                TiberiumEater.AmountPerCell=4\nTiberiumEater.Display=no\n";
    let updated = layered_rules(base, "[EATER]\nTiberiumEater.Display=yes\n");
    let eater = updated
        .object("EATER")
        .unwrap()
        .phobos_tiberium_eater
        .as_ref()
        .expect("type object");
    assert_eq!(eater.trans_delay, 5);
    assert_eq!(eater.cash_multiplier, 2.0);
    assert_eq!(eater.amount_per_cell, 4);
    assert!(
        eater.display,
        "an absent TransDelay keeps the object and updates fields"
    );

    // <default>/<none> on TransDelay keeps the object (only isset && <0
    // destroys it) and keeps TransDelay through the failed Valueable read.
    for sentinel in ["<default>", "<none>"] {
        let kept = layered_rules(
            base,
            &format!(
                "[EATER]\nTiberiumEater.TransDelay={sentinel}\nTiberiumEater.CashMultiplier=3\n"
            ),
        );
        let eater = kept
            .object("EATER")
            .unwrap()
            .phobos_tiberium_eater
            .as_ref()
            .expect("type object");
        assert_eq!(eater.trans_delay, 5);
        assert_eq!(eater.cash_multiplier, 3.0);
    }
}

#[test]
fn cells_grow_keep_unset_entries_and_stop_at_the_first_missing_key() {
    let rules = rules(
        "TiberiumEater.TransDelay=1\n\
         TiberiumEater.Cell0=2,3\n\
         TiberiumEater.Cell1=4,5\n",
    );
    let eater = rules
        .object("EATER")
        .unwrap()
        .phobos_tiberium_eater
        .as_ref()
        .expect("type object");
    assert_eq!(eater.cells, vec![[512, 768], [1024, 1280]]);

    // An unset existing entry keeps its old value; a present entry past the
    // vector end appends.
    let kept = layered_rules(
        "[InfantryTypes]\n0=EATER\n[EATER]\nStrength=100\nTiberiumEater.TransDelay=1\n\
         TiberiumEater.Cell0=2,3\n",
        "[EATER]\nTiberiumEater.Cell0=<default>\nTiberiumEater.Cell1=4,5\n\
         TiberiumEater.Cell2=6,7\n",
    );
    let eater = kept
        .object("EATER")
        .unwrap()
        .phobos_tiberium_eater
        .as_ref()
        .expect("type object");
    assert_eq!(eater.cells, vec![[512, 768], [1024, 1280], [1536, 1792]]);

    // A failed cell read does not stop the loop before the vector's end; an
    // absent key at or past the end stops it.
    let stopped = layered_rules(
        "[InfantryTypes]\n0=EATER\n[EATER]\nStrength=100\nTiberiumEater.TransDelay=1\n\
         TiberiumEater.Cell0=2,3\n",
        "[EATER]\nTiberiumEater.Cell0=bad\n",
    );
    let eater = stopped
        .object("EATER")
        .unwrap()
        .phobos_tiberium_eater
        .as_ref()
        .expect("type object");
    assert_eq!(eater.cells, vec![[512, 768]]);
}

#[test]
fn anim_lists_replace_and_nullable_vectors_keep_or_override() {
    let base = "[InfantryTypes]\n0=EATER\n[EATER]\nStrength=100\n\
                TiberiumEater.TransDelay=1\n\
                TiberiumEater.Anims=FIRST,SECOND\n\
                TiberiumEater.Anims.Tiberium0=TWOCELLS\n";
    let layered = layered_rules(
        base,
        "[EATER]\n\
         TiberiumEater.Anims=none\n\
         TiberiumEater.Anims.Tiberium0=<default>\n\
         TiberiumEater.Anims.Tiberium1=none\n\
         TiberiumEater.Anims.Tiberium2=CELLA,CELLB\n",
    );
    let eater = layered
        .object("EATER")
        .unwrap()
        .phobos_tiberium_eater
        .as_ref()
        .expect("type object");
    assert!(
        eater.anims.is_empty(),
        "Anims=none replaces the global list"
    );
    assert_eq!(
        eater.anims_tiberiums[0], None,
        "<default> clears the nullable list back to the global fallback"
    );
    assert_eq!(
        eater.anims_tiberiums[1],
        Some(Vec::new()),
        "none is a present empty override, not <default>"
    );
    assert_eq!(
        eater.anims_tiberiums[2],
        Some(vec!["CELLA".to_owned(), "CELLB".to_owned()])
    );

    // A layer omitting the nullable key keeps it; a layer omitting Anims
    // keeps the earlier list.
    let kept = layered_rules(
        &format!("{base}TiberiumEater.Anims.Tiberium2=CELLA\n"),
        "[EATER]\nTiberiumEater.UnderEMP=yes\n",
    );
    let eater = kept
        .object("EATER")
        .unwrap()
        .phobos_tiberium_eater
        .as_ref()
        .expect("type object");
    assert_eq!(eater.anims, vec!["FIRST", "SECOND"]);
    assert_eq!(eater.anims_tiberiums[2], Some(vec!["CELLA".to_owned()]));
    assert!(eater.under_emp);
}

#[test]
fn tiberium_eater_enters_the_digest_and_the_master_switch_clears_it() {
    let plain = rules("");
    assert!(!plain.phobos());
    assert_eq!(plain.object("EATER").unwrap().phobos_tiberium_eater, None);

    let eater = rules("TiberiumEater.TransDelay=1\n");
    assert!(eater.phobos());
    let other = rules("TiberiumEater.TransDelay=1\nTiberiumEater.AmountPerCell=2\n");
    assert_ne!(
        eater.simulation_config_hash(),
        other.simulation_config_hash(),
        "a different eating rate enters the rules digest"
    );
    assert_ne!(
        eater.simulation_config_hash(),
        plain.simulation_config_hash()
    );

    let off = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=no\n[InfantryTypes]\n0=EATER\n[EATER]\nStrength=100\n\
         TiberiumEater.TransDelay=1\n",
    ))
    .unwrap();
    assert!(!off.phobos());
    assert_eq!(
        off.object("EATER").unwrap().phobos_tiberium_eater,
        None,
        "the Phobos master switch off clears the optional type object"
    );
}
