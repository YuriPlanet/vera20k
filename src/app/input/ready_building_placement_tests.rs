//! Retail Battle rules -> paid House factories -> retained sidebar -> gadget
//! press -> SelectClass decision -> the shared pending-placement input owner.
//!
//! Clear terrain and the initial healthy base are supplied fixture inputs. The
//! ordinary frame spine pays and completes the builds; this test does not pin
//! native production cadence, whole-map loading, a window/GPU, or physical audio.
//! The pending guard is HouseClass::Manual_Place4FB852..4FB859: any pending
//! building rejects a new entry, including another type's completed building.

use super::MatchInputState;
use crate::app::input::hotkeys::HotkeyBindings;
use crate::app::input::sidebar_eva::{self, CameoClick, CameoOrder, CameoPress};
use crate::app::sidebar_projection::{SidebarProjectionState, cameo_candidates};
use crate::app::types::TargetingMode;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::house_state::HouseState;
use crate::sim::intern::InternedId;
use crate::sim::production::{self, BuildQueueState, ProductionCategory};
use crate::sim::world::{
    FrameEffects, LifecycleOutput, SimFrameOutput, SimSoundEvent, Simulation, TickLane,
};
use crate::ui::sidebar::cameo_order::{CameoId, CameoRequestState};
use crate::ui::sidebar::gadget_flash::SidebarGadgetState;
use crate::ui::sidebar::{
    ArmedSidebarEntry, SidebarAction, SidebarChromeLayoutSpec, SidebarTab,
    build_sidebar_view_with_spec, hit_test_item,
};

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

#[path = "ready_building_placement_tests/pending_production_tests.rs"]
mod pending_production_tests;
#[path = "ready_building_placement_tests/produced_build_limit_tests.rs"]
mod produced_build_limit_tests;
#[path = "ready_building_placement_tests/scenario_house_name_tests.rs"]
mod scenario_house_name_tests;

struct Fixture {
    sim: Simulation,
    rules: RuleSet,
    owner: InternedId,
    input: MatchInputState,
    projection: SidebarProjectionState,
}

fn stock_base_fixture(
    owner_name: &str,
    buildings: &[(&str, u16)],
    bind_buildup: bool,
) -> Option<Fixture> {
    let retail = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")?;
    stock_base_fixture_from_retail(owner_name, buildings, bind_buildup, retail)
}

fn stock_base_fixture_from_retail(
    owner_name: &str,
    buildings: &[(&str, u16)],
    bind_buildup: bool,
    retail: crate::rules::retail_ini_fixture::RetailBattleRules,
) -> Option<Fixture> {
    let mut rules = retail.rules;
    if bind_buildup {
        let (_, mut assets) = crate::rules::retail_ini_fixture::retail_assets()?;
        crate::map::theater::load_theater(&mut assets, "TEMPERATE");
        rules.bind_building_buildup_assets(&assets, "TEMPERATE");
    }
    let mut sim = Simulation::with_seed(0x4FB8_4000);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.intern(owner_name);
    let mut house = HouseState::new(owner, 0, Some(owner), true, 50_000, 10);
    house.project_country_mults(&rules, sim.interner());
    sim.houses_mut_for_test().register(house);
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(owner));
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    // Like the supplied flat terrain/base, mapped ground is an explicit
    // fixture prerequisite. This fixture does not execute map reveal startup.
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(32, 32);
    sim.fog_mut_for_test().reveal_all_for_owner(owner);
    for &(name, rx) in buildings {
        sim.spawn_object(name, owner_name, rx, 4, 0, &rules)
            .unwrap_or_else(|| panic!("healthy retail placement prerequisite {name}"));
    }
    Some(Fixture {
        sim,
        rules,
        owner,
        input: MatchInputState::new(HotkeyBindings::default()),
        projection: SidebarProjectionState::default(),
    })
}

/// The supplied arena has no saved retail-map resource record. Its bound
/// terrain/rules enter the existing fixture adapter to the same fallible
/// world preparation and commit used by the app's resource loader.
fn roundtrip_fixture_save(fixture: &mut Fixture, label: &str) {
    let saved_order = fixture.projection.model.saved_order();
    let bytes = crate::sim::snapshot::GameSnapshot::save_validated_with_presentation(
        &fixture.sim,
        0,
        fixture.rules.simulation_config_hash(),
        label,
        0,
        &[],
        &[],
        saved_order.as_ref(),
        None,
        None,
        None,
    )
    .unwrap();
    let directory = crate::map::source::test_support::TestDirectory::new(label);
    let repository = crate::app::persistence::SaveRepository::at(directory.path());
    let path = repository.write_named("fixture.bin", &bytes).unwrap();
    let terrain = fixture.sim.resolved_terrain().unwrap().clone();
    let mut runtime = crate::sim::runtime::SimRuntime {
        simulation: std::mem::replace(&mut fixture.sim, Simulation::new()),
        resources: crate::sim::runtime::SimResources {
            rules: fixture.rules.clone(),
            terrain_template: Some(terrain),
        }
        .into(),
    };
    let prepared = crate::app::persistence::PreparedLoad::from_repository(
        crate::app::persistence::LoadPreparationView::from_runtime(
            &repository,
            Some(&runtime),
            Some(0),
        ),
        &path,
    )
    .expect("paid production world restores through the app owner");
    let committed = prepared.commit_into(&mut runtime);
    fixture
        .projection
        .model
        .restore_order(committed.sidebar_order);
    fixture.sim = runtime.simulation;
}

fn paid_ready_fixture() -> Option<Fixture> {
    paid_ready_fixture_from(
        crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")?,
    )
}

fn paid_ready_fixture_from(
    retail: crate::rules::retail_ini_fixture::RetailBattleRules,
) -> Option<Fixture> {
    let Fixture {
        mut sim,
        rules,
        owner,
        input,
        mut projection,
    } = stock_base_fixture_from_retail(
        "Americans",
        &[("GACNST", 4), ("GAPOWR", 11), ("GAPILE", 18)],
        false,
        retail,
    )?;

    let options = production::all_build_options_for_owner(&sim, &rules, "Americans");
    let candidates = cameo_candidates(&sim, &rules, None, owner, &options, &[]);
    let additions = production::initial_construction_options(&sim, &rules);
    projection
        .model
        .reconcile_cameos(owner, &candidates, 12, &additions, false);
    let starting_credits = production::credits_for_owner(&sim, "Americans");
    let total_cost: i32 = ["GAPOWR", "GAPILL"]
        .iter()
        .map(|name| sim.cost_of(owner, rules.object(name).unwrap(), &rules))
        .sum();
    assert!(
        production::enqueue_by_type(
            &mut sim,
            &rules,
            "Americans",
            "GAPOWR",
            &mut FrameEffects::default(),
            false,
        )
        .is_ok()
    );
    assert!(
        production::enqueue_by_type(
            &mut sim,
            &rules,
            "Americans",
            "GAPILL",
            &mut FrameEffects::default(),
            false,
        )
        .is_ok()
    );
    // A fixture timeout, not an expected native completion frame. Both strips
    // run their real timers and charge the same House economy during these frames.
    for _ in 0..4096 {
        let output = sim
            .advance_app_frame(
                &[],
                &rules,
                67,
                TickLane::Ordinary,
                &mut FrameEffects::default(),
            )
            .expect("ordinary paid production frame");
        for fact in output.lifecycle_outputs {
            projection
                .model
                .apply_lifecycle_output(&fact, Some(owner), rules.ares());
        }
        if production::ready_buildings_for_owner(
            sim.interner(),
            sim.production(),
            &rules,
            "Americans",
        )
        .len()
            == 2
        {
            break;
        }
    }
    let queue = production::queue_view_for_owner(&sim, &rules, "Americans");
    assert_eq!(queue.len(), 2, "one real object in each structure strip");
    assert!(queue.iter().all(|item| item.state == BuildQueueState::Done));
    assert_eq!(
        production::credits_for_owner(&sim, "Americans"),
        starting_credits - total_cost,
        "the completed objects must have been paid through the House economy"
    );
    assert_eq!(sim.houses()[&owner].economy().spent_credits(), total_cost);

    Some(Fixture {
        sim,
        rules,
        owner,
        input,
        projection,
    })
}

fn refresh_fixture_sidebar(
    fixture: &mut Fixture,
    tab: SidebarTab,
) -> crate::ui::sidebar::SidebarView {
    let owner_name = fixture.sim.resolve(fixture.owner).to_owned();
    let queue = production::queue_view_for_owner(&fixture.sim, &fixture.rules, &owner_name);
    let ready = production::ready_buildings_for_owner(
        fixture.sim.interner(),
        fixture.sim.production(),
        &fixture.rules,
        &owner_name,
    );
    let options =
        production::all_build_options_for_owner(&fixture.sim, &fixture.rules, &owner_name);
    let candidates = cameo_candidates(
        &fixture.sim,
        &fixture.rules,
        None,
        fixture.owner,
        &options,
        &[],
    );
    let layout_spec = SidebarChromeLayoutSpec::stock();
    let frame = crate::ui::sidebar::SidebarFrame::native(800, 1200);
    let visible_rows =
        crate::ui::sidebar::compute_layout_with_spec(layout_spec, frame).side2_tile_count;
    // Use the production Sidebar seed/pending-additions boundary. Eligibility
    // changes cannot admit a new cameo without its real House lifecycle pass.
    let seed_additions = fixture
        .projection
        .model
        .needs_cameo_seed(fixture.owner)
        .then(|| production::initial_construction_options(&fixture.sim, &fixture.rules))
        .unwrap_or_default();
    fixture.projection.model.reconcile_cameos(
        fixture.owner,
        &candidates,
        visible_rows,
        &seed_additions,
        false,
    );
    fixture
        .projection
        .model
        .reconcile_factory_links(&fixture.sim, fixture.owner);
    fixture
        .projection
        .model
        .advance_cameo_requests(&fixture.sim, fixture.owner);
    let armed = fixture
        .input
        .targeting_mode
        .as_ref()
        .and_then(TargetingMode::as_building_placement)
        .map(|name| ArmedSidebarEntry::BuildingPlacement(name.to_owned()));
    let (power_produced, power_drained) =
        production::power_balance_for_owner(&fixture.sim, &fixture.rules, &owner_name);
    let mut view = build_sidebar_view_with_spec(
        layout_spec,
        frame,
        tab,
        production::credits_for_owner(&fixture.sim, &owner_name),
        power_produced,
        power_drained,
        None,
        &queue,
        &options,
        &ready,
        armed.as_ref(),
        Some(fixture.sim.interner()),
        &[],
        &SidebarGadgetState::new(),
        None,
        None,
        None,
        None,
        [None; 2],
        fixture.projection.model.cameo_strips(),
    );
    let armed_building = armed
        .as_ref()
        .and_then(ArmedSidebarEntry::as_building_placement)
        .and_then(|name| fixture.sim.interner().get(name));
    fixture.projection.model.apply_cameo_draw_state(
        &mut view,
        &fixture.sim,
        &frame_for(&fixture.sim, &fixture.rules, fixture.owner),
        &fixture.rules,
        fixture.owner,
        armed_building,
    );
    view
}

fn press_cameo(
    fixture: &mut Fixture,
    name: &str,
    tab: SidebarTab,
    press: CameoPress,
) -> CameoClick {
    let view = refresh_fixture_sidebar(fixture, tab);
    let owner_name = fixture.sim.resolve(fixture.owner);
    let queue = production::queue_view_for_owner(&fixture.sim, &fixture.rules, owner_name);
    let ready = production::ready_buildings_for_owner(
        fixture.sim.interner(),
        fixture.sim.production(),
        &fixture.rules,
        owner_name,
    );
    let slot = view
        .items
        .iter()
        .position(|item| item.type_id == name)
        .unwrap_or_else(|| panic!("retail {name} on retained {tab:?} strip"));
    let item = &view.items[slot];
    if name == "GAPOWR"
        && fixture
            .sim
            .production()
            .factories()
            .view(fixture.owner, ProductionCategory::Building)
            .and_then(|factory| factory.complete_object())
            .is_some_and(|object| fixture.sim.interner().resolve(object.type_id) == "GAPILE")
    {
        assert!(
            item.is_ready,
            "StripDraw6A9822 reads the same rearmed Factory as input"
        );
        assert!(!item.is_on_hold);
        assert_eq!(
            item.queued_count, 0,
            "the separate House/type badge has no old Power product"
        );
    }
    if ready
        .iter()
        .any(|ready| fixture.sim.resolve(ready.type_id) == name)
    {
        assert!(item.is_ready, "the actual completed factory draws Ready");
    }
    let rects: Vec<_> = view
        .items
        .iter()
        .map(|item| {
            let rect = item.rect;
            vera20k_gui::Rect::new(
                rect.x.round() as i32,
                rect.y.round() as i32,
                rect.w.round() as i32,
                rect.h.round() as i32,
            )
        })
        .collect();
    let x = (item.rect.x + item.rect.w / 2.0).round() as i32;
    let y = (item.rect.y + item.rect.h / 2.0).round() as i32;
    let (is_right, shift) = match press {
        CameoPress::Left => (false, false),
        CameoPress::Right { shift } => (true, shift),
    };
    // The chrome's cameo pool on the view's items: the press fires cameo
    // `ID_CAMEO_BASE + slot`, with the right marker for the right button.
    let (fired_slot, right_marker) =
        crate::app::input::chrome_input::press_cameo(&rects, x, y, is_right)
            .expect("the cameo fires on the press");
    assert_eq!(fired_slot, slot);
    assert_eq!(right_marker, is_right);
    let action = hit_test_item(&view.items[fired_slot], right_marker, shift);
    let SidebarAction::CameoPress {
        type_id,
        right,
        shift,
        at_build_limit,
    } = action
    else {
        panic!("build gadget must reach the ordinary cameo decision");
    };
    assert_eq!(type_id, name);
    let dispatched_press = if right {
        CameoPress::Right { shift }
    } else {
        CameoPress::Left
    };
    assert_eq!(dispatched_press, press);
    let category = production::category_for_object(fixture.rules.object(&type_id).unwrap());
    let click = sidebar_eva::cameo_click(
        &queue,
        category,
        fixture.sim.interner().get(&type_id),
        fixture
            .projection
            .model
            .cameo_factory(
                &fixture.sim,
                fixture.owner,
                fixture.sim.interner().get(&type_id).unwrap(),
            )
            .map(|factory| factory.cameo_state()),
        fixture
            .projection
            .model
            .cameo_request(fixture.sim.interner().get(&type_id).unwrap()),
        dispatched_press,
        at_build_limit,
    );
    if click.clear_building_placement {
        fixture.input.cancel_building_placement();
    }
    fixture.projection.model.record_cameo_click(
        &fixture.sim,
        &fixture.rules,
        fixture.owner,
        fixture.sim.interner().get(&type_id).unwrap(),
        click,
    );
    // Cameos fire on DOWN; the real UP edge dispatches no other entry
    // (`press_cameo` checks the release).
    click
}

fn press_ready_cameo(fixture: &mut Fixture, name: &str, tab: SidebarTab) -> bool {
    let click = press_cameo(fixture, name, tab, CameoPress::Left);
    assert!(
        click.sound,
        "ready presses retain the ordinary GUI sound request"
    );
    assert_eq!(click.eva, None);
    assert_eq!(click.order, Some(CameoOrder::Place));
    assert!(!click.clear_building_placement);
    let type_id = fixture
        .projection
        .model
        .cameo_factory(
            &fixture.sim,
            fixture.owner,
            fixture.sim.interner().get(name).unwrap(),
        )
        .unwrap()
        .complete_object()
        .unwrap()
        .type_id;
    let product = production::ready_building_entity_for_owner(
        &fixture.sim,
        &fixture.rules,
        fixture.owner,
        type_id,
    )
    .expect("completed product comes from the authoritative House factory");
    fixture
        .sim
        .object_find_factory(&fixture.rules, product, false, false)
        .expect("the actual held object finds its healthy retail builder");
    fixture.input.begin_building_placement(
        fixture.sim.interner().resolve(type_id),
        product,
        fixture.owner,
    )
}

fn ready_identities(fixture: &Fixture) -> [(InternedId, u64); 2] {
    ["GAPOWR", "GAPILL"].map(|name| {
        let type_id = fixture.sim.interner().get(name).unwrap();
        let product = production::ready_building_entity_for_owner(
            &fixture.sim,
            &fixture.rules,
            fixture.owner,
            type_id,
        )
        .expect("the paid factory must still hold its completed object");
        (type_id, product)
    })
}

fn ready_product(fixture: &Fixture, name: &str) -> u64 {
    production::ready_building_entity_for_owner(
        &fixture.sim,
        &fixture.rules,
        fixture.owner,
        fixture.sim.interner().get(name).unwrap(),
    )
    .expect("completed product identity remains owned by its House factory")
}

fn submit_ready_building(
    fixture: &mut Fixture,
    name: &str,
    tab: SidebarTab,
    cell: (u16, u16),
) -> CommandEnvelope {
    assert!(press_ready_cameo(fixture, name, tab));
    submit_current_building(fixture, cell)
}

fn submit_current_building(fixture: &mut Fixture, cell: (u16, u16)) -> CommandEnvelope {
    let name = fixture
        .input
        .targeting_mode
        .as_ref()
        .and_then(TargetingMode::as_building_placement)
        .expect("the current actual product type supplies PLACE")
        .to_string();
    let preview = production::placement_preview_for_owner_with_overlays(
        &fixture.sim,
        &fixture.rules,
        "Americans",
        &name,
        cell.0,
        cell.1,
        Some(fixture.rules.overlay_registry()),
    )
    .expect("ready object's real preview");
    assert!(
        preview.in_build_area && preview.foundation_visible,
        "native local proximity/visibility gates admit the PLACE event"
    );
    fixture.input.building_placement_preview = Some(preview);
    assert_eq!(
        fixture.input.building_placement_issuer(),
        Some(fixture.owner)
    );
    let command = CommandEnvelope::new(
        fixture.input.building_placement_issuer().unwrap(),
        fixture.sim.session().tick() + 1,
        Command::PlaceReadyBuilding {
            type_id: fixture.sim.interner().get(&name).unwrap(),
            rx: cell.0,
            ry: cell.1,
        },
    );
    fixture
        .input
        .submit_building_placement(&mut fixture.projection.model);
    assert!(fixture.input.targeting_mode.is_none());
    assert!(fixture.input.building_placement_preview.is_none());
    assert!(fixture.input.building_placement_issuer().is_none());
    command
}

fn cancel_envelope(fixture: &Fixture, name: &str) -> CommandEnvelope {
    CommandEnvelope::new(
        fixture.owner,
        fixture.sim.session().tick() + 1,
        Command::CancelProductionByType {
            type_id: fixture.sim.interner().get(name).unwrap(),
            all: false,
        },
    )
}

fn advance_commands(fixture: &mut Fixture, commands: &[CommandEnvelope]) -> SimFrameOutput {
    fixture.sim.queue_commands(commands.iter().cloned());
    let due = fixture.sim.take_due_commands();
    let visits = fixture
        .projection
        .model
        .production_factory_visits(&fixture.sim);
    let projection = std::cell::RefCell::new(&mut fixture.projection);
    let mut clear_request = |type_id| {
        projection
            .borrow_mut()
            .model
            .clear_production_request(type_id)
    };
    fixture
        .sim
        .advance_app_frame(
            &due,
            &fixture.rules,
            67,
            TickLane::Ordinary,
            &mut FrameEffects::default()
                .with_production_strip(&visits)
                .with_production_request_cleared(&mut clear_request),
        )
        .expect("ordinary authoritative command frame")
}

#[test]
#[ignore = "slow; CI runs it"]
fn loaded_ready_tabs_wait_for_the_saved_factory_changed_edge() {
    for already_published in [false, true] {
        let Some(mut fixture) = paid_ready_fixture() else {
            return;
        };
        let owner = fixture.owner;
        // The supplied clear arena still needs its empty map authority for
        // the same validated world restore the ordinary loader uses.
        let overlays = crate::sim::overlay_grid::OverlayGrid::new(
            fixture.sim.session().map_width(),
            fixture.sim.session().map_height(),
        );
        *fixture.sim.overlay_grid_mut_for_test() = Some(overlays);
        if already_published {
            let published = advance_commands(&mut fixture, &[]);
            consume_frame_outputs(&mut fixture, &published, Some(owner));
        }
        let product = ready_product(&fixture, "GAPOWR");
        let type_id = fixture.sim.interner().get("GAPOWR").unwrap();
        roundtrip_fixture_save(&mut fixture, "ready-tab-history");
        // PostLoad6851D9 clears734270 without changing the saved Factory
        // byte or retained links. Completeness still drives the tab flash.
        assert_eq!(
            fixture.projection.model.ready_building_for_tab(
                &fixture.sim,
                owner,
                SidebarTab::Building,
            ),
            None,
        );
        assert_eq!(
            fixture.projection.model.ready_building_tabs(
                &fixture.sim,
                &frame_for(&fixture.sim, RuleSet::empty_for_test(), owner),
                owner
            ),
            [true, true],
        );
        let published = advance_commands(&mut fixture, &[]);
        consume_frame_outputs(&mut fixture, &published, Some(owner));
        assert_eq!(
            fixture.projection.model.ready_building_for_tab(
                &fixture.sim,
                owner,
                SidebarTab::Building,
            ),
            (!already_published).then_some((type_id, product)),
            "only the unconsumed changed edge registers the loaded reference",
        );
    }
}

#[test]
fn building_and_defense_tab_history_outlives_the_single_saved_retry() {
    let Some(mut fixture) = paid_ready_fixture() else {
        return;
    };
    let owner = fixture.owner;
    let published = advance_commands(&mut fixture, &[]);
    consume_frame_outputs(&mut fixture, &published, Some(owner));
    let held = ready_identities(&fixture);
    let _building = submit_ready_building(&mut fixture, "GAPOWR", SidebarTab::Building, (8, 4));
    let _defense = submit_ready_building(&mut fixture, "GAPILL", SidebarTab::Defense, (8, 4));
    assert_eq!(ready_identities(&fixture), held);
    assert_eq!(
        fixture
            .input
            .building_placement_view()
            .saved_retry
            .unwrap()
            .product_id,
        Some(held[1].1),
    );
    assert_eq!(
        [SidebarTab::Building, SidebarTab::Defense].map(|tab| {
            fixture
                .projection
                .model
                .ready_building_for_tab(&fixture.sim, owner, tab)
        }),
        [None, None],
        "the overwritten retry does not resurrect the Building tab reference",
    );

    // An admitted abandonment clears the actual held product even when no
    // placement was submitted. The other tab retains its own reference.
    let Some(mut fixture) = paid_ready_fixture() else {
        return;
    };
    let owner = fixture.owner;
    let published = advance_commands(&mut fixture, &[]);
    consume_frame_outputs(&mut fixture, &published, Some(owner));
    let defense =
        fixture
            .projection
            .model
            .ready_building_for_tab(&fixture.sim, owner, SidebarTab::Defense);
    assert!(defense.is_some());
    let cancel = cancel_envelope(&fixture, "GAPOWR");
    for commands in [&[cancel][..], &[][..]] {
        let frame = advance_commands(&mut fixture, commands);
        consume_frame_outputs(&mut fixture, &frame, Some(owner));
    }
    assert_eq!(
        fixture
            .projection
            .model
            .ready_building_for_tab(&fixture.sim, owner, SidebarTab::Building),
        None,
    );
    assert_eq!(
        fixture
            .projection
            .model
            .ready_building_for_tab(&fixture.sim, owner, SidebarTab::Defense),
        defense,
    );
}

#[test]
#[ignore = "slow; CI runs it"]
fn pending_produce_right_click_suspends_on_arrival_without_duplicate_orders() {
    let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/sidebar_oracle/draw_availability.json",
    ))
    .unwrap();
    for idle in native["pending_right_clicks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|control| control["before"] == 0)
    {
        let name = idle["source"].as_str().unwrap();
        let tab = SidebarTab::all()[idle["tab"].as_u64().unwrap() as usize];
        let Some(mut fixture) = stock_base_fixture(
            "Americans",
            &[
                ("GACNST", 4),
                ("GAPOWR", 10),
                ("GAPILE", 15),
                ("GAREFN", 21),
                ("GAWEAP", 27),
            ],
            false,
        ) else {
            return;
        };
        let category = production::category_for_object(fixture.rules.object(name).unwrap());
        let right_idle = press_cameo(&mut fixture, name, tab, CameoPress::Right { shift: false });
        assert_eq!(right_idle, CameoClick::default());
        assert_eq!(idle["after"], 0);
        assert!(idle["events"].as_array().unwrap().is_empty());
        let type_id = fixture.sim.interner().get(name).unwrap();
        let left = press_cameo(&mut fixture, name, tab, CameoPress::Left);
        assert_eq!(left.order, Some(CameoOrder::Produce));
        crate::app::input::commands::schedule_command_in_sim(
            &mut fixture.sim,
            "Americans",
            Command::QueueProduction { type_id },
        )
        .unwrap();
        assert!(
            fixture
                .projection
                .model
                .cameo_factory(&fixture.sim, fixture.owner, type_id)
                .is_none()
        );

        let right = press_cameo(&mut fixture, name, tab, CameoPress::Right { shift: false });
        assert_eq!(
            right.order,
            Some(CameoOrder::Suspend),
            "{name}: unlinked request1"
        );
        let running = native["pending_right_clicks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|control| control["source"] == name && control["before"] == 1)
            .unwrap();
        assert_eq!(running["events"].as_array().unwrap().len(), 1);
        assert_eq!(running["events"][0]["kind"], 15);
        assert!(right.sound && !right.clear_building_placement);
        assert_eq!(right.eva, Some(sidebar_eva::EVA_ON_HOLD));
        crate::app::input::commands::schedule_command_in_sim(
            &mut fixture.sim,
            "Americans",
            Command::SuspendProduction { category },
        )
        .unwrap();
        assert_eq!(
            fixture.projection.model.cameo_request(type_id),
            Some(CameoRequestState::Held)
        );
        assert_eq!(running["after"], 2);
        let repeated = press_cameo(&mut fixture, name, tab, CameoPress::Right { shift: true });
        assert_eq!(
            repeated,
            CameoClick::default(),
            "{name}: request2 adds no second event"
        );
        let held = native["pending_right_clicks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|control| control["source"] == name && control["before"] == 2)
            .unwrap();
        assert_eq!(held["after"], running["after"]);
        assert!(held["events"].as_array().unwrap().is_empty());
        assert_eq!(fixture.sim.pending_command_snapshot().len(), 2);

        let owner = fixture.owner;
        let frame = advance_commands(&mut fixture, &[]);
        consume_frame_outputs(&mut fixture, &frame, Some(owner));
        let factory = fixture
            .sim
            .production()
            .factories()
            .view(fixture.owner, category)
            .unwrap();
        assert!(
            factory.object.is_some(),
            "the original PRODUCE still executes"
        );
        assert_eq!(factory.cameo_state(), BuildQueueState::Paused);
        let resume = press_cameo(&mut fixture, name, tab, CameoPress::Left);
        assert_eq!(resume.order, Some(CameoOrder::Produce));
        let command = CommandEnvelope::new(
            owner,
            fixture.sim.session().tick() + 1,
            Command::QueueProduction { type_id },
        );
        let frame = advance_commands(&mut fixture, &[command]);
        consume_frame_outputs(&mut fixture, &frame, Some(owner));
        assert_eq!(
            fixture
                .sim
                .production()
                .factories()
                .view(fixture.owner, category)
                .unwrap()
                .cameo_state(),
            BuildQueueState::Building
        );
        // Scheduling alone cannot mutate the retained request. The local
        // click owner and Factory lifecycle keep their separate authorities.
        let request = fixture.projection.model.cameo_request(type_id);
        crate::app::input::commands::schedule_command_in_sim(
            &mut fixture.sim,
            "Americans",
            Command::QueueProduction { type_id },
        )
        .unwrap();
        assert_eq!(fixture.projection.model.cameo_request(type_id), request);
    }
}

// The Infantry request mark falls through to the Vehicle one only without
// Ares (FactoryClass flag fixes 1005CBD0/1005CB30/1005CBF0, hooks
// 0x5005CC/0x50067C/0x5007BE).
#[test]
#[ignore = "slow; CI runs it"]
fn pending_alternating_clicks_retain_native_hold_request_and_resume_on_arrival() {
    let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/sidebar_oracle/draw_availability.json",
    ))
    .unwrap();
    for history in native["pending_click_histories"].as_array().unwrap() {
        let name = history["source"].as_str().unwrap();
        let Some(mut fixture) = stock_base_fixture(
            "Americans",
            &[
                ("GACNST", 4),
                ("GAPOWR", 10),
                ("GAPILE", 15),
                ("GAREFN", 21),
                ("GAWEAP", 27),
            ],
            false,
        ) else {
            return;
        };
        let category = production::category_for_object(fixture.rules.object(name).unwrap());
        for step in history["steps"].as_array().unwrap() {
            let clicked_name = step["source"].as_str().unwrap();
            let clicked_tab = SidebarTab::all()[step["tab"].as_u64().unwrap() as usize];
            let type_id = fixture.sim.interner().get(clicked_name).unwrap();
            let clicked_category =
                production::category_for_object(fixture.rules.object(clicked_name).unwrap());
            let press = match step["press"].as_str().unwrap() {
                "left" => CameoPress::Left,
                "right" => CameoPress::Right { shift: false },
                _ => unreachable!(),
            };
            let click = press_cameo(&mut fixture, clicked_name, clicked_tab, press);
            let event = match click.order {
                Some(CameoOrder::Produce) => Some((14, Command::QueueProduction { type_id })),
                Some(CameoOrder::Suspend) => Some((
                    15,
                    Command::SuspendProduction {
                        category: clicked_category,
                    },
                )),
                None => None,
                _ => panic!("unexpected unlinked pending click: {click:?}"),
            };
            assert_eq!(
                serde_json::json!(
                    event
                        .as_ref()
                        .map(|(kind, _)| *kind)
                        .into_iter()
                        .collect::<Vec<_>>()
                ),
                step["events"],
                "{name}: {press:?} must emit the native events"
            );
            if let Some((_, command)) = event {
                crate::app::input::commands::schedule_command_in_sim(
                    &mut fixture.sim,
                    "Americans",
                    command,
                )
                .unwrap();
            } else {
                assert_eq!(click, CameoClick::default());
            }
            let mut expected: Vec<_> = step["requests"]
                .as_array()
                .unwrap()
                .iter()
                .map(|request| {
                    let id = fixture
                        .sim
                        .interner()
                        .get(request["source"].as_str().unwrap())
                        .unwrap();
                    let state = match request["request_state"].as_u64().unwrap() {
                        1 => CameoRequestState::Started,
                        2 => CameoRequestState::Held,
                        _ => unreachable!(),
                    };
                    (id, state)
                })
                .collect();
            let mut actual: Vec<_> = fixture
                .projection
                .model
                .cameo_strips()
                .requested_ids()
                .filter_map(|id| match id {
                    CameoId::Object(id) => fixture
                        .projection
                        .model
                        .cameo_request(id)
                        .map(|state| (id, state)),
                    CameoId::SuperWeapon(_) => None,
                })
                .collect();
            expected.sort_by_key(|(id, _)| *id);
            actual.sort_by_key(|(id, _)| *id);
            assert_eq!(
                actual, expected,
                "{name}: {press:?} must retain the native request word"
            );
        }
        let frame = advance_commands(&mut fixture, &[]);
        let owner = fixture.owner;
        consume_frame_outputs(&mut fixture, &frame, Some(owner));
        assert_eq!(
            fixture
                .sim
                .production()
                .factories()
                .view(owner, category)
                .unwrap()
                .cameo_state(),
            BuildQueueState::Building,
            "the final native PRODUCE resumes the factory without a fourth SUSPEND"
        );
    }
}

/// Admission summary, not an ordered cursor journal. The production cache
/// owner supplies the link-dependent House prefix during output consumption.
fn placement_facts(frame: &SimFrameOutput) -> Vec<LifecycleOutput> {
    frame
        .lifecycle_outputs
        .iter()
        .copied()
        .filter_map(|output| match output {
            LifecycleOutput::BuildingPlacementRetry { .. }
            | LifecycleOutput::BuildingPlacementSucceeded { .. } => Some(output),
            LifecycleOutput::ProductionFactoryAbandoning {
                owner,
                category: ProductionCategory::Building | ProductionCategory::Defense,
                ..
            } => Some(LifecycleOutput::BuildingProductionAbandoned { owner }),
            _ => None,
        })
        .collect()
}

fn consume_frame_outputs(
    fixture: &mut Fixture,
    frame: &SimFrameOutput,
    local_house: Option<InternedId>,
) -> usize {
    frame
        .lifecycle_outputs
        .iter()
        .filter(|output| consume_lifecycle_output(fixture, output, local_house))
        .count()
}

fn consume_lifecycle_output(
    fixture: &mut Fixture,
    output: &LifecycleOutput,
    local_house: Option<InternedId>,
) -> bool {
    let ares = fixture.rules.ares();
    if let Some(cursor_clear) =
        fixture
            .projection
            .model
            .apply_lifecycle_output(output, local_house, ares)
    {
        fixture
            .input
            .apply_lifecycle_output(&cursor_clear, local_house);
    }
    fixture.input.apply_lifecycle_output(output, local_house)
}

fn install_late_stationary_blocker(fixture: &mut Fixture, cell: (u16, u16)) -> u64 {
    // Original43B740/440580 can reveal this independent stationary object
    // between admitted input and Event execution. Supply that lifecycle
    // boundary through the shared constructor/Unlimbo owner, not a whole
    // trigger cadence or a fabricated failing PLACE return.
    fixture
        .sim
        .spawn_object("GAPILL", "Americans", cell.0, cell.1, 0, &fixture.rules)
        .expect("independent stationary GAPILL blocks the admitted site")
}

fn native_step(history_id: &str, command: &str, occurrence: usize) -> &'static serde_json::Value {
    static CORPUS: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
    let corpus = CORPUS.get_or_init(|| {
        serde_json::from_str(crate::test_fixture::text(
            "tools/sidebar_oracle/cameo_order.json",
        ))
        .expect("executed ready-building corpus")
    });
    let history = corpus["ready_building_histories"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"].as_str() == Some(history_id))
        .unwrap_or_else(|| panic!("native ready-building history {history_id}"));
    history["steps"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|step| step["command"].as_str() == Some(command))
        .nth(occurrence)
        .unwrap_or_else(|| panic!("native {history_id} step {command}"))
}

fn native_after(history_id: &str, command: &str, occurrence: usize) -> &'static serde_json::Value {
    &native_step(history_id, command, occurrence)["after"]
}

fn native_placement_after(
    history_id: &str,
    command: &str,
    occurrence: usize,
) -> &'static serde_json::Value {
    &native_after(history_id, command, occurrence)["placement"]
}

// The executable corpus pins these control-flow fields. Fixture coordinates,
// numeric stable IDs, and camera-derived preview pixels are independent
// inputs rather than assertions of whole native scene parity.
fn assert_current_matches_native(fixture: &Fixture, expected: &serde_json::Value) {
    assert_eq!(
        fixture
            .input
            .targeting_mode
            .as_ref()
            .and_then(TargetingMode::as_building_placement),
        expected["current_type"].as_str(),
    );
    let product_present = match fixture.input.targeting_mode.as_ref() {
        Some(TargetingMode::BuildingPlacement(target)) => target.product_id.is_some(),
        _ => false,
    };
    assert_eq!(product_present, !expected["current_product"].is_null());
    assert_eq!(
        fixture
            .input
            .targeting_mode
            .as_ref()
            .and_then(TargetingMode::as_building_placement)
            .is_some(),
        expected["active_foundation"].as_str() != Some("0x0"),
    );
}

fn assert_saved_matches_native(fixture: &Fixture, expected: &serde_json::Value) {
    assert_eq!(
        fixture
            .input
            .saved_building_placement
            .as_ref()
            .map(|saved| saved.target.type_id()),
        expected["saved_type"].as_str(),
    );
    assert_eq!(
        fixture
            .input
            .saved_building_placement
            .as_ref()
            .is_some_and(|saved| saved.target.product_id.is_some()),
        !expected["saved_product"].is_null(),
    );
    assert_eq!(
        fixture.input.saved_building_placement.is_some(),
        expected["saved_foundation"].as_str() != Some("0x0"),
    );
}

/// Executed HousePlace4FB35F/4FB395 control: an independent stationary
/// GAPILL appears after admission. The failure restores the saved product
/// and House issuer, then consumes that one backup.
#[test]
fn late_stationary_blocker_restores_saved_product_and_requests_preview_refresh() {
    let Some(mut fixture) = paid_ready_fixture() else {
        return;
    };
    let product = ready_product(&fixture, "GAPOWR");
    let command = submit_ready_building(&mut fixture, "GAPOWR", SidebarTab::Building, (8, 4));
    assert!(fixture.input.saved_building_placement.is_some());
    let blocker = install_late_stationary_blocker(&mut fixture, (8, 4));
    let credits = production::credits_for_owner(&fixture.sim, "Americans");
    let frame = advance_commands(&mut fixture, &[command]);

    assert_eq!(frame.tick.executed_commands, 1);
    assert!(!frame.tick.spawned_entities);
    assert_eq!(
        placement_facts(&frame),
        vec![LifecycleOutput::BuildingPlacementRetry {
            owner: fixture.owner
        }]
    );
    assert_eq!(
        frame
            .sound_events
            .iter()
            .filter(|event| matches!(event, SimSoundEvent::CannotDeployHere { owner } if *owner == fixture.owner))
            .count(),
        1
    );
    let owner = fixture.owner;
    assert_eq!(consume_frame_outputs(&mut fixture, &frame, Some(owner)), 1);
    let Some(TargetingMode::BuildingPlacement(target)) = fixture.input.targeting_mode.as_ref()
    else {
        panic!("failed Unlimbo restores the exact saved placement");
    };
    assert_eq!(target.type_id(), "GAPOWR");
    assert_eq!(target.product_id, Some(product));
    assert_eq!(target.owner, fixture.owner);
    assert_eq!(
        fixture.input.building_placement_issuer(),
        Some(fixture.owner)
    );
    assert!(fixture.input.saved_building_placement.is_none());
    assert_eq!(ready_product(&fixture, "GAPOWR"), product);
    let native = native_placement_after(
        "admitted_then_blocked_retry_then_abandon",
        "local_event_corridor",
        0,
    );
    assert_current_matches_native(&fixture, native);
    assert_saved_matches_native(&fixture, native);
    assert!(
        fixture
            .sim
            .entities()
            .get(product)
            .unwrap()
            .lifecycle
            .in_limbo()
    );
    assert!(
        !fixture
            .sim
            .entities()
            .get(blocker)
            .unwrap()
            .lifecycle
            .in_limbo()
    );
    assert_eq!(
        production::credits_for_owner(&fixture.sim, "Americans"),
        credits
    );
    // The consumer requests a fresh actual-cursor preview. This headless
    // fixture does not equate its supplied (8,4) preview with native tactical
    // cursor projection or execute the AppState camera/GPU wrapper.
}

#[test]
#[ignore = "slow; CI runs it"]
fn unlinked_abandon_clears_current_before_product_expiry() {
    for ares_way in [false, true] {
        let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
        let Some(mut fixture) = paid_ready_fixture() else {
            return;
        };
        let owner = fixture.owner;
        let power_type = fixture.sim.interner().get("GAPOWR").unwrap();
        let power_product = ready_product(&fixture, "GAPOWR");
        let pill_type = fixture.sim.interner().get("GAPILL").unwrap();
        let pill_product = ready_product(&fixture, "GAPILL");
        let pill_order = fixture
            .sim
            .production()
            .factories()
            .view(owner, ProductionCategory::Defense)
            .unwrap()
            .construction_order();
        // Supply the executed StripClear6A81B0 helper boundary: no Building
        // links, an independent Defense link, and the real completed product
        // still current. This is not whole UI/scenario reset coverage. Other
        // regressions cover actual gadget Select through the same input owner.
        fixture.projection.model.reset_cameo_seed();
        refresh_fixture_sidebar(&mut fixture, SidebarTab::Building);
        let _ = fixture.projection.model.apply_lifecycle_output(
            &LifecycleOutput::ProductionFactoryLinked {
                owner,
                type_id: pill_type,
                category: ProductionCategory::Defense,
                construction_order: pill_order,
            },
            Some(owner),
            ares_way,
        );
        fixture
            .sim
            .object_find_factory(&fixture.rules, power_product, false, false)
            .expect("the real completed product finds its healthy builder");
        assert!(
            fixture
                .input
                .begin_building_placement("GAPOWR", power_product, owner)
        );
        assert!(
            fixture
                .projection
                .model
                .cameo_factory(&fixture.sim, owner, power_type)
                .is_none()
        );
        let history = "local_unlinked_strip_clear_active_abandon_order";
        assert_current_matches_native(
            &fixture,
            &native_after(history, "strip_clear", 0)["placement"],
        );

        let cancel = cancel_envelope(&fixture, "GAPOWR");
        let frame = advance_commands(&mut fixture, &[cancel]);
        let expiry = frame
            .lifecycle_outputs
            .iter()
            .position(|output| {
                *output
                    == LifecycleOutput::ObjectPointerExpired {
                        stable_id: power_product,
                    }
            })
            .unwrap();
        let native_calls = native_step(history, "house_abandon", 0)["native_calls"]
            .as_array()
            .unwrap();
        let native_expiry = native_calls
            .iter()
            .find(|call| call["name"] == "dispatch_pointer_expired")
            .unwrap();
        let mut clears = 0;
        for (index, output) in frame.lifecycle_outputs.iter().enumerate() {
            if let Some(cursor_clear) =
                fixture
                    .projection
                    .model
                    .apply_lifecycle_output(output, Some(owner), ares_way)
            {
                clears += 1;
                fixture
                    .input
                    .apply_lifecycle_output(&cursor_clear, Some(owner));
            }
            fixture.input.apply_lifecycle_output(output, Some(owner));
            if index == expiry {
                assert_current_matches_native(&fixture, &native_expiry["placement"]);
                assert_eq!(clears, 1, "zero-link House prefix precedes product expiry");
            }
        }
        assert_eq!(clears, 1, "the finish boundary must not clear twice");
        assert_current_matches_native(
            &fixture,
            &native_after(history, "house_abandon", 0)["placement"],
        );
        assert_saved_matches_native(
            &fixture,
            &native_after(history, "house_abandon", 0)["placement"],
        );
        assert!(!fixture.sim.entities().contains(power_product));
        assert!(
            fixture
                .sim
                .production()
                .factories()
                .view(owner, ProductionCategory::Building)
                .is_none()
        );
        assert_eq!(
            fixture
                .projection
                .model
                .cameo_factory(&fixture.sim, owner, pill_type)
                .unwrap()
                .construction_order(),
            pill_order
        );
        assert_eq!(ready_product(&fixture, "GAPILL"), pill_product);
    }
}

/// TacticalPointerExpired6DA57D consumes the saved product transaction while
/// the independent active placement survives. A later failure restores NULL.
#[test]
fn saved_product_expiry_clears_backup_without_clearing_another_current_product() {
    let Some(mut fixture) = paid_ready_fixture() else {
        return;
    };
    let product = ready_product(&fixture, "GAPOWR");
    let submitted = submit_ready_building(&mut fixture, "GAPOWR", SidebarTab::Building, (8, 4));
    assert!(press_ready_cameo(
        &mut fixture,
        "GAPILL",
        SidebarTab::Defense
    ));
    let pending = fixture.input.targeting_mode.clone();
    fixture
        .sim
        .detach_all_pointer_expired(product, &fixture.rules, &mut FrameEffects::default());
    let frame = advance_commands(&mut fixture, &[submitted]);
    let owner = fixture.owner;
    assert_eq!(consume_frame_outputs(&mut fixture, &frame, Some(owner)), 0);
    assert_eq!(fixture.input.targeting_mode, pending);
    assert!(fixture.input.saved_building_placement.is_none());
    assert_saved_matches_native(
        &fixture,
        native_placement_after("saved_product_expiry", "dispatch_pointer_expired", 0),
    );
    assert!(
        production::ready_building_entity_for_owner(
            &fixture.sim,
            &fixture.rules,
            fixture.owner,
            fixture.sim.interner().get("GAPOWR").unwrap(),
        )
        .is_none()
    );
    assert!(
        !production::ready_buildings_for_owner(
            fixture.sim.interner(),
            fixture.sim.production(),
            &fixture.rules,
            "Americans"
        )
        .iter()
        .any(|ready| fixture.sim.resolve(ready.type_id) == "GAPOWR")
    );
    assert!(
        placement_facts(&frame).is_empty(),
        "the expired saved object's queued PLACE is an early guard"
    );

    install_late_stationary_blocker(&mut fixture, (8, 4));
    let failed = CommandEnvelope::new(
        fixture.owner,
        fixture.sim.session().tick() + 1,
        Command::PlaceReadyBuilding {
            type_id: fixture.sim.interner().get("GAPILL").unwrap(),
            rx: 8,
            ry: 4,
        },
    );
    let frame = advance_commands(&mut fixture, &[failed]);
    assert_eq!(
        placement_facts(&frame),
        vec![LifecycleOutput::BuildingPlacementRetry { owner }]
    );
    assert_eq!(consume_frame_outputs(&mut fixture, &frame, Some(owner)), 0);
    assert!(fixture.input.targeting_mode.is_none());
    assert!(fixture.input.saved_building_placement.is_none());
}

#[test]
fn fresh_targeting_reset_drops_current_and_saved_without_consuming_factories() {
    let Some(mut fixture) = paid_ready_fixture() else {
        return;
    };
    let identities = ready_identities(&fixture);
    submit_ready_building(&mut fixture, "GAPOWR", SidebarTab::Building, (8, 4));
    assert!(press_ready_cameo(
        &mut fixture,
        "GAPILL",
        SidebarTab::Defense
    ));
    assert!(fixture.input.saved_building_placement.is_some());
    let hash = fixture.sim.state_hash();
    fixture.input.reset_targeting_for_new_world();

    assert!(fixture.input.targeting_mode.is_none());
    assert!(fixture.input.building_placement_preview.is_none());
    assert!(fixture.input.saved_building_placement.is_none());
    assert!(fixture.input.building_placement_issuer().is_none());
    assert_eq!(ready_identities(&fixture), identities);
    assert_eq!(fixture.sim.state_hash(), hash);
    assert!(press_ready_cameo(
        &mut fixture,
        "GAPOWR",
        SidebarTab::Building
    ));
    assert_eq!(
        fixture.input.building_placement_issuer(),
        Some(fixture.owner)
    );
    // Exercises the input owner's reset; fresh-world production integration
    // is validated separately at the scenario-installation boundary.
    // It does not execute held saved-load/scenario replacement or claim that
    // native RuleType pointers live across a world replacement.
}
