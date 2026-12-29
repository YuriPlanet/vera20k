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
        &mut Vec::new(),
    );
}

fn previous_radiation_layout() -> crate::util::save_codec::PreviousLayout {
    crate::util::save_codec::PreviousLayout {
        absent_fields: &[
            (
                "RadiationStateWire",
                &[
                    "site_cells",
                    "sites_by_id",
                    "creation_order_by_id",
                    "next_site_id",
                ],
            ),
            ("RadSite", &["id"]),
        ],
        common_absent_fields: &[],
        always_absent_fields: &[],
        absent_fills: &[],
        removed_fields: &[],
        widened_fields: &[],
        absent_variants: &[],
    }
}

#[test]
fn a_stock_site_merges_with_the_default_phobos_type() {
    let stock = rules_from(GLOBALS);
    let center = (12, 12);
    let mut state = RadiationState::default();
    detonate(
        &mut state,
        &stock,
        det(center.0, center.1, 20, 2, "Radiation", None, None),
        0,
    );
    assert_eq!(state.sites_at(center).count(), 1);
    assert!(state.sites_at(center).next().unwrap().rad_type().is_none());

    let phobos = rules_from(&format!("[RadiationTypes]\n0=Radiation\n{GLOBALS}"));
    assert!(phobos.phobos());
    detonate(
        &mut state,
        &phobos,
        det(center.0, center.1, 20, 2, "Radiation", None, None),
        0,
    );
    assert_eq!(
        state.sites_at(center).count(),
        1,
        "a restored stock site is the default type in a Phobos game"
    );
}

#[test]
fn an_unlisted_rad_type_is_a_distinct_site_type() {
    // Native `RadType.Read<true>` calls FindOrAllocate: a name missing from
    // [RadiationTypes] gets its own type with the global parameters, so it
    // must not merge with the default Radiation field.
    let rules = rules_from(&format!("{GLOBALS}RadHasOwner=yes\n"));
    assert!(rules.phobos());
    let center = (14, 14);
    let mut state = RadiationState::default();
    let default_site = RadDetonation {
        rx: center.0,
        ry: center.1,
        rad_level: 20,
        spread: 2,
        rad_type: None,
        firing_house: None,
        invoker: None,
    };
    detonate(&mut state, &rules, default_site, 0);
    detonate(
        &mut state,
        &rules,
        det(center.0, center.1, 20, 2, "Unlisted", None, None),
        0,
    );
    let names: Vec<_> = state
        .sites_at(center)
        .map(|site| site.rad_type().unwrap_or(DEFAULT_RADIATION_TYPE))
        .collect();
    assert_eq!(names.len(), 2, "the unlisted type keeps its own site");
    assert!(names.contains(&DEFAULT_RADIATION_TYPE));
    assert!(names.contains(&"Unlisted"));
}

#[test]
fn a_long_rad_type_name_does_not_bind_a_truncated_catalog_entry() {
    // `FindOrAllocate` compares the full `RadType=` text with the stored
    // `Name[32]`, so this long request cannot be the listed entry even though
    // the listed name fills the whole stored payload.
    let short = "CustomRadiationTypeThatExceedsX";
    let long = "CustomRadiationTypeThatExceedsXAndMore";
    assert_eq!(
        short.len(),
        crate::rules::phobos_radiation::NAME_PAYLOAD_BYTES
    );
    let rules = rules_from(&format!(
        "[RadiationTypes]\n0=Radiation\n1={short}\n{GLOBALS}"
    ));
    assert!(rules.phobos());
    let mut state = RadiationState::default();
    detonate(&mut state, &rules, det(9, 9, 20, 1, short, None, None), 0);
    detonate(&mut state, &rules, det(9, 9, 20, 1, long, None, None), 0);
    assert_eq!(
        state.sites_at((9, 9)).count(),
        2,
        "the long name is a separate site type from the full-payload listed entry"
    );
    let site = state
        .sites_at((9, 9))
        .find(|site| site.rad_type() == Some(long))
        .expect("the long type keeps its own site");
    assert_eq!(
        site.rad_type(),
        Some(long),
        "the long name is the unlisted type's identity, not the short entry"
    );
}

#[test]
fn phobos_merge_reduces_a_site_above_the_type_level_max() {
    let rules = rules_from(&format!(
        "[RadiationTypes]\n0=Toxic\n{GLOBALS}\
         [Toxic]\nRadLevelMax=10\n"
    ));
    let center = (7, 7);
    let mut state = RadiationState::default();
    detonate(
        &mut state,
        &rules,
        det(center.0, center.1, 100, 1, "Toxic", None, None),
        0,
    );
    let id = state.sites_at(center).next().unwrap().id;
    state.sites.get_mut(&id).unwrap().level = 50;
    detonate(
        &mut state,
        &rules,
        det(center.0, center.1, 5, 1, "Toxic", None, None),
        0,
    );
    assert_eq!(
        state.sites_at(center).next().unwrap().level,
        10,
        "native takes min(5, 10 - 50) and keeps the level at the cap"
    );
}

#[test]
fn phobos_spread_drops_a_retained_stock_cell_total() {
    // A converted retail save carries CellClass F0 totals. Phobos reads only
    // per-site slots, so a new Phobos field must not resurrect the old total
    // when its own slot leaves the cell.
    let rules = rules_from(&format!("{GLOBALS}RadHasOwner=yes\n"));
    let center = (5, 5);
    let mut state = RadiationState::default();
    state.cells.insert(center, 9.0);
    detonate(
        &mut state,
        &rules,
        det(center.0, center.1, 20, 1, "Radiation", None, None),
        0,
    );
    assert!(state.cells.is_empty(), "the Phobos field owns the cell now");
    state.sites.clear();
    state.creation_order.clear();
    state.site_cells.clear();
    assert_eq!(
        state.cell_level(center),
        0.0,
        "expiring the Phobos site leaves no stock ghost"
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

    // Half faded, the site is worth `10 x 100 / 200 = 5`. The cap counts that
    // remainder, so the shot adds `min(4, 10 - 5) = 4`, then `min(8, 10 - 4)`.
    let mut frame = 0;
    for (remaining, rad_level, merged) in [(100, 4, 9), (90, 8, 10)] {
        while state.site_at(center).unwrap().remaining > remaining {
            frame += 1;
            state.tick_decay(frame, &rules, None, &mut Vec::new());
        }
        detonate(
            &mut state,
            &rules,
            det(center.0, center.1, rad_level, 1, "Toxic", None, None),
            frame,
        );
        let merged_site = state.site_at(center).unwrap();
        assert_eq!(merged_site.level(), merged);
        assert_eq!(merged_site.duration(), merged * 20);
        assert_eq!(state.cell_site_levels(center).next().unwrap().1, merged);
    }
}

/// The outer cells of a field show it: the center is at `RadLevelMax=` either
/// way. The next decay sets every cell by the site's own level again.
#[test]
fn a_merged_field_adds_up_in_a_recording_until_its_next_decay() {
    use crate::rules::cncnet_client::CncnetClient;
    use crate::rules::recording_rules::RecordingRules;
    let outer = (6, 4);
    let mut levels = Vec::new();
    for client in [None, Some(CncnetClient::V9_5_3), Some(CncnetClient::V9_5_4)] {
        let mut rules = rules_from(&format!("[RadiationTypes]\n0=Radiation\n{GLOBALS}"));
        rules.set_recording_for_test(client.map(RecordingRules::new));
        let mut state = RadiationState::default();
        let level = |state: &RadiationState, cell| state.cell_site_levels(cell).next().unwrap().1;
        detonate(
            &mut state,
            &rules,
            det(4, 4, 60, 3, "Radiation", None, None),
            0,
        );
        let first = level(&state, outer);
        detonate(
            &mut state,
            &rules,
            det(4, 4, 60, 3, "Radiation", None, None),
            0,
        );
        let merged = level(&state, outer);
        assert_eq!(state.site_at((4, 4)).unwrap().level(), 100);
        assert_eq!(level(&state, (4, 4)), 100, "{client:?}");
        for frame in 1..=11 {
            state.tick_decay(frame, &rules, None, &mut Vec::new());
        }
        levels.push((first, merged, level(&state, outer)));
    }
    let (first, merged, decayed) = levels[0];
    assert!(0 < first && first < merged && decayed < first + merged);
    assert_eq!(levels[1], (first, first + merged, decayed));
    assert_eq!(levels[2], levels[1]);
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
        state.deployment_site_level((4, 4), 2, Some("Toxic"), &rules),
        0,
        "CellExt::RadSites only holds sites based on the queried cell"
    );
    assert_eq!(
        state.deployment_site_level((6, 6), 2, Some("Toxic"), &rules),
        0,
        "a cell outside the site's square has no RadSites entry"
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
fn a_center_outside_the_map_does_not_create_a_site_or_consume_an_id() {
    let rules = rules_from(&format!("[RadiationTypes]\n0=Radiation\n{GLOBALS}"));
    let terrain = crate::map::resolved_terrain::test_flat_ground_grid(16);
    let mut state = RadiationState::default();
    state.apply_detonation(
        det(16, 4, 20, 2, "Radiation", None, None),
        0,
        "temperate",
        &rules,
        Some(&terrain),
        &mut Vec::new(),
    );
    assert!(state.sites.is_empty());
    assert_eq!(
        state.next_site_id(),
        0,
        "the rejected center allocates nothing"
    );
}

#[test]
fn a_dead_phobos_site_drops_a_retained_stock_cell_total() {
    let rules = rules_from(&format!("[RadiationTypes]\n0=Radiation\n{GLOBALS}"));
    let mut state = RadiationState::default();
    detonate(
        &mut state,
        &rules,
        det(3, 3, 1, 1, "Radiation", None, None),
        0,
    );
    // A converted save can still carry the stock F0 total under the same
    // cell as the per-site slot.
    state.cells.insert((3, 3), 9.0);
    let mut deltas = Vec::new();
    for frame in 1..=200 {
        state.tick_decay(frame, &rules, None, &mut deltas);
    }
    assert!(state.sites.is_empty());
    assert_eq!(state.cell_level((3, 3)), 0.0);
}

#[test]
fn phobos_deploy_guard_reads_what_is_left_of_the_site() {
    let mut rules = rules_from(&format!("[RadiationTypes]\n0=Radiation\n{GLOBALS}"));
    let center = (3, 3);
    let mut state = RadiationState::default();
    detonate(
        &mut state,
        &rules,
        det(center.0, center.1, 20, 2, "Radiation", None, None),
        0,
    );
    let mut deltas = Vec::new();
    for frame in 1..=100 {
        state.tick_decay(frame, &rules, None, &mut deltas);
    }
    let site = state.site_at(center).expect("the field is still alive");
    assert_eq!(RadiationState::current_site_level(site), 10);
    for (ares, level) in [(true, 10), (false, 20)] {
        rules.set_ares_for_test(ares);
        assert_eq!(
            state.deployment_site_level(center, 2, Some("Radiation"), &rules),
            level,
            "what the deploy check reads (Ares {ares})"
        );
    }
}

#[test]
fn stock_save_keeps_the_allocator_position_after_a_higher_id_was_removed() {
    let rules = rules_from(GLOBALS);
    let mut state = RadiationState::default();
    detonate(
        &mut state,
        &rules,
        det(4, 4, 20, 1, "Radiation", None, None),
        0,
    );
    detonate(
        &mut state,
        &rules,
        det(9, 9, 20, 1, "Radiation", None, None),
        0,
    );
    assert_eq!(state.sites().count(), 2);
    assert!(state.sites().all(|site| site.rad_type().is_none()));

    let retired = state.sites.keys().next_back().copied().unwrap();
    state.sites.remove(&retired);
    state.creation_order.retain(|id| *id != retired);
    let next_before = state.next_site_id();
    assert_eq!(next_before, 3, "IDs 1 and 2 were allocated");

    let bytes = crate::util::save_codec::serialize(&state).unwrap();
    let restored: RadiationState = crate::util::save_codec::deserialize(&bytes).unwrap();
    assert_eq!(restored.sites().count(), 1);
    assert_eq!(
        restored.next_site_id(),
        next_before,
        "a stock save carries its identity allocator, including retired IDs"
    );
}

#[test]
fn cell_level_and_iter_cells_prefer_site_slots_over_a_retained_stock_total() {
    let mut state = RadiationState::default();
    state.cells.insert((3, 3), 9.0);
    state.cells.insert((5, 5), 2.0);
    state.site_cells.insert(
        (3, 3),
        std::collections::BTreeMap::from([(RadSiteId(7), 4)]),
    );

    assert_eq!(state.cell_level((3, 3)), 4.0);
    assert_eq!(
        state.iter_cells().collect::<Vec<_>>(),
        vec![((3, 3), 4.0), ((5, 5), 2.0)],
        "the site-cell view must not add a stale stock total twice, and \
         stock-only cells remain visible"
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
    let previous = previous_radiation_layout();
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

#[test]
fn a_phobos_load_moves_a_converted_stock_field_into_site_levels() {
    // A v0.4.7 save keeps a stock field: an untyped site whose levels live in
    // the CellClass totals, beside any residual total a dead site left.
    let stock = rules_from(GLOBALS);
    let center = (5, 5);
    let mut state = RadiationState::default();
    detonate(
        &mut state,
        &stock,
        det(center.0, center.1, 50, 1, "Radiation", None, None),
        0,
    );
    let mut deltas = Vec::new();
    for frame in 1..=25 {
        state.tick_decay(frame, &stock, None, &mut deltas);
    }
    state.cells.insert((20, 20), 0.5);
    let previous = previous_radiation_layout();
    let old = crate::util::save_codec::serialize_previous(&state, &previous).unwrap();
    let (mut converted, _) = crate::util::save_codec::deserialize_previous::<RadiationState>(
        &old,
        previous,
        &mut Vec::new(),
    )
    .unwrap();
    assert!(converted.site_cells.is_empty());
    assert!(converted.site_at(center).unwrap().rad_type().is_none());

    let mut kept = converted.clone();
    kept.adopt_stock_fields_for_phobos(&stock, None);
    assert_eq!(
        kept.cells, converted.cells,
        "the switch off keeps the stock field"
    );
    assert!(kept.site_cells.is_empty());
    assert!(kept.site_at(center).unwrap().rad_type().is_none());

    let phobos = rules_from(&format!("[RadiationTypes]\n0=Radiation\n{GLOBALS}"));
    converted.adopt_stock_fields_for_phobos(&phobos, None);
    assert!(
        converted.cells.is_empty(),
        "no Phobos path reads a CellClass total"
    );
    let site = converted.site_at(center).unwrap().clone();
    assert_eq!(site.rad_type(), Some("Radiation"));
    // RadLevelDelay=10 with 475 frames left: the slots Phobos' level update
    // writes with 47 of the site's 50 level steps ahead.
    assert_eq!(site.remaining(), 475);
    for_each_square_cell(center, site.spread(), FALLBACK_BOUNDS, |cell| {
        assert_eq!(
            stored_site_level(&converted.site_cells, cell, site.id()),
            phobos_cell_step(&site, None, cell, 47),
            "{cell:?}"
        );
    });
    assert_eq!(converted.cell_level(center), 47.0);

    // From then on the field fades a level step at a time and leaves nothing
    // when its lifetime ends.
    let mut level = converted.cell_level(center);
    let mut drops = 0;
    for frame in 26..=500 {
        converted.tick_decay(frame, &phobos, None, &mut deltas);
        let next = converted.cell_level(center);
        assert!(next <= level, "frame {frame}: {next} > {level}");
        drops += usize::from(next < level);
        level = next;
    }
    assert_eq!(drops, 47);
    assert!(
        converted.is_empty(),
        "the expired site takes its slots along"
    );
}

#[test]
fn a_phobos_load_keeps_existing_slots_and_the_dummy_cell() {
    let stock = rules_from(GLOBALS);
    let phobos = rules_from(&format!("[RadiationTypes]\n0=Radiation\n{GLOBALS}"));

    // A field a Phobos game wrote is already in that form.
    let mut native = RadiationState::default();
    detonate(
        &mut native,
        &phobos,
        det(5, 5, 20, 1, "Radiation", None, None),
        0,
    );
    let (generation, slots) = (native.generation(), native.site_cells.clone());
    native.adopt_stock_fields_for_phobos(&phobos, None);
    assert_eq!(
        (native.generation(), &native.site_cells),
        (generation, &slots),
        "a Phobos-written field passes through unchanged"
    );

    // A main build before this conversion existed merged a Phobos detonation
    // into a converted stock site: the site has slots but no bound type.
    let mut merged = RadiationState::default();
    detonate(
        &mut merged,
        &stock,
        det(5, 5, 20, 1, "Radiation", None, None),
        0,
    );
    detonate(
        &mut merged,
        &phobos,
        det(5, 5, 20, 1, "Radiation", None, None),
        3,
    );
    let id = merged.site_at((5, 5)).unwrap().id();
    assert!(merged.site(id).unwrap().rad_type().is_none());
    let slots = merged.site_cells.clone();
    assert!(!slots.is_empty());
    merged.adopt_stock_fields_for_phobos(&phobos, None);
    assert_eq!(merged.site(id).unwrap().rad_type(), Some("Radiation"));
    assert_eq!(merged.site_cells, slots, "the merge's slots stay");

    // v0.4.7 created a site without checking its center against the map, and
    // a lookup that misses the map stamps the shared Dummy cell. The
    // conversion leaves the Dummy as the load left it.
    let terrain = crate::map::resolved_terrain::test_grid(
        8,
        8,
        crate::map::resolved_terrain::test_clear_cell,
    );
    let mut off_map = RadiationState::default();
    detonate(
        &mut off_map,
        &stock,
        det(20, 20, 20, 15, "Radiation", None, None),
        0,
    );
    let dummy = terrain.shared_cell_dummy();
    let fresh = dummy.state_words();
    cell_distance_leptons(Some(&terrain), (30, 30), (5, 5));
    let loaded = dummy.state_words();
    assert_ne!(loaded, fresh, "a lookup off the map stamps the Dummy");
    off_map.adopt_stock_fields_for_phobos(&phobos, Some(&terrain));
    assert_eq!(
        off_map.site_at((20, 20)).unwrap().rad_type(),
        Some("Radiation")
    );
    assert_eq!(dummy.state_words(), loaded);
}

#[test]
fn converted_stock_save_keeps_creation_order_in_cell_slots() {
    let stock = rules_from(GLOBALS);
    let first_center = (8, 8);
    let second_center = (6, 6);
    let cell = (7, 7);
    let mut state = RadiationState::default();
    detonate(
        &mut state,
        &stock,
        det(
            first_center.0,
            first_center.1,
            20,
            2,
            "Radiation",
            None,
            None,
        ),
        0,
    );
    detonate(
        &mut state,
        &stock,
        det(
            second_center.0,
            second_center.1,
            30,
            2,
            "Radiation",
            None,
            None,
        ),
        0,
    );
    let (first_id, second_id) = (
        state.site_at(first_center).unwrap().id(),
        state.site_at(second_center).unwrap().id(),
    );
    assert!(first_id < second_id);

    let previous = previous_radiation_layout();
    let old = crate::util::save_codec::serialize_previous(&state, &previous).unwrap();
    let mut missing = Vec::new();
    let (mut converted, rest) = crate::util::save_codec::deserialize_previous::<RadiationState>(
        &old,
        previous,
        &mut missing,
    )
    .unwrap();
    assert!(rest.is_empty());
    assert_eq!(converted.site_at(first_center).unwrap().id(), first_id);
    assert_eq!(converted.site_at(second_center).unwrap().id(), second_id);
    assert!(converted.site_cells.is_empty());

    let phobos = rules_from(&format!("[RadiationTypes]\n0=Radiation\n{GLOBALS}"));
    converted.adopt_stock_fields_for_phobos(&phobos, None);
    let expected = [(first_id, 20), (second_id, 30)].map(|(id, _)| {
        let site = converted.site(id).unwrap();
        (
            id,
            phobos_cell_step(site, None, cell, site.remaining() / 10),
        )
    });
    assert!(
        expected.iter().all(|(_, level)| *level > 0),
        "both overlapping sites contribute to the shared cell"
    );
    assert_eq!(
        converted.cell_site_levels(cell).collect::<Vec<_>>(),
        expected,
        "converted IDs and cell slots follow saved creation order, not center-map order"
    );
}

#[test]
fn zero_step_one_frame_site_decays_and_retires_in_same_tick() {
    let rules = rules_from(&format!(
        "[RadiationTypes]\n0=OneFrame\n{GLOBALS}\
         [OneFrame]\nRadDurationMultiple=0\nRadLevelDelay=1\nRadLevelMax=100\n"
    ));
    let center = (6, 6);
    let mut state = RadiationState::default();
    let mut deltas = Vec::new();
    state.apply_detonation(
        det(center.0, center.1, 20, 1, "OneFrame", None, None),
        0,
        "temperate",
        &rules,
        None,
        &mut deltas,
    );
    let (id, duration, level_steps) = {
        let site = state.site_at(center).expect("one-frame site exists");
        (site.id(), site.duration(), site.level_steps())
    };
    assert_eq!((duration, level_steps), (0, 0));
    assert!(state.cell_site_levels(center).next().is_some());
    deltas.clear();

    state.tick_decay(1, &rules, None, &mut deltas);
    assert!(
        state.is_empty(),
        "RadLevelDelay=1 expires and retires the site on the same tick"
    );
    assert_eq!(state.cell_level(center), 0.0);
    assert_eq!(deltas.len(), 1);
    assert_eq!((deltas[0].site, deltas[0].center), (id, center));
    assert!(deltas[0].source.is_none());
}
