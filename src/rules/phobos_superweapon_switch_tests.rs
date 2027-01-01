//! Phobos-only switch selection and `[General] AISuperWeaponDelay` parsing.

use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;

const BASE: &str = "[Countries]\n0=Americans\n[InfantryTypes]\n0=E1\n[VehicleTypes]\n\
[AircraftTypes]\n[BuildingTypes]\n[E1]\nStrength=100\nSpeed=4\n\
[SuperWeaponTypes]\n0=GateSpecial\n\
[GateSpecial]\nType=PsychicReveal\nRechargeTime=1\nIsPowered=no\n";

fn parse_rules(extra: &str) -> RuleSet {
    let mut ini = IniFile::from_str(extra);
    ini.merge(&IniFile::from_str(BASE));
    RuleSet::from_ini(&ini).expect("rules parse")
}

#[test]
fn shared_ares_influence_keys_do_not_select_phobos_by_themselves() {
    let rules = parse_rules(
        "[GateSpecial]\nSW.Designators=E1\nSW.AnyDesignator=yes\n\
         SW.Inhibitors=E1\nSW.AnyInhibitor=yes\nSW.AllowPlayer=no\nSW.AllowAI=no\n[E1]\nDesignatorRange=5\nInhibitorRange=6\n",
    );
    assert!(
        !rules.phobos(),
        "SW.Designators/Inhibitors/Allow* are shared Ares keys"
    );
    let metadata = rules
        .phobos_super_weapon_metadata("GateSpecial")
        .expect("metadata");
    assert_eq!(metadata.influence.designators.len(), 1);
    assert_eq!(metadata.influence.inhibitors.len(), 1);
    assert!(!metadata.availability.allow_player());
    assert!(!metadata.availability.allow_ai());
    let e1 = rules.object("E1").expect("E1");
    assert_eq!(e1.designator_range(), Some(5));
    assert_eq!(e1.inhibitor_range(), Some(6));
}

#[test]
fn aisuperweapon_delay_is_read_and_selects_phobos() {
    let rules = parse_rules("[General]\nAISuperWeaponDelay=30\n");
    assert_eq!(rules.general.phobos_ai_super_weapon_delay, Some(30));
    assert!(rules.phobos());
    let none = parse_rules("[GateSpecial]\nSW.TechLevel=1\n");
    assert_eq!(none.general.phobos_ai_super_weapon_delay, None);
    assert!(none.phobos(), "SW.TechLevel is a Phobos-only key");
}

#[test]
fn phobos_convert_defaults_to_owner_and_reads_legacy_alias_and_shots() {
    use crate::rules::superweapon_targeting::HouseMask;
    let rules = parse_rules("[GateSpecial]\nConvert.To=E1\nSW.Shots=2\n");
    assert!(rules.phobos());
    let metadata = rules
        .phobos_super_weapon_metadata("GateSpecial")
        .expect("metadata");
    assert_eq!(metadata.shots, 2);
    assert_eq!(metadata.convert.len(), 1);
    assert_eq!(
        metadata.convert[0].affects_house,
        HouseMask::OWNER,
        "Phobos Convert_Pairs defaults to AffectedHouse::Owner"
    );
    let legacy = parse_rules(
        "[GateSpecial]\nConvert.From=E1\nConvert.To=E1\n\
         Convert.AffectedHouses=ally, enemy\n",
    );
    let legacy_mask = legacy
        .phobos_super_weapon_metadata("GateSpecial")
        .unwrap()
        .convert[0]
        .affects_house;
    assert!(
        legacy_mask.intersects(HouseMask::ALLIES)
            && legacy_mask.intersects(HouseMask::ENEMIES)
            && !legacy_mask.intersects(HouseMask::OWNER),
        "the deprecated AffectedHouses key still parses Phobos aliases"
    );
    let both = parse_rules(
        "[GateSpecial]\nConvert.From=E1\nConvert.To=E1\n\
         Convert.AffectedHouses=allies\nConvert.AffectsHouse=team\n",
    );
    assert_eq!(
        both.phobos_super_weapon_metadata("GateSpecial")
            .unwrap()
            .convert[0]
            .affects_house,
        HouseMask::TEAM,
        "AffectsHouse overrides the deprecated AffectedHouses key"
    );
}
