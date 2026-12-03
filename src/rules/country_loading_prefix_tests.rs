//! First Draw's retained Country reads straddle one real E_multi prefix.
//! Native call ordering: PrepareSession52E123, early6847B7/552D58,
//! E_multi68741D..687451, Draw687588, TypeReset6876AC. The parent-copy and
//! second-primary-read behavior has executed component controls in
//! tools/rules_oracle/ares_country_loading.{py,json,meta.json}.
//! These are owner/lifecycle regressions, not whole-loading native captures.

use super::*;
use crate::rules::ruleset::CountryIdx;

const ROOT: &str = "\
[Countries]
0=PARENT
1=CHILD
[Colors]
First=17,128,240
[PARENT]
File.LoadScreen=parent.shp
File.LoadScreenPAL=parent.pal
LoadScreenText.Name=Name:Parent
LoadScreenText.Color=First
[CHILD]
ParentCountry=PARENT
File.LoadScreen=child.shp
File.LoadScreenPAL=child.pal
LoadScreenText.Name=Name:Child
LoadScreenText.Color=First
";

fn owner(root: &str) -> NativeRulesProcessOwner {
    NativeRulesProcessOwner::from_cold_start_sources(
        IniFile::from_str(root),
        None,
        IniFile::empty(),
        Arc::new(SoundRegistry::default()),
        Arc::new(EvaRegistry::default()),
    )
    .unwrap()
}

fn enter_shell(owner: &mut NativeRulesProcessOwner) {
    owner.read_multiplayer_country(&IniFile::empty(), 1);
    owner.refresh_multiplayer_country_bodies();
}

fn child(owner: &NativeRulesProcessOwner) -> &crate::rules::country_loading::AresCountryLoading {
    owner.country_loading(CountryIdx(1)).unwrap().0
}

#[test]
fn ares_country_loading_prefix_exposes_both_primary_passes_before_type_reset() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let mut owner = owner(ROOT);
    enter_shell(&mut owner);
    let early = child(&owner).clone();
    assert_eq!(early.files(), ("parent.shp", "parent.pal"));
    assert_eq!(early.labels()[0], "Name:Parent");
    assert_eq!(
        owner.country_loading_text_hsv(CountryIdx(1)),
        Some([17, 128, 240])
    );

    let preparation = owner.prepare_noncampaign_scenario_prefix();
    assert_eq!(child(&owner).files(), ("child.shp", "child.pal"));
    assert_eq!(child(&owner).labels()[0], "Name:Child");
    assert_eq!(early.files().1, "parent.pal", "early PAL stays immutable");
    assert!(owner.saved_scenario_rules().is_none());

    let loaded = owner
        .load_scenario(
            NativeScenarioRulesPrefix::PreparedNonCampaign {
                preparation,
                mode_rules_override: None,
            },
            &IniFile::empty(),
        )
        .unwrap();
    assert_eq!(loaded.into_parts().3.pre_reset().event_count(), 0);
    // Destructive reset creates fresh Countries; its first root body can copy
    // the parent again. A late final RuleSet/registry is not Draw's authority.
    assert_eq!(child(&owner).files(), ("parent.shp", "parent.pal"));
}
