//! Phobos custom-radiation site identity and cell-slot behavior.

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::RulesLayerStack;
use crate::rules::ruleset::RuleSet;

fn rules_from(ini: &str) -> RuleSet {
    let processed = RulesLayerStack::new(IniFile::from_str(ini))
        .process()
        .expect("process radiation fixture");
    RuleSet::from_processed_rules(&processed).expect("project radiation fixture")
}

const GLOBALS: &str = "\
[Radiation]
RadDurationMultiple=10
RadApplicationDelay=5
RadLevelMax=100
RadLevelDelay=10
RadLightDelay=10
RadLevelFactor=0.1
RadLightFactor=1.0
RadTintFactor=1.0
RadColor=0,255,0
RadSiteWarhead=RadSite
";

fn det(
    rx: u16,
    ry: u16,
    rad_level: i32,
    spread: i32,
    rad_type: &str,
    firing_house: Option<InternedId>,
    invoker: Option<u64>,
) -> RadDetonation {
    RadDetonation {
        rx,
        ry,
        rad_level,
        spread,
        rad_type: Some(rad_type.to_owned()),
        firing_house,
        invoker,
    }
}

fn detonate(state: &mut RadiationState, rules: &RuleSet, detonation: RadDetonation, frame: u32) {
    state.apply_detonation(
        detonation,
        frame,
        "temperate",
        rules,
        None,
        &mut LightingSources::default(),
    );
}

#[test]
fn phobos_sites_at_one_center_stay_independent_by_type_spread_and_invoker() {
    let rules = rules_from(&format!(
        "[RadiationTypes]\n0=Radiation\n1=Toxic\n2=Fire\n\
         {GLOBALS}\
         [Toxic]\nRadHasInvoker=yes\nRadLevelMax=100\n\
         [Fire]\nRadLevelMax=100\n"
    ));
    assert!(rules.phobos(), "[RadiationTypes] turns the switch on");

    let mut state = RadiationState::default();
    let center = (10, 10);
    detonate(
        &mut state,
        &rules,
        det(center.0, center.1, 20, 2, "Toxic", None, Some(7)),
        0,
    );
    // Same type, spread and invoker merge.
    detonate(
        &mut state,
        &rules,
        det(center.0, center.1, 20, 2, "Toxic", None, Some(7)),
        0,
    );
    assert_eq!(state.sites_at(center).count(), 1);

    // Different type, spread and invoker each create an independent site.
    detonate(
        &mut state,
        &rules,
        det(center.0, center.1, 20, 2, "Fire", None, None),
        0,
    );
    detonate(
        &mut state,
        &rules,
        det(center.0, center.1, 20, 3, "Toxic", None, Some(7)),
        0,
    );
    detonate(
        &mut state,
        &rules,
        det(center.0, center.1, 20, 2, "Toxic", None, Some(8)),
        0,
    );

    let sites: Vec<_> = state.sites_at(center).collect();
    assert_eq!(sites.len(), 4);
    assert_eq!(sites[0].spread(), 2);
    assert_eq!(sites[0].rad_type(), Some("Toxic"));
    assert_eq!(sites[1].rad_type(), Some("Fire"));
    assert_eq!(sites[2].spread(), 3);
    assert_eq!(sites[3].invoker(), Some(8));
    assert_eq!(
        state.cell_site_levels(center).count(),
        4,
        "the shared center cell keeps every site's slot"
    );
    assert_eq!(
        state.cell_level(center),
        state
            .cell_site_levels(center)
            .map(|(_, level)| level)
            .sum::<i32>() as f64
    );
}

#[test]
fn phobos_merge_caps_at_level_max_and_retains_integer_level() {
    let rules = rules_from(&format!(
        "[RadiationTypes]\n0=Radiation\n1=Toxic\n\
         {GLOBALS}\
         [Toxic]\nRadLevelMax=10\nRadDurationMultiple=20\nRadLevelDelay=5\n"
    ));
    assert!(rules.phobos());

    let mut state = RadiationState::default();
    let center = (4, 4);
    detonate(
        &mut state,
        &rules,
        det(center.0, center.1, 8, 1, "Toxic", None, None),
        0,
    );
    assert_eq!(state.site_at(center).unwrap().level(), 8);
    assert_eq!(state.cell_site_levels(center).next().unwrap().1, 8);

    // `min(radLevel, LevelMax - GetRadLevel())` caps the added level at 2.
    detonate(
        &mut state,
        &rules,
        det(center.0, center.1, 8, 1, "Toxic", None, None),
        0,
    );
    let site = state.site_at(center).unwrap();
    assert_eq!(site.level(), 10);
    assert_eq!(site.duration(), 200);
    assert_eq!(state.cell_site_levels(center).next().unwrap().1, 10);

    // A later merge computes the retained level as integer
    // `level × remaining / duration`: 10 × 100 / 200 = 5, plus a capped zero.
    state.sites.get_mut(&site.id()).unwrap().remaining = 100;
    detonate(
        &mut state,
        &rules,
        det(center.0, center.1, 8, 1, "Toxic", None, None),
        1,
    );
    assert_eq!(state.site_at(center).unwrap().level(), 5);
    assert_eq!(state.site_at(center).unwrap().duration(), 100);
}

#[test]
fn stock_radiation_stays_single_site_and_native_float_cells() {
    let rules = rules_from(GLOBALS);
    assert!(
        !rules.phobos(),
        "stock [Radiation] keys do not open the switch"
    );

    let mut state = RadiationState::default();
    let center = (6, 6);
    detonate(
        &mut state,
        &rules,
        det(center.0, center.1, 8, 1, "Radiation", None, None),
        0,
    );
    detonate(
        &mut state,
        &rules,
        det(center.0, center.1, 8, 2, "Radiation", None, None),
        0,
    );
    assert_eq!(
        state.sites_at(center).count(),
        1,
        "stock merges at the center"
    );
    assert_eq!(
        state.cell_site_levels(center).count(),
        0,
        "stock does not use Phobos per-site slots"
    );
    assert!(state.cell_level(center) > 0.0);
}

#[test]
fn a_phobos_only_radiation_key_alone_opens_the_switch() {
    let rules = rules_from(&format!("{GLOBALS}UseGlobalRadApplicationDelay=no\n"));
    assert!(rules.phobos());
}

#[test]
fn rad_has_owner_and_invoker_select_which_site_fields_are_kept() {
    let rules = rules_from(&format!(
        "[RadiationTypes]\n0=Radiation\n1=OwnerOnly\n2=OwnerAndInvoker\n\
         {GLOBALS}\
         [OwnerOnly]\nRadHasOwner=yes\n\
         [OwnerAndInvoker]\nRadHasOwner=yes\nRadHasInvoker=yes\n"
    ));
    assert!(rules.phobos());
    let house = InternedId::default();

    let mut state = RadiationState::default();
    detonate(
        &mut state,
        &rules,
        det(1, 1, 10, 1, "OwnerOnly", Some(house), Some(77)),
        0,
    );
    let site = state.site_at((1, 1)).unwrap();
    assert_eq!(site.firing_house(), Some(house));
    assert_eq!(site.invoker(), None);

    detonate(
        &mut state,
        &rules,
        det(2, 2, 10, 1, "OwnerAndInvoker", Some(house), Some(77)),
        0,
    );
    let site = state.site_at((2, 2)).unwrap();
    assert_eq!(site.firing_house(), Some(house));
    assert_eq!(site.invoker(), Some(77));
}

#[test]
fn phobos_save_keeps_each_site_identity_and_cell_slot() {
    let rules = rules_from(&format!(
        "[RadiationTypes]\n0=Radiation\n1=Toxic\n2=Fire\n{GLOBALS}\
         [Toxic]\nRadLevelMax=100\n[Fire]\nRadLevelMax=100\n"
    ));
    let center = (9, 9);
    let mut state = RadiationState::default();
    detonate(
        &mut state,
        &rules,
        det(center.0, center.1, 20, 2, "Toxic", None, None),
        0,
    );
    detonate(
        &mut state,
        &rules,
        det(center.0, center.1, 20, 2, "Fire", None, None),
        0,
    );
    let ids: Vec<_> = state.sites_at(center).map(RadSite::id).collect();

    let bytes = crate::util::save_codec::serialize(&state).unwrap();
    let restored: RadiationState = crate::util::save_codec::deserialize(&bytes).unwrap();
    assert_eq!(
        restored
            .sites_at(center)
            .map(RadSite::id)
            .collect::<Vec<_>>(),
        ids
    );
    assert_eq!(restored.cell_site_levels(center).count(), 2);
    assert_eq!(restored.cell_level(center), state.cell_level(center));
}

#[test]
fn phobos_deploy_guard_matches_spread_and_bound_type() {
    let rules = rules_from(&format!(
        "[RadiationTypes]\n0=Radiation\n1=Toxic\n2=Fire\n{GLOBALS}\
         [Toxic]\nRadLevelMax=100\n[Fire]\nRadLevelMax=100\n"
    ));
    let center = (3, 3);
    let mut state = RadiationState::default();
    detonate(
        &mut state,
        &rules,
        det(center.0, center.1, 20, 2, "Toxic", None, None),
        0,
    );
    assert_eq!(
        state.deployment_site_level(center, 2, Some("Toxic"), &rules),
        20
    );
    assert_eq!(
        state.deployment_site_level(center, 1, Some("Toxic"), &rules),
        0,
        "a different spread is not the deploy weapon's field"
    );
    assert_eq!(
        state.deployment_site_level(center, 2, Some("Fire"), &rules),
        0,
        "a different bound type is not the deploy weapon's field"
    );
}

#[test]
fn stock_radiation_save_restores_its_center_sites() {
    let rules = rules_from(GLOBALS);
    let center = (7, 7);
    let mut state = RadiationState::default();
    detonate(
        &mut state,
        &rules,
        det(center.0, center.1, 8, 1, "Radiation", None, None),
        0,
    );

    let bytes = crate::util::save_codec::serialize(&state).unwrap();
    let restored: RadiationState = crate::util::save_codec::deserialize(&bytes).unwrap();
    assert_eq!(restored.sites().count(), 1);
    assert_eq!(restored.site_at(center).unwrap().center(), center);
    assert_eq!(restored.cell_level(center), state.cell_level(center));
    assert!(
        restored.site_at(center).unwrap().id() != RadSiteId::default(),
        "a converted stock site receives an identity"
    );
}

#[test]
fn retail_layout_save_gains_site_identities_on_conversion() {
    let rules = rules_from(GLOBALS);
    let center = (8, 8);
    let mut state = RadiationState::default();
    detonate(
        &mut state,
        &rules,
        det(center.0, center.1, 8, 1, "Radiation", None, None),
        0,
    );

    // The writer immediately before custom radiation keyed sites by center
    // and had no `RadSite.id`.
    let previous = crate::sim::snapshot::migration::previous_layout(0x9F61_3D16).unwrap();
    let old = crate::util::save_codec::serialize_previous(&state, &previous).unwrap();
    let mut missing = Vec::new();
    let (restored, rest) = crate::util::save_codec::deserialize_previous::<RadiationState>(
        &old,
        previous,
        &mut missing,
    )
    .unwrap();
    assert!(rest.is_empty());
    assert_eq!(restored.sites().count(), 1);
    assert_eq!(restored.site_at(center).unwrap().center(), center);
    assert_ne!(restored.site_at(center).unwrap().id(), RadSiteId::default());
    assert_eq!(restored.cell_level(center), state.cell_level(center));
}
