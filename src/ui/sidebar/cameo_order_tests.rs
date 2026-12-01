//! Replay original CompareItems/AddCameo/Recalculate outputs. The fixture
//! supplies type/House inputs; it does not establish full CanBuild timing.

use super::SidebarTab;
use super::cameo_order::{Cameo, CameoId, CameoKey, CameoStrips};
use crate::sim::intern::StringInterner;

impl CameoStrips {
    /// These older strip-only fixtures supply admitted object identities;
    /// they deliberately do not exercise Building/House admission.
    pub(crate) fn reconcile_fixture(
        &mut self,
        candidates: &[Cameo],
        rows: usize,
        recheck: bool,
        ares: bool,
    ) -> super::cameo_order::CameoReconcile {
        let additions: Vec<_> = candidates
            .iter()
            .filter_map(|item| match item.id {
                CameoId::Object(id) if item.available => Some(id),
                _ => None,
            })
            .collect();
        self.reconcile(candidates, rows, recheck, &additions, ares)
    }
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
    let cameo = |id, tab| Cameo {
        id: CameoId::Object(id),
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

/// Eleven Vehicle cameos: six rows, four visible, so the last TopRow is 2.
fn eleven_vehicle_strips() -> CameoStrips {
    let mut interner = StringInterner::new();
    let entries = (0..11)
        .map(|i| Cameo {
            id: CameoId::Object(interner.intern(&format!("U{i}"))),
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
            id: CameoId::Object(interner.intern(&format!("U{i}"))),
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
        id: CameoId::Object(id),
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
            .position(|known| *known == id)
            .map(|i| i as i32 + 1),
        CameoId::SuperWeapon(_) => None,
    };
    strips.flash_type_index(SidebarTab::Vehicle, 0, 30, 1000, index_of, false);
    strips.set_frame(1001);
    assert!(strips.empty_slot_flash_darkened(SidebarTab::Vehicle, 2));
    assert!(!strips.empty_slot_flash_darkened(SidebarTab::Vehicle, 3));

    strips.retain(4, |id| id != CameoId::Object(ids[1]), false);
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
