//! The extension switches' three layers (issue #5361): the launch setting, the
//! game's data master switch and the automatic key detection, for Ares, Kratos
//! and Phobos, decided through the production Rules path.

use crate::rules::ares_switch::{self, AresInputs};
use crate::rules::ini_parser::IniFile;
use crate::rules::kratos_switch::KratosInputs;
use crate::rules::mission_data::MissionType;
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

/// The Ares-compatible `Insignia`/`InsigniaFrame` keys do not claim Phobos;
/// the shorthand and type registry added by Phobos do.
#[test]
fn custom_insignia_keys_leave_phobos_to_its_own_inputs() {
    let direct = rules_with(
        "[BuildingTypes]\n0=POWR\n[POWR]\nStrength=750\nInsignia=direct\nInsigniaFrame=1\n",
    );
    assert!(
        !direct.phobos(),
        "Ares reads the same direct insignia keys, so they turn neither on"
    );

    let shorthand = rules_with(
        "[BuildingTypes]\n0=POWR\n[POWR]\nStrength=750\nInsignia=direct\nInsigniaFrames=1,2,3\n",
    );
    assert!(shorthand.phobos(), "InsigniaFrames is Phobos' own key");

    let registry = rules_with(
        "[InsigniaTypes]\n0=TYPE\n[TYPE]\nInsignia=typed\n\
         [BuildingTypes]\n0=POWR\n[POWR]\nStrength=750\nInsigniaType=TYPE\n",
    );
    assert!(registry.phobos(), "InsigniaType is Phobos' own key");
}

/// `[General] EnemyInsignia` and `[AudioVisual] DrawInsignia.*` both belong
/// to the drawing block; only the latter is Phobos' own key.
#[test]
fn the_enemy_insignia_switch_is_shared_but_draw_insignia_is_phobos() {
    let shared = rules_with("[General]\nEnemyInsignia=no\n");
    assert!(
        !shared.phobos(),
        "Ares owns EnemyInsignia, so it does not turn Phobos on"
    );

    let draw = rules_with("[AudioVisual]\nDrawInsignia.OnlyOnSelected=yes\n");
    assert!(draw.phobos(), "DrawInsignia.OnlyOnSelected turns Phobos on");
}

/// `[AudioVisual] MissingCameo=` is a Phobos key: it selects Phobos and keeps
/// its name with the processed rules, while `none` returns the stock
/// `XXICON.SHP` fallback and an empty read keeps the constructor value.
#[test]
fn missing_cameo_is_a_phobos_key_with_the_stock_default() {
    let types = "[BuildingTypes]\n0=TEST\n[TEST]\nStrength=1000\n";
    let stock = rules_with(&format!("[AudioVisual]\n{types}"));
    assert_eq!(stock.missing_cameo(), "XXICON.SHP");
    assert!(!stock.phobos());

    let configured = rules_with(&format!("[AudioVisual]\nMissingCameo=MISSING.SHP\n{types}"));
    assert!(configured.phobos(), "MissingCameo is Phobos' own key");
    assert_eq!(configured.missing_cameo(), "MISSING.SHP");

    let cleared = rules_with(&format!("[AudioVisual]\nMissingCameo=none\n{types}"));
    assert!(cleared.phobos());
    assert_eq!(cleared.missing_cameo(), "");

    let empty = rules_with(&format!("[AudioVisual]\nMissingCameo=\n{types}"));
    assert_eq!(empty.missing_cameo(), "XXICON.SHP");
}

/// A TechnoType's `TeamMember.ConsideredAs=` is Phobos' own key: it selects
/// the extension by itself and keeps the list in the processed rules.
#[test]
fn team_member_considered_as_is_a_phobos_key() {
    let ini = "[InfantryTypes]\n0=E1\n1=E3\n\
               [E1]\nStrength=100\n\
               [E3]\nStrength=100\nTeamMember.ConsideredAs=E1\n";
    let rules = rules_with(ini);
    assert!(rules.phobos(), "TeamMember.ConsideredAs turns Phobos on");
    assert_eq!(
        rules.object("E3").unwrap().team_member_considered_as,
        ["E1"]
    );
}

/// Phobos `TintTypeClass` holds a TechnoType's own tint. Each key selects
/// Phobos by itself; absent or rejected values keep the `Valueable` defaults
/// (black, 0.0, `AffectedHouse::All`) and a black colour with zero intensity
/// leaves the tint disabled.
#[test]
fn techno_tint_keys_select_phobos_and_keep_valuable_defaults() {
    use crate::rules::object_type::PhobosTechnoTint;
    use crate::rules::phobos_shields::AffectedHouse;

    for key in [
        "Tint.Color=255,128,64",
        "Tint.Intensity=0.5",
        "Tint.VisibleToHouses=owner",
    ] {
        let ini = format!("[InfantryTypes]\n0=E1\n[E1]\nStrength=100\n{key}\n");
        let rules = rules_with(&ini);
        assert!(rules.phobos(), "{key} turns Phobos on by itself");
    }

    let retail = rules_with("[InfantryTypes]\n0=E1\n[E1]\nStrength=100\n");
    assert!(!retail.phobos(), "absent Tint keys leave Phobos off");
    assert!(!retail.object("E1").unwrap().phobos_tint.enabled());

    let rules = rules_with(
        "[InfantryTypes]\n0=E1\n1=E3\n\
         [E1]\nStrength=100\nTint.Color=255,128,64\nTint.Intensity=0.5\n\
         Tint.VisibleToHouses=owner,team\n\
         [E3]\nStrength=100\nTint.Color=300,0,0\nTint.Intensity=abc\n\
         Tint.VisibleToHouses=bogus\n",
    );
    assert!(rules.phobos());
    let tint = rules.object("E1").unwrap().phobos_tint;
    assert_eq!(tint.color, [255, 128, 64]);
    assert_eq!(tint.intensity, 0.5);
    assert!(tint.enabled());
    assert!(tint.visible_to_houses.contains(AffectedHouse::OWNER));
    assert!(tint.visible_to_houses.contains(AffectedHouse::ALLIES));
    assert!(!tint.visible_to_houses.contains(AffectedHouse::ENEMIES));
    assert!(!tint.visible_to_houses.contains(AffectedHouse::NEUTRAL));

    let rejected = rules.object("E3").unwrap().phobos_tint;
    assert_eq!(rejected, PhobosTechnoTint::default());
    assert!(!rejected.enabled());
    assert_eq!(rejected.visible_to_houses, AffectedHouse::ALL);
}

/// Phobos keeps `TintTypeClass` on the live TechnoType and reads it on every
/// reached Rules pass; valid values replace their field while absent, empty or
/// invalid later text keeps the earlier layer's value.
#[test]
fn techno_tint_accumulates_each_reached_layer_and_keeps_earlier_values_after_invalid_ones() {
    use crate::rules::native_processing::RulesLayerKind;
    use crate::rules::phobos_shields::AffectedHouse;

    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[InfantryTypes]\n0=E1\n[E1]\nStrength=100\n\
         Tint.Color=255,0,0\nTint.Intensity=0.5\nTint.VisibleToHouses=owner\n",
    ));
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str(
            "[E1]\nTint.Color=bad\nTint.Intensity=0.75\nTint.VisibleToHouses=bogus\n",
        ),
    );
    let processed = layers.process().unwrap();
    let rules = RuleSet::from_processed_rules(&processed).unwrap();
    assert!(rules.phobos());
    let tint = rules.object("E1").unwrap().phobos_tint;
    assert_eq!(
        tint.color,
        [255, 0, 0],
        "an invalid later colour keeps the earlier layer's colour"
    );
    assert_eq!(
        tint.intensity, 0.75,
        "a valid later intensity replaces only that field"
    );
    assert!(
        tint.visible_to_houses.contains(AffectedHouse::OWNER),
        "an invalid later visibility keeps the earlier mask"
    );
    assert!(!tint.visible_to_houses.contains(AffectedHouse::ALLIES));
    assert!(!tint.visible_to_houses.contains(AffectedHouse::ENEMIES));
    assert!(!tint.visible_to_houses.contains(AffectedHouse::NEUTRAL));

    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[VehicleTypes]\n0=TANK\n[TANK]\nStrength=100\n\
         Tint.Color=1,2,3\nTint.Intensity=0.25\nTint.VisibleToHouses=allies\n",
    ));
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[TANK]\nTint.Color=0,255,255\nTint.Intensity=\n"),
    );
    let processed = layers.process().unwrap();
    let rules = RuleSet::from_processed_rules(&processed).unwrap();
    let tint = rules.object("TANK").unwrap().phobos_tint;
    assert_eq!(tint.color, [0, 255, 255]);
    assert_eq!(tint.intensity, 0.25);
    assert_eq!(tint.visible_to_houses, AffectedHouse::ALLIES);
}

/// Phobos `Parser<BYTE,3>` splits comma tokens and parses each channel as
/// `Parser<BYTE>`: `FFh` is hex, `$255` is decimal, and spaces around commas
/// are trimmed. A bare `FF` is not a decimal channel.
#[test]
fn techno_tint_color_uses_the_phobos_byte_parser() {
    let rules = rules_with(
        "[InfantryTypes]\n0=E1\n1=E2\n2=E3\n3=E4\n\
         [E1]\nStrength=100\nTint.Color=FFh,80h,40h\n\
         [E2]\nStrength=100\nTint.Color=$255,$128,$64\n\
         [E3]\nStrength=100\nTint.Color=255 , 128 , 64\n\
         [E4]\nStrength=100\nTint.Color=FF,80,40\n",
    );
    assert!(rules.phobos());
    for id in ["E1", "E2", "E3"] {
        assert_eq!(
            rules.object(id).unwrap().phobos_tint.color,
            [255, 128, 64],
            "{id} uses the Phobos BYTE parser"
        );
    }
    assert_eq!(rules.object("E4").unwrap().phobos_tint.color, [0, 0, 0]);
}

/// The three global-default keys are Phobos' own: a mod that sets only one of
/// them plays Phobos and its defaults. The per-type keys they back up belong
/// to gamemd/Ares and turn neither extension on.
#[test]
fn the_global_default_keys_select_phobos() {
    for ini in [
        "[AudioVisual]\nLeptonMindControlOffset=90\n",
        "[AudioVisual]\nMindControlRingOffset=150\n",
        "[CombatDamage]\nWarhead.PreventScatter=yes\n",
    ] {
        let rules = rules_with(ini);
        assert!(rules.phobos(), "{ini} is a Phobos key");
    }
    let per_type = rules_with(
        "[VehicleTypes]\n0=TANK\n[TANK]\nStrength=100\n\
         LeptonMindControlOffset=90\nMindControlRingOffset=150\n",
    );
    assert!(
        !per_type.phobos(),
        "the per-type keys are Ares'/gamemd's, not Phobos'"
    );
}

/// `[CombatDamage] AdjacentWallDamage=` replaces the native `push 200` at
/// `0x00480EA8`, so it plays only with Phobos on; stock keeps 200.
#[test]
fn adjacent_wall_damage_follows_the_phobos_switch() {
    let on = rules_with_phobos(
        "[CombatDamage]\nAdjacentWallDamage=500\n",
        PhobosSetting::On,
    );
    assert_eq!(on.adjacent_wall_damage(), 500);
    let defaulted = rules_with_phobos("", PhobosSetting::On);
    assert_eq!(defaulted.adjacent_wall_damage(), 200);
    let off = rules_with_phobos(
        "[CombatDamage]\nAdjacentWallDamage=500\n",
        PhobosSetting::Off,
    );
    assert!(!off.phobos());
    assert_eq!(off.adjacent_wall_damage(), 200);
}

/// The launch setting is the outer answer: an Off setting keeps Phobos off
/// even when the mod sets `MissingCameo`, so the renderer draws the stock
/// placeholder rather than the configured file.
#[test]
fn the_phobos_setting_keeps_missing_cameo_from_playing_when_off() {
    let rules = rules_with_phobos(
        "[AudioVisual]\nMissingCameo=MISSING.SHP\n\
         [BuildingTypes]\n0=TEST\n[TEST]\nStrength=1000\n",
        PhobosSetting::Off,
    );
    assert!(!rules.phobos());
    assert_eq!(rules.missing_cameo(), "MISSING.SHP");
}

/// The three `OreGathering.*` lists are UnitTypeExt keys: a VehicleType key
/// alone selects Phobos, the rules projection retains the lists, and the
/// gather-overlay asset preload follows the runtime switch rather than a build
/// feature.
#[test]
fn ore_gathering_keys_are_a_runtime_phobos_feature() {
    let ini = "[Animations]\n0=GATHER\n\
               [VehicleTypes]\n0=HARV\n\
               [HARV]\nStrength=300\nHarvester=yes\n\
               OreGathering.Anims=GATHER\n\
               OreGathering.Tiberiums=0,1\n\
               OreGathering.FramesPerDir=12\n";
    let rules = rules_with(ini);
    assert!(
        rules.phobos(),
        "OreGathering keys turn Phobos on without [General] Phobos="
    );
    let harv = rules.object("HARV").expect("HARV is a VehicleType");
    assert_eq!(harv.ore_gathering().anims, ["GATHER"]);
    assert_eq!(harv.ore_gathering().tiberiums, [0, 1]);
    assert_eq!(harv.ore_gathering().frames_per_dir, [12]);
    assert_eq!(rules.harvest_overlay_anim_types(), ["GATHER"]);

    let off = rules_with(&format!("[General]\nPhobos=no\n{ini}"));
    assert!(!off.phobos(), "[General] Phobos=no keeps the extension off");
    assert!(
        off.harvest_overlay_anim_types().is_empty(),
        "the custom gather overlay is not preloaded when Phobos is off"
    );
}

/// `[General] ParadropMission`/`AIParadropMission` and their TechnoType
/// nullable overrides belong to the runtime paradrop-mission feature: either
/// global key alone selects Phobos, an unset type key inherits the global,
/// and `none` clears it again.
#[test]
fn paradrop_mission_keys_are_a_runtime_phobos_feature() {
    let defaults = rules_with("[General]\nPhobos=yes\n");
    assert!(defaults.phobos());
    assert_eq!(defaults.general.paradrop_mission, MissionType::Guard);
    assert_eq!(defaults.general.ai_paradrop_mission, MissionType::Hunt);

    let ini = "[VehicleTypes]\n0=MTNK\n\
               [MTNK]\nStrength=300\n\
               ParadropMission=Sleep\n\
               AIParadropMission=Move\n";
    let rules = rules_with(&format!(
        "[General]\nParadropMission=Area Guard\nAIParadropMission=Hunt\n{ini}"
    ));
    assert!(
        rules.phobos(),
        "the global or type paradrop mission keys turn Phobos on"
    );
    assert_eq!(rules.general.paradrop_mission, MissionType::AreaGuard);
    assert_eq!(rules.general.ai_paradrop_mission, MissionType::Hunt);
    let tank = rules.object("MTNK").expect("MTNK is a VehicleType");
    assert_eq!(tank.paradrop_mission(), Some(MissionType::Sleep));
    assert_eq!(tank.ai_paradrop_mission(), Some(MissionType::Move));

    let cleared = rules_with(
        "[General]\nParadropMission=Area Guard\nAIParadropMission=Hunt\n\
         [VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\n\
         ParadropMission=<default>\nAIParadropMission=none\n",
    );
    let tank = cleared.object("MTNK").expect("MTNK is a VehicleType");
    assert_eq!(tank.paradrop_mission(), None);
    assert_eq!(tank.ai_paradrop_mission(), None);

    let unknown = rules_with(
        "[General]\nParadropMission=NotAMission\nAIParadropMission=NotAMission\n\
         [VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\nAIParadropMission=NotAMission\n",
    );
    assert_eq!(unknown.general.paradrop_mission, MissionType::Guard);
    assert_eq!(unknown.general.ai_paradrop_mission, MissionType::Hunt);
    assert_eq!(
        unknown
            .object("MTNK")
            .expect("MTNK is a VehicleType")
            .ai_paradrop_mission(),
        None
    );
}

/// `[General] ParadropDelay`/`ParadropEndDelay` and their AircraftType
/// nullable overrides belong to the runtime delay feature: the two globals
/// start at the Overfly visit's five frames, either one selects Phobos, and a
/// type value overrides or clears.
#[test]
fn paradrop_delay_keys_are_a_runtime_phobos_feature() {
    let defaults = rules_with("[General]\nPhobos=yes\n");
    assert_eq!(
        (
            defaults.general.paradrop_delay,
            defaults.general.paradrop_end_delay
        ),
        (5, 5)
    );

    let rules = rules_with(
        "[General]\nParadropDelay=9\nParadropEndDelay=-1\n\
         [AircraftTypes]\n0=PDPLANE\n\
         [PDPLANE]\nStrength=400\nParadropDelay=7\nParadropEndDelay=13\n",
    );
    assert!(
        rules.phobos(),
        "the global or type delay keys turn Phobos on"
    );
    assert_eq!(rules.general.paradrop_delay, 9);
    assert_eq!(rules.general.paradrop_end_delay, -1);
    let plane = rules.object("PDPLANE").expect("PDPLANE is an AircraftType");
    assert_eq!(plane.paradrop_delay(), Some(7));
    assert_eq!(plane.paradrop_end_delay(), Some(13));

    let cleared = rules_with(
        "[General]\nParadropDelay=9\n\
         [AircraftTypes]\n0=PDPLANE\n\
         [PDPLANE]\nStrength=400\nParadropDelay=<default>\nParadropEndDelay=none\n",
    );
    let plane = cleared
        .object("PDPLANE")
        .expect("PDPLANE is an AircraftType");
    assert_eq!(plane.paradrop_delay(), None);
    assert_eq!(plane.paradrop_end_delay(), None);

    let unreadable = rules_with(
        "[General]\nParadropEndDelay=spam\n\
         [AircraftTypes]\n0=PDPLANE\n[PDPLANE]\nStrength=400\nParadropDelay=spam\n",
    );
    assert_eq!(
        unreadable.general.paradrop_end_delay, 5,
        "an absent value keeps five frames"
    );
    assert_eq!(
        unreadable
            .object("PDPLANE")
            .expect("PDPLANE is an AircraftType")
            .paradrop_delay(),
        None
    );

    // Phobos keeps both keys in AircraftTypeExt: an Infantry section carries
    // neither, and such a key is not even a Phobos input.
    let infantry = rules_with(
        "[InfantryTypes]\n0=E1\n[E1]\nStrength=125\nParadropDelay=7\nParadropEndDelay=-1\n",
    );
    assert!(
        !infantry.phobos(),
        "a non-aircraft key does not turn Phobos on"
    );
    let soldier = infantry.object("E1").expect("E1 is an InfantryType");
    assert_eq!(soldier.paradrop_delay(), None);
    assert_eq!(soldier.paradrop_end_delay(), None);

    // The launch's Off setting keeps the stock five frames over any authored
    // value, even though the processed general keeps the parsed 9.
    let off = rules_with_phobos("[General]\nParadropDelay=9\n", PhobosSetting::Off);
    assert_eq!(off.paradrop_delay_for(None), 5);
}

/// The launch setting is the outer answer for the paradrop mission too: an
/// Off setting keeps the stock Infantry/Unit branches even when the mod sets
/// both global keys.
#[test]
fn the_phobos_setting_keeps_paradrop_missions_from_playing_when_off() {
    let rules = rules_with_phobos(
        "[General]\nParadropMission=Sleep\nAIParadropMission=Move\n\
         [InfantryTypes]\n0=E1\n[E1]\nStrength=100\n",
        PhobosSetting::Off,
    );
    assert!(!rules.phobos());
    assert_eq!(rules.general.paradrop_mission, MissionType::Sleep);
    assert_eq!(rules.general.ai_paradrop_mission, MissionType::Move);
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

/// The airstrike flare's Phobos keys turn Phobos on in the rules projection,
/// while `[AudioVisual] LaserTargetColor` is a stock key and turns nothing on.
/// The data master switch still keeps them off.
#[test]
fn the_airstrike_flare_keys_are_phobos_inputs() {
    let rules = rules_with(
        "[AudioVisual]\nAirstrikeLineColor=0,64,0\nAirstrikeLineZAdjust=-5\n\
         [InfantryTypes]\n0=FLARE\n\
         [FLARE]\nLaserTargetColor=4\nAirstrikeLineColor=0,0,255\n",
    );
    assert!(rules.phobos(), "an airstrike flare key turns Phobos on");
    assert_eq!(rules.general.airstrike_line_color, [0, 64, 0]);
    assert_eq!(rules.general.airstrike_line_z_adjust, -5);
    assert_eq!(rules.object("FLARE").unwrap().laser_target_color(), Some(4));
    assert_eq!(
        rules.object("FLARE").unwrap().airstrike_line_color(),
        Some([0, 0, 255])
    );

    let stock = rules_with("[AudioVisual]\nLaserTargetColor=4\n");
    assert!(!stock.phobos(), "the stock global key is not a Phobos key");

    let z_adjust = rules_with("[AudioVisual]\nAirstrikeLineZAdjust=-5\n");
    assert!(z_adjust.phobos(), "the depth key turns Phobos on");
    assert_eq!(z_adjust.general.airstrike_line_z_adjust, -5);

    let off = rules_with_phobos(
        "[General]\nPhobos=no\n[AudioVisual]\nAirstrikeLineColor=0,64,0\n",
        PhobosSetting::Auto,
    );
    assert!(!off.phobos(), "[General] Phobos=no keeps the chain off");
    assert_eq!(off.general.airstrike_line_color, [0, 64, 0]);
}

/// `AllowAirstrike` and `AirstrikeTargets` are Phobos keys: either turns
/// Phobos on, and `[General] Phobos=no` keeps both dormant while the parsed
/// values stay available.
#[test]
fn the_airstrike_target_keys_are_phobos_inputs() {
    let allow_only = rules_with("[VehicleTypes]\n0=TGT\n[TGT]\nAllowAirstrike=no\n");
    assert!(allow_only.phobos(), "AllowAirstrike turns Phobos on");

    let targets_only =
        rules_with("[Warheads]\n0=AWH\n[AWH]\nAirstrike=yes\nAirstrikeTargets=units\n");
    assert!(targets_only.phobos(), "AirstrikeTargets turns Phobos on");

    let source = "[VehicleTypes]\n0=TGT\n\
                  [TGT]\nAllowAirstrike=no\n\
                  [Warheads]\n0=AWH\n\
                  [AWH]\nAirstrike=yes\nAirstrikeTargets=units\n";
    let rules = rules_with(source);
    assert_eq!(rules.object("TGT").unwrap().allow_airstrike, Some(false));
    assert_eq!(
        rules.warhead("AWH").unwrap().airstrike_targets,
        crate::rules::airstrike_targets::AirstrikeTargets::UNIT
    );

    let off = rules_with_phobos(
        &format!("[General]\nPhobos=no\n{source}"),
        PhobosSetting::Auto,
    );
    assert!(!off.phobos(), "[General] Phobos=no keeps the chain off");
    assert_eq!(off.object("TGT").unwrap().allow_airstrike, Some(false));
    assert_eq!(
        off.warhead("AWH").unwrap().airstrike_targets,
        crate::rules::airstrike_targets::AirstrikeTargets::UNIT
    );
}

#[test]
fn the_superweapon_sidebar_keys_are_phobos_inputs() {
    let global = rules_with("[GlobalControls]\nSuperWeaponSidebarKeysEnabled=yes\n");
    assert!(global.phobos(), "the keys switch turns Phobos on");
    assert!(global.sw_sidebar.keys_enabled);

    let audio = rules_with("[AudioVisual]\nSuperWeaponSidebar.AllowByDefault=yes\n");
    assert!(audio.phobos(), "AllowByDefault turns Phobos on");
    assert!(audio.sw_sidebar.allow_by_default);

    let type_key = rules_with(
        "[SuperWeaponTypes]\n0=SUPER\n[SUPER]\nType=MultiMissile\n\
         SuperWeaponSidebar.Allow=yes\n",
    );
    assert!(type_key.phobos(), "a per-type Allow turns Phobos on");
    assert_eq!(
        type_key.super_weapon("SUPER").unwrap().sw_sidebar_allow,
        Some(true)
    );

    let off = rules_with_phobos(
        "[General]\nPhobos=no\n[GlobalControls]\nSuperWeaponSidebarKeysEnabled=yes\n",
        PhobosSetting::Auto,
    );
    assert!(!off.phobos(), "[General] Phobos=no keeps it dormant");
    assert!(off.sw_sidebar.keys_enabled, "the parsed value remains");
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
        ares.ares_kept_off(),
        "Off keeps Ares from the game Auto would play with [General] Ares=yes"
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

/// A save from before the master switches has no marker in its
/// `phobos_inputs`; the new `[General] Ares/Kratos/Phobos` keys must not turn
/// an extension on behind its back. Its own keys still decide.
#[test]
fn an_old_save_keeps_its_old_master_switch_answer() {
    let mut processed = RulesLayerStack::new(IniFile::from_str(
        "[General]\nAres=yes\nKratos=yes\nPhobos=yes\n",
    ))
    .process()
    .unwrap();
    processed
        .phobos_inputs_mut_for_test()
        .clear_saved_with_switches_for_test();
    assert!(!processed.phobos_inputs().saved_with_switches());

    let rules = RuleSet::from_processed_rules(&processed).unwrap();
    assert!(!rules.ares(), "the old save did not save Ares on");
    assert!(!rules.kratos(), "the old save did not save Kratos on");
    assert!(!rules.phobos(), "the old save did not save Phobos on");

    let fresh = RulesLayerStack::new(IniFile::from_str(
        "[General]\nAres=yes\nKratos=yes\nPhobos=yes\n",
    ))
    .process()
    .unwrap();
    let fresh = RuleSet::from_processed_rules(&fresh).unwrap();
    assert!(fresh.ares());
    assert!(fresh.kratos());
    assert!(fresh.phobos());
}

/// The image swap is read per pass, before the projection that decides
/// `RuleSet::phobos`. An Off setting or `[General] Phobos=no` must therefore
/// keep the key from changing the image at all; On must still apply it.
#[test]
fn the_phobos_switch_keeps_art_image_swap_from_leaking_through() {
    fn rules(source: &str, setting: PhobosSetting) -> RuleSet {
        let art = IniFile::from_str("[SAPCX]\nImage=SAPC\nVoxel=yes\n");
        let processed = RulesLayerStack::new(IniFile::from_str(source))
            .with_phobos_setting(setting)
            .process_with_fixed_art(&art)
            .unwrap();
        RuleSet::from_processed_rules(&processed).unwrap()
    }

    let source = |master: &str| {
        format!(
            "[General]\n{master}ArtImageSwap=yes\n\
             [VehicleTypes]\n0=SAPCX\n\
             [SAPCX]\nName=Subterranean APC\nStrength=500\nSpeed=6\n\
             Image=SAPCX\nVoxel=yes\n"
        )
    };
    for (source, setting) in [
        (source("Phobos=no\n"), PhobosSetting::Auto),
        (source(""), PhobosSetting::Off),
    ] {
        let rules = rules(&source, setting);
        assert!(!rules.phobos());
        assert_eq!(
            rules.object("SAPCX").unwrap().voxel_image_load(),
            Some("SAPCX"),
            "the key must not rename the loaded voxel"
        );
        assert_eq!(
            crate::rules::voxel_frame_catalog::voxel_image_id("SAPCX", Some(&rules)),
            "SAPCX"
        );
    }

    let on = rules(&source(""), PhobosSetting::On);
    assert!(on.phobos());
    assert_eq!(
        on.object("SAPCX").unwrap().voxel_image_load(),
        Some("SAPC"),
        "On still plays the image swap"
    );
}

/// Phobos `AnimTypeExt::LoadFromINI` reads `CustomPalette=` unconditionally
/// (`Ext/AnimType/Body.cpp:81`), but the key is a shared Ares name: reading the
/// raw name must neither enable Phobos under Auto nor expose the Ares switch
/// field when Ares is off.
#[test]
fn the_phobos_switch_keeps_tiled_custom_palette_from_leaking_through() {
    fn rules(setting: PhobosSetting) -> RuleSet {
        let art = IniFile::from_str("[TILED]\nTiled=yes\nCustomPalette=axes~~~.pal\n");
        let processed = RulesLayerStack::new(IniFile::from_str("[General]\n"))
            .with_phobos_setting(setting)
            .process_with_fixed_art(&art)
            .unwrap();
        let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
        rules
    }

    for (setting, enabled) in [
        (PhobosSetting::Auto, false),
        (PhobosSetting::Off, false),
        (PhobosSetting::On, true),
    ] {
        let rules = rules(setting);
        assert_eq!(rules.phobos(), enabled);
        assert!(!rules.ares(), "CustomPalette must not turn Ares on");
        let config = rules
            .art()
            .anim_runtime_config("TILED")
            .expect("TILED anim");
        assert_eq!(config.phobos_custom_palette(), Some("axes~~~.pal"));
        assert_eq!(
            config.custom_palette(),
            None,
            "the raw Phobos read must not populate the Ares-only palette field"
        );
    }
}

/// `DamagedSpeed` is read during the rules pass, before the projection that
/// decides `RuleSet::phobos`. An Off setting or `[General] Phobos=no` must keep
/// its per-type and global values out of the movement chain.
#[test]
fn the_phobos_switch_keeps_damaged_speed_from_leaking_through() {
    fn rules(source: &str, setting: PhobosSetting) -> RuleSet {
        let processed = RulesLayerStack::new(IniFile::from_str(source))
            .with_phobos_setting(setting)
            .process_with_fixed_art(&IniFile::from_str(""))
            .unwrap();
        RuleSet::from_processed_rules(&processed).unwrap()
    }

    let source = |master: &str| {
        format!(
            "[General]\n{master}DamagedSpeed=0.4\n\
             [VehicleTypes]\n0=MTNK\n\
             [MTNK]\nName=Medium Tank\nStrength=100\nSpeed=6\nDamagedSpeed=0.3\n"
        )
    };
    for (source, setting) in [
        (source("Phobos=no\n"), PhobosSetting::Auto),
        (source(""), PhobosSetting::Off),
    ] {
        let rules = rules(&source, setting);
        assert!(!rules.phobos());
        assert_eq!(
            rules.damaged_speed_for(rules.object("MTNK").unwrap()),
            crate::rules::phobos_damaged_speed::DEFAULT_DAMAGED_SPEED,
            "a key without the switch must not change the damaged multiplier"
        );
    }

    let on = rules(&source(""), PhobosSetting::On);
    assert!(on.phobos());
    assert_eq!(
        on.damaged_speed_for(on.object("MTNK").unwrap()).bits(),
        f64::from(0.3_f32).to_bits(),
        "On still applies the type's value"
    );
}

/// A semantic `Locomotor=` alias is a Phobos input value: it turns the
/// extension on under Auto, and the type keeps the kind it names. A braced
/// CLSID is stock, so it turns nothing on and keeps its alias flag false.
#[test]
fn a_semantic_locomotor_alias_turns_phobos_on() {
    let drive = rules_with("[VehicleTypes]\n0=TANK\n[TANK]\nLocomotor=Drive\n");
    assert!(drive.phobos(), "the alias turns Phobos on");
    let tank = drive.object("TANK").unwrap();
    assert_eq!(
        tank.locomotor,
        crate::rules::locomotor_type::LocomotorKind::Drive
    );
    assert!(tank.locomotor_alias);

    let braced = rules_with(
        "[VehicleTypes]\n0=TANK\n[TANK]\n\
         Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n",
    );
    assert!(!braced.phobos(), "a braced CLSID is not a Phobos input");
    let tank = braced.object("TANK").unwrap();
    assert_eq!(
        tank.locomotor,
        crate::rules::locomotor_type::LocomotorKind::Drive
    );
    assert!(!tank.locomotor_alias);
}

/// `[General] Phobos=no` and the launch setting Off both keep alias-selected
/// kinds dormant. The parser still accepts the alias, but the rules owner
/// restores the constructor's Teleport seed and clears the marker.
#[test]
fn the_master_switch_keeps_a_locomotor_alias_off() {
    let source = "[VehicleTypes]\n0=TANK\n[TANK]\nLocomotor=Drive\n";
    for rules in [
        rules_with_phobos(
            "[General]\nPhobos=no\n[VehicleTypes]\n0=TANK\n[TANK]\nLocomotor=Drive\n",
            PhobosSetting::Auto,
        ),
        rules_with_phobos(source, PhobosSetting::Off),
    ] {
        assert!(!rules.phobos());
        let tank = rules.object("TANK").unwrap();
        assert_eq!(
            tank.locomotor,
            crate::rules::locomotor_type::DEFAULT_INSTALLED_KIND
        );
        assert!(!tank.locomotor_alias);
    }
}

/// The shared resolver covers a WarheadType's `Locomotor=` too, including its
/// Phobos input marker and the same Off reset.
#[test]
fn a_semantic_warhead_locomotor_alias_turns_phobos_on() {
    let source = "[Warheads]\n0=WH\n[WH]\nIsLocomotor=yes\nLocomotor=Ship\n";
    let rules = rules_with(source);
    assert!(rules.phobos(), "a warhead alias turns Phobos on");
    let wh = rules.warhead("WH").unwrap();
    assert_eq!(
        wh.locomotor,
        crate::rules::locomotor_type::LocomotorKind::Ship
    );
    assert!(wh.locomotor_alias);

    let off = rules_with_phobos(
        "[General]\nPhobos=no\n[Warheads]\n0=WH\n[WH]\nIsLocomotor=yes\nLocomotor=Ship\n",
        PhobosSetting::Auto,
    );
    assert!(!off.phobos());
    let wh = off.warhead("WH").unwrap();
    assert_eq!(
        wh.locomotor,
        crate::rules::locomotor_type::DEFAULT_INSTALLED_KIND
    );
    assert!(!wh.locomotor_alias);
}

/// Every harvester key the Phobos harvester block adds is Phobos' own input,
/// and its value reaches the type or the rules.
#[test]
fn the_harvester_keys_select_phobos_and_read_their_values() {
    for key in [
        "Harvester.CanGuardArea=yes",
        "Harvester.CanGuardArea.RequireTarget=yes",
        "HarvesterScanAfterUnload=yes",
        "HarvesterLoadRate=5",
        "HarvesterDumpRate=0.01",
        "HarvesterDumpAmount=3",
    ] {
        let rules = rules_with(&format!(
            "[VehicleTypes]\n0=HARV\n[HARV]\nStrength=300\nHarvester=yes\n{key}\n"
        ));
        assert!(rules.phobos(), "{key} is Phobos' own harvester key");
    }

    let rules = rules_with(
        "[General]\nHarvesterScanAfterUnload=yes\nHarvesterDumpAmount=2.5\n\
         [VehicleTypes]\n0=HARV\n[HARV]\nStrength=300\nHarvester=yes\n\
         Harvester.CanGuardArea=yes\nHarvester.CanGuardArea.RequireTarget=yes\n\
         HarvesterScanAfterUnload=yes\nHarvesterLoadRate=5\n\
         HarvesterDumpRate=0.01\nHarvesterDumpAmount=3\n",
    );
    let harv = rules.object("HARV").expect("HARV is listed");
    assert!(harv.harvester_can_guard_area);
    assert!(harv.harvester_can_guard_area_require_target);
    assert_eq!(harv.harvester_scan_after_unload, Some(true));
    assert_eq!(harv.harvester_load_rate, Some(5));
    assert_eq!(harv.harvester_dump_frames, Some(9));
    assert_eq!(harv.harvester_dump_amount, Some(3.0));
    assert_eq!(rules.general.phobos_harvester_dump_amount, 2.5);
    assert!(rules.general.phobos_harvester_scan_after_unload);

    // Stock data reads none of it: the type inherits the global harvester
    // values and keeps the two globals off.
    let stock = rules_with("[VehicleTypes]\n0=HARV\n[HARV]\nStrength=300\nHarvester=yes\n");
    let harv = stock.object("HARV").expect("HARV is listed");
    assert!(!stock.phobos());
    assert!(!harv.harvester_can_guard_area);
    assert!(!harv.harvester_can_guard_area_require_target);
    assert_eq!(harv.harvester_scan_after_unload, None);
    assert_eq!(harv.harvester_load_rate, None);
    assert_eq!(harv.harvester_dump_frames, None);
    assert_eq!(harv.harvester_dump_amount, None);
    assert_eq!(stock.general.phobos_harvester_dump_amount, 0.0);
    assert!(!stock.general.phobos_harvester_scan_after_unload);
}

/// The eight engine bugfixes that Phobos also applies activate whenever Phobos
/// plays, even when Fix Original Gameplay Bugs is off, and stay off when
/// Phobos is disabled and Fix Original Gameplay Bugs is off.
#[test]
fn phobos_enables_its_original_bug_fixes() {
    let all_eight = |rules: &RuleSet| {
        [
            rules.retaliation_keeps_equal_threat_target(),
            rules.rounds_deploy_health(),
            rules.lands_off_map_fly_wreck(),
            rules.refuses_lift_from_bunker(),
            rules.detaches_destroyed_wall_targets(),
            rules.stop_keeps_aircraft_pad(),
            rules.chrono_walk_skips_dead_owner_mark(),
            rules.counts_cell_infantry_for_owner_reset(),
        ]
    };

    let stock = rules_with("");
    assert!(!stock.phobos());
    assert!(!stock.fixes_original_bugs());
    assert_eq!(all_eight(&stock), [false; 8]);

    let by_data = rules_with("[General]\nPhobos=yes\n");
    assert!(by_data.phobos());
    assert!(!by_data.fixes_original_bugs());
    assert_eq!(all_eight(&by_data), [true; 8]);

    let by_launch_on = rules_with_phobos("", PhobosSetting::On);
    assert!(by_launch_on.phobos());
    assert!(!by_launch_on.fixes_original_bugs());
    assert_eq!(all_eight(&by_launch_on), [true; 8]);

    let by_launch_off = rules_with_phobos("[General]\nPhobos=yes\n", PhobosSetting::Off);
    assert!(!by_launch_off.phobos());
    assert!(!by_launch_off.fixes_original_bugs());
    assert_eq!(all_eight(&by_launch_off), [false; 8]);

    let by_fix_switch = rules_with_phobos("[General]\nFixOriginalBugs=yes\n", PhobosSetting::Off);
    assert!(!by_fix_switch.phobos());
    assert!(by_fix_switch.fixes_original_bugs());
    assert_eq!(all_eight(&by_fix_switch), [true; 8]);
}

/// `ROF.RandomDelay`, `DiskLaser.Radius`, `Bolt.Disable1..3`/`Bolt.Arcs` and
/// `AmbientDamage.Warhead`/`AmbientDamage.IgnoreTarget` are Phobos' own keys:
/// any one selects the extension, the constructor defaults stay stock, and
/// the accessors hand back stock values whenever the switch is off.
#[test]
fn phobos_weapon_combat_keys_are_runtime_phobos_features() {
    use crate::rules::ini_parser::ini_value::PartialIntPair;

    let defaults = rules_with(
        "[VehicleTypes]\n0=TANK\n[TANK]\nStrength=100\nPrimary=GUN\n\
         [Warheads]\n0=WH\n[WH]\n[GUN]\nDamage=10\nWarhead=WH\n",
    );
    assert!(!defaults.phobos());
    let gun = defaults.weapon("GUN").unwrap();
    assert_eq!(
        defaults.general.rof_random_delay,
        PartialIntPair {
            low: 0,
            high: 2,
            values: 2,
        }
    );
    assert_eq!(gun.rof_random_delay, None);
    assert_eq!(gun.disk_laser_radius(true), 240.0);
    assert_eq!(gun.phobos_bolt_disable, [false; 3]);
    assert_eq!(gun.phobos_bolt_arcs, 8);
    assert_eq!(gun.ambient_damage_warhead(&defaults), Some("WH"));
    assert!(!defaults.phobos_globals.ambient_damage_ignore_target);
    assert!(!gun.ambient_damage_ignore_target(true, false));

    let ini = "[CombatDamage]\nROF.RandomDelay=5\n\
               [General]\nAmbientDamage.IgnoreTarget=yes\n\
               [VehicleTypes]\n0=TANK\n[TANK]\nStrength=100\nPrimary=GUN\nSecondary=PLAIN\n\
               [Warheads]\n0=WH\n1=WH2\n[WH]\n[WH2]\n\
               [GUN]\nDamage=10\nWarhead=WH\nROF.RandomDelay=1,4\n\
               DiskLaser.Radius=320\nBolt.Disable1=yes\nBolt.Disable3=yes\nBolt.Arcs=12\n\
               AmbientDamage.Warhead=WH2\nAmbientDamage.IgnoreTarget=no\n\
               [PLAIN]\nDamage=1\nWarhead=WH\n";
    let rules = rules_with(ini);
    assert!(rules.phobos(), "the weapon combat keys select Phobos");
    assert_eq!(
        rules.general.rof_random_delay,
        PartialIntPair {
            low: 5,
            high: 2,
            values: 1,
        },
        "a single global value keeps the constructor's high field and reads as single"
    );
    assert!(rules.general.rof_random_delay.is_single());
    assert!(rules.phobos_globals.ambient_damage_ignore_target);
    let gun = rules.weapon("GUN").unwrap();
    assert_eq!(
        gun.rof_random_delay,
        Some(PartialIntPair {
            low: 1,
            high: 4,
            values: 2,
        })
    );
    assert_eq!(gun.disk_laser_radius(true), 320.0);
    assert_eq!(gun.disk_laser_radius(false), 240.0);
    assert_eq!(gun.phobos_bolt_disable, [true, false, true]);
    assert_eq!(gun.phobos_bolt_arcs, 12);
    assert_eq!(gun.ambient_damage_warhead(&rules), Some("WH2"));
    assert!(
        !gun.ambient_damage_ignore_target(true, true),
        "a weapon's own no overrides the global yes"
    );
    let plain = rules.weapon("PLAIN").unwrap();
    assert_eq!(
        plain.ambient_damage_warhead(&rules),
        Some("WH"),
        "an unset AmbientDamage.Warhead inherits Warhead"
    );
    assert!(
        plain.ambient_damage_ignore_target(true, true),
        "an unset AmbientDamage.IgnoreTarget inherits [General]"
    );

    let cleared = rules_with(
        "[VehicleTypes]\n0=TANK\n[TANK]\nStrength=100\nPrimary=GUN\n\
         [Warheads]\n0=WH\n[WH]\n\
         [GUN]\nDamage=10\nWarhead=WH\nROF.RandomDelay=none\n\
         AmbientDamage.Warhead=none\nAmbientDamage.IgnoreTarget=yes\n",
    );
    let gun = cleared.weapon("GUN").unwrap();
    assert_eq!(gun.rof_random_delay, None, "none clears the weapon range");
    assert_eq!(
        gun.ambient_damage_warhead(&cleared),
        Some("WH"),
        "none clears the ambient warhead back to Warhead"
    );
    assert_eq!(gun.phobos_ambient_damage_ignore_target, Some(true));

    let unknown = rules_with(
        "[VehicleTypes]\n0=TANK\n[TANK]\nStrength=100\nPrimary=GUN\n\
         [GUN]\nDamage=10\nWarhead=WH\nAmbientDamage.Warhead=Missing\n",
    );
    assert_eq!(
        unknown
            .weapon("GUN")
            .unwrap()
            .ambient_damage_warhead(&unknown),
        Some("WH"),
        "Find leaves an unknown name unset, so the weapon keeps Warhead="
    );

    let off = rules_with(
        "[General]\nPhobos=no\n\
         [CombatDamage]\nROF.RandomDelay=5\n\
         [VehicleTypes]\n0=TANK\n[TANK]\nStrength=100\nPrimary=GUN\n\
         [Warheads]\n0=WH\n[WH]\n\
         [GUN]\nDamage=10\nWarhead=WH\nROF.RandomDelay=1,4\n\
         DiskLaser.Radius=320\nBolt.Disable1=yes\nBolt.Arcs=12\n\
         AmbientDamage.Warhead=WH\nAmbientDamage.IgnoreTarget=yes\n",
    );
    assert!(!off.phobos(), "[General] Phobos=no keeps the keys dormant");
    let gun = off.weapon("GUN").unwrap();
    assert_eq!(gun.disk_laser_radius(off.phobos()), 240.0);
    assert_eq!(gun.ambient_damage_warhead(&off), Some("WH"));
    assert!(!gun.ambient_damage_ignore_target(off.phobos(), true));
}

/// Vanilla mods sometimes write `ForbidParallelAIQueues.*=no` defensively to
/// suppress Phobos queue changes without opting into Phobos. Only enabling a
/// forbid switch (`=yes`) should activate Phobos auto-detection.
#[test]
fn forbid_parallel_ai_queues_only_selects_phobos_when_enabled() {
    use crate::rules::object_type::ObjectCategory;

    let vanilla_defensive = rules_with(
        "[GlobalControls]\n\
         AllowParallelAIQueues=yes\n\
         ForbidParallelAIQueues.Infantry=no\n\
         ForbidParallelAIQueues.Vehicle=no\n\
         ForbidParallelAIQueues.Navy=no\n\
         ForbidParallelAIQueues.Aircraft=no\n\
         ForbidParallelAIQueues.Building=no\n\
         [VehicleTypes]\n0=TANK\n\
         [TANK]\nStrength=300\nForbidParallelAIQueues=no\n",
    );
    assert!(
        !vanilla_defensive.phobos(),
        "default-off ForbidParallelAIQueues keys must not turn Phobos on"
    );
    assert!(!vanilla_defensive.parallel_ai_queues_act());
    assert!(
        !vanilla_defensive
            .object("TANK")
            .unwrap()
            .forbid_parallel_ai_queues
    );

    for (key, category, naval) in [
        (
            "ForbidParallelAIQueues.Infantry",
            ObjectCategory::Infantry,
            false,
        ),
        (
            "ForbidParallelAIQueues.Vehicle",
            ObjectCategory::Vehicle,
            false,
        ),
        ("ForbidParallelAIQueues.Navy", ObjectCategory::Vehicle, true),
        (
            "ForbidParallelAIQueues.Aircraft",
            ObjectCategory::Aircraft,
            false,
        ),
        (
            "ForbidParallelAIQueues.Building",
            ObjectCategory::Building,
            false,
        ),
    ] {
        let enabled = rules_with(&format!("[GlobalControls]\n{key}=yes\n"));
        assert!(enabled.phobos(), "{key}=yes must turn Phobos on");
        assert!(enabled.parallel_ai_queues_act());
        assert!(
            enabled
                .parallel_ai_queues()
                .forbids_category(category, naval)
        );
    }

    let per_type = rules_with(
        "[VehicleTypes]\n0=TANK\n\
         [TANK]\nStrength=300\nForbidParallelAIQueues=yes\n",
    );
    assert!(
        per_type.phobos(),
        "per-type ForbidParallelAIQueues=yes must turn Phobos on"
    );
    assert!(per_type.object("TANK").unwrap().forbid_parallel_ai_queues);

    // A later scenario layer clearing a base layer's =yes back to =no keeps
    // Phobos off under Auto.
    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[GlobalControls]\nForbidParallelAIQueues.Infantry=yes\n",
    ));
    layers.push(
        crate::rules::native_processing::RulesLayerKind::Scenario,
        IniFile::from_str("[GlobalControls]\nForbidParallelAIQueues.Infantry=no\n"),
    );
    let overridden = RuleSet::from_processed_rules(&layers.process().unwrap()).unwrap();
    assert!(
        !overridden.phobos(),
        "a scenario clearing ForbidParallelAIQueues back to no must not turn Phobos on"
    );

    let master_off = rules_with(
        "[General]\nPhobos=no\n\
         [GlobalControls]\nForbidParallelAIQueues.Infantry=yes\n",
    );
    assert!(!master_off.phobos());
    assert!(!master_off.parallel_ai_queues_act());

    // Non-vehicle categories and per-type layer override (`=yes` -> `=no`).
    for (list, id) in [
        ("InfantryTypes", "INF1"),
        ("AircraftTypes", "AIR1"),
        ("BuildingTypes", "BLD1"),
    ] {
        let off_type = rules_with(&format!(
            "[{list}]\n0={id}\n[{id}]\nStrength=100\nForbidParallelAIQueues=no\n"
        ));
        assert!(
            !off_type.phobos(),
            "{list} ForbidParallelAIQueues=no stays off"
        );
        assert!(!off_type.object(id).unwrap().forbid_parallel_ai_queues);

        let on_type = rules_with(&format!(
            "[{list}]\n0={id}\n[{id}]\nStrength=100\nForbidParallelAIQueues=yes\n"
        ));
        assert!(
            on_type.phobos(),
            "{list} ForbidParallelAIQueues=yes turns Phobos on"
        );
        assert!(on_type.object(id).unwrap().forbid_parallel_ai_queues);
    }

    let mut per_type_layers = RulesLayerStack::new(IniFile::from_str(
        "[VehicleTypes]\n0=TANK\n[TANK]\nStrength=300\nForbidParallelAIQueues=yes\n",
    ));
    per_type_layers.push(
        crate::rules::native_processing::RulesLayerKind::Scenario,
        IniFile::from_str("[TANK]\nForbidParallelAIQueues=no\n"),
    );
    let per_type_cleared =
        RuleSet::from_processed_rules(&per_type_layers.process().unwrap()).unwrap();
    assert!(!per_type_cleared.phobos());
    assert!(
        !per_type_cleared
            .object("TANK")
            .unwrap()
            .forbid_parallel_ai_queues
    );

    // AllowParallelAIQueues=no combined with ForbidParallelAIQueues.*=no/yes,
    // and PhobosSetting::On paired with =no.
    let gate_off_no = rules_with(
        "[GlobalControls]\nAllowParallelAIQueues=no\nForbidParallelAIQueues.Infantry=no\n",
    );
    assert!(!gate_off_no.phobos());
    assert!(!gate_off_no.parallel_ai_queues().allows_parallel());

    let gate_off_yes = rules_with(
        "[GlobalControls]\nAllowParallelAIQueues=no\nForbidParallelAIQueues.Infantry=yes\n",
    );
    assert!(gate_off_yes.phobos());
    assert!(!gate_off_yes.parallel_ai_queues_act());

    let forced_on = rules_with_phobos(
        "[GlobalControls]\nForbidParallelAIQueues.Infantry=no\n",
        PhobosSetting::On,
    );
    assert!(forced_on.phobos());
    assert!(
        !forced_on
            .parallel_ai_queues()
            .forbids_category(ObjectCategory::Infantry, false)
    );

    // An unrecognized boolean token on its own falls back to false (does not
    // trigger Phobos). In a two-layer override (`=yes` then `=invalid`),
    // `read_bool` retains the prior `true` value and keeps Phobos active.
    let invalid_token = rules_with("[GlobalControls]\nForbidParallelAIQueues.Infantry=invalid\n");
    assert!(!invalid_token.phobos());
    assert!(
        !invalid_token
            .parallel_ai_queues()
            .forbids_category(ObjectCategory::Infantry, false)
    );
    let mut invalid_over_yes = RulesLayerStack::new(IniFile::from_str(
        "[GlobalControls]\nForbidParallelAIQueues.Infantry=yes\n",
    ));
    invalid_over_yes.push(
        crate::rules::native_processing::RulesLayerKind::Scenario,
        IniFile::from_str("[GlobalControls]\nForbidParallelAIQueues.Infantry=invalid\n"),
    );
    let retained_yes = RuleSet::from_processed_rules(&invalid_over_yes.process().unwrap()).unwrap();
    assert!(retained_yes.phobos());
    assert!(
        retained_yes
            .parallel_ai_queues()
            .forbids_category(ObjectCategory::Infantry, false)
    );

    // Cross-extension check: default-off `ForbidParallelAIQueues.*=no` does not
    // turn Ares on either, and leaves an explicit Ares key's detection intact.
    assert!(!vanilla_defensive.ares());
    let ares_with_defensive_no = rules_with(
        "[General]\nAres=yes\n\
         [GlobalControls]\nForbidParallelAIQueues.Infantry=no\n",
    );
    assert!(ares_with_defensive_no.ares());
    assert!(!ares_with_defensive_no.phobos());

    // Save/reload roundtrip preserves the auto-detection decision for both =no and =yes.
    for (val, expected) in [("no", false), ("yes", true)] {
        let processed = RulesLayerStack::new(IniFile::from_str(&format!(
            "[GlobalControls]\nForbidParallelAIQueues.Building={val}\n"
        )))
        .process()
        .unwrap();
        let bytes = crate::util::save_codec::serialize(&processed).unwrap();
        let reloaded =
            RuleSet::from_processed_rules(&crate::util::save_codec::deserialize(&bytes).unwrap())
                .unwrap();
        assert_eq!(reloaded.phobos(), expected, "roundtrip ={val}");
        assert_eq!(
            reloaded
                .parallel_ai_queues()
                .forbids_category(ObjectCategory::Building, false),
            expected,
            "roundtrip category ={val}"
        );
    }
}

/// Phobos `RemoveDisguise`, `RemoveMindControl` and their global/local silent
/// keys turn Phobos on, keep stock defaults when unset, and read the local
/// nullable override over `[AudioVisual]`.
#[test]
fn phobos_remove_disguise_and_mind_control_keys_parse_as_phobos() {
    let types = "[Warheads]\n0=WH\n[WH]\n";
    let stock = rules_with(types);
    assert!(!stock.phobos());
    let wh = stock.warhead("WH").expect("stock warhead");
    assert!(!wh.remove_disguise);
    assert!(!wh.remove_mind_control);
    assert_eq!(wh.remove_mind_control_silent, None);
    assert!(wh.can_kill);
    assert_eq!(wh.remove_parasite, None);
    assert!(wh.remove_parasite_allow.is_empty());
    assert!(wh.remove_parasite_disallow.is_empty());
    assert!(!wh.cell_spread_cylinder);
    assert!(!wh.change_owner);
    assert!(!wh.change_owner_set_as_mind_control);
    assert_eq!(wh.change_owner_mind_control_anim, None);
    assert!(!wh.building_sell);
    assert!(!wh.building_sell_ignore_unsellable);
    assert!(!wh.building_undeploy);
    assert!(!wh.building_undeploy_leave);
    assert!(!wh.prevent_crew_escape);
    assert!(!wh.prevent_passenger_escape);
    assert!(!wh.prevent_occupant_escape);
    assert_eq!(wh.penetrates_iron_curtain, None);
    assert_eq!(wh.penetrates_force_shield, None);
    assert!(!wh.taunt);
    assert!(!wh.reverse_engineer);
    assert_eq!(wh.transact_money, 0);
    assert!(!wh.transact_money_display);
    assert!(!wh.transact_money_display_at_firer);
    assert_eq!(wh.transact_money_display_offset, [0, 0]);
    assert_eq!(wh.not_human_death_sequence, -1);
    assert!(wh.launch_sw.is_empty());
    assert!(!wh.launch_sw_real_launch);
    assert!(!wh.launch_sw_ignore_inhibitors);
    assert!(!wh.launch_sw_ignore_designators);
    assert!(!wh.launch_sw_display_money);
    assert_eq!(wh.launch_sw_display_money_offset, [0, 0]);
    assert!(wh.spawns_crate_types.is_empty());
    assert!(wh.spawns_crate_weights.is_empty());
    assert_eq!(wh.kill_weapon, None);
    assert_eq!(wh.kill_weapon_on_firer, None);
    assert_eq!(
        wh.kill_weapon_affects_house,
        crate::rules::phobos_shields::AffectedHouse::ALL
    );
    assert_eq!(
        wh.kill_weapon_affects_target,
        crate::rules::phobos_crit::AffectedTarget::ALL
    );
    assert_eq!(
        wh.kill_weapon_on_firer_affects_target,
        crate::rules::phobos_crit::AffectedTarget::ALL
    );
    assert!(!wh.affects_underground);
    assert!(wh.convert_pairs.is_empty());
    assert_eq!(wh.reveal, 0);
    assert_eq!(wh.merge_building_damage, None);
    assert_eq!(wh.return_warhead, None);
    assert_eq!(wh.return_warhead_damage, 0);
    assert_eq!(wh.return_warhead_chance, 1.0);
    assert!(wh.return_warhead_full_detonation);
    assert_eq!(
        wh.return_warhead_affects_target,
        crate::rules::phobos_crit::AffectedTarget::ALL
    );
    assert_eq!(
        wh.return_warhead_affects_house,
        crate::rules::phobos_shields::AffectedHouse::ALL
    );
    assert!(!wh.detonate_on_all_map_objects);
    assert!(wh.detonate_on_all_map_objects_full);
    assert!(!wh.detonate_on_all_map_objects_require_verses);
    assert_eq!(
        wh.detonate_on_all_map_objects_affects_target,
        crate::rules::phobos_crit::AffectedTarget::NONE
    );
    assert_eq!(
        wh.detonate_on_all_map_objects_affects_house,
        crate::rules::phobos_shields::AffectedHouse::NONE
    );
    assert!(wh.detonate_on_all_map_objects_affect_types.is_empty());
    assert!(wh.detonate_on_all_map_objects_ignore_types.is_empty());
    assert_eq!(wh.create_gap, 0);
    assert!(!wh.unlimbo_detonate);
    assert!(!wh.unlimbo_detonate_force_location);
    assert!(wh.unlimbo_detonate_keep_target);
    assert!(wh.unlimbo_detonate_keep_selected);
    assert_eq!(wh.penetrates_transport_level, 0);
    assert_eq!(wh.penetrates_transport_pass_through, 1.0);
    assert_eq!(wh.penetrates_transport_fatal_rate, 0.0);
    assert_eq!(wh.penetrates_transport_damage_multiplier, 1.0);
    assert!(!wh.penetrates_transport_damage_all);
    assert_eq!(wh.penetrates_transport_clean_sound, None);
    assert!(!stock.mind_control.remove_mind_control_silent);
    assert!(!stock.mind_control.mind_control_permanent_replace_silent);

    let configured = rules_with(
        "[VehicleTypes]\n0=SHIP\n\
         [AudioVisual]\nRemoveMindControl.Silent=yes\n\
         MindControl.Permanent.ReplaceSilent=yes\n\
         [Warheads]\n0=WH\n[WH]\n\
         RemoveDisguise=yes\nRemoveMindControl=yes\nCanKill=no\n\
         RemoveParasite=yes\nRemoveParasite.Allow=DRON, E1\n\
         RemoveParasite.Disallow=DOG\nCellSpread.Cylinder=yes\n\
         ChangeOwner=yes\nChangeOwner.SetAsMindControl=yes\n\
         ChangeOwner.MindControlAnim=RING\n\
         BuildingSell=yes\nBuildingSell.IgnoreUnsellable=yes\n\
         BuildingUndeploy=yes\nBuildingUndeploy.Leave=yes\n\
         PreventCrewEscape=yes\nPreventPassengerEscape=yes\nPreventOccupantEscape=yes\n\
         PenetratesIronCurtain=yes\nPenetratesForceShield=no\nTaunt=yes\nReverseEngineer=yes\n\
         TransactMoney=250\nTransactMoney.Display=yes\nTransactMoney.Display.Houses=enemies\n\
         TransactMoney.Display.AtFirer=yes\nTransactMoney.Display.Offset=3,4\n\
         NotHuman.DeathSequence=4\nLaunchSW=2,5\nLaunchSW.RealLaunch=yes\n\
         LaunchSW.IgnoreInhibitors=yes\nLaunchSW.IgnoreDesignators=yes\n\
         LaunchSW.DisplayMoney=yes\nLaunchSW.DisplayMoney.Houses=allies\n\
         LaunchSW.DisplayMoney.Offset=-2,6\n\
         SpawnsCrate0.Type=MONEY\nSpawnsCrate0.Weight=3\n\
         SpawnsCrate1.Type=Unit\nSpawnsCrate1.Weight=7\n\
         KillWeapon=KW1\nKillWeapon.OnFirer=KW2\n\
         KillWeapon.AffectsHouse=enemies\nKillWeapon.AffectsTarget=infantry,units\n\
         KillWeapon.OnFirer.AffectsHouse=allies\nKillWeapon.OnFirer.AffectsTarget=buildings\n\
         AffectsUnderground=yes\n\
         Convert0.From=E1,INIT\nConvert0.To=ENGINEER\nConvert0.AffectsHouse=enemies\n\
         Convert1.To=GHOST\nConvert1.AffectsHouse=allies\nReveal=3\nMergeBuildingDamage=yes\n\
         ReturnWarhead=RWH\nReturnWarhead.Damage=75\nReturnWarhead.Chance=0.25\n\
         ReturnWarhead.FullDetonation=no\nReturnWarhead.AffectsTarget=units\n\
         ReturnWarhead.AffectsHouse=enemies\n\
         DetonateOnAllMapObjects=yes\nDetonateOnAllMapObjects.Full=no\n\
         DetonateOnAllMapObjects.RequireVerses=yes\n\
         DetonateOnAllMapObjects.AffectTargets=infantry,units\n\
         DetonateOnAllMapObjects.AffectsTarget=units\n\
         DetonateOnAllMapObjects.AffectHouses=enemies\n\
         DetonateOnAllMapObjects.AffectsHouse=allies\n\
         DetonateOnAllMapObjects.AffectTypes=E1,HTNK\n\
         DetonateOnAllMapObjects.IgnoreTypes=DOG\n\
         CreateGap=4\nUnlimboDetonate=yes\nUnlimboDetonate.ForceLocation=yes\n\
         UnlimboDetonate.KeepTarget=no\nUnlimboDetonate.KeepSelected=no\n\
         PenetratesTransport.Level=3\nPenetratesTransport.PassThrough=0.5\n\
         PenetratesTransport.FatalRate=0.25\nPenetratesTransport.DamageMultiplier=2.5\n\
         PenetratesTransport.DamageAll=yes\n\
         PenetratesTransport.CleanSound=CleanCue\n\
         [SHIP]\nStrength=500\nPenetratesTransport.Level=7\n\
         PenetratesTransport.PassThroughMultiplier=0.5\n\
         PenetratesTransport.FatalRateMultiplier=2.0\n\
         PenetratesTransport.DamageMultiplier=3.0\n",
    );
    assert!(configured.phobos());
    let wh = configured.warhead("WH").expect("phobos warhead");
    assert!(wh.remove_disguise);
    assert!(wh.remove_mind_control);
    assert!(!wh.can_kill);
    assert_eq!(wh.remove_parasite, Some(true));
    assert_eq!(wh.remove_parasite_allow, vec!["DRON", "E1"]);
    assert_eq!(wh.remove_parasite_disallow, vec!["DOG"]);
    assert!(wh.cell_spread_cylinder);
    assert!(wh.change_owner);
    assert!(wh.change_owner_set_as_mind_control);
    assert_eq!(wh.change_owner_mind_control_anim.as_deref(), Some("RING"));
    assert!(wh.building_sell);
    assert!(wh.building_sell_ignore_unsellable);
    assert!(wh.building_undeploy);
    assert!(wh.building_undeploy_leave);
    assert!(wh.prevent_crew_escape);
    assert!(wh.prevent_passenger_escape);
    assert!(wh.prevent_occupant_escape);
    assert_eq!(wh.penetrates_iron_curtain, Some(true));
    assert_eq!(wh.penetrates_force_shield, Some(false));
    assert!(wh.taunt);
    assert!(wh.reverse_engineer);
    assert_eq!(wh.transact_money, 250);
    assert!(wh.transact_money_display);
    assert!(wh.transact_money_display_at_firer);
    assert_eq!(wh.transact_money_display_offset, [3, 4]);
    assert_eq!(wh.not_human_death_sequence, 4);
    assert_eq!(wh.launch_sw, vec![2, 5]);
    assert!(wh.launch_sw_real_launch);
    assert!(wh.launch_sw_ignore_inhibitors);
    assert!(wh.launch_sw_ignore_designators);
    assert!(wh.launch_sw_display_money);
    assert_eq!(wh.launch_sw_display_money_offset, [-2, 6]);
    assert_eq!(wh.spawns_crate_types, vec![0, 1]);
    assert_eq!(wh.spawns_crate_weights, vec![3, 7]);
    assert_eq!(wh.kill_weapon.as_deref(), Some("KW1"));
    assert_eq!(wh.kill_weapon_on_firer.as_deref(), Some("KW2"));
    assert_eq!(
        wh.kill_weapon_affects_house,
        crate::rules::phobos_shields::AffectedHouse::parse("enemies").unwrap()
    );
    assert_eq!(
        wh.kill_weapon_affects_target,
        crate::rules::phobos_crit::AffectedTarget::parse("infantry,units").unwrap()
    );
    assert_eq!(
        wh.kill_weapon_on_firer_affects_house,
        crate::rules::phobos_shields::AffectedHouse::parse("allies").unwrap()
    );
    assert_eq!(
        wh.kill_weapon_on_firer_affects_target,
        crate::rules::phobos_crit::AffectedTarget::parse("buildings").unwrap()
    );
    assert!(wh.affects_underground);
    assert_eq!(wh.convert_pairs.len(), 2);
    assert_eq!(wh.convert_pairs[0].from_types, vec!["E1", "INIT"]);
    assert_eq!(wh.convert_pairs[0].to_type, "ENGINEER");
    assert_eq!(wh.convert_pairs[1].to_type, "GHOST");
    assert!(wh.convert_pairs[1].from_types.is_empty());
    assert_eq!(wh.reveal, 3);
    assert_eq!(wh.merge_building_damage, Some(true));
    assert_eq!(wh.return_warhead.as_deref(), Some("RWH"));
    assert_eq!(wh.return_warhead_damage, 75);
    assert_eq!(wh.return_warhead_chance, 0.25);
    assert!(!wh.return_warhead_full_detonation);
    assert_eq!(
        wh.return_warhead_affects_target,
        crate::rules::phobos_crit::AffectedTarget::parse("units").unwrap()
    );
    assert_eq!(
        wh.return_warhead_affects_house,
        crate::rules::phobos_shields::AffectedHouse::parse("enemies").unwrap()
    );
    assert!(wh.detonate_on_all_map_objects);
    assert!(!wh.detonate_on_all_map_objects_full);
    assert!(wh.detonate_on_all_map_objects_require_verses);
    assert_eq!(
        wh.detonate_on_all_map_objects_affects_target,
        crate::rules::phobos_crit::AffectedTarget::parse("units").unwrap()
    );
    assert_eq!(
        wh.detonate_on_all_map_objects_affects_house,
        crate::rules::phobos_shields::AffectedHouse::parse("allies").unwrap()
    );
    assert_eq!(
        wh.detonate_on_all_map_objects_affect_types,
        vec!["E1", "HTNK"]
    );
    assert_eq!(wh.detonate_on_all_map_objects_ignore_types, vec!["DOG"]);
    assert_eq!(wh.create_gap, 4);
    assert!(wh.unlimbo_detonate);
    assert!(wh.unlimbo_detonate_force_location);
    assert!(!wh.unlimbo_detonate_keep_target);
    assert!(!wh.unlimbo_detonate_keep_selected);
    assert_eq!(wh.penetrates_transport_level, 3);
    assert_eq!(wh.penetrates_transport_pass_through, 0.5);
    assert_eq!(wh.penetrates_transport_fatal_rate, 0.25);
    assert_eq!(wh.penetrates_transport_damage_multiplier, 2.5);
    assert!(wh.penetrates_transport_damage_all);
    assert_eq!(
        wh.penetrates_transport_clean_sound.as_deref(),
        Some("CleanCue")
    );
    let ship = configured.object("SHIP").expect("ship");
    assert_eq!(ship.penetrates_transport_level, Some(7));
    assert_eq!(ship.penetrates_transport_pass_through_multiplier, 0.5);
    assert_eq!(ship.penetrates_transport_fatal_rate_multiplier, 2.0);
    assert_eq!(ship.penetrates_transport_damage_multiplier, 3.0);
    assert_eq!(configured.crit_globals().penetrates_transport_level, 10);
    assert_eq!(wh.remove_mind_control_silent, None);
    assert!(configured.mind_control.remove_mind_control_silent);
    assert!(
        configured
            .mind_control
            .mind_control_permanent_replace_silent
    );

    let overridden = rules_with(
        "[AudioVisual]\nRemoveMindControl.Silent=yes\n\
         [Warheads]\n0=WH\n[WH]\n\
         RemoveMindControl.Silent=no\n",
    );
    assert_eq!(
        overridden
            .warhead("WH")
            .expect("overridden warhead")
            .remove_mind_control_silent,
        Some(false),
        "the warhead value overrides the [AudioVisual] default"
    );
    assert!(
        overridden.mind_control.remove_mind_control_silent,
        "the global default itself remains parsed"
    );
}
