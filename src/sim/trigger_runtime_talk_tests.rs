//! Steam gamemd: Execute6DF588, TeamType6F1F70, Talk70F120.
use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
use crate::util::save_codec;

#[test]
fn talk_time_matches_original_unsigned_default_and_ftol_controls() {
    // Complete original671E3B..671E83 with original5283D0/CRT/ftol;
    // inputs are raw cached INI entries, not VERA-derived scalar results.
    // Scratch command/script and selected binary hash are recorded in the PR.
    for (current, raw, expected) in [
        (300, None, 300),
        (301, None, 301),
        (-1, None, 222),
        (300, Some("2.5"), 150),
        (300, Some("-1"), -60),
        (300, Some("1.1"), 66),
        (300, Some("junk"), 0),
        (300, Some("50%"), 30),
        (300, Some("nan"), 0),
        (300, Some("1e20"), 0),
    ] {
        let text = raw.map_or("[General]\n".to_owned(), |s| {
            format!("[General]\nTalkBubbleTime={s}\n")
        });
        let ini = IniFile::from_str(&text);
        assert_eq!(
            ini.section_or_empty("General")
                .read_talk_bubble_time(current),
            expected,
            "{current}/{raw:?}"
        );
    }
}

#[test]
#[ignore = "slow; CI runs it"]
fn talk_time_uses_production_rules_layers_and_retail_defaults() {
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    let mut layers = RulesLayerStack::new(IniFile::from_str("[General]\nTalkBubbleTime=2.5\n"));
    assert_eq!(
        RuleSet::from_rules_layers(&layers)
            .unwrap()
            .general
            .talk_bubble_time,
        150
    );
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[General]\ntalkbubbletime=9\nTalkBubbleTime=\n"),
    );
    assert_eq!(
        RuleSet::from_rules_layers(&layers)
            .unwrap()
            .general
            .talk_bubble_time,
        150
    );
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[General]\nTalkBubbleTime=-1\n"),
    );
    assert_eq!(
        RuleSet::from_rules_layers(&layers)
            .unwrap()
            .general
            .talk_bubble_time,
        -60
    );
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    // Actual RULESMD and Battle contain no override; the native selected
    // reader produced300. This fixture also loads LANGRULE-if-present/Hills.
    assert_eq!(retail.rules.general.talk_bubble_time, 300);
    let Some(patched) = crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch(
        &IniFile::from_str("[General]\nTalkBubbleTime=2.5\n"),
    ) else {
        return;
    };
    assert_eq!(patched.rules.general.talk_bubble_time, 150);
}

#[test]
fn retail_speech_shape_has_no_invented_substitute() {
    let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    assert!(
        assets.get("TALKBUBL.SHP").is_none(),
        "physical retail stack unexpectedly gained speech art; inspect and expand rendering coverage"
    );
}

#[test]
fn talk_time_survives_registry_snapshot_handoff_and_type_reset() {
    use crate::rules::native_processing::{NativeRulesRegistryState, RulesLayerStack};
    let first = RulesLayerStack::new(IniFile::from_str("[General]\nTalkBubbleTime=2.5\n"))
        .process()
        .unwrap();
    let (_, trace) = first.into_ini_and_native_type_construction_trace();
    let state = trace.into_registry_state_discarding_events();
    let loaded: NativeRulesRegistryState =
        save_codec::deserialize(&save_codec::serialize(&state).unwrap()).unwrap();
    let next = RulesLayerStack::new(IniFile::from_str("[General]\nTalkBubbleTime=\n"))
        .process_with_fixed_art_and_registry_state(&IniFile::empty(), loaded.destructive_reset())
        .unwrap();
    assert_eq!(
        RuleSet::from_processed_rules(&next)
            .unwrap()
            .general
            .talk_bubble_time,
        150
    );
}
