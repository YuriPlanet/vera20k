//! Replay original CompareItems/AddCameo/Recalculate outputs. The fixture
//! supplies type/House inputs; it does not establish full CanBuild timing.

use super::SidebarTab;
use super::cameo_order::{Cameo, CameoId, CameoKey, CameoStrips};
use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::RulesLayerKind;
use crate::rules::native_processing::RulesLayerStack;
use crate::rules::ruleset::HouseCostFactors;
use crate::rules::ruleset::RuleSet;
use crate::sim::intern::StringInterner;
use crate::sim::production_types::ProductionCategory;
use crate::util::native_x87::NativeF32Bits;
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use std::collections::HashSet;
use std::fmt::Write;

fn corpus() -> &'static Value {
    let corpus = crate::test_fixture::json("tools/sidebar_oracle/cameo_order.json");
    assert_eq!(corpus["schema"], 1);
    corpus
}

#[derive(Deserialize)]
struct NativeType {
    id: String,
    kind: i32,
    side: i32,
    tech_level: i32,
    cost: i32,
    ui_name: String,
    considered_aircraft: bool,
    naval: bool,
    build_cat: i32,
    recharge_frames: i32,
    free_unit: Option<String>,
}

struct Fixture {
    types: Vec<NativeType>,
    rules: RuleSet,
    interner: StringInterner,
    side: i32,
    factors: HouseCostFactors,
}

fn factor_bits(values: &Value) -> [NativeF32Bits; 5] {
    let values = values.as_array().unwrap();
    assert_eq!(values.len(), 5);
    std::array::from_fn(|slot| {
        NativeF32Bits::from_bits((values[slot].as_f64().unwrap() as f32).to_bits())
    })
}

impl Fixture {
    fn new(context: &Value) -> Self {
        let types: Vec<NativeType> = serde_json::from_value(context["types"].clone()).unwrap();
        // Feed raw Cost/FreeUnit/BuildCat inputs to the production reader and
        // Cost_Of owner, including the BuildingType override. No cost formula
        // or ordering implementation is reproduced by this adapter.
        let mut ini = String::from("[General]\nSeparateAircraft=yes\n");
        for (kind, section) in [
            (7, "BuildingTypes"),
            (16, "InfantryTypes"),
            (40, "VehicleTypes"),
            (3, "AircraftTypes"),
        ] {
            writeln!(ini, "[{section}]").unwrap();
            for (index, item) in types.iter().filter(|item| item.kind == kind).enumerate() {
                writeln!(ini, "{index}={}", item.id).unwrap();
            }
        }
        for item in types
            .iter()
            .filter(|item| !matches!(item.kind, 31 | 32 | 57))
        {
            writeln!(ini, "[{}]\nCost={}", item.id, item.cost).unwrap();
            if item.build_cat == 5 {
                writeln!(ini, "BuildCat=Combat").unwrap();
            }
            if let Some(free) = &item.free_unit {
                writeln!(ini, "FreeUnit={free}").unwrap();
            }
        }
        let mut interner = StringInterner::new();
        for item in &types {
            interner.intern(&item.id);
        }
        Self {
            types,
            rules: RuleSet::from_ini(&IniFile::from_str(&ini)).unwrap(),
            interner,
            side: context["current_side"].as_i64().unwrap() as i32,
            factors: HouseCostFactors {
                country: context
                    .get("country")
                    .map_or([NativeF32Bits::ONE; 5], factor_bits),
                factory_plant: context
                    .get("plant")
                    .map_or([NativeF32Bits::ONE; 5], factor_bits),
                restricted_factory_plant: NativeF32Bits::ONE,
            },
        }
    }

    fn candidates(&self) -> Vec<Cameo> {
        self.types
            .iter()
            .map(|item| {
                let id = self.interner.get(&item.id).unwrap();
                if matches!(item.kind, 31 | 32 | 57) {
                    Cameo {
                        id: CameoId::SuperWeapon(id),
                        tab: SidebarTab::Defense,
                        available: true,
                        key: CameoKey::SuperWeapon {
                            recharge_frames: item.recharge_frames,
                            name: item.ui_name.clone(),
                        },
                    }
                } else {
                    let vehicle = matches!(item.kind, 3 | 40);
                    Cameo {
                        id: CameoId::Object(
                            match item.kind {
                                7 => ProductionCategory::Building,
                                16 => ProductionCategory::Infantry,
                                3 => ProductionCategory::Aircraft,
                                40 => ProductionCategory::Vehicle,
                                kind => panic!("uncovered native kind {kind}"),
                            }
                            .build_type(id),
                        ),
                        tab: match item.kind {
                            7 if item.build_cat == 5 => SidebarTab::Defense,
                            7 => SidebarTab::Building,
                            16 => SidebarTab::Infantry,
                            3 | 40 => SidebarTab::Vehicle,
                            kind => panic!("uncovered native kind {kind}"),
                        },
                        available: true,
                        key: CameoKey::Techno {
                            own_side: item.side == self.side,
                            considered_aircraft: vehicle && item.considered_aircraft,
                            naval: vehicle && item.naval,
                            tech_level: item.tech_level,
                            cost: self
                                .rules
                                .cost_of(self.rules.object(&item.id).unwrap(), Some(&self.factors)),
                            name: item.ui_name.clone(),
                        },
                    }
                }
            })
            .collect()
    }

    fn name(&self, id: CameoId) -> &str {
        match id {
            CameoId::Object(id) => self.interner.resolve(id.id),
            CameoId::SuperWeapon(id) => self.interner.resolve(id),
        }
    }

    fn assert_order(&self, strips: &CameoStrips, expected: &Value, label: &str) {
        for tab in SidebarTab::all() {
            let actual: Vec<_> = strips
                .items(tab)
                .iter()
                .map(|item| self.name(item.id))
                .collect();
            assert_eq!(
                serde_json::json!(actual),
                expected[tab.tab_index()],
                "{label}, {tab:?}"
            );
        }
    }

    fn assert_costs(&self, expected: &Value) {
        for (name, value) in expected.as_object().unwrap() {
            assert_eq!(
                self.rules
                    .cost_of(self.rules.object(name).unwrap(), Some(&self.factors)),
                value.as_i64().unwrap() as i32,
                "original Cost_Of for {name} with {:?}",
                self.factors,
            );
        }
    }

    fn assert_comparisons(&self, cases: &Value) {
        let candidates = self.candidates();
        let by_name: HashMap<_, _> = candidates
            .iter()
            .map(|item| (self.name(item.id), &item.key))
            .collect();
        for case in cases.as_array().unwrap() {
            let left = case["left"].as_str().unwrap();
            let right = case["right"].as_str().unwrap();
            assert_eq!(
                by_name[left].inserts_before(by_name[right]),
                case["before_or_equal"].as_bool().unwrap(),
                "original CompareItems: {left} versus {right}",
            );
        }
    }
}

#[test]
fn original_pair_matrix_covers_utf16_ties_flag_overlap_and_key_hierarchy() {
    let corpus = corpus();
    let context = &corpus["comparisons"];
    assert_eq!(context["types"].as_array().unwrap().len(), 33);
    assert_eq!(context["cases"].as_array().unwrap().len(), 1089);
    Fixture::new(context).assert_comparisons(&context["cases"]);
}

#[test]
fn original_cost_contexts_use_country_plant_and_free_unit_owners() {
    let corpus = corpus();
    let contexts = corpus["cost_contexts"].as_array().unwrap();
    assert_eq!(contexts.len(), 4);
    for context in contexts {
        let fixture = Fixture::new(context);
        fixture.assert_costs(&context["native_costs"]);
        fixture.assert_comparisons(&context["cases"]);
        assert_eq!(context["cases"].as_array().unwrap().len(), 36);
    }
}

fn replay_history(context: &Value) {
    let mut fixture = Fixture::new(context);
    let mut candidates = fixture.candidates();
    let mut strips = CameoStrips::default();
    let mut unavailable = HashSet::new();
    if let Some(costs) = context.get("initial_native_costs") {
        fixture.assert_costs(costs);
    }
    if let Some(initial) = context["initial_adds"].as_array() {
        for name in initial {
            let item = candidates
                .iter()
                .find(|item| fixture.name(item.id) == name.as_str().unwrap())
                .unwrap();
            assert!(strips.insert(item, false));
        }
        fixture.assert_order(
            &strips,
            &context["initial_order"],
            "initial capacity admissions",
        );
    }
    for (index, step) in context["steps"].as_array().unwrap().iter().enumerate() {
        let action = step["action"].as_str().unwrap();
        let label = format!("{} step {index}: {action}", context["id"]);
        match action {
            "add" => {
                let name = step["id"].as_str().unwrap();
                let item = candidates
                    .iter()
                    .find(|item| fixture.name(item.id) == name)
                    .unwrap();
                assert_eq!(
                    strips.insert(item, false),
                    step["accepted"].as_bool().unwrap(),
                    "{label}, {name}"
                );
            }
            "plant_factors" => {
                fixture.factors.factory_plant = factor_bits(&step["values"]);
                fixture.assert_costs(&step["native_costs"]);
                candidates = fixture.candidates();
                strips.refresh_keys(&candidates);
            }
            "factory_available" | "can_build" | "super_granted" => {
                let name = step["id"].as_str().unwrap();
                let id = candidates
                    .iter()
                    .find(|item| fixture.name(item.id) == name)
                    .unwrap()
                    .id;
                let available = step["value"]
                    .as_bool()
                    .unwrap_or_else(|| step["value"].as_i64().unwrap() != 0);
                if available {
                    unavailable.remove(&id);
                } else {
                    unavailable.insert(id);
                }
            }
            "recalculate" => {
                let tab = step["tab"].as_u64().unwrap() as usize;
                strips.retain(
                    3,
                    |id| {
                        let item = candidates.iter().find(|item| item.id == id).unwrap();
                        item.tab.tab_index() != tab || !unavailable.contains(&id)
                    },
                    false,
                );
            }
            "init_clear" => strips = CameoStrips::default(),
            other => panic!("uncovered native history action {other}"),
        }
        if let Some(order) = step.get("order") {
            fixture.assert_order(&strips, order, &label);
        }
    }
}

// The native insertion order and top row: Ares 3.0 inserts at its own
// lower bound (1002C2D0, hook 0x6A8710) and keeps the top cameo row after
// a removal (1002C660, hook 0x6AA600); see docs/en/ares-sidebar-ui-hooks.md.
#[test]
fn original_histories_preserve_survivors_and_reinsert_using_current_costs() {
    let corpus = corpus();
    let histories = corpus["histories"].as_array().unwrap();
    assert_eq!(histories.len(), 3);
    for history in histories {
        replay_history(history);
    }
}

// Ares 3.0 keeps its own unbounded cameo vector per tab, so the native 75-entry
// capacity history does not hold when Ares plays in the game (`RuleSet::ares`).
#[test]
fn original_capacity_gate_and_duplicate_rejection_do_not_move_entries() {
    replay_history(&corpus()["capacity_history"]);
}

#[test]
fn reconciliation_adds_before_pruning_and_retries_on_the_next_recheck() {
    let corpus = corpus();
    let context = &corpus["capacity_history"];
    let fixture = Fixture::new(context);
    let mut candidates = fixture.candidates();
    let initial: HashSet<_> = context["initial_adds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|name| name.as_str().unwrap())
        .collect();
    for item in &mut candidates {
        item.available = initial.contains(fixture.name(item.id));
    }
    let mut strips = CameoStrips::default();
    assert!(
        strips
            .reconcile_fixture(&candidates, 3, true, false)
            .build_inserted()
    );
    fixture.assert_order(&strips, &context["initial_order"], "initial reconciliation");

    let steps = context["steps"].as_array().unwrap();
    for item in &mut candidates {
        item.available = fixture.name(item.id) != steps[0]["id"].as_str().unwrap();
    }
    assert!(
        !strips
            .reconcile_fixture(&candidates, 3, true, false)
            .build_inserted(),
        "full strip rejects the new item before removing the old one"
    );
    fixture.assert_order(&strips, &steps[2]["order"], "first reconciliation");
    assert!(
        strips
            .reconcile_fixture(&candidates, 3, true, false)
            .build_inserted()
    );
    fixture.assert_order(&strips, &steps[3]["order"], "second reconciliation");
}

/// Native flips the tab buttons and moves the active tab only on the two
/// AddCameo/Recalculate transitions, never from a strip's current contents.
///
/// AddCameo 6A6472 enables the added strip's button and, when no strip held an
/// entry before the insertion, hands ActiveTab to the first populated strip.
/// Recalculate 6AAAE7 disables the button of the strip it just emptied and
/// re-checks ActiveTab the same way. A strip that is empty without such a
/// transition keeps its enabled button, so the executable controls
/// (tools/sidebar_oracle/cameo_order.json) and the four command gates
/// (`StripClass::HasEntries` 6ABAC0) agree.
#[test]
fn native_tab_transitions_follow_add_cameo_and_recalculate() {
    let mut interner = StringInterner::new();
    let unit = interner.intern("TABVEHICLE");
    let building = interner.intern("TABSTRUCTURE");
    let cameo = |id, tab: SidebarTab| Cameo {
        id: CameoId::Object(tab.category().build_type(id)),
        tab,
        available: true,
        key: CameoKey::Techno {
            own_side: true,
            considered_aircraft: false,
            naval: false,
            tech_level: 1,
            cost: 100,
            name: "Test Type".to_string(),
        },
    };

    // The first entry of an empty sidebar selects its own strip.
    let mut strips = CameoStrips::default();
    let first = strips.reconcile_fixture(&[cameo(unit, SidebarTab::Vehicle)], 3, true, false);
    assert_eq!(
        first.transitions().tab_button_disabled(SidebarTab::Vehicle),
        Some(false)
    );
    assert_eq!(
        first.transitions().active_tab_destination(),
        Some(SidebarTab::Vehicle)
    );

    // A later addition into a populated sidebar moves nothing.
    let populated = [
        cameo(unit, SidebarTab::Vehicle),
        cameo(building, SidebarTab::Building),
    ];
    let second = strips.reconcile_fixture(&populated, 3, true, false);
    assert_eq!(
        second
            .transitions()
            .tab_button_disabled(SidebarTab::Building),
        Some(false)
    );
    assert_eq!(second.transitions().active_tab_destination(), None);

    // Recalculate dropping the last vehicle entry disables that strip's own
    // button and re-checks the active tab against the first populated strip.
    let mut pruned = populated;
    pruned[0].available = false;
    let third = strips.reconcile_fixture(&pruned, 3, true, false);
    assert_eq!(
        third.transitions().tab_button_disabled(SidebarTab::Vehicle),
        Some(true)
    );
    assert_eq!(
        third
            .transitions()
            .tab_button_disabled(SidebarTab::Building),
        None
    );
    assert_eq!(
        third.transitions().active_tab_destination(),
        Some(SidebarTab::Building)
    );
    assert_eq!(strips.first_populated_tab(), Some(SidebarTab::Building));

    // Re-reconciling the now empty vehicle strip reports no transition: it was
    // already empty, so native never disabled its button on this pass.
    let fourth = strips.reconcile_fixture(&[cameo(building, SidebarTab::Building)], 3, true, false);
    assert_eq!(
        fourth
            .transitions()
            .tab_button_disabled(SidebarTab::Vehicle),
        None
    );
    assert_eq!(fourth.transitions().active_tab_destination(), None);
}

#[test]
fn original_super_recharge_input_keeps_reader_history_and_native_rounding() {
    let corpus = corpus();
    let reader = &corpus["recharge_reader"];
    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[SuperWeaponTypes]\n0=TESTSW\n[TESTSW]\nType=LightningStorm\n",
    ));
    let read_frames = |layers: &RulesLayerStack| {
        RuleSet::from_rules_layers(layers)
            .unwrap()
            .super_weapon("TESTSW")
            .unwrap()
            .recharge_time_frames
    };
    assert_eq!(
        i64::from(read_frames(&layers)),
        reader["constructor_frames"]
    );
    for case in reader["cases"].as_array().unwrap() {
        assert_eq!(i64::from(read_frames(&layers)), case["before"]);
        let text = case["raw"].as_str().map_or_else(
            || "[TESTSW]\n".to_string(),
            |raw| format!("[TESTSW]\nRechargeTime={raw}\n"),
        );
        layers.push(RulesLayerKind::Scenario, IniFile::from_str(&text));
        assert_eq!(
            i64::from(read_frames(&layers)),
            case["recharge_frames"],
            "original retained RechargeTime reader: {case}",
        );
    }
}

#[test]
fn original_complete_recalculate_preserves_order_and_adjusts_each_strip_scroll() {
    let corpus = corpus();
    let native = &corpus["recalculate_scroll"];
    let fixture = Fixture::new(&serde_json::json!({
        "current_side": 0, "types": native["types"],
    }));
    let candidates = fixture.candidates();
    let cases = native["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 430);
    for case in cases {
        let initial: Vec<_> = case["initial_order"]
            .as_array()
            .unwrap()
            .iter()
            .map(|name| {
                candidates
                    .iter()
                    .find(|item| fixture.name(item.id) == name.as_str().unwrap())
                    .unwrap()
                    .clone()
            })
            .collect();
        let mut strips = CameoStrips::from_retained(
            [Vec::new(), Vec::new(), Vec::new(), initial],
            [0, 0, 0, case["top_row_before"].as_u64().unwrap() as usize],
        );
        let removed: HashSet<_> = case["remove_ids"]
            .as_array()
            .unwrap()
            .iter()
            .map(|name| name.as_str().unwrap())
            .collect();
        // Ares 3.0 replaces Recalculate's TopRow rule (see `retain`); this
        // replays the stock one.
        strips.retain(
            case["visible_slots"].as_u64().unwrap() as usize / 2,
            |id| !removed.contains(fixture.name(id)),
            false,
        );
        assert_eq!(
            strips.scroll_row(SidebarTab::Vehicle),
            case["top_row_after"].as_u64().unwrap() as usize,
            "{}",
            case["id"]
        );
        let actual: Vec<_> = strips
            .items(SidebarTab::Vehicle)
            .iter()
            .map(|item| fixture.name(item.id))
            .collect();
        assert_eq!(serde_json::json!(actual), case["order"], "{}", case["id"]);
        assert_eq!(&strips.scroll_rows()[..3], &[0; 3]);
    }
}

/// Eleven Vehicle cameos: six rows, four visible, so the last TopRow is 2.
fn eleven_vehicle_strips() -> CameoStrips {
    let mut interner = StringInterner::new();
    let entries = (0..11)
        .map(|i| Cameo {
            id: CameoId::Object(
                ProductionCategory::Vehicle.build_type(interner.intern(&format!("U{i}"))),
            ),
            tab: SidebarTab::Vehicle,
            available: true,
            key: CameoKey::Techno {
                own_side: true,
                considered_aircraft: false,
                naval: false,
                tech_level: 1,
                cost: 100,
                name: format!("U{i}"),
            },
        })
        .collect();
    CameoStrips::from_retained([vec![], vec![], vec![], entries], [0; 4])
}

#[test]
fn scroll_arrows_queue_a_page_and_roll_one_row_per_visit() {
    // Sidebar Action 0x006A7780 queues; StripClass::AI 0x006A8B30 rolls.
    let mut strips = eleven_vehicle_strips();
    let tab = SidebarTab::Vehicle;
    // Six rows, four visible: the last TopRow is 2.
    assert!(
        !strips.queue_scroll(tab, false, 4, 4),
        "R-UP at the top scolds"
    );
    assert!(strips.queue_scroll(tab, true, 4, 4));
    let mut rows = Vec::new();
    for _ in 0..4 {
        strips.step_pending_scroll(4);
        rows.push(strips.scroll_row(tab));
    }
    assert_eq!(rows, [1, 2, 2, 2], "one row per visit, stopping at the end");
    assert!(
        !strips.has_pending_scroll(),
        "the blocked remainder is dropped"
    );
    assert!(
        !strips.queue_scroll(tab, true, 4, 4),
        "R-DN at the end scolds"
    );
    assert!(strips.queue_scroll(tab, false, 4, 4));
    strips.step_pending_scroll(4);
    assert_eq!(strips.scroll_row(tab), 1);
}

#[test]
fn scroll_commands_queue_one_row_each_until_the_next_visit() {
    // SidebarClass::Scroll 0x006A6A00 gates on TopRow, not on the queue.
    let mut strips = eleven_vehicle_strips();
    let tab = SidebarTab::Vehicle;
    for _ in 0..3 {
        assert!(strips.queue_scroll(tab, true, 4, 1));
    }
    assert_eq!(strips.scroll_row(tab), 0, "StripClass::AI moves the strip");
    let mut rows = Vec::new();
    for _ in 0..3 {
        strips.step_pending_scroll(4);
        rows.push(strips.scroll_row(tab));
    }
    assert_eq!(rows, [1, 2, 2], "the row past the end is dropped");
    assert!(!strips.has_pending_scroll());
}

#[test]
fn the_observers_arrows_move_one_house_of_two_rows() {
    // Sidebar Action 0x006A7BA2 / 0x006A7CD9 and StripClass::AI 0x006A8BA7:
    // five Houses, of which six rows show three.
    let mut strips = CameoStrips::default();
    strips.set_observer_entries(Some(5));
    let tab = SidebarTab::Building;
    assert!(
        strips.queue_scroll(tab, true, 6, 6),
        "one House is left below"
    );
    strips.step_pending_scroll(6);
    assert_eq!(strips.scroll_row(tab), 1, "a page moves one House");
    assert!(strips.queue_scroll(tab, true, 6, 6));
    strips.step_pending_scroll(6);
    assert_eq!(strips.scroll_row(tab), 2);
    assert!(
        !strips.queue_scroll(tab, true, 6, 6),
        "the last House shows"
    );
    // All five fit on ten rows: nothing moves.
    assert!(strips.queue_scroll(tab, false, 10, 1));
    strips.step_pending_scroll(10);
    assert_eq!(strips.scroll_row(tab), 2);
    assert!(!strips.has_pending_scroll());
}

/// Vehicle cameos `U0..` with rising costs, so the strip order is the index order.
fn costed_vehicle_cameos(count: usize) -> Vec<Cameo> {
    let mut interner = StringInterner::new();
    (0..count)
        .map(|i| Cameo {
            id: CameoId::Object(
                ProductionCategory::Vehicle.build_type(interner.intern(&format!("U{i}"))),
            ),
            tab: SidebarTab::Vehicle,
            available: true,
            key: CameoKey::Techno {
                own_side: true,
                considered_aircraft: false,
                naval: false,
                tech_level: 1,
                cost: 100 + i as i32,
                name: format!("U{i}"),
            },
        })
        .collect()
}

/// Twelve cameos, two visible rows, scrolled to row 2 (top = U4). Native
/// Recalculate 6AA600 jumps to row 3 when the last cameo disappears, or U0;
/// Ares 3.0 `RecheckCameos` (Ares.dll 1002C660) looks U4 up again with
/// `lower_bound` and stays on row 2 (after U0 goes, row 2 starts one cameo past
/// U4, because `lower_bound` passes the cameo itself).
#[test]
fn ares_recalculate_keeps_the_top_cameo_row_where_native_jumps() {
    for ares in [false, true] {
        let after = |removed: &str| {
            let cameos = costed_vehicle_cameos(12);
            let gone = cameos.iter().find(|c| c.key.name() == removed).unwrap().id;
            let mut strips =
                CameoStrips::from_retained([vec![], vec![], vec![], cameos], [0, 0, 0, 2]);
            strips.retain(2, |id| id != gone, ares);
            strips.scroll_row(SidebarTab::Vehicle)
        };
        let (later, earlier) = if ares { (2, 2) } else { (3, 3) };
        assert_eq!(after("U11"), later);
        assert_eq!(after("U0"), earlier);
    }
}

fn priced_vehicle_cameo(id: crate::sim::intern::InternedId, cost: i32) -> Cameo {
    Cameo {
        id: CameoId::Object(ProductionCategory::Vehicle.build_type(id)),
        tab: SidebarTab::Vehicle,
        available: true,
        key: CameoKey::Techno {
            own_side: true,
            considered_aircraft: false,
            naval: false,
            tech_level: 1,
            cost,
            name: "Test Type".to_string(),
        },
    }
}

/// FlashCameo 6AC5F0 compares TypeIndex alone over all 75 records, so a type
/// at index 0 that no entry matches lights the empty record at the strip's
/// count (6AC6F2). A removal moves only the records below the count
/// (Recalculate 6AA9A5..6AAA25), so the lit record keeps its index, and the
/// next InsertEntry 6A8710 overwrites only the record at the count it found.
#[test]
fn an_unmatched_index_zero_flash_lights_the_first_empty_record() {
    let mut interner = StringInterner::new();
    let ids: Vec<_> = (0..3)
        .map(|index| interner.intern(&format!("CAMEO{index}")))
        .collect();
    let mut strips = CameoStrips::default();
    assert!(strips.insert(&priced_vehicle_cameo(ids[1], 100), false));
    assert!(strips.insert(&priced_vehicle_cameo(ids[2], 200), false));
    // No entry has type index 0.
    let index_of = |id: CameoId| match id {
        CameoId::Object(id) => ids
            .iter()
            .position(|known| *known == id.id)
            .map(|i| i as i32 + 1),
        CameoId::SuperWeapon(_) => None,
    };
    strips.flash_type_index(SidebarTab::Vehicle, 0, 30, 1000, index_of, false);
    strips.set_frame(1001);
    assert!(strips.empty_slot_flash_darkened(SidebarTab::Vehicle, 2));
    assert!(!strips.empty_slot_flash_darkened(SidebarTab::Vehicle, 3));

    strips.retain(
        4,
        |id| id != CameoId::Object(ProductionCategory::Vehicle.build_type(ids[1])),
        false,
    );
    assert!(
        strips.empty_slot_flash_darkened(SidebarTab::Vehicle, 2),
        "a removal leaves the lit record where it was"
    );
    assert!(strips.insert(&priced_vehicle_cameo(ids[0], 50), false));
    assert!(strips.empty_slot_flash_darkened(SidebarTab::Vehicle, 2));
    assert!(strips.insert(&priced_vehicle_cameo(ids[1], 100), false));
    assert!(
        !strips.empty_slot_flash_darkened(SidebarTab::Vehicle, 2),
        "the insert at count 2 overwrites the lit record"
    );
    assert!(
        strips
            .items(SidebarTab::Vehicle)
            .iter()
            .all(|entry| !strips.flash_darkened(entry.id)),
        "the new entry's deadline starts at zero (6A87DA)"
    );
}

/// Mouse Save 5BE6D0 writes all 75 records, so a lit empty record survives a
/// load.
#[test]
fn a_lit_empty_record_survives_save_and_load() {
    let mut interner = StringInterner::new();
    let id = interner.intern("CAMEO1");
    let mut strips = CameoStrips::default();
    assert!(strips.insert(&priced_vehicle_cameo(id, 100), false));
    strips.flash_type_index(SidebarTab::Vehicle, 0, 30, 1000, |_| Some(1), false);
    let (deadlines, redraw_until) = strips.saved_flash();
    assert_eq!(deadlines[SidebarTab::Vehicle.tab_index()], [0, 1030]);

    let mut retained: [Vec<Cameo>; 4] = std::array::from_fn(|_| Vec::new());
    retained[SidebarTab::Vehicle.tab_index()] = strips.items(SidebarTab::Vehicle).to_vec();
    let mut loaded = CameoStrips::from_retained(retained, [0; 4]);
    loaded.restore_flash(deadlines, redraw_until);
    loaded.set_frame(1001);
    assert!(loaded.empty_slot_flash_darkened(SidebarTab::Vehicle, 1));
}

#[test]
fn six_tab_counts_availability_scroll_and_fallback_share_retained_cameos() {
    let mut interner = StringInterner::new();
    let mut cameo =
        |name: &str, category: ProductionCategory, naval: bool, considered_aircraft: bool| Cameo {
            id: CameoId::Object(category.build_type(interner.intern(name))),
            tab: SidebarTab::Vehicle,
            available: true,
            key: CameoKey::Techno {
                own_side: true,
                considered_aircraft,
                naval,
                tech_level: 1,
                cost: 100,
                name: name.to_string(),
            },
        };
    let vehicles: Vec<_> = (0..2)
        .map(|i| {
            cameo(
                &format!("VEH{i}"),
                ProductionCategory::Vehicle,
                false,
                i == 1,
            )
        })
        .collect();
    // AircraftType stays Aircraft even when its key carries naval; Kirov-like
    // ConsideredAircraft VehicleTypes stay Vehicle.
    let aircraft: Vec<_> = (0..10)
        .map(|i| {
            cameo(
                &format!("AIR{i}"),
                ProductionCategory::Aircraft,
                i == 0,
                false,
            )
        })
        .collect();
    let naval: Vec<_> = (0..8)
        .map(|i| cameo(&format!("NAV{i}"), ProductionCategory::Ship, true, false))
        .collect();
    let mut entries = Vec::new();
    entries.extend(vehicles);
    entries.extend(aircraft.iter().cloned());
    entries.extend(naval);
    let mut strips = CameoStrips::from_retained([vec![], vec![], vec![], entries], [0; 4]);
    strips.set_six_tabs(true);
    assert_eq!(strips.six_tab_unit_counts(), [2, 10, 8]);
    for tab in [SidebarTab::Vehicle, SidebarTab::Aircraft, SidebarTab::Naval] {
        assert!(strips.six_tab_has_entries(tab));
    }
    assert_eq!(
        strips.six_tab_active_tab(SidebarTab::Aircraft, true),
        SidebarTab::Aircraft
    );
    assert_eq!(
        strips.six_tab_active_tab(SidebarTab::Naval, false),
        SidebarTab::Vehicle
    );

    assert!(strips.queue_scroll(SidebarTab::Aircraft, true, 2, 3));
    assert!(strips.has_pending_scroll());
    strips.step_pending_scroll(2);
    strips.step_pending_scroll(2);
    assert_eq!(strips.scroll_row(SidebarTab::Aircraft), 2);
    assert!(strips.has_pending_scroll());

    // Shrinking Aircraft count to 2 (1 row at 2 columns) clamps extra_scroll_rows.
    let removed: HashSet<_> = aircraft[2..].iter().map(|entry| entry.id).collect();
    strips.retain(2, |id| !removed.contains(&id), false);
    assert_eq!(strips.six_tab_unit_counts(), [2, 2, 8]);
    assert_eq!(strips.scroll_row(SidebarTab::Aircraft), 0);

    // Losing the last Aircraft entry relocates an Aircraft selection to the
    // first populated split tab.
    let removed: HashSet<_> = aircraft[..2].iter().map(|entry| entry.id).collect();
    strips.retain(2, |id| !removed.contains(&id), false);
    assert_eq!(strips.six_tab_unit_counts(), [2, 0, 8]);
    assert!(!strips.six_tab_has_entries(SidebarTab::Aircraft));
    assert_eq!(
        strips.six_tab_active_tab(SidebarTab::Aircraft, true),
        SidebarTab::Vehicle
    );

    // Turning 6-tab mode off clears remaining extra pending scroll so
    // has_pending_scroll does not stay stuck true.
    strips.set_six_tabs(false);
    assert!(!strips.has_pending_scroll());
    assert!(!strips.six_tab_has_entries(SidebarTab::Vehicle));
}
