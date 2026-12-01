//! Production rules/admission -> retained strip -> displayed/clicked identity.
//! Native ordering goldens are separate from the bounded admission fixture.

use std::collections::HashMap;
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
    SidebarAction, SidebarChromeLayoutSpec, SidebarTab, SidebarView, build_sidebar_view_with_spec,
    hit_test_item,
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
