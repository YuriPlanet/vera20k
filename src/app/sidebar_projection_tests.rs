//! Production rules/admission -> retained strip -> displayed/clicked identity.
//! Native ordering goldens are separate from the bounded admission fixture.

use std::collections::{HashMap, HashSet};
use std::fmt::Write;

use serde_json::Value;

use super::sidebar_projection::{SidebarModel, SidebarProjectionState, cameo_candidates};
use crate::assets::csf_file::{CsfFile, test_csf};
use crate::rules::ruleset::RuleSet;
use crate::sim::house_state::HouseState;
use crate::sim::intern::InternedId;
use crate::sim::production::{BuildOption, all_build_options_for_owner};
use crate::sim::world::{LifecycleOutput, Simulation};
use crate::ui::sidebar::cameo_order::{Cameo, CameoId, CameoReconcile};
use crate::ui::sidebar::gadget_flash::SidebarGadgetState;
use crate::ui::sidebar::{
    ArmedSidebarEntry, SidebarAction, SidebarChromeLayoutSpec, SidebarTab, SidebarView,
    build_sidebar_view_with_spec, hit_test_item,
};
use crate::util::save_codec;

/// The presentation frame of `sim` as `owner` sees it: the sidebar reads its
/// cameo answers from the frame's local player.
fn frame_for(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
) -> crate::app::presentation::frame::PresentationFrame {
    let mut sim = sim.clone();
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(owner));
    crate::app::presentation::frame::PresentationFrame::of_test(&sim, rules)
}

impl SidebarModel {
    /// Strip/projection fixtures below supply their admitted identities;
    /// real Building admission is exercised separately through production.
    pub(super) fn reconcile_fixture(
        &mut self,
        owner: InternedId,
        candidates: &[Cameo],
        rows: usize,
        ares: bool,
    ) -> CameoReconcile {
        let additions: Vec<_> = candidates
            .iter()
            .filter_map(|item| match item.id {
                CameoId::Object(id) if item.available => Some(id),
                _ => None,
            })
            .collect();
        for &type_id in &additions {
            self.apply_lifecycle_output(
                &LifecycleOutput::SidebarConstructionOption { owner, type_id },
                Some(owner),
                ares,
            );
        }
        self.reconcile_cameos(owner, candidates, rows, &additions, ares)
    }
}

fn world(rules: &RuleSet, factories: &[&str]) -> (Simulation, InternedId) {
    let mut sim = Simulation::with_seed(0x6A84_2000);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let owner = sim.intern("Americans");
    let mut house = HouseState::new(owner, 0, None, true, 50_000, 10);
    house.project_country_mults(rules, sim.interner());
    sim.houses_mut_for_test().register(house);
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(owner));
    crate::sim::arena_fixture::flat_ground(&mut sim, rules);
    for (index, name) in factories.iter().enumerate() {
        let x = 4 + (index % 4) as u16 * 7;
        let y = 4 + (index / 4) as u16 * 7;
        sim.spawn_object(name, "Americans", x, y, 0, rules)
            .unwrap_or_else(|| panic!("place sidebar fixture factory {name}"));
    }
    (sim, owner)
}

#[test]
fn superweapon_money_cameo_refresh_tracks_wallet_without_membership_rebuild() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(
            "[Countries]\n0=Americans\n[SuperWeaponTypes]\n0=Paid\n[Paid]\nType=PsychicReveal\nMoney.Amount=-50001\n"
        ), &crate::rules::ini_parser::IniFile::empty(),
    ).unwrap();
    let (mut sim, owner) = world(&rules, &[]);
    let id = sim.interner().get("Paid").unwrap();
    let mut instance = crate::sim::superweapon::SuperWeaponInstance::new(id, owner, 0);
    instance.set_is_active_for_test(true);
    instance.set_is_ready_for_test(true);
    sim.super_weapons_mut_for_test()
        .entry(owner)
        .or_default()
        .insert(id, instance);
    let supers = crate::sim::superweapon::superweapon_views_for_owner(&sim, &rules, &owner);
    let mut projection = SidebarProjectionState::default();
    let candidates = cameo_candidates(&sim, &rules, None, owner, &[], &supers);
    projection.model.reconcile_fixture(owner, &candidates, 4, true);
    let mut view = build_sidebar_view_with_spec(
        SidebarChromeLayoutSpec::stock(),
        crate::ui::sidebar::SidebarFrame::native(800, 600),
        SidebarTab::Defense,
        50_000,
        0,
        0,
        None,
        &[],
        &[],
        &[],
        None,
        Some(sim.interner()),
        &supers,
        &SidebarGadgetState::new(),
        None,
        None,
        None,
        None,
        [None; 2],
        projection.model.cameo_strips(),
    );
    assert_eq!(view.items.len(), 1);
    assert!(!view.items[0].enabled);
    let order = projection.model.cameo_strips().saved_identities();
    sim.houses_mut_for_test()
        .get_mut(&owner)
        .unwrap()
        .economy_mut_for_test()
        .add_credits(1);
    let before = sim.state_hash();
    projection.model.apply_cameo_draw_state(
        &mut view,
        &sim,
        &frame_for(&sim, &rules, owner),
        &rules,
        owner,
        None,
    );
    assert!(view.items[0].enabled);
    assert!(view.items[0].is_ready);
    assert_eq!(sim.state_hash(), before);
    sim.houses_mut_for_test()
        .get_mut(&owner)
        .unwrap()
        .economy_mut_for_test()
        .add_credits(-1);
    projection.model.apply_cameo_draw_state(
        &mut view,
        &sim,
        &frame_for(&sim, &rules, owner),
        &rules,
        owner,
        None,
    );
    assert!(!view.items[0].enabled);
    assert!(view.items[0].is_ready);
    assert_eq!(projection.model.cameo_strips().saved_identities(), order);
}

/// The view revision is the redraw gate's sidebar input: an equal view
/// republished by the per-pass gadget refresh keeps it, any change moves it.
#[test]
fn only_a_changed_view_moves_the_view_revision() {
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini("[Countries]\n0=Americans\n"),
        &crate::rules::ini_parser::IniFile::empty(),
    )
    .unwrap();
    let (sim, owner) = world(&rules, &[]);
    let options = all_build_options_for_owner(&sim, &rules, "Americans");
    let mut projection = SidebarProjectionState::default();
    projection.model.reconcile_fixture(owner, &[], 4, false);
    let drawn = view(&sim, &options, &projection, SidebarTab::Building, 600.0);
    projection.replace_view(Some(drawn.clone()));
    let first = projection.view_revision();
    let placement = projection.placement_revision();
    projection.replace_view(Some(drawn.clone()));
    assert_eq!(projection.view_revision(), first);
    let mut richer = drawn;
    richer.credits += 25;
    projection.replace_view(Some(richer.clone()));
    let second = projection.view_revision();
    assert_ne!(second, first);
    assert_eq!(projection.placement_revision(), placement);
    richer.scroll_down_button.disabled = !richer.scroll_down_button.disabled;
    projection.replace_view(Some(richer));
    assert_ne!(projection.placement_revision(), placement);
    let third = projection.view_revision();
    projection.replace_view(None);
    assert_ne!(projection.view_revision(), third);
}

/// A render notes the revision of the view it drew and reads that view
/// back from the projection: found while it stands, gone once replaced.
#[test]
fn a_noted_view_revision_finds_its_view_until_it_changes() {
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini("[Countries]\n0=Americans\n"),
        &crate::rules::ini_parser::IniFile::empty(),
    )
    .unwrap();
    let (sim, owner) = world(&rules, &[]);
    let options = all_build_options_for_owner(&sim, &rules, "Americans");
    let mut projection = SidebarProjectionState::default();
    projection.model.reconcile_fixture(owner, &[], 4, false);
    let mut drawn = view(&sim, &options, &projection, SidebarTab::Building, 600.0);
    projection.replace_view(Some(drawn.clone()));
    let noted = projection.view_revision();
    assert_eq!(projection.view_at(noted), Some(&drawn));
    drawn.credits += 25;
    projection.replace_view(Some(drawn));
    assert_eq!(projection.view_at(noted), None);
    assert!(projection.view_at(projection.view_revision()).is_some());
}

/// The per-pass gadget refresh keeps a view built from the same inputs,
/// strips and Factory links; a change to any of them builds it again.
#[test]
fn a_built_view_holds_only_while_its_inputs_and_strips_hold() {
    use super::sidebar_projection::{SidebarSimInputs, SidebarViewInputs};
    use std::sync::Arc;
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini("[Countries]\n0=Americans\n"),
        &crate::rules::ini_parser::IniFile::empty(),
    )
    .unwrap();
    let (sim, owner) = world(&rules, &[]);
    let options = all_build_options_for_owner(&sim, &rules, "Americans");
    let mut projection = SidebarProjectionState::default();
    projection.model.reconcile_fixture(owner, &[], 4, false);
    let kept = Arc::new(SidebarSimInputs::derive(
        &sim,
        &rules,
        "Americans",
        &Default::default(),
    ));
    let inputs = |sim: &Arc<SidebarSimInputs>, tab| SidebarViewInputs {
        spec: SidebarChromeLayoutSpec::stock(),
        frame: crate::ui::sidebar::SidebarFrame::native(800, 600),
        tab,
        credits: 50_000,
        sim: Arc::clone(sim),
        button_sizes: [None; 7],
        armed: None,
        supers: Vec::new(),
        gadgets: SidebarGadgetState::new(),
        grids: Vec::new(),
    };
    let drawn = view(&sim, &options, &projection, SidebarTab::Building, 600.0);
    projection.replace_built_view(drawn, inputs(&kept, SidebarTab::Building));
    assert!(projection.view_holds_for(&inputs(&kept, SidebarTab::Building)));
    assert!(!projection.view_holds_for(&inputs(&kept, SidebarTab::Defense)));
    let derived = Arc::new(SidebarSimInputs::derive(
        &sim,
        &rules,
        "Americans",
        &Default::default(),
    ));
    assert!(!projection.view_holds_for(&inputs(&derived, SidebarTab::Building)));
    projection.model.set_scroll_row(SidebarTab::Building, 1);
    assert!(!projection.view_holds_for(&inputs(&kept, SidebarTab::Building)));
}

fn view(
    sim: &Simulation,
    options: &[BuildOption],
    projection: &SidebarProjectionState,
    tab: SidebarTab,
    height: f32,
) -> SidebarView {
    view_with_gadgets(
        sim,
        options,
        projection,
        tab,
        height,
        &SidebarGadgetState::new(),
    )
}

fn view_with_gadgets(
    sim: &Simulation,
    options: &[BuildOption],
    projection: &SidebarProjectionState,
    tab: SidebarTab,
    height: f32,
    gadgets: &SidebarGadgetState,
) -> SidebarView {
    build_sidebar_view_with_spec(
        SidebarChromeLayoutSpec::stock(),
        crate::ui::sidebar::SidebarFrame::native(800, height as u32),
        tab,
        50_000,
        1_000,
        0,
        None,
        &[],
        options,
        &[],
        None,
        Some(sim.interner()),
        &[],
        gadgets,
        None,
        None,
        None,
        None,
        [None; 2],
        projection.model.cameo_strips(),
    )
}

#[test]
fn retail_ready_buildings_flash_retained_tabs_and_stop_after_cancel() {
    use crate::sim::production::{self, ProductionCategory};
    for ares_way in [false, true] {
        let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
        let Some(retail) =
            crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
        else {
            return;
        };
        let rules = &retail.rules;
        let (mut sim, owner) = world(rules, &["GACNST", "GAPOWR", "GAPILE"]);
        let options = all_build_options_for_owner(&sim, rules, "Americans");
        let candidates = cameo_candidates(&sim, rules, None, owner, &options, &[]);
        let mut projection = SidebarProjectionState::default();
        projection.model.reconcile_fixture(owner, &candidates, 1, false);
        for kind in ["GAPOWR", "GAPILL"] {
            assert!(
                production::enqueue_by_type(
                    &mut sim,
                    rules,
                    "Americans",
                    kind,
                    &mut crate::sim::world::FrameEffects::default(),
                    false
                )
                .is_ok()
            );
        }
        for output in sim.take_lifecycle_outputs_for_test() {
            projection.model.apply_lifecycle_output(&output, Some(owner), ares_way);
        }
        projection.model.reconcile_factory_links(&sim, owner);
        assert_eq!(
            projection.model.ready_building_tabs(
                &sim,
                &frame_for(&sim, RuleSet::empty_for_test(), owner),
                owner
            ),
            [false; 2]
        );
        for category in [ProductionCategory::Building, ProductionCategory::Defense] {
            assert!(
                sim.production_mut_for_test()
                    .factories_mut_for_test()
                    .test_arm_ready(owner, category)
            );
        }
        let ready = projection.model.ready_building_tabs(
            &sim,
            &frame_for(&sim, RuleSet::empty_for_test(), owner),
            owner,
        );
        assert_eq!(ready, [true; 2]);
        assert_eq!(
            SidebarModel::default().ready_building_tabs(
                &sim,
                &frame_for(&sim, RuleSet::empty_for_test(), owner),
                owner
            ),
            [false; 2]
        );
        let foreign_owner = sim.intern("Russians");
        assert_eq!(
            projection.model.ready_building_tabs(
                &sim,
                &frame_for(&sim, RuleSet::empty_for_test(), foreign_owner),
                foreign_owner
            ),
            [false; 2]
        );

        let mut gadgets = SidebarGadgetState::default();
        gadgets.update_tab_flashes(10, 10, [ready[0], ready[1], false, false]);
        // Flashing belongs to every retained strip, including the tabs whose
        // cameos are absent from the current view. Both active and inactive
        // buttons consume the pulsing state through the production view builder.
        let other_tab = view_with_gadgets(
            &sim,
            &options,
            &projection,
            SidebarTab::Vehicle,
            480.0,
            &gadgets,
        );
        assert_eq!(other_tab.tabs[0].frame_index, 3);
        assert_eq!(other_tab.tabs[1].frame_index, 3);
        let building_tab = view_with_gadgets(
            &sim,
            &options,
            &projection,
            SidebarTab::Building,
            480.0,
            &gadgets,
        );
        assert_eq!(building_tab.tabs[0].frame_index, 4);
        gadgets.update_tab_flashes(19, 29, [true, true, false, false]);
        let normal = view_with_gadgets(
            &sim,
            &options,
            &projection,
            SidebarTab::Building,
            480.0,
            &gadgets,
        );
        assert_eq!(normal.tabs[0].frame_index, 1);
        assert_eq!(normal.tabs[1].frame_index, 0);

        for (kind, expected) in [("GAPOWR", [false, true]), ("GAPILL", [false, false])] {
            assert!(production::cancel_production_for_owner(
                &mut sim,
                rules,
                "Americans",
                production::ProductionCancellation::Type {
                    type_id: kind.into(),
                    naval: false
                },
                false,
                &mut crate::sim::world::FrameEffects::default()
            ));
            assert_eq!(
                projection.model.ready_building_tabs(
                    &sim,
                    &frame_for(&sim, RuleSet::empty_for_test(), owner),
                    owner
                ),
                expected
            );
        }
        gadgets.update_tab_flashes(1, 30, [false; 4]);
        assert!(!gadgets.tab_flashes[0].is_active());
        assert!(!gadgets.tab_flashes[1].is_active());
    }
}

/// A placed building is off the tab's hands.
///
/// Native clears the retained reference on the abandon tail, and that tail does
/// not run for a placement: `complete_placement` has already released the
/// factory's object, so the cancel that follows answers `NoMatch` and no
/// `ProductionFactoryAbandoning` is emitted. The slot then names the *placed*
/// building, and the Q/W tab commands handed it back to
/// `Begin_Building_Placement` — the wishlist's "已托管建造完成的建筑仍会被
/// 快捷键触发摆放".
///
/// The tab's live answer is the factory's, not the slot's: a building the
/// factory no longer holds is on the map.
#[test]
fn a_building_the_factory_no_longer_holds_is_not_ready_for_its_tab() {
    use crate::sim::production::ProductionCategory;
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(
            "[Countries]\n0=Americans\n[BuildingTypes]\n0=GACNST\n1=GAPOWR\n\
             [GACNST]\nBuildCat=Resource\nFoundation=3x3\nStrength=1000\n\
             [GAPOWR]\nBuildCat=Resource\nFoundation=2x2\nStrength=750\nPower=200\n",
        ),
        &crate::rules::ini_parser::IniFile::empty(),
    )
    .expect("a two-building ruleset");
    let (mut sim, owner) = world(&rules, &["GACNST"]);
    let options = all_build_options_for_owner(&sim, &rules, "Americans");
    let candidates = cameo_candidates(&sim, &rules, None, owner, &options, &[]);
    let mut projection = SidebarProjectionState::default();
    projection.reconcile_fixture(owner, &candidates, 1);

    // A completed power plant is published as the tab's ready building, then
    // placed: the entity lives on the map and no factory holds it.
    let plant = sim
        .spawn_object("GAPOWR", "Americans", 20, 6, 255, &rules)
        .expect("a power plant");
    projection.apply_lifecycle_output(
        &crate::sim::world::LifecycleOutput::ProductionBuildingReady {
            owner,
            category: ProductionCategory::Building,
            stable_id: plant,
        },
        Some(owner),
    );
    assert!(
        projection
            .ready_building_for_tab(&sim, owner, SidebarTab::Building)
            .is_none(),
        "a building the factory no longer holds is not a ready building: the tab \
         must not hand it back to placement"
    );
}

fn native_context_world(context: &Value) -> (Simulation, RuleSet, InternedId, CsfFile) {
    let types: Vec<_> = context["types"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| !matches!(item["kind"].as_i64().unwrap(), 31 | 32 | 57))
        .collect();
    let factories = [
        ("TESTBUILD", "BuildingType"),
        ("TESTINF", "InfantryType"),
        ("TESTUNIT", "UnitType"),
        ("TESTAIR", "AircraftType"),
    ];
    let mut ini =
        String::from("[Countries]\n0=Americans\n[Sides]\nGDI=Americans\n[Americans]\nSide=GDI\n");
    for (kind, section) in [
        (7, "BuildingTypes"),
        (16, "InfantryTypes"),
        (40, "VehicleTypes"),
        (3, "AircraftTypes"),
    ] {
        writeln!(ini, "[{section}]").unwrap();
        for (index, item) in types.iter().filter(|item| item["kind"] == kind).enumerate() {
            writeln!(ini, "{index}={}", item["id"].as_str().unwrap()).unwrap();
        }
        if kind == 7 {
            for (index, (name, _)) in factories.iter().enumerate() {
                writeln!(ini, "{}={name}", index + 100).unwrap();
            }
        }
    }
    let mut labels = Vec::new();
    for item in &types {
        let id = item["id"].as_str().unwrap();
        let label = format!("CAMEO:{id}");
        labels.push((label.clone(), item["ui_name"].as_str().unwrap().to_string()));
        writeln!(
            ini,
            "[{id}]\nName=Internal {id}\nUIName={label}\nOwner=Americans\n\
             Strength=100\nCost={}\nTechLevel={}\nAIBasePlanningSide={}\n\
             ConsideredAircraft={}\nNaval={}\n",
            item["cost"],
            item["tech_level"],
            item["side"],
            item["considered_aircraft"],
            item["naval"],
        )
        .unwrap();
        if item["build_cat"] == 5 {
            writeln!(ini, "BuildCat=Combat").unwrap();
        }
    }
    for (name, kind) in factories {
        writeln!(
            ini,
            "[{name}]\nOwner=Americans\nFactory={kind}\nStrength=1000\nTechLevel=-1"
        )
        .unwrap();
    }
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&ini)).unwrap();
    let (sim, owner) = world(&rules, &factories.map(|(name, _)| name));
    let csf = test_csf(
        &labels
            .iter()
            .map(|(label, value)| (label.as_str(), value.as_str()))
            .collect::<Vec<_>>(),
    );
    (sim, rules, owner, csf)
}

fn native_history_world() -> (Simulation, RuleSet, InternedId, CsfFile, Value) {
    let corpus: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/sidebar_oracle/cameo_order.json",
    ))
    .unwrap();
    let history = &corpus["histories"][0];
    let (sim, rules, owner, csf) = native_context_world(history);
    // The tenth accepted ordinary insertion is the native complete roster
    // before supers, repricing or removals. Expected order is never computed
    // from the Rust comparator or an independent test sorting function.
    let expected = history["steps"][9]["order"].clone();
    (sim, rules, owner, csf, expected)
}

#[test]
fn trigger_duplicate_type_keeps_selected_cameo_kind_through_sidebar_projection() {
    use crate::rules::native_processing::RulesLayerStack;
    use crate::sim::production::ProductionCategory;
    use crate::sim::trigger_runtime::TriggerEffect;

    //6E4150 searches global construction chronology, not the projection's
    //I,V,A,B order.6AC5F0 then deliberately matches only the numeric index.
    let processed = RulesLayerStack::new(crate::sim::arena_fixture::clear_ground_ini(
        "[Countries]\n0=Americans\n[Sides]\nGDI=Americans\n[Americans]\nSide=GDI\n\
         [BuildingTypes]\n0=SHARED\n1=TESTBUILD\n2=TESTAIR\n\
         [VehicleTypes]\n0=SHARED\n[AircraftTypes]\n0=ORCA\n\
         [SHARED]\nOwner=Americans\nStrength=100\nCost=200\nTechLevel=1\n\
         [ORCA]\nOwner=Americans\nStrength=100\nCost=100\nTechLevel=1\nConsideredAircraft=yes\n\
         [TESTBUILD]\nOwner=Americans\nFactory=BuildingType\nStrength=1000\nTechLevel=-1\n\
         [TESTAIR]\nOwner=Americans\nFactory=AircraftType\nStrength=1000\nTechLevel=-1\n",
    ))
    .process()
    .unwrap();
    let rules = RuleSet::from_processed_rules(&processed).unwrap();
    let (mut sim, owner) = world(&rules, &["TESTBUILD", "TESTAIR"]);
    let options = all_build_options_for_owner(&sim, &rules, "Americans");
    let candidates = cameo_candidates(&sim, &rules, None, owner, &options, &[]);
    let mut projection = SidebarProjectionState::default();
    projection.model.reconcile_fixture(owner, &candidates, 3, false);
    let map = crate::map::map_file::MapFile::from_bytes(
        b"[Map]\nTheater=TEMPERATE\nSize=0,0,16,16\nLocalSize=0,0,16,16\n\
          [IsoMapPack5]\n1=DwALABwBAAIA/////wAAABEAAA==\n\
          [Triggers]\nFLASH=Americans,<none>,Flash,0,1,1,1,0\n\
          [Events]\nFLASH=1,13,0,0\n[Actions]\nFLASH=1,115,9,SHARED,0,0,0,0,100\n\
          [Tags]\nFLASHTAG=0,Flash,FLASH\n",
    )
    .unwrap();
    sim.session_mut_for_test().set_binary_frame_for_test(123);
    sim.initialize_trigger_definitions(&map, &Default::default(), None, None, None);
    sim.classify_map_triggers(&rules);
    let effects = sim.advance_triggers(
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let [
        TriggerEffect::FlashSidebarCameo {
            category,
            type_index,
            duration,
            frame,
        },
    ] = effects.as_slice()
    else {
        panic!("ordinary Event13 should emit one cameo pulse: {effects:?}");
    };
    projection.model.flash_cameo(
        *category,
        *type_index,
        *duration,
        *frame,
        sim.interner(),
        &rules,
    );
    projection.model.set_cameo_frame(*frame);
    let vehicle = view(&sim, &options, &projection, SidebarTab::Vehicle, 600.);
    assert_eq!(
        vehicle
            .items
            .iter()
            .filter(|item| item.flash_darkened)
            .map(|item| item.type_id.as_str())
            .collect::<Vec<_>>(),
        ["ORCA"],
        "selected Vehicle SHARED index0 must retain the native Aircraft collision"
    );
    let building = view(&sim, &options, &projection, SidebarTab::Building, 600.);
    assert!(building.items.iter().any(|item| item.type_id == "SHARED"));
    assert!(building.items.iter().all(|item| !item.flash_darkened));
    assert_eq!(
        (*category, *type_index, *duration, *frame),
        (ProductionCategory::Vehicle, 0, 100, 123)
    );
}

// The native insertion order and top row: Ares 3.0 inserts at its own
// lower bound (1002C2D0, hook 0x6A8710) and keeps the top cameo row after
// a removal (1002C660, hook 0x6AA600); see docs/ares-sidebar-ui-hooks.md.
#[test]
fn trigger_cameo_flash_reaches_view_and_survives_projection_save_lifecycle() {
    let native: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/sidebar_oracle/trigger_cameos.json",
    ))
    .unwrap();
    let (sim, rules, owner, csf) = native_context_world(&serde_json::json!({
        "current_side": 0, "types": native["catalog"]
    }));
    let options: Vec<_> = all_build_options_for_owner(&sim, &rules, "Americans")
        .into_iter()
        .filter(|item| sim.interner().resolve(item.type_id) != "UNLISTED")
        .collect();
    let candidates = cameo_candidates(&sim, &rules, Some(&csf), owner, &options, &[]);
    let mut projection = SidebarProjectionState::default();
    projection.model.reconcile_fixture(owner, &candidates, 3, false);
    let control = &native["flash_controls"][0];
    let requested = rules.object("HTNK").unwrap();
    projection.model.flash_cameo(
        crate::sim::production::category_for_object(requested),
        rules
            .type_array_index(requested.category, &requested.id)
            .unwrap(),
        control["duration"].as_i64().unwrap() as i32,
        control["frame"].as_i64().unwrap() as i32,
        sim.interner(),
        &rules,
    );
    projection.model.set_cameo_frame(control["frame"].as_i64().unwrap() as i32);
    // Projection key refresh must not clobber entry+88. Native's numeric-only
    // index collision flashes ORCA rather than the requested HTNK.
    projection.model.reconcile_fixture(owner, &candidates, 3, false);
    let vehicle_view = view(&sim, &options, &projection, SidebarTab::Vehicle, 600.);
    assert_eq!(
        vehicle_view
            .items
            .iter()
            .filter(|item| item.flash_darkened)
            .map(|item| item.type_id.as_str())
            .collect::<Vec<_>>(),
        ["ORCA"]
    );
    let saved = projection.model.saved_order().unwrap();
    let bytes = save_codec::serialize(&saved).unwrap();
    let saved: crate::sim::snapshot::SavedSidebarOrder = save_codec::deserialize(&bytes).unwrap();
    let restored =
        super::sidebar_projection::prepare_saved_order(Some(saved.clone()), &sim, &rules).unwrap();
    let mut loaded = SidebarProjectionState::default();
    loaded.model.restore_order(restored);
    loaded.model.set_cameo_frame(123);
    loaded.model.reconcile_fixture(owner, &candidates, 3, false);
    assert_eq!(loaded.model.saved_order(), Some(saved));
    assert!(
        view(&sim, &options, &loaded, SidebarTab::Vehicle, 600.)
            .items
            .iter()
            .any(|item| item.type_id == "ORCA" && item.flash_darkened)
    );
    let mut removed = candidates.clone();
    removed
        .iter_mut()
        .find(|item| item.id == CameoId::Object(sim.interner().get("ORCA").unwrap()))
        .unwrap()
        .available = false;
    loaded.model.apply_lifecycle_output(
        &LifecycleOutput::SidebarRecalculated { owner },
        Some(owner),
        false,
    );
    loaded.model.reconcile_fixture(owner, &removed, 3, false);
    loaded.model.apply_lifecycle_output(
        &LifecycleOutput::SidebarRecalculated { owner },
        Some(owner),
        false,
    );
    loaded.model.reconcile_fixture(owner, &candidates, 3, false);
    assert!(
        !view(&sim, &options, &loaded, SidebarTab::Vehicle, 600.)
            .items
            .iter()
            .any(|item| item.flash_darkened)
    );
    loaded.model.reset_cameo_seed();
    loaded.model.reconcile_fixture(owner, &candidates, 3, false);
    loaded.model.set_cameo_frame(123);
    assert!(
        !view(&sim, &options, &loaded, SidebarTab::Vehicle, 600.)
            .items
            .iter()
            .any(|item| item.flash_darkened)
    );
}

// The native insertion order and top row: Ares 3.0 inserts at its own
// lower bound (1002C2D0, hook 0x6A8710) and keeps the top cameo row after
// a removal (1002C660, hook 0x6AA600); see docs/ares-sidebar-ui-hooks.md.
#[test]
fn original_post_removal_scroll_reaches_view_and_hit_test() {
    let corpus: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/sidebar_oracle/cameo_order.json",
    ))
    .unwrap();
    let native = &corpus["recalculate_scroll"];
    let case = native["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["id"] == "twenty_six_slots_row1_remove19")
        .unwrap();
    let context = serde_json::json!({"current_side": 0, "types": native["types"]});
    let (sim, rules, owner, csf) = native_context_world(&context);
    let options: Vec<_> = all_build_options_for_owner(&sim, &rules, "Americans")
        .into_iter()
        .filter(|item| {
            case["initial_order"]
                .as_array()
                .unwrap()
                .iter()
                .any(|name| name.as_str().unwrap() == sim.interner().resolve(item.type_id))
        })
        .collect();
    let mut candidates = cameo_candidates(&sim, &rules, Some(&csf), owner, &options, &[]);
    let mut projection = SidebarProjectionState::default();
    projection.model.reconcile_fixture(owner, &candidates, 3, false);
    projection.model.set_scroll_row(SidebarTab::Vehicle, 1);
    for candidate in &mut candidates {
        let CameoId::Object(id) = candidate.id else {
            unreachable!()
        };
        candidate.available = !case["remove_ids"]
            .as_array()
            .unwrap()
            .iter()
            .any(|name| name.as_str().unwrap() == sim.interner().resolve(id));
    }
    projection.model.apply_lifecycle_output(
        &LifecycleOutput::SidebarRecalculated { owner },
        Some(owner),
        false,
    );
    projection.model.reconcile_fixture(owner, &candidates, 3, false);
    let view = view(&sim, &options, &projection, SidebarTab::Vehicle, 430.);
    assert_eq!(view.layout.side2_tile_count, 3);
    assert_eq!(
        view.scroll_rows,
        case["top_row_after"].as_u64().unwrap() as usize
    );
    let expected_first = case["order"][view.scroll_rows * 2].as_str().unwrap();
    assert_eq!(view.items[0].type_id, expected_first);
    assert!(matches!(
        hit_test_item(&view.items[0], false, false),
        SidebarAction::CameoPress { type_id, .. } if type_id == expected_first
    ));
}

#[test]
fn production_projection_uses_rule_side_category_flags_and_csf_utf16_inputs() {
    let corpus: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/sidebar_oracle/cameo_order.json",
    ))
    .unwrap();
    let context = &corpus["comparisons"];
    let (sim, rules, owner, csf) = native_context_world(context);
    let options = all_build_options_for_owner(&sim, &rules, "Americans");
    let candidates = cameo_candidates(&sim, &rules, Some(&csf), owner, &options, &[]);
    let keys: HashMap<_, _> = candidates
        .iter()
        .map(|item| {
            let CameoId::Object(id) = item.id else {
                panic!("ordinary type fixture")
            };
            (id, &item.key)
        })
        .collect();
    // Rules may have interned an ID with different display casing already.
    // Compare the native names through the identity owner, and require every
    // ordinary fixture type before excluding the seven superweapon types.
    let ordinary: HashMap<_, _> = context["types"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| !matches!(item["kind"].as_i64().unwrap(), 31 | 32 | 57))
        .map(|item| {
            let name = item["id"].as_str().unwrap();
            let id = sim
                .interner()
                .get(name)
                .unwrap_or_else(|| panic!("native ordinary type was not interned: {name}"));
            let key = keys
                .get(&id)
                .unwrap_or_else(|| panic!("native ordinary type was not projected: {name}"));
            (name, *key)
        })
        .collect();
    assert_eq!(ordinary.len(), 26);
    let mut compared = 0;
    for case in context["cases"].as_array().unwrap() {
        let left = case["left"].as_str().unwrap();
        let right = case["right"].as_str().unwrap();
        let (Some(left_key), Some(right_key)) = (ordinary.get(left), ordinary.get(right)) else {
            continue; // Supers are separately covered by the native key replay.
        };
        assert_eq!(
            left_key.inserts_before(right_key),
            case["before_or_equal"].as_bool().unwrap(),
            "projected native inputs: {left} versus {right}"
        );
        compared += 1;
    }
    assert_eq!(compared, 26 * 26);
}

// The native insertion order and top row: Ares 3.0 inserts at its own
// lower bound (1002C2D0, hook 0x6A8710) and keeps the top cameo row after
// a removal (1002C660, hook 0x6AA600); see docs/ares-sidebar-ui-hooks.md.
#[test]
fn native_order_reaches_localized_views_scrolling_and_click_identity() {
    let (sim, rules, owner, csf, expected) = native_history_world();
    let options = all_build_options_for_owner(&sim, &rules, "Americans");
    assert_eq!(
        options
            .iter()
            .filter(|item| item.visible_in_sidebar())
            .count(),
        10
    );
    let candidates = cameo_candidates(&sim, &rules, Some(&csf), owner, &options, &[]);
    let mut projection = SidebarProjectionState::default();
    assert!(
        !projection
            .model.reconcile_fixture(owner, &candidates, 3, false)
            .build_inserted(),
        "scenario seeding is silent"
    );
    assert!(
        !projection
            .model.reconcile_fixture(owner, &candidates, 3, false)
            .build_inserted(),
        "retained identities are not insertions"
    );

    for tab in SidebarTab::all() {
        let expected = expected[tab.tab_index()].as_array().unwrap();
        projection.model.set_scroll_row(tab, 0);
        let first = view(&sim, &options, &projection, tab, 360.0);
        for scroll in 0..=first.max_scroll_rows {
            projection.model.set_scroll_row(tab, scroll);
            let view = view(&sim, &options, &projection, tab, 360.0);
            let names: Vec<_> = view
                .items
                .iter()
                .map(|item| item.type_id.as_str())
                .collect();
            let expected_names: Vec<_> = expected
                .iter()
                .skip(scroll * 2)
                .take(view.layout.side2_tile_count * 2)
                .map(|name| name.as_str().unwrap())
                .collect();
            assert_eq!(names, expected_names, "{tab:?}, row {scroll}");
            for item in &view.items {
                let object = rules.object(&item.type_id).unwrap();
                assert_eq!(
                    item.display_name,
                    csf.get(object.ui_name.as_deref().unwrap()).unwrap()
                );
                assert_ne!(item.display_name, object.name.as_deref().unwrap());
                assert_eq!(
                    hit_test_item(item, false, false),
                    SidebarAction::CameoPress {
                        type_id: item.type_id.clone(),
                        right: false,
                        shift: false,
                        at_build_limit: item.at_build_limit,
                    },
                );
                let option = options
                    .iter()
                    .find(|option| sim.interner().resolve(option.type_id) == item.type_id)
                    .unwrap();
                assert_eq!(item.cost, Some(option.cost));
                assert_eq!(item.queue_category, option.queue_category);
            }
        }
    }
    projection.model.set_scroll_row(SidebarTab::Vehicle, 1);
    let scrolled = view(&sim, &options, &projection, SidebarTab::Vehicle, 360.0);
    assert_eq!(
        scrolled.scroll_rows, 1,
        "fixture must exercise an actual second page"
    );
}

#[test]
fn touchpad_release_keeps_scrolled_cameos_selectable_after_refresh() {
    let (sim, rules, owner, csf, _) = native_history_world();
    let options = all_build_options_for_owner(&sim, &rules, "Americans");
    let candidates = cameo_candidates(&sim, &rules, Some(&csf), owner, &options, &[]);
    let mut projection = SidebarProjectionState::default();
    projection.model.reconcile_fixture(owner, &candidates, 3, false);
    let tab = SidebarTab::Vehicle;
    let first = view(&sim, &options, &projection, tab, 360.0);
    assert!(first.max_scroll_rows > 0, "the strip must overflow");

    let visible_rows = first.layout.side2_tile_count;
    assert!(projection.model.queue_scroll(tab, true, visible_rows, 1));
    projection.model.step_pending_scroll(visible_rows, 1);
    let row = first.scroll_rows + 1;
    let scrolled = view(&sim, &options, &projection, tab, 360.0);
    assert_eq!(scrolled.scroll_rows, row);
    let selected = scrolled.items[0].type_id.clone();

    // macOS sends a zero-motion wheel event when the touchpad gesture ends.
    assert_eq!(crate::app::input::dispatch::wheel_notch(0.0), None);
    projection.model.reconcile_fixture(owner, &candidates, 3, false);
    let after = view(&sim, &options, &projection, tab, 360.0);
    assert_eq!(
        after.scroll_rows, row,
        "release must preserve the lower row"
    );
    assert!(matches!(
        hit_test_item(&after.items[0], false, false),
        SidebarAction::CameoPress { type_id, .. } if type_id == selected
    ));
}

#[test]
fn only_an_accepted_new_object_in_the_same_house_announces_construction_options() {
    for ares_way in [false, true] {
        let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
        let (sim, rules, owner, csf, _) = native_history_world();
        let options = all_build_options_for_owner(&sim, &rules, "Americans");
        let candidates = cameo_candidates(&sim, &rules, Some(&csf), owner, &options, &[]);
        let mut initial = candidates.clone();
        let tank = CameoId::Object(sim.interner().get("tank").unwrap());
        initial
            .iter_mut()
            .find(|item| item.id == tank)
            .unwrap()
            .available = false;
        let mut projection = SidebarProjectionState::default();
        assert!(
            !projection
                .model.reconcile_fixture(owner, &initial, 3, false)
                .build_inserted()
        );
        assert!(
            !projection
                .model.reconcile_fixture(owner, &candidates, 3, false)
                .build_inserted(),
            "a refresh does not add ordinary entries without a House pass"
        );
        projection.model.apply_lifecycle_output(
            &LifecycleOutput::SidebarRecalculated { owner },
            Some(owner),
            ares_way,
        );
        assert!(
            projection
                .model.reconcile_fixture(owner, &candidates, 3, false)
                .build_inserted()
        );
        assert!(
            !projection
                .model.reconcile_fixture(owner, &candidates, 3, false)
                .build_inserted()
        );
        projection.model.apply_lifecycle_output(
            &LifecycleOutput::SidebarRecalculated { owner },
            Some(owner),
            ares_way,
        );
        assert!(
            !projection
                .model.reconcile_fixture(owner, &initial, 3, false)
                .build_inserted(),
            "removal is silent"
        );
        projection.model.apply_lifecycle_output(
            &LifecycleOutput::SidebarRecalculated { owner },
            Some(owner),
            ares_way,
        );
        assert!(
            projection
                .model.reconcile_fixture(owner, &candidates, 3, false)
                .build_inserted(),
            "a later accepted reinsertion announces again"
        );
        let other = sim.interner().get("TESTBUILD").unwrap();
        assert!(
            !projection
                .model.reconcile_fixture(other, &candidates, 3, false)
                .build_inserted(),
            "local-house replacement seeds silently"
        );
    }
}

#[test]
fn a_warped_factory_keeps_old_infantry_cameos_but_cannot_add_a_new_one() {
    for ares_way in [false, true] {
        let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
        // Building4456D0 requires +660 for an AddCameo attempt; retained
        // Strip6AA600 deliberately asks FindFactory with require_online=false.
        // The production capture house-admission-before-run1 discriminates this
        // with stock NAHAND/CLEG and a CASLAB grant arriving during the warp.
        let (mut sim, rules, owner, csf, _) = native_history_world();
        let options = all_build_options_for_owner(&sim, &rules, "Americans");
        let candidates = cameo_candidates(&sim, &rules, Some(&csf), owner, &options, &[]);
        let new_infantry = CameoId::Object(sim.interner().get("engineer").unwrap());
        let initial: Vec<_> = candidates
            .iter()
            .filter(|entry| entry.id != new_infantry)
            .cloned()
            .collect();
        let mut projection = SidebarProjectionState::default();
        let seed: Vec<_> = initial
            .iter()
            .filter_map(|entry| match entry.id {
                CameoId::Object(id) if entry.available => Some(id),
                _ => None,
            })
            .collect();
        projection.model.reconcile_cameos(owner, &initial, 3, &seed, false);
        let factory = sim
            .entities()
            .iter_sorted()
            .find(|(_, entity)| {
                sim.object_type(entity.type_ref(), &rules)
                    .is_some_and(|object| object.id == "TESTINF")
            })
            .unwrap()
            .0;
        // This strip fixture supplies an already discovered barracks; it does
        // not run the map's Cell PUT/discovery transaction.
        sim.entity_mut_for_test(factory)
            .unwrap()
            .seldom
            .discovery
            .set_discovered_by_current_house_for_test(true);
        sim.entity_mut_for_test(factory)
            .unwrap()
            .set_temporal_for_test(crate::sim::temporal::TemporalState::warped_by_for_test(
                factory,
            ));
        assert!(!sim.entities().get(factory).unwrap().building_online());
        let options = all_build_options_for_owner(&sim, &rules, "Americans");
        let candidates = cameo_candidates(&sim, &rules, Some(&csf), owner, &options, &[]);
        for type_id in crate::sim::production::construction_options_for_owner(&sim, &rules, owner) {
            projection.model.apply_lifecycle_output(
                &LifecycleOutput::SidebarConstructionOption { owner, type_id },
                Some(owner),
                ares_way,
            );
        }
        projection.model.apply_lifecycle_output(
            &LifecycleOutput::SidebarRecalculated { owner },
            Some(owner),
            ares_way,
        );
        projection.model.reconcile_cameos(owner, &candidates, 3, &[], false);
        let infantry = projection.model.cameo_strips().items(SidebarTab::Infantry);
        assert!(
            infantry
                .iter()
                .any(|entry| entry.id == CameoId::Object(sim.interner().get("gi").unwrap()))
        );
        assert!(
            !infantry.iter().any(|entry| entry.id == new_infantry),
            "retention admission must not insert an infantry option while its adding factory is warped"
        );
        sim.entity_mut_for_test(factory)
            .unwrap()
            .set_temporal_for_test(Default::default());
        // Thawing after that House pass cannot retroactively add an option.
        projection.model.reconcile_cameos(owner, &candidates, 3, &[], false);
        assert!(
            !projection
                .model.cameo_strips()
                .items(SidebarTab::Infantry)
                .iter()
                .any(|entry| entry.id == new_infantry)
        );
        for type_id in crate::sim::production::construction_options_for_owner(&sim, &rules, owner) {
            projection.model.apply_lifecycle_output(
                &LifecycleOutput::SidebarConstructionOption { owner, type_id },
                Some(owner),
                ares_way,
            );
        }
        projection.model.apply_lifecycle_output(
            &LifecycleOutput::SidebarRecalculated { owner },
            Some(owner),
            ares_way,
        );
        assert!(
            projection
                .model.reconcile_cameos(owner, &candidates, 3, &[], false)
                .build_inserted()
        );
        assert!(
            projection
                .model.cameo_strips()
                .items(SidebarTab::Infantry)
                .iter()
                .any(|entry| entry.id == new_infantry)
        );
    }
}

/// One refresh's frame reads (`sidebar_render::refresh_projection`): the
/// types answered, after the strip pass ran on them.
fn refresh_through_frame(
    host: &mut crate::app::match_runtime::sim_host::SimHost,
    projection: &mut SidebarProjectionState,
    csf: &CsfFile,
    owner: InternedId,
    seed: &[InternedId],
) -> Vec<InternedId> {
    let asked = projection.model.asked_types(seed);
    host.ask_sidebar_types(&asked);
    let frame = host.frame().unwrap();
    assert!(frame.scene.ui.sidebar_types().covers(&asked));
    let inputs = std::sync::Arc::clone(frame.scene.ui.sidebar().unwrap());
    let runtime = host.presentation().unwrap();
    let candidates = projection.cameo_candidates(
        &runtime.simulation,
        &runtime.resources.rules,
        Some(csf),
        owner,
        &inputs,
        &[],
        false,
    );
    projection.model.reconcile_cameos(owner, &candidates, 3, seed, false);
    let mut answered: Vec<_> = inputs.build_options.iter().map(|o| o.type_id).collect();
    answered.sort_unstable();
    answered
}

/// A frame answers the sidebar for the types its strips hold and the House
/// pass is about to add, and no others: `StripClass::Recalculate @
/// 0x006AA600` and `StripClass::Draw @ 0x006A9540` ask only the strip's
/// entries, AddCameo only its candidate. A type offered after the frame was
/// captured still reaches the strip.
#[test]
fn the_sidebar_frame_answers_its_strips_and_the_types_the_house_offers() {
    let (sim, rules, owner, csf, _) = native_history_world();
    let gi = sim.interner().get("gi").unwrap();
    let engineer = sim.interner().get("engineer").unwrap();
    let mut host = crate::app::match_runtime::sim_host::SimHost::default();
    host.install(Some(crate::sim::runtime::SimRuntime {
        simulation: sim,
        resources: std::sync::Arc::new(crate::sim::runtime::SimResources::new(rules)),
    }));
    let mut projection = SidebarProjectionState::default();
    let answered = refresh_through_frame(&mut host, &mut projection, &csf, owner, &[gi]);
    assert_eq!(answered, [gi]);
    for output in [
        LifecycleOutput::SidebarConstructionOption {
            owner,
            type_id: engineer,
        },
        LifecycleOutput::SidebarRecalculated { owner },
    ] {
        projection.model.apply_lifecycle_output(&output, Some(owner), false);
    }
    let mut both = vec![gi, engineer];
    both.sort_unstable();
    let answered = refresh_through_frame(&mut host, &mut projection, &csf, owner, &[]);
    assert_eq!(answered, both);
    let infantry = projection.model.cameo_strips().items(SidebarTab::Infantry);
    assert!(infantry.iter().any(|entry| entry.id == CameoId::Object(gi)));
    assert!(
        infantry
            .iter()
            .any(|entry| entry.id == CameoId::Object(engineer))
    );
}

#[test]
fn a_house_recheck_stays_pending_until_the_projection_runs_it() {
    for ares_way in [false, true] {
        let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
        // House4F92E2 is event-driven, so the strip pass it requested must run in
        // the frame that produced it rather than wait for the next player input.
        let mut projection = SidebarProjectionState::default();
        let owner = InternedId::default();
        assert!(!projection.model.cameo_recheck_pending());
        projection.model.apply_lifecycle_output(
            &LifecycleOutput::SidebarRecalculated { owner },
            Some(owner),
            ares_way,
        );
        assert!(projection.model.cameo_recheck_pending());
        projection.model.reconcile_cameos(owner, &[], 3, &[], false);
        assert!(!projection.model.cameo_recheck_pending());
    }
}

#[test]
#[ignore = "slow; CI runs it"]
fn building_production_darkens_other_cameos_until_cancelled() {
    for ares_way in [false, true] {
        let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
        let Some(rules) =
            crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
                .map(|retail| retail.rules)
        else {
            return;
        };
        let (mut sim, owner) = world(&rules, &["GACNST", "GAPOWR", "GAPILE"]);
        let options = all_build_options_for_owner(&sim, &rules, "Americans");
        let candidates = cameo_candidates(&sim, &rules, None, owner, &options, &[]);
        let mut projection = SidebarProjectionState::default();
        projection.model.reconcile_fixture(owner, &candidates, 12, false);
        let drawn = view(&sim, &options, &projection, SidebarTab::Building, 1200.0);
        projection.replace_view(Some(drawn));
        assert!(
            crate::sim::production::enqueue_by_type(
                &mut sim,
                &rules,
                "Americans",
                "GAPOWR",
                &mut crate::sim::world::FrameEffects::default(),
                false,
            )
            .is_ok()
        );
        for output in sim.take_lifecycle_outputs_for_test() {
            projection.model.apply_lifecycle_output(&output, Some(owner), ares_way);
        }
        projection.model.reconcile_factory_links(&sim, owner);
        projection.refresh_cameo_draw_state(
            &sim,
            &frame_for(&sim, &rules, owner),
            &rules,
            owner,
            None,
        );
        let items = &projection.view().unwrap().items;
        assert!(
            items
                .iter()
                .find(|item| item.type_id == "GAPOWR")
                .unwrap()
                .enabled
        );
        assert!(
            !items
                .iter()
                .find(|item| item.type_id == "GAPILE")
                .unwrap()
                .enabled,
            "StripDraw6A95C8..6A95E9 sees an active request anywhere in the strip"
        );
        assert!(sim.suspend_production_for_test(
            "Americans",
            crate::sim::production::ProductionCategory::Building,
        ));
        projection.refresh_cameo_draw_state(
            &sim,
            &frame_for(&sim, &rules, owner),
            &rules,
            owner,
            None,
        );
        assert!(
            projection
                .view()
                .unwrap()
                .items
                .iter()
                .find(|item| item.type_id == "GAPOWR")
                .unwrap()
                .is_on_hold
        );
        assert!(
            !projection
                .view()
                .unwrap()
                .items
                .iter()
                .find(|item| item.type_id == "GAPILE")
                .unwrap()
                .enabled
        );
        assert!(
            crate::sim::production::enqueue_by_type(
                &mut sim,
                &rules,
                "Americans",
                "GAPOWR",
                &mut crate::sim::world::FrameEffects::default(),
                false,
            )
            .is_ok()
        );
        for _ in 0..4096 {
            let frame = sim
                .advance_app_frame(
                    &[],
                    &rules,
                    67,
                    crate::sim::world::TickLane::Ordinary,
                    &mut crate::sim::world::FrameEffects::default(),
                )
                .unwrap();
            for output in &frame.lifecycle_outputs {
                projection.model.apply_lifecycle_output(output, Some(owner), ares_way);
            }
            projection.refresh_cameo_draw_state(
                &sim,
                &frame_for(&sim, &rules, owner),
                &rules,
                owner,
                None,
            );
            if projection
                .view()
                .unwrap()
                .items
                .iter()
                .any(|item| item.type_id == "GAPOWR" && item.is_ready)
            {
                break;
            }
        }
        let items = &projection.view().unwrap().items;
        let power = items.iter().find(|item| item.type_id == "GAPOWR").unwrap();
        assert!(power.enabled && power.is_ready && power.progress == 1.0);
        assert!(
            !items
                .iter()
                .find(|item| item.type_id == "GAPILE")
                .unwrap()
                .enabled,
            "ready-to-place still owns the strip"
        );
        assert!(crate::sim::production::cancel_production_for_owner(
            &mut sim,
            &rules,
            "Americans",
            crate::sim::production::ProductionCancellation::Type {
                type_id: "GAPOWR".into(),
                naval: false
            },
            false,
            &mut crate::sim::world::FrameEffects::default(),
        ));
        for output in sim.take_lifecycle_outputs_for_test() {
            projection.model.apply_lifecycle_output(&output, Some(owner), ares_way);
        }
        projection.model.reconcile_factory_links(&sim, owner);
        projection.refresh_cameo_draw_state(
            &sim,
            &frame_for(&sim, &rules, owner),
            &rules,
            owner,
            None,
        );
        assert!(
            projection
                .view()
                .unwrap()
                .items
                .iter()
                .find(|item| item.type_id == "GAPILE")
                .unwrap()
                .enabled,
            "cancellation releases the strip without another input"
        );
        let power = projection
            .view()
            .unwrap()
            .items
            .iter()
            .find(|item| item.type_id == "GAPOWR")
            .unwrap();
        assert!(!power.is_ready && !power.is_on_hold && power.progress == 0.0);
    }
}

#[test]
#[ignore = "slow; CI runs it"]
fn busy_strip_draw_matches_native_pending_and_linked_controls() {
    use crate::sim::command::{Command, CommandEnvelope};
    for ares_way in [false, true] {
        let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
        let Some(rules) =
            crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
                .map(|retail| retail.rules)
        else {
            return;
        };
        let native: Value = serde_json::from_str(crate::test_fixture::text(
            "tools/sidebar_oracle/draw_availability.json",
        ))
        .unwrap();
        for control in native["controls"].as_array().unwrap() {
            let state = control["state"].as_str().unwrap();
            // State3 is a synthetic draw control with no established writer;
            // Ready has its own production lifecycle test above.
            if !matches!(state, "idle" | "pending" | "pending_hold" | "building") {
                continue;
            }
            let (mut sim, owner) = world(
                &rules,
                &[
                    "GACNST", "GAPOWR", "GAPILE", "GAREFN", "GAWEAP", "GAAIRC", "GATECH",
                ],
            );
            let options = all_build_options_for_owner(&sim, &rules, "Americans");
            let candidates = cameo_candidates(&sim, &rules, None, owner, &options, &[]);
            let mut projection = SidebarProjectionState::default();
            projection.model.reconcile_fixture(owner, &candidates, 12, false);
            let source = control["source"].as_str().unwrap();
            if state == "idle" {
                // A scripted future order must not lock today's strip. The
                // scheduler admits the next ordinary frame, not every queued tick.
                sim.queue_command(CommandEnvelope::new(
                    owner,
                    sim.session().tick() + 100,
                    Command::QueueProduction {
                        type_id: sim.interner().get(source).unwrap(),
                    },
                ));
                // A different player's due orders must not hold this local strip.
                let foreign = sim.intern("Russians");
                sim.queue_commands([
                    CommandEnvelope::new(
                        foreign,
                        sim.session().tick() + 1,
                        Command::QueueProduction {
                            type_id: sim.interner().get(source).unwrap(),
                        },
                    ),
                    CommandEnvelope::new(
                        foreign,
                        sim.session().tick() + 1,
                        Command::SuspendProduction {
                            category: crate::sim::production::category_for_object(
                                rules.object(source).unwrap(),
                            ),
                        },
                    ),
                ]);
            }
            if matches!(state, "pending" | "pending_hold") {
                let category =
                    crate::sim::production::category_for_object(rules.object(source).unwrap());
                let type_id = sim.interner().get(source).unwrap();
                let click = crate::app::input::sidebar_eva::cameo_click(
                    &[],
                    category,
                    Some(type_id),
                    None,
                    projection.model.cameo_request(type_id),
                    crate::app::input::sidebar_eva::CameoPress::Left,
                    false,
                );
                projection.model.record_cameo_click(&sim, &rules, owner, type_id, click);
                if state == "pending_hold" {
                    let click = crate::app::input::sidebar_eva::cameo_click(
                        &[],
                        category,
                        Some(type_id),
                        None,
                        projection.model.cameo_request(type_id),
                        crate::app::input::sidebar_eva::CameoPress::Right { shift: false },
                        false,
                    );
                    projection.model.record_cameo_click(&sim, &rules, owner, type_id, click);
                }
            } else if state == "building" {
                assert!(
                    crate::sim::production::enqueue_by_type(
                        &mut sim,
                        &rules,
                        "Americans",
                        source,
                        &mut crate::sim::world::FrameEffects::default(),
                        false,
                    )
                    .is_ok(),
                    "{control}"
                );
            }
            for output in sim.take_lifecycle_outputs_for_test() {
                projection.model.apply_lifecycle_output(&output, Some(owner), ares_way);
            }
            projection.model.reconcile_factory_links(&sim, owner);
            let tab = SidebarTab::all()[control["tab"].as_u64().unwrap() as usize];
            let drawn = view(&sim, &options, &projection, tab, 2400.0);
            projection.replace_view(Some(drawn));
            projection.refresh_cameo_draw_state(
                &sim,
                &frame_for(&sim, &rules, owner),
                &rules,
                owner,
                None,
            );
            for expected in control["entries"].as_array().unwrap() {
                let name = expected["type"].as_str().unwrap();
                let item = projection
                    .view()
                    .unwrap()
                    .items
                    .iter()
                    .find(|item| item.type_id == name)
                    .unwrap();
                assert_eq!(
                    !item.enabled,
                    expected["unavailable"].as_bool().unwrap(),
                    "{control}: {name}"
                );
            }
            // Building and defense are different retained strips.
            if tab == SidebarTab::Building && state != "idle" {
                let drawn = view(&sim, &options, &projection, SidebarTab::Defense, 2400.0);
                projection.replace_view(Some(drawn));
                projection.refresh_cameo_draw_state(
                    &sim,
                    &frame_for(&sim, &rules, owner),
                    &rules,
                    owner,
                    None,
                );
                assert!(
                    projection
                        .view()
                        .unwrap()
                        .items
                        .iter()
                        .find(|item| item.type_id == "GAPILL")
                        .unwrap()
                        .enabled
                );
            }
        }
    }
}

#[test]
fn a_retained_cameo_darkens_on_the_frame_its_restriction_appears() {
    // `StripClass::Draw @ 0x006A9540` re-asks `FindFactory(1, 1, 1)`,
    // `CanBuild(type, 0, 0)` and `CheckBuildLimit` for every entry it draws.
    // A BuildLimit reached between two House passes must darken the retained
    // cameo without another projection rebuild or an unrelated input.
    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art() else {
        return;
    };
    let (mut sim, owner) = world(
        &rules,
        &[
            "GACNST", "GAPOWR", "GAPILE", "GAREFN", "GAWEAP", "GAAIRC", "GATECH",
        ],
    );
    let options = all_build_options_for_owner(&sim, &rules, "Americans");
    let candidates = cameo_candidates(&sim, &rules, None, owner, &options, &[]);
    let mut projection = SidebarProjectionState::default();
    projection.model.reconcile_fixture(owner, &candidates, 12, false);
    // Retail `BuildLimit=1` types on both factory kinds: the Chronosphere on
    // the Buildings factory and Tanya on the house's Infantry factory.
    let drawn_state = |projection: &SidebarProjectionState, type_id: &str| {
        let item = projection
            .view()
            .expect("reviewed projection")
            .items
            .iter()
            .find(|item| item.type_id == type_id)
            .unwrap_or_else(|| panic!("the base admits the {type_id} cameo"));
        (item.enabled, item.at_build_limit)
    };
    let drawn = view(&sim, &options, &projection, SidebarTab::Defense, 2400.0);
    projection.replace_view(Some(drawn));
    projection.refresh_cameo_draw_state(&sim, &frame_for(&sim, &rules, owner), &rules, owner, None);
    assert_eq!(drawn_state(&projection, "GACSPH"), (true, false));

    // The house builds the one Chronosphere its `BuildLimit=1` allows.
    sim.spawn_object("GACSPH", "Americans", 30, 4, 0, &rules)
        .expect("place the Chronosphere");
    projection.refresh_cameo_draw_state(&sim, &frame_for(&sim, &rules, owner), &rules, owner, None);
    assert_eq!(
        drawn_state(&projection, "GACSPH"),
        (false, true),
        "the retained cameo draws the unavailable overlay and gates the press"
    );

    let drawn = view(&sim, &options, &projection, SidebarTab::Infantry, 2400.0);
    projection.replace_view(Some(drawn));
    projection.refresh_cameo_draw_state(&sim, &frame_for(&sim, &rules, owner), &rules, owner, None);
    assert_eq!(drawn_state(&projection, "TANY"), (true, false));
    sim.spawn_object("TANY", "Americans", 4, 20, 0, &rules)
        .expect("place Tanya");
    projection.refresh_cameo_draw_state(&sim, &frame_for(&sim, &rules, owner), &rules, owner, None);
    assert_eq!(
        drawn_state(&projection, "TANY"),
        (false, true),
        "the same Draw queries cover a house factory's retained infantry cameo"
    );
}

#[test]
fn retail_rules_admission_and_csf_names_keep_the_same_identity_in_every_view() {
    // Extracted RULESMD/ARTMD are an explicit base-rules fixture, not a claim
    // about all mode/map layers. The separate native replay supplies order.
    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art() else {
        return;
    };
    let (sim, owner) = world(
        &rules,
        &[
            "GACNST", "GAPOWR", "GAPILE", "GAREFN", "GAWEAP", "GAAIRC", "GATECH",
        ],
    );
    let options = all_build_options_for_owner(&sim, &rules, "Americans");
    let csf = crate::rules::retail_ini_fixture::retail_assets().map(|(_, assets)| {
        let selected = assets
            .load_file_from_mix("ra2md.csf")
            .expect("retail active-YR string table");
        CsfFile::from_bytes(&selected.bytes).unwrap()
    });
    let candidates = cameo_candidates(&sim, &rules, csf.as_ref(), owner, &options, &[]);
    let mut projection = SidebarProjectionState::default();
    assert!(
        !projection
            .model.reconcile_fixture(owner, &candidates, 3, false)
            .build_inserted()
    );
    let visible: HashSet<_> = options
        .iter()
        .filter(|item| item.visible_in_sidebar())
        .map(|item| item.type_id)
        .collect();
    assert!(
        visible.contains(&sim.interner().get("E1").unwrap()),
        "placed Allied barracks exposes the GI"
    );
    assert!(
        !visible.contains(&sim.interner().get("E2").unwrap()),
        "foreign infantry is not admitted by the Allied factory"
    );
    let mut observed = HashSet::new();
    for tab in SidebarTab::all() {
        let view = view(&sim, &options, &projection, tab, 2400.0);
        for item in &view.items {
            let id = sim.interner().get(&item.type_id).unwrap();
            assert!(
                observed.insert(id),
                "no duplicate projected identity: {}",
                item.type_id
            );
            assert!(visible.contains(&id));
            let kind = rules.object(&item.type_id).unwrap();
            let label = kind.ui_name.as_deref().unwrap();
            let expected_name = csf
                .as_ref()
                .map_or_else(|| label.to_string(), |csf| csf.text(label).into_owned());
            assert_eq!(item.display_name, expected_name);
            assert_eq!(item.cost, Some(sim.cost_of(owner, kind, &rules)));
            assert!(
                matches!(hit_test_item(item, false, false), SidebarAction::CameoPress { type_id, .. } if type_id == item.type_id)
            );
        }
    }
    assert_eq!(observed, visible);
}

/// Supplied charge/hold flags isolate retained membership from the live click
/// decision. Native CanFire/Select controls and real retail power transitions
/// are covered separately by the superweapon cameo tests.
#[test]
fn superweapon_retained_cameo_keeps_identity_through_hold_and_recovery() {
    use crate::app::input::state::MatchInputState;
    use crate::app::input::superweapon_cameo::{self, SuperWeaponClick};
    use crate::app::types::TargetingMode;
    use crate::sim::superweapon::{SuperWeaponInstance, superweapon_views_for_owner};

    fn sw_cameo(
        sim: &Simulation,
        rules: &RuleSet,
        owner: InternedId,
        projection: &mut SidebarProjectionState,
        armed: Option<&ArmedSidebarEntry>,
    ) -> (crate::ui::sidebar::SidebarItem, CameoReconcile) {
        let sw_views = superweapon_views_for_owner(sim, rules, &owner);
        let candidates = cameo_candidates(sim, rules, None, owner, &[], &sw_views);
        let change = projection.model.reconcile_cameos(owner, &candidates, 3, &[], false);
        let ids: Vec<_> = projection
            .model.cameo_strips()
            .items(SidebarTab::Defense)
            .iter()
            .map(|entry| entry.id)
            .collect();
        assert_eq!(ids, vec![CameoId::SuperWeapon(sw_views[0].type_id)]);
        let mut sidebar = build_sidebar_view_with_spec(
            SidebarChromeLayoutSpec::stock(),
            crate::ui::sidebar::SidebarFrame::native(800, 430),
            SidebarTab::Defense,
            50_000,
            1_000,
            0,
            None,
            &[],
            &[],
            &[],
            armed,
            Some(sim.interner()),
            &sw_views,
            &SidebarGadgetState::new(),
            None,
            None,
            None,
            None,
            [None; 2],
            projection.model.cameo_strips(),
        );
        assert_eq!(
            sidebar.items.len(),
            1,
            "one retained Super, without duplicates"
        );
        // The per-frame receiver must restore the live Super display without
        // rebuilding membership; drain transitions use this same receiver.
        sidebar.items[0].super_weapon_display = None;
        projection.model.apply_cameo_draw_state(
            &mut sidebar,
            sim,
            &frame_for(sim, rules, owner),
            rules,
            owner,
            None,
        );
        assert_eq!(
            sidebar.items[0].super_weapon_display,
            Some(sw_views[0].display)
        );
        (sidebar.items[0].clone(), change)
    }

    fn click(
        sim: &Simulation,
        rules: &RuleSet,
        owner: InternedId,
        item: &crate::ui::sidebar::SidebarItem,
        right: bool,
        input: &mut MatchInputState,
        gadgets: &mut SidebarGadgetState,
    ) -> SuperWeaponClick {
        let SidebarAction::SuperWeaponPress {
            section,
            right: routed_right,
        } = hit_test_item(item, right, false)
        else {
            panic!("held and charging cameos must still forward their press");
        };
        assert_eq!(section, "NukeSpecial");
        assert_eq!(routed_right, right);
        let views = superweapon_views_for_owner(sim, rules, &owner);
        superweapon_cameo::press(
            input,
            gadgets,
            views.iter().find(|view| view.display_name == section),
            rules.super_weapon(&section).unwrap().action.as_deref(),
            right,
        )
    }

    let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
        "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
         [SuperWeaponTypes]\n0=NukeSpecial\n\
         [NukeSpecial]\nType=MultiMissile\nAction=Nuke\nRechargeTime=10\nIsPowered=yes\n",
    ))
    .unwrap();
    let mut sim = Simulation::with_seed(0);
    let owner = sim.intern("Americans");
    sim.houses_mut_for_test()
        .register(HouseState::new(owner, 0, None, true, 0, 10));
    let sw_type = sim.intern("NukeSpecial");
    let mut instance = SuperWeaponInstance::new(sw_type, owner, 0);
    instance.set_is_active_for_test(true);
    instance.set_is_ready_for_test(true);
    sim.super_weapons_mut_for_test()
        .entry(owner)
        .or_default()
        .insert(sw_type, instance);
    let mut projection = SidebarProjectionState::default();
    let (online, initial) = sw_cameo(&sim, &rules, owner, &mut projection, None);
    assert!(online.enabled && online.is_ready);
    assert_eq!(
        initial
            .transitions()
            .tab_button_disabled(SidebarTab::Defense),
        Some(false)
    );

    sim.super_weapons_mut_for_test()
        .get_mut(&owner)
        .unwrap()
        .get_mut(&sw_type)
        .unwrap()
        .set_is_suspended_for_test(true);
    let (held, change) = sw_cameo(&sim, &rules, owner, &mut projection, None);
    assert_eq!(
        change,
        CameoReconcile::default(),
        "hold keeps the retained entry"
    );
    // A held Super cannot fire, so StripDraw never darkens it (6A99B5).
    assert!(held.enabled && held.is_ready);
    let mut input = MatchInputState::new(Default::default());
    let mut gadgets = SidebarGadgetState::new();
    input.begin_building_placement("BUILDING", 0, owner);
    gadgets.repair_mode_on = true;
    // Cached online draw flags cannot admit the newly held live Super.
    assert_eq!(
        click(
            &sim,
            &rules,
            owner,
            &online,
            false,
            &mut input,
            &mut gadgets
        ),
        SuperWeaponClick::Refused
    );
    assert!(
        input
            .targeting_mode
            .as_ref()
            .unwrap()
            .as_building_placement()
            .is_some()
    );
    assert!(gadgets.repair_mode_on);

    input.targeting_mode = Some(TargetingMode::SuperWeapon("NukeSpecial".into()));
    let (armed_held, change) = sw_cameo(
        &sim,
        &rules,
        owner,
        &mut projection,
        Some(&ArmedSidebarEntry::SuperWeapon("NukeSpecial".into())),
    );
    assert_eq!(change, CameoReconcile::default());
    assert!(armed_held.is_armed);
    assert_eq!(
        click(
            &sim,
            &rules,
            owner,
            &armed_held,
            false,
            &mut input,
            &mut gadgets
        ),
        SuperWeaponClick::Refused
    );
    assert_eq!(
        input.targeting_mode.as_ref().unwrap().as_super_weapon(),
        Some("NukeSpecial")
    );
    assert_eq!(
        click(&sim, &rules, owner, &held, true, &mut input, &mut gadgets),
        SuperWeaponClick::None
    );
    assert!(
        input.targeting_mode.is_none(),
        "held right-click cancels targeting"
    );

    sim.super_weapons_mut_for_test()
        .get_mut(&owner)
        .unwrap()
        .get_mut(&sw_type)
        .unwrap()
        .set_is_suspended_for_test(false);
    let (recovered, change) = sw_cameo(&sim, &rules, owner, &mut projection, None);
    assert_eq!(
        change,
        CameoReconcile::default(),
        "recovery does not reinsert the cameo"
    );
    assert!(recovered.enabled && recovered.is_ready);
    // Cached offline draw flags cannot veto the now-admitted live Super.
    assert_eq!(
        click(&sim, &rules, owner, &held, false, &mut input, &mut gadgets),
        SuperWeaponClick::Target
    );
    assert!(!gadgets.repair_mode_on);
    assert_eq!(
        input.targeting_mode.as_ref().unwrap().as_super_weapon(),
        Some("NukeSpecial")
    );

    sim.super_weapons_mut_for_test()
        .get_mut(&owner)
        .unwrap()
        .get_mut(&sw_type)
        .unwrap()
        .set_is_ready_for_test(false);
    let (charging, change) = sw_cameo(&sim, &rules, owner, &mut projection, None);
    assert_eq!(
        change,
        CameoReconcile::default(),
        "charging keeps membership too"
    );
    assert!(!charging.is_ready);
    assert_eq!(
        click(
            &sim,
            &rules,
            owner,
            &charging,
            false,
            &mut input,
            &mut gadgets
        ),
        SuperWeaponClick::Refused
    );
}

/// One idle Allied barracks and the GI it offers, on synthetic rules so the
/// case runs without retail data.
fn agent_clock_world() -> (Simulation, RuleSet, InternedId) {
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
        "[Countries]\n0=Americans\n[Sides]\nGDI=Americans\n[Americans]\nSide=GDI\n\
         [InfantryTypes]\n0=E1\n[BuildingTypes]\n0=GAPILE\n\
         [E1]\nName=GI\nOwner=Americans\nStrength=100\nCost=100\nTechLevel=1\n\
         [GAPILE]\nName=Barracks\nOwner=Americans\nFactory=InfantryType\n\
         Strength=1000\nTechLevel=-1\n",
    ))
    .unwrap();
    let (sim, owner) = world(&rules, &["GAPILE"]);
    (sim, rules, owner)
}

/// An agent answers a build option, not a drawn button. The House pass that
/// inserts the cameo (`AddCameo`) runs in the frame its order executes, one
/// projection pass after the write, and the Begin link lands before that insert
/// — so the press's `request1` is what has to carry the cameo's clock.
#[test]
fn an_agent_order_placed_before_the_button_is_drawn_keeps_the_build_clock() {
    let (sim, rules, owner) = agent_clock_world();
    let e1 = sim.interner().get("E1").unwrap();
    let options = all_build_options_for_owner(&sim, &rules, "Americans");
    let candidates = cameo_candidates(&sim, &rules, None, owner, &options, &[]);
    let mut projection = SidebarProjectionState::default();
    // The scenario's first projection, before any button exists.
    projection.reconcile_cameos(owner, &[], 3, &[]);
    assert!(projection.cameo_request(e1).is_none());

    // One frame, in the app's order: the agent's order, the House pass's option,
    // the projection's insert, and the answer to the order at the end of that
    // same frame — the button is drawn by then, so the press path takes it.
    projection.record_auto_play_order(&sim, &rules, owner, e1);
    projection.apply_lifecycle_output(
        &LifecycleOutput::SidebarConstructionOption { owner, type_id: e1 },
        Some(owner),
    );
    projection.apply_lifecycle_output(&LifecycleOutput::SidebarRecalculated { owner }, Some(owner));
    projection.reconcile_cameos(owner, &candidates, 3, &[]);
    projection.apply_auto_play_orders(&sim, &rules, owner);

    let tab = SidebarTab::for_category(crate::sim::production::category_for_object(
        rules.object("E1").unwrap(),
    ));
    let mut view = view(&sim, &options, &projection, tab, 480.0);
    projection.apply_cameo_draw_state(&mut view, &sim, &rules, owner, None);
    let item = view
        .items
        .iter()
        .find(|item| item.type_id == "E1")
        .expect("the House pass inserted the GI");
    assert!(
        item.is_building_this_type,
        "the pending request draws the build clock instead of the queue count"
    );
    assert!(!item.is_ready && !item.is_on_hold);
}

/// Auto play answers a build option, not a drawn button, so its order can land
/// before the House pass inserts the cameo. It must wait for that pass and be
/// answered by the press: writing the request into a strip that has no entry
/// for it leaves a clock with no Factory behind it, and the strip then reads
/// `pending_production_smoothed_stage(0, predicted)` — half the real progress,
/// frozen where it stopped when the build ends.
#[test]
fn an_agent_order_without_a_button_waits_for_the_press_path() {
    let (sim, rules, owner) = agent_clock_world();
    let e1 = sim.interner().get("E1").unwrap();
    let options = all_build_options_for_owner(&sim, &rules, "Americans");
    let candidates = cameo_candidates(&sim, &rules, None, owner, &options, &[]);
    let mut projection = SidebarProjectionState::default();
    projection.reconcile_cameos(owner, &[], 3, &[]);

    projection.record_auto_play_order(&sim, &rules, owner, e1);
    assert!(
        projection.cameo_request(e1).is_none(),
        "an order with no button yet writes no clock of its own"
    );

    // The House pass inserts the button; the projection answers the order.
    projection.apply_lifecycle_output(
        &LifecycleOutput::SidebarConstructionOption { owner, type_id: e1 },
        Some(owner),
    );
    projection.apply_lifecycle_output(&LifecycleOutput::SidebarRecalculated { owner }, Some(owner));
    projection.reconcile_cameos(owner, &candidates, 3, &[]);
    projection.apply_auto_play_orders(&sim, &rules, owner);
    assert_eq!(
        projection.cameo_request(e1),
        Some(crate::ui::sidebar::cameo_order::CameoRequestState::Started),
        "the press path wrote the request once the button stood"
    );
}

/// An agent's Begin can run in the frame whose House pass first publishes the
/// option, so `StartProduction` publishes the Factory link before this
/// projection holds the cameo `LinkFactory6A6140` writes it into. The emitted
/// association waits for the pass that inserts the entry: without it the strip
/// has neither link nor request and draws no clock at all while the Factory
/// builds.
#[test]
fn an_agent_build_that_begins_before_its_button_is_drawn_shows_the_linked_clock() {
    let (mut sim, rules, owner) = agent_clock_world();
    let e1 = sim.interner().get("E1").unwrap();
    let options = all_build_options_for_owner(&sim, &rules, "Americans");
    let candidates = cameo_candidates(&sim, &rules, None, owner, &options, &[]);
    let mut projection = SidebarProjectionState::default();
    projection.reconcile_cameos(owner, &[], 3, &[]);

    // The agent's order executes in this frame; the barracks Begin publishes
    // its link before the House pass has drawn the GI's button.
    assert!(
        crate::sim::production::enqueue_by_type(
            &mut sim,
            &rules,
            "Americans",
            "E1",
            Default::default(),
            false,
        ),
        "the idle barracks admits the GI"
    );
    for output in sim.take_lifecycle_outputs_for_test() {
        projection.apply_lifecycle_output(&output, Some(owner));
    }
    assert!(
        projection.cameo_factory(&sim, owner, e1).is_none(),
        "an absent cameo takes no link yet (6A61C7..6A61E4)"
    );

    // The same frame's House pass publishes the option; the projection's pass
    // inserts the entry and only then can the link be written.
    projection.apply_lifecycle_output(
        &LifecycleOutput::SidebarConstructionOption { owner, type_id: e1 },
        Some(owner),
    );
    projection.apply_lifecycle_output(&LifecycleOutput::SidebarRecalculated { owner }, Some(owner));
    projection.reconcile_cameos(owner, &candidates, 3, &[]);
    assert!(projection.cameo_factory(&sim, owner, e1).is_none());
    projection.apply_pending_factory_links(&sim, owner);
    projection.reconcile_factory_links(&sim, owner);
    assert!(
        projection.cameo_factory(&sim, owner, e1).is_some(),
        "the pass that inserted the entry writes the pending link"
    );

    let tab = SidebarTab::for_category(crate::sim::production::category_for_object(
        rules.object("E1").unwrap(),
    ));
    let mut view = view(&sim, &options, &projection, tab, 480.0);
    projection.apply_cameo_draw_state(&mut view, &sim, &rules, owner, None);
    let item = view
        .items
        .iter()
        .find(|item| item.type_id == "E1")
        .expect("the House pass inserted the GI");
    assert!(
        item.is_building_this_type && item.enabled,
        "the linked Factory draws the build clock the agent's build runs on"
    );
}

/// The press path keeps the native admission: `Select6AB0C9` searches the
/// retained strip, and a mouse press can only land on a drawn button.
#[test]
fn a_press_on_a_cameo_the_strip_has_not_inserted_writes_no_request() {
    use crate::app::input::sidebar_eva::{CameoClick, CameoOrder};
    let (sim, rules, owner) = agent_clock_world();
    let e1 = sim.interner().get("E1").unwrap();
    let mut projection = SidebarProjectionState::default();
    projection.reconcile_cameos(owner, &[], 3, &[]);

    projection.record_cameo_click(
        &sim,
        &rules,
        owner,
        e1,
        CameoClick {
            order: Some(CameoOrder::Produce),
            ..CameoClick::default()
        },
    );

    assert!(
        projection.cameo_request(e1).is_none(),
        "an entry the strip does not hold takes no request"
    );
}

/// `StripClass::Draw` asks the House's primary Factory for the type's kind
/// (Fetch_Factory 0x00500510 with BuildCat 0, 0x006A9C52..0x006A9C67) whether
/// it holds the entry's type before drawing a count of one
/// (0x006A9CB0..0x006A9CC3); the cameo's own Factory link plays no part.
#[test]
fn the_count_badge_asks_the_primary_factory_not_the_cameo_link() {
    let Some(rules) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
        .map(|retail| retail.rules)
    else {
        return;
    };
    let (mut sim, owner) = world(&rules, &["GACNST", "GAPILE"]);
    let options = all_build_options_for_owner(&sim, &rules, "Americans");
    let candidates = cameo_candidates(&sim, &rules, None, owner, &options, &[]);
    let mut projection = SidebarProjectionState::default();
    projection.model.reconcile_fixture(owner, &candidates, 12, false);
    let drawn = view(&sim, &options, &projection, SidebarTab::Infantry, 1200.0);
    projection.replace_view(Some(drawn));
    assert!(
        crate::sim::production::enqueue_by_type(
            &mut sim,
            &rules,
            "Americans",
            "E1",
            &mut crate::sim::world::FrameEffects::default(),
            false,
        )
        .is_ok()
    );
    // No lifecycle output reaches the projection: the E1 cameo has no link.
    projection.refresh_cameo_draw_state(&sim, &frame_for(&sim, &rules, owner), &rules, owner, None);
    let items = &projection.view().unwrap().items;
    assert!(
        items
            .iter()
            .find(|item| item.type_id == "E1")
            .unwrap()
            .is_held_this_type
    );
}
