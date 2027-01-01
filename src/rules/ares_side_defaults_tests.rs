//! Ares 3.0 SideExt values through the retained production Rules owner.
//!
//! `SideExt::initialize @ 0x1002E190` defaults and the reader prefix
//! `0x1002E450..0x1002EA4C` are bounded in
//! `tools/rules_oracle/ares_side_sidebar.py`; these tests exercise the same
//! projection the gameplay consumers read.

use super::*;

const TYPES: &str = "\
[InfantryTypes]\n\
0=ACREW\n1=SCREW\n2=TCREW\n3=ENG\n4=TECH\n5=ADIS\n6=SDIS\n7=TDIS\n8=APD\n\
9=CREWX\n10=ENGX\n11=TECHX\n12=DISGX\n13=FCREW\n14=GCREW\n\
[VehicleTypes]\n0=UNITX\n\
[AircraftTypes]\n0=PDPLANE\n1=PLANEX\n\
[BuildingTypes]\n0=ABLD\n1=SBLD\n2=TBLD\n3=BLDA\n4=BLDB\n\
[Animations]\n0=ANIMX\n";

const GENERAL: &str = "\
[General]\n\
AlliedCrew=ACREW\nSovietCrew=SCREW\nThirdCrew=TCREW\n\
Engineer=ENG\nTechnician=TECH\n\
AlliedDisguise=ADIS\nSovietDisguise=SDIS\nThirdDisguise=TDIS\n\
AlliedSurvivorDivisor=100\nSovietSurvivorDivisor=200\nThirdSurvivorDivisor=300\n\
AlliedBaseDefenseCounts=1,2,3\nSovietBaseDefenseCounts=4,5,6\nThirdBaseDefenseCounts=7,8,9\n\
AllyParaDropInf=APD\nAllyParaDropNum=3\n\
SovParaDropInf=APD\nSovParaDropNum=2\nYuriParaDropInf=APD\nYuriParaDropNum=1\n";

/// The score shells read SideExt through the live process owner, which holds
/// it once a scenario's Rules passes have run.
fn process_owner(ini: &str) -> crate::rules::process_owner::NativeRulesProcessOwner {
    scenario(ini, "").0
}

/// The process owner and the match's Rules once `map` is loaded over `ini`.
fn scenario(
    ini: &str,
    map: &str,
) -> (
    crate::rules::process_owner::NativeRulesProcessOwner,
    crate::rules::ruleset::RuleSet,
) {
    use crate::rules::process_owner::{NativeRulesProcessOwner, NativeScenarioRulesPrefix};
    let mut owner = NativeRulesProcessOwner::from_cold_start_sources(
        IniFile::from_str(ini),
        None,
        IniFile::empty(),
        Default::default(),
        Default::default(),
    )
    .expect("side score cold start");
    let rules = owner
        .load_scenario(
            NativeScenarioRulesPrefix::NonCampaign(None),
            &IniFile::from_str(map),
        )
        .expect("side score scenario rules")
        .into_parts()
        .0;
    (owner, rules)
}

/// What each getter that can replace a side's stock path answers for `side`,
/// by the key it is for. `None` keeps the stock path.
fn side_answers(
    rules: &crate::rules::ruleset::RuleSet,
    side: i32,
) -> Vec<(&'static str, Option<String>)> {
    fn shown(answer: Option<impl std::fmt::Debug>) -> Option<String> {
        answer.map(|answer| format!("{answer:?}"))
    }
    let index = crate::rules::ruleset::SideIdx(u8::try_from(side).unwrap());
    vec![
        (
            "Sidebar.MixFileIndex",
            shown(rules.side_sidebar_mix_file_index(index)),
        ),
        (
            "Sidebar.YuriFileNames",
            shown(rules.side_sidebar_yuri_file_names(index)),
        ),
        ("EVA.Tag", shown(rules.side_eva_voice_index(side))),
        ("Crew", shown(rules.side_crew(side))),
        ("Engineer", shown(rules.side_engineer(side))),
        ("Technician", shown(rules.side_technician(side))),
        ("DefaultDisguise", shown(rules.side_disguise(side))),
        ("SurvivorDivisor", shown(rules.side_survivor_divisor(side))),
        ("AI.BaseDefenses", shown(rules.side_base_defenses(side))),
        (
            "AI.BaseDefenseCounts",
            shown(rules.side_base_defense_counts(side)),
        ),
        ("ParaDrop.Types", shown(rules.side_paradrop(side))),
        (
            "ParaDrop.Aircraft",
            shown(rules.side_paradrop_aircraft(side)),
        ),
        ("Parachute.Anim", shown(rules.side_parachute_override(side))),
        ("ToolTipColor", shown(rules.side_tooltip_color(side))),
        (
            "MessageTextColor",
            shown(rules.side_message_text_color_index(side)),
        ),
        ("HunterSeeker", shown(rules.side_hunter_seeker(side))),
        ("GraphicalText", shown(rules.side_graphical_text(side))),
    ]
}

/// One Ares key in a map or a mod's Rules turns Ares on without `ares.mix`:
/// the Rules are still read the stock way, so no side's Ares data is. With the
/// stock game's five sides, 0-2 then keep their stock path in every getter and
/// 3 and 4 their extra-side defaults, as in the same game without the key.
#[test]
fn an_ares_key_keeps_the_first_three_sides_on_their_stock_paths() {
    use crate::rules::ruleset::ScoreTheme;

    let root = format!(
        "{TYPES}{GENERAL}\
         [AI]\nAlliedBaseDefenses=ABLD\nSovietBaseDefenses=SBLD\nThirdBaseDefenses=TBLD\n\
         [Sides]\nGDI=x\nNod=x\nThirdSide=x\nCivilian=x\nMutant=x\n\
         [UNITX]\nPrimary=GUN\n"
    );
    let key = "[GUN]\nProjectileRange=8\n";
    let stock = scenario(&root, "");
    let map_key = scenario(&root, key);
    let mod_key = scenario(&format!("{root}{key}"), "");
    assert!(!stock.1.ares());
    for (_, rules) in [&map_key, &mod_key] {
        assert!(rules.ares(), "the key turns Ares on");
        assert!(
            !rules.reads_ares_way(),
            "without ares.mix no Side section is read"
        );
    }

    for (owner, rules) in [&stock, &map_key, &mod_key] {
        for side in 0..3 {
            let answered: Vec<_> = side_answers(rules, side)
                .into_iter()
                .filter(|(_, answer)| answer.is_some())
                .collect();
            assert_eq!(answered, [], "side {side} keeps its stock paths");
            assert_eq!(owner.side_score_art(side), Default::default());
            assert_eq!(owner.side_dialog_background(side), None);
            for theme in [
                ScoreTheme::Campaign { over_par: false },
                ScoreTheme::Multiplayer { defeated: true },
            ] {
                assert_eq!(owner.side_score_theme(side, theme), None);
            }
        }
        for (side, defenses) in [(0, "ABLD"), (1, "SBLD"), (2, "TBLD"), (3, "ABLD")] {
            assert_eq!(rules.base_defense_types(side), [defenses]);
        }
        for side in 3..5 {
            let answers = side_answers(rules, side);
            assert_eq!(answers, side_answers(&stock.1, side), "side {side}");
            assert_eq!(answers[0], ("Sidebar.MixFileIndex", Some("1".to_owned())));
            assert_eq!(answers[2], ("EVA.Tag", Some("0".to_owned())));
        }
    }
}

#[test]
fn ares_side_score_files_follow_the_side_buffers_the_hooks_copy() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let owner = process_owner(&format!(
        "{TYPES}{GENERAL}\
         [Sides]\nGDI=x\nNod=x\nThirdSide=x\nFourth=x\n\
         [Fourth]\n\
         MultiplayerScore.Bars=MyBars~~.pcx\n\
         MultiplayerScore.Palette=\n"
    ));
    // Side 0 keeps `SideExt::initialize`'s Allied row: the hooks copy these
    // buffers over gamemd's own, so a fourth side takes the Yuri row it is
    // initialized with, not the stock fallback.
    assert_eq!(
        owner.side_score_art(0).campaign_background,
        Some("ASCRBKMD.SHP")
    );
    let fourth = owner.side_score_art(3);
    assert_eq!(fourth.campaign_background, Some("SYCRBKMD.SHP"));
    assert_eq!(fourth.multiplayer_bars, Some("MyBars~~.pcx"));
    // An empty value retains the initialized name (AresFixedString read).
    assert_eq!(fourth.multiplayer_palette, Some("MPYSCRN.PAL"));
    // No SideExt: every name keeps its caller's fixed table.
    assert_eq!(owner.side_score_art(9), Default::default());
    assert_eq!(owner.side_score_art(-1), Default::default());
}

/// A stock four-side game has no Ares SideExt, but sides 3 and later still get
/// the initialized extra-side defaults the gameplay getters read.
#[test]
fn fourth_side_defaults_work_without_ares() {
    use crate::rules::native_processing::RulesLayerStack;
    use crate::rules::ruleset::{RuleSet, SideIdx};

    let processed = RulesLayerStack::new(IniFile::from_str(&format!(
        "{TYPES}{GENERAL}\
         [AI]\nAlliedBaseDefenses=ABLD\nSovietBaseDefenses=SBLD\nThirdBaseDefenses=TBLD\n\
         [Sides]\nGDI=x\nNod=x\nThirdSide=x\nFourth=x\n"
    )))
    .process()
    .unwrap();
    let rules = RuleSet::from_processed_rules(&processed).unwrap();
    assert!(!rules.ares(), "this game was read without Ares");
    assert_eq!(rules.side_crew(3), Some(Some("ACREW")));
    assert_eq!(rules.side_disguise(3), Some(Some("ADIS")));
    assert_eq!(
        rules.side_base_defenses(3),
        Some(&[String::from("ABLD")][..])
    );
    assert_eq!(rules.side_paradrop_aircraft(3), Some("PDPLANE"));
    assert_eq!(rules.side_tooltip_color(3), Some([164, 210, 255]));
    assert_eq!(rules.side_sidebar_mix_file_index(SideIdx(3)), Some(1));
}

/// NPatch without Ares reads the same per-Side Ares sections for every extra
/// Side; it does not add a second set of `Fourth*` aliases.
#[test]
fn npatch_reads_ares_side_ext_for_extra_sides_without_ares() {
    use crate::rules::native_processing::RulesLayerStack;
    use crate::rules::ruleset::{RuleSet, SideIdx};

    let general = GENERAL.replace("[General]\n", "[General]\nNPatch=yes\n");
    let processed = RulesLayerStack::new(IniFile::from_str(&format!(
        "{TYPES}{general}\
         [Sides]\nGDI=x\nNod=x\nThirdSide=x\nFourth=x\nFifth=x\n\
         [Fourth]\nCrew=FCREW\nEVA.Tag=Russian\nSidebar.MixFileIndex=4\n\
         [Fifth]\nCrew=GCREW\nSidebar.MixFileIndex=5\n"
    )))
    .process()
    .unwrap();
    let registry = processed.native_registry_state();
    assert!(registry.npatch_side_extensions(), "NPatch side reader ran");
    let side = &registry.families[&RulesTypeFamily::Side][3];
    assert!(side.ares_side.is_some(), "side 3 owns its SideExt");
    let rules = RuleSet::from_processed_rules(&processed).unwrap();
    assert!(!rules.ares(), "Ares itself stays off");
    assert!(rules.npatch(), "NPatch reads the Ares per-Side keys");
    assert_eq!(rules.side_crew(3), Some(Some("FCREW")));
    assert_eq!(rules.side_crew(4), Some(Some("GCREW")));
    assert_eq!(rules.side_eva_voice_index(3), Some(1));
    assert_eq!(rules.side_sidebar_mix_file_index(SideIdx(3)), Some(4));
    assert_eq!(rules.side_sidebar_mix_file_index(SideIdx(4)), Some(5));
}

/// Ares and NPatch together keep one SideExt vocabulary: Ares reads the
/// per-Side sections, while NPatch's generic keys remain available. The old
/// `[General] FourthCrew=` alias stays ignored even in this combination.
#[test]
fn both_extensions_keep_ares_side_keys_and_npatch_generic_keys() {
    use crate::rules::native_processing::RulesLayerStack;
    use crate::rules::ruleset::RuleSet;
    use crate::util::npatch_launch::NpatchSetting;

    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let general = GENERAL.replace(
        "[General]\n",
        "[General]\nNPatch=yes\nFourthCrew=NCREW\n\
         SideGateOne=,,YAGATE,FGATE,XGATE\n\
         SideGateTwo=,,YAGATE2,FGATE2,XGATE2\n\
         OverlayWalls=2,26,243,250,6\nPlayableCountries=12\n",
    );
    let processed = RulesLayerStack::new(IniFile::from_str(&format!(
        "{TYPES}{general}\
         [Sides]\nGDI=x\nNod=x\nThirdSide=x\nFourth=x\nFifth=x\n\
         [Fourth]\nCrew=FCREW\nSidebar.MixFileIndex=4\n\
         [Fifth]\nCrew=GCREW\nSidebar.MixFileIndex=5\n"
    )))
    .with_npatch_setting(NpatchSetting::On)
    .process()
    .unwrap();

    let registry = processed.native_registry_state();
    assert!(registry.reads_ares_way(), "Ares owns the SideExt reader");
    assert!(
        registry.npatch_side_extensions(),
        "NPatch's layer is active"
    );
    assert!(
        registry.families[&RulesTypeFamily::Side][3]
            .ares_side
            .is_some(),
        "Ares allocated side 3"
    );

    let rules = RuleSet::from_processed_rules(&processed).unwrap();
    assert!(rules.ares());
    assert!(rules.npatch());
    assert_eq!(rules.side_crew(3), Some(Some("FCREW")));
    assert_eq!(rules.side_crew(4), Some(Some("GCREW")));
    assert_eq!(
        rules.side_sidebar_mix_file_index(crate::rules::ruleset::SideIdx(3)),
        Some(4)
    );
    assert_eq!(
        rules.side_sidebar_mix_file_index(crate::rules::ruleset::SideIdx(4)),
        Some(5)
    );

    let building_types = &rules.general.building_types;
    assert_eq!(building_types.side_gate_one[3].as_deref(), Some("FGATE"));
    assert_eq!(building_types.side_gate_one[4].as_deref(), Some("XGATE"));
    assert_eq!(building_types.side_gate_two[3].as_deref(), Some("FGATE2"));
    assert_eq!(building_types.overlay_walls, vec![2, 26, 243, 250, 6]);
    assert_eq!(building_types.playable_countries, Some(12));
}

/// NPatch's extra-Side reader flag and the SideExt values it read are part of
/// the processed-rules save, so a loaded game keeps the extra Side's values
/// without re-reading the source INI.
#[test]
fn npatch_side_extensions_survive_a_processed_rules_save() {
    use crate::rules::native_processing::{ProcessedRulesLayers, RulesLayerStack};
    use crate::rules::ruleset::RuleSet;
    use crate::util::npatch_launch::NpatchSetting;
    use crate::util::save_codec;

    let general = GENERAL.replace(
        "[General]\n",
        "[General]\nNPatch=yes\nSideGateOne=,,YAGATE,FGATE\n\
         OverlayWalls=2,26,243,250\nPlayableCountries=12\n",
    );
    let processed = RulesLayerStack::new(IniFile::from_str(&format!(
        "{TYPES}{general}\
         [Sides]\nGDI=x\nNod=x\nThirdSide=x\nFourth=x\n\
         [Fourth]\nCrew=FCREW\nSidebar.MixFileIndex=4\n"
    )))
    .with_npatch_setting(NpatchSetting::On)
    .process()
    .unwrap();

    let bytes = save_codec::serialize(&processed).unwrap();
    let restored: ProcessedRulesLayers = save_codec::deserialize(&bytes).unwrap();
    assert!(
        restored.native_registry_state().npatch_side_extensions(),
        "the saved registry keeps the extra-Side reader flag"
    );

    let rules = RuleSet::from_processed_rules(&restored).unwrap();
    assert!(!rules.ares());
    assert!(rules.npatch());
    assert_eq!(rules.side_crew(3), Some(Some("FCREW")));
    assert_eq!(
        rules.side_sidebar_mix_file_index(crate::rules::ruleset::SideIdx(3)),
        Some(4)
    );
    assert_eq!(
        rules.general.building_types.side_gate_one[3].as_deref(),
        Some("FGATE")
    );
    assert_eq!(rules.general.building_types.playable_countries, Some(12));
}
