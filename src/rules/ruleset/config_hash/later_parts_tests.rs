use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::hash::Hash;

use self::keys::ASKED_BEFORE_LATER_PARTS;
use super::{DigestPart, LATER_PARTS, PartHasher};
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;

#[path = "later_parts_keys.rs"]
mod keys;

fn fold_one(_: &RuleSet, hasher: &mut PartHasher<'_>) {
    1_u8.hash(hasher);
}

fn fold_nothing(_: &RuleSet, _: &mut PartHasher<'_>) {}

const OLDER: u32 = 0x8000_0001;
const NEWER: u32 = 0x8000_0002;

fn part(tag: &'static str, under: u32, fold: fn(&RuleSet, &mut PartHasher<'_>)) -> DigestPart {
    DigestPart {
        tag,
        under,
        keys: &[],
        fold,
    }
}

#[test]
fn the_digest_folds_every_later_part_after_the_inline_ones() {
    let rules = RuleSet::from_ini(&IniFile::from_str("[General]\n")).unwrap();
    assert_eq!(
        rules.simulation_config_hash(),
        rules.digest_with(LATER_PARTS)
    );
}

#[test]
fn phobos_superweapons_list_part_is_droppable_for_saves_of_its_layout() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=yes\n[SuperWeaponTypes]\n0=SW1\n[SW1]\nType=MultiMissile\n\
         [BuildingTypes]\n0=TEST\n[TEST]\nStrength=1000\nSuperWeapons=SW1\n",
    ))
    .unwrap();
    let index = LATER_PARTS
        .iter()
        .position(|part| part.tag == "phobos-superweapons-list-v1")
        .expect("later parts");
    let part = &LATER_PARTS[index];
    let through_layout = &LATER_PARTS[..=index];
    let without = rules.digest_with(&LATER_PARTS[..index]);
    assert_ne!(rules.digest_with(through_layout), without);
    assert!(rules.matches_without_newest(through_layout, part.under, without));
}

#[test]
fn phobos_build_limit_group_part_is_droppable_for_saves_of_its_layout() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=yes\n[VehicleTypes]\n0=A\n[A]\nStrength=100\n\
         BuildLimitGroup.Types=A\nBuildLimitGroup.Nums=1\n",
    ))
    .unwrap();
    let index = LATER_PARTS
        .iter()
        .position(|part| part.tag == "phobos-build-limit-group-v1")
        .expect("later parts");
    let part = &LATER_PARTS[index];
    let through_layout = &LATER_PARTS[..=index];
    let without = rules.digest_with(&LATER_PARTS[..index]);
    assert_ne!(rules.digest_with(through_layout), without);
    assert!(rules.matches_without_newest(through_layout, part.under, without));
}

#[test]
fn phobos_building_extensions_fold_first_list_host_and_preserve_invalid_tokens() {
    let base = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=yes\n[BuildingTypes]\n0=HOST\n1=UPGRADE\n\
         [HOST]\nStrength=100\n[UPGRADE]\nStrength=100\nPowersUp.Buildings=HOST\n",
    ))
    .unwrap();
    let empty = base.object("HOST").unwrap();
    assert!(empty.building_upgrade().host().is_none());
    let upgrade = base.object("UPGRADE").unwrap();
    assert_eq!(upgrade.building_upgrade().host(), Some("HOST"));
    let index = LATER_PARTS
        .iter()
        .position(|part| part.tag == "phobos-building-extensions-v1")
        .expect("later parts");
    let without = base.digest_with(&LATER_PARTS[..index]);
    assert_ne!(base.simulation_config_hash(), without);

    let invalid = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=yes\n[BuildingTypes]\n0=HOST\n1=UPGRADE\n\
         [HOST]\nStrength=100\n\
         [UPGRADE]\nStrength=100\nPowersUp.Buildings=NO_SUCH_BUILDING\n",
    ))
    .unwrap();
    let invalid_upgrade = invalid.object("UPGRADE").unwrap().building_upgrade();
    assert_eq!(
        invalid_upgrade.host(),
        Some("NO_SUCH_BUILDING"),
        "Phobos folds the first raw list token without validating it"
    );
    assert_eq!(invalid_upgrade.hosts(), ["NO_SUCH_BUILDING"]);
}

#[test]
fn phobos_building_extensions_part_is_droppable_for_saves_of_its_layout() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=yes\n[BuildingTypes]\n0=A\n[A]\nStrength=100\n\
         EngineerRepairAmount=10\n",
    ))
    .unwrap();
    let index = LATER_PARTS
        .iter()
        .position(|part| part.tag == "phobos-building-extensions-v1")
        .expect("later parts");
    let part = &LATER_PARTS[index];
    let through_layout = &LATER_PARTS[..=index];
    let without = rules.digest_with(&LATER_PARTS[..index]);
    assert_ne!(rules.digest_with(through_layout), without);
    assert!(rules.matches_without_newest(through_layout, part.under, without));
}

#[test]
fn a_part_that_folds_nothing_keeps_the_digest_and_its_tag_goes_in_with_a_value() {
    let rules = RuleSet::from_ini(&IniFile::from_str("[General]\n")).unwrap();
    let none = rules.digest_with(&[]);
    assert_eq!(
        rules.digest_with(&[part("test-nothing-v1", NEWER, fold_nothing)]),
        none
    );
    let one = rules.digest_with(&[part("test-one-v1", NEWER, fold_one)]);
    assert_ne!(one, none);
    assert_ne!(
        rules.digest_with(&[part("test-other-v1", NEWER, fold_one)]),
        one,
        "the tag folds with the value"
    );
}

/// A save may lack only the newest parts, and only those added under its own
/// layout: every part added under an older layout predates every save
/// written in a later one.
#[test]
fn a_save_check_drops_only_the_newest_parts_of_the_save_layout() {
    let rules = RuleSet::from_ini(&IniFile::from_str("[General]\n")).unwrap();
    let parts = [
        part("test-older-v1", OLDER, fold_one),
        part("test-newer-v1", NEWER, fold_one),
        part("test-newest-v1", NEWER, fold_one),
    ];
    let kept = |count: usize| rules.digest_with(&parts[..count]);
    let digests: BTreeSet<u64> = (0..=parts.len()).map(kept).collect();
    assert_eq!(digests.len(), parts.len() + 1);
    assert!(rules.matches_without_newest(&parts, NEWER, kept(2)));
    assert!(rules.matches_without_newest(&parts, NEWER, kept(1)));
    assert!(!rules.matches_without_newest(&parts, NEWER, kept(0)));
    assert!(!rules.matches_without_newest(&parts, NEWER, kept(2) ^ 1));
    assert!(!rules.matches_without_newest(&parts, OLDER, kept(2)));
    assert!(!rules.matches_without_newest(&parts, OLDER, kept(1)));
    // The whole digest is the caller's own comparison.
    assert!(!rules.matches_without_newest(&parts, NEWER, kept(3)));
}

#[test]
fn multiweapon_keeps_default_rules_and_accepts_pre_extension_saves() {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=yes\n[VehicleTypes]\n0=TEST\n[TEST]\nStrength=100\n",
    ))
    .unwrap();
    let index = LATER_PARTS
        .iter()
        .position(|part| part.tag == "phobos-multiweapon-warp-v1")
        .unwrap();
    let through = &LATER_PARTS[..=index];
    let previous = &LATER_PARTS[..index];
    assert!(rules.phobos());
    rules.object_list[0].set_phobos_voice_weapon_states(vec![None; 2], vec![None; 2]);
    assert_eq!(rules.digest_with(through), rules.digest_with(previous));
    rules.object_list[0].warp_in_weapon = Some("W0".to_string());
    let before = rules.digest_with(previous);
    assert_ne!(rules.digest_with(through), before);
    assert!(rules.matches_without_newest(through, 0x8FD1_415D, before));
    assert!(!rules.matches_without_newest(through, 0x9105_1694, before));

    // A save from the merged MultiWeapon part still matches the full digest:
    // later main parts fold nothing on these defaults.
    let end = LATER_PARTS
        .iter()
        .position(|part| part.tag == "phobos-multiweapon-selection-range-v1")
        .unwrap();
    let merged = &LATER_PARTS[..=end];
    let main_only = rules.digest_with(&LATER_PARTS[..index]);
    assert_eq!(rules.digest_with(LATER_PARTS), rules.digest_with(merged));
    assert!(rules.matches_without_newest(merged, 0x8FD1_415D, main_only));
}

#[test]
fn later_part_tags_are_unique_and_versioned() {
    let mut tags = BTreeSet::new();
    for part in LATER_PARTS {
        let version = part.tag.rsplit_once("-v").map(|(_, version)| version);
        assert!(
            version.is_some_and(|version| version.parse::<u32>().is_ok()),
            "{}: a part's tag ends in its version, such as `-v1`",
            part.tag
        );
        assert!(tags.insert(part.tag), "{}: two parts share a tag", part.tag);
    }
}

/// Keys an extension reader asks for that change only what the game shows or
/// plays as sound, so no digest part folds them. Name a new such key here.
const KEYS_OUTSIDE_THE_DIGEST: &[&str] = &[
    // Ares uses these frames and hotspots for the allowed and blocked cursors.
    "Cursor.Frame",
    "Cursor.Count",
    "Cursor.Interval",
    "Cursor.MiniFrame",
    "Cursor.MiniCount",
    "Cursor.HotSpot",
    "NoCursor.Frame",
    "NoCursor.Count",
    "NoCursor.Interval",
    "NoCursor.MiniFrame",
    "NoCursor.MiniCount",
    "NoCursor.HotSpot",
    // Phobos's unit description, which only a tooltip shows.
    "UIDescription",
    // Phobos sidebars draw the weed store as a timer or readiness animation.
    "UseWeeds.StorageTimer",
    "UseWeeds.ReadinessAnimationPercentage",
    // Phobos LaserTrail ART attachments and VoxelAnim trails: visual effects only.
    "LaserTrail.Types",
    "LaserTrail0.Type",
    // Phobos custom TechnoType tint: lighting presentation only.
    "Tint.Color",
    "Tint.Intensity",
    "Tint.VisibleToHouses",
    // Phobos warhead extensions: these keys only pick sounds, animations,
    // money text or other client-side presentation.
    "ChangeOwner.MindControlAnim",
    "LaunchSW.DisplayMoney",
    "LaunchSW.DisplayMoney.Houses",
    "LaunchSW.DisplayMoney.Offset",
    "MindControl.Permanent.ReplaceSilent",
    "NotHuman.DeathSequence",
    "PenetratesTransport.CleanSound",
    "RemoveMindControl.Silent",
    "TransactMoney.Display",
    "TransactMoney.Display.AtFirer",
    "TransactMoney.Display.Houses",
    "TransactMoney.Display.Offset",
];

#[test]
fn ares_superweapon_cursor_layouts_do_not_change_processed_simulation_rules() {
    use crate::rules::native_processing::RulesLayerStack;

    let load = |layout: &str| {
        let ini = IniFile::from_str(&format!(
            "[SuperWeaponTypes]\n0=Scan\n[Scan]\nType=SpyPlane\nAction=Custom\n{layout}"
        ));
        RuleSet::from_rules_layers(&RulesLayerStack::new(ini).with_ares_mix(true)).unwrap()
    };
    let stock = load("");
    let mut custom = load(
        "Cursor.Frame=77\nCursor.Count=6\nCursor.Interval=3\n\
         Cursor.MiniFrame=171\nCursor.MiniCount=4\nCursor.HotSpot=Right,Top\n\
         NoCursor.Frame=88\nNoCursor.Count=2\nNoCursor.Interval=7\n\
         NoCursor.MiniFrame=-1\nNoCursor.MiniCount=-1\nNoCursor.HotSpot=Left,Bottom\n",
    );
    let pair = custom.ares_super_weapon_cursors("Scan").unwrap();
    let cursors = custom.ares_mouse_cursors();
    assert_eq!(cursors.get(pair.cursor).unwrap().frame, 77);
    assert_eq!(cursors.get(pair.no_cursor).unwrap().frame, 88);

    // The source fingerprint still covers the complete INI. Isolate the processed rules.
    assert_ne!(stock.source_ini_hash(), custom.source_ini_hash());
    custom.source_ini_hash = stock.source_ini_hash;
    assert_eq!(
        stock.simulation_config_hash(),
        custom.simulation_config_hash()
    );
}

/// One type of each family and the global sections the readers read, each
/// with a placeholder entry (a section without entries is dropped), so each
/// reader that does not wait on another key's value runs once.
const PROBE_RULES: &str = "\
[General]\nProbe=1\n[CombatDamage]\nProbe=1\n[AudioVisual]\nProbe=1\n[AI]\nProbe=1\n\
[JumpjetControls]\nProbe=1\n[Sidebar]\nProbe=1\n[GlobalControls]\nProbe=1\n\
[Colors]\nProbe=1\n[SpecialWeapons]\nProbe=1\n[Radiation]\nProbe=1\n[CrateRules]\nProbe=1\n\
[ColorAdd]\nProbe=1\n[MultiplayerDialogSettings]\nProbe=1\n[WallModel]\nProbe=1\n\
[ElevationModel]\nProbe=1\n[UISettings]\nProbe=1\n[Powerups]\nProbe=1\n\
[SpecialFlags]\nProbe=1\n[MouseCursors]\nProbe=1\n[GenericPrerequisites]\nProbe=1\n\
[Countries]\n0=ProbeCountry\n\
[InfantryTypes]\n0=ProbeInfantry\n[VehicleTypes]\n0=ProbeVehicle\n\
[AircraftTypes]\n0=ProbeAircraft\n[BuildingTypes]\n0=ProbeBuilding\n\
[Warheads]\n0=ProbeWarhead\n[SuperWeaponTypes]\n0=ProbeSuperWeapon\n\
[Animations]\n0=ProbeAnim\n[VoxelAnims]\n0=ProbeVoxelAnim\n[Particles]\n0=ProbeParticle\n\
[ParticleSystems]\n0=ProbeParticleSystem\n[OverlayTypes]\n0=ProbeOverlay\n\
[SmudgeTypes]\n0=ProbeSmudge\n[TerrainTypes]\n0=ProbeTerrain\n[Tiberiums]\n0=ProbeTiberium\n\
[AttachEffectTypes]\n0=ProbeAttachEffect\n[ShieldTypes]\n0=ProbeShield\n\
[DigitalDisplayTypes]\n0=ProbeDigitalDisplay\n[InsigniaTypes]\n0=ProbeInsignia\n\
[RadiationTypes]\n0=ProbeRadiation\n\
[ProbeCountry]\nProbe=1\n[ProbeInfantry]\nPrimary=ProbeWeapon\n\
[ProbeVehicle]\nPrimary=ProbeWeapon\n[ProbeAircraft]\nPrimary=ProbeWeapon\n\
[ProbeBuilding]\nPrimary=ProbeWeapon\n\
[ProbeWeapon]\nProjectile=ProbeProjectile\nWarhead=ProbeWarhead\n\
[ProbeProjectile]\nProbe=1\n[ProbeWarhead]\nProbe=1\n[ProbeSuperWeapon]\nProbe=1\n\
[ProbeAnim]\nProbe=1\n[ProbeVoxelAnim]\nProbe=1\n[ProbeParticle]\nProbe=1\n\
[ProbeParticleSystem]\nProbe=1\n\
[ProbeOverlay]\nProbe=1\n[ProbeSmudge]\nProbe=1\n[ProbeTerrain]\nProbe=1\n\
[ProbeTiberium]\nProbe=1\n[ProbeAttachEffect]\nProbe=1\n[ProbeShield]\nProbe=1\n\
[ProbeDigitalDisplay]\nProbe=1\n[ProbeInsignia]\nProbe=1\n[ProbeRadiation]\nProbe=1\n";

/// The ART sections of the probe's types.
const PROBE_ART: &str = "\
[ProbeInfantry]\nProbe=1\n[ProbeVehicle]\nProbe=1\n[ProbeAircraft]\nProbe=1\n\
[ProbeBuilding]\nProbe=1\n[ProbeAnim]\nProbe=1\n[ProbeVoxelAnim]\nProbe=1\n\
[ProbeTerrain]\nProbe=1\n[ProbeOverlay]\nProbe=1\n[ProbeSmudge]\nProbe=1\n";

/// FNV-1a over each key and a line feed, in order: a digest a script can
/// recompute.
fn key_digest<'a>(keys: impl IntoIterator<Item = &'a str>) -> u64 {
    keys.into_iter()
        .flat_map(|key| key.bytes().chain([b'\n']))
        .fold(0xcbf2_9ce4_8422_2325, |digest, byte| {
            (digest ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        })
}

/// A key an extension reader reads must reach the digest, or a build that
/// reads it and one that does not could play the same rules apart. The keys
/// the extension readers ask for while reading [`PROBE_RULES`] with every
/// extension on, less those a later digest part or [`KEYS_OUTSIDE_THE_DIGEST`]
/// names, are in each reader and section the keys of
/// [`ASKED_BEFORE_LATER_PARTS`]: a new key read there fails until an entry
/// names it.
///
/// It does not see a key whose reader runs only for a value of another key,
/// for a type family or section the probe lacks, or outside an extension's
/// reader scope; nor whether a part's fold really folds the keys it names.
#[test]
fn every_new_extension_key_is_named_by_a_digest_part() {
    use crate::rules::art_data::ArtRegistry;
    use crate::rules::native_processing::RulesLayerStack;
    use crate::util::extension_setting::ExtensionSetting::On;

    let art = IniFile::from_str(PROBE_ART);
    let (_, asked) = crate::rules::ares_switch::record_asked(|| {
        let processed = RulesLayerStack::new(IniFile::from_str(PROBE_RULES))
            .with_ares_mix(true)
            .with_phobos_setting(On)
            .with_kratos_setting(On)
            .with_npatch_setting(On)
            .process_with_fixed_art(&art)
            .unwrap();
        let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
        rules.install_art_data(ArtRegistry::from_ini(&art));
    });
    assert!(
        asked
            .iter()
            .any(|(reader, _, key)| *reader == "phobos" && key == "AffectsNeutral"),
        "the probe ran the Phobos warhead reader"
    );
    let named: BTreeSet<&str> = LATER_PARTS
        .iter()
        .flat_map(|part| part.keys.iter().copied())
        .chain(KEYS_OUTSIDE_THE_DIGEST.iter().copied())
        .collect();
    let mut sections: BTreeMap<(&str, &str), Vec<&str>> = BTreeMap::new();
    for (reader, section, key) in &asked {
        if !named.contains(key.as_str()) {
            sections
                .entry((*reader, section.as_str()))
                .or_default()
                .push(key.as_str());
        }
    }
    let pinned: BTreeMap<(&str, &str), (usize, u64)> = ASKED_BEFORE_LATER_PARTS
        .iter()
        .map(|&(reader, section, count, digest)| ((reader, section), (count, digest)))
        .collect();
    let mut changed = String::new();
    let mut table = String::new();
    for (&(reader, section), keys) in &sections {
        let now = (keys.len(), key_digest(keys.iter().copied()));
        writeln!(
            table,
            "    (\"{reader}\", \"{section}\", {}, {:#018X}),",
            now.0, now.1
        )
        .unwrap();
        if pinned.get(&(reader, section)) != Some(&now) {
            let before = pinned.get(&(reader, section)).map_or(0, |pin| pin.0);
            writeln!(
                changed,
                "{reader} [{section}]: {} keys, {before} before; it asks for {}",
                now.0,
                keys.join(", ")
            )
            .unwrap();
        }
    }
    for &(reader, section) in pinned.keys() {
        if !sections.contains_key(&(reader, section)) {
            writeln!(changed, "{reader} [{section}]: no keys now").unwrap();
        }
    }
    assert!(
        changed.is_empty(),
        "an extension reader asks for keys no digest part names. If a new key changes \
         what a match plays, append a DigestPart that folds it to LATER_PARTS in \
         src/rules/ruleset/config_hash/later_parts.rs and name the key in its `keys`; \
         if it only changes what the game shows or sounds like, name it in \
         KEYS_OUTSIDE_THE_DIGEST in later_parts_tests.rs. If the probe or a reader \
         changed what it asks for, replace ASKED_BEFORE_LATER_PARTS with the table \
         below.\n{changed}\n{table}"
    );
}
