//! VERA local-view persistence admission and continuation. Native camera and
//! bookmark outputs are consumed by the camera tests and bookmark test below;
//! these entity fixtures test the app/Simulation boundary, not native SAV IO.

use super::{MatchInputState, PreparedSavedLocalView};
use crate::app::types::TargetingMode;
use crate::map::entities::EntityCategory;
use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
use crate::sim::combat::Health;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::game_entity::GameEntity;
use crate::sim::snapshot::saved_local_view::SavedLocalView;
use crate::sim::world::Simulation;
use crate::ui::sidebar::gadget_flash::SidebarGadgetState;
use crate::util::save_codec;

#[test]
fn repair_sell_keep_super_release_priority_and_cancel_before_the_super() {
    use super::TacticalPointerMode;
    use crate::ui::sidebar::gadget_flash::SelectionMode;
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    assert_eq!(
        retail
            .rules
            .super_weapon("NukeSpecial")
            .unwrap()
            .action
            .as_deref(),
        Some("Nuke")
    );
    for mode in [SelectionMode::Repair, SelectionMode::Sell] {
        let mut input = MatchInputState::new(Default::default());
        input.targeting_mode = Some(TargetingMode::SuperWeapon("NukeSpecial".into()));
        let mut sidebar = SidebarGadgetState::new();
        assert!(
            sidebar.toggle_selection_mode(mode, false, 1),
            "entry requests UnselectAll"
        );
        assert_eq!(
            input.tactical_pointer_mode(&sidebar, true),
            TacticalPointerMode::SuperWeapon("NukeSpecial")
        );
        assert_eq!(
            input.tactical_pointer_mode(&sidebar, false),
            TacticalPointerMode::Ordinary
        );
        assert!(input.cancel_pointer_mode(&mut sidebar));
        assert!(!sidebar.repair_mode_on && !sidebar.sell_mode_on);
        assert_eq!(
            input.targeting_mode,
            Some(TargetingMode::SuperWeapon("NukeSpecial".into()))
        );
        assert!(input.cancel_pointer_mode(&mut sidebar));
        assert_eq!(input.targeting_mode, None);
        assert!(!input.cancel_pointer_mode(&mut sidebar));
    }
}

fn fixture() -> (Simulation, RuleSet, MatchInputState) {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n1=UNIT\n[UNIT]\nStrength=100\n",
    ))
    .unwrap();
    let mut sim = Simulation::new();
    let owner = sim.intern("local");
    let type_ref = sim.intern("UNIT");
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(owner));
    for id in 1..=3 {
        let mut entity = GameEntity::new_at_frame_zero_for_test(
            id,
            0,
            0,
            0,
            0,
            owner,
            Health::new(100),
            type_ref,
            EntityCategory::Unit,
            0,
            5,
            false,
        );
        entity.lifecycle.set_object_alive_for_test(true);
        entity.lifecycle.set_in_limbo_for_test(false);
        entity.seldom.selection.set_selected_for_test(id != 2);
        entity.set_object_group_for_test(if id == 1 { 8 } else { 9 });
        sim.entities_mut_for_test().insert(entity);
    }
    let mut input = MatchInputState::new(Default::default());
    input.selection_order = vec![3, 1];
    input.follow_target = Some(3);
    (sim, rules, input)
}

fn serialized_capture(
    input: &MatchInputState,
    sim: &Simulation,
    rules: &RuleSet,
) -> SavedLocalView {
    serialized_capture_with(input, &SidebarGadgetState::new(), sim, rules)
}

fn serialized_capture_with(
    input: &MatchInputState,
    sidebar: &SidebarGadgetState,
    sim: &Simulation,
    rules: &RuleSet,
) -> SavedLocalView {
    let saved = input.capture_saved_local_view(sim, rules, sidebar).unwrap();
    save_codec::deserialize(&save_codec::serialize(&saved).unwrap()).unwrap()
}

fn commit(prepared: PreparedSavedLocalView, input: &mut MatchInputState) {
    prepared.commit_into(input, &mut SidebarGadgetState::new());
}

#[test]
fn player_load_resets_q_producer_state_without_committing_incoming_commands() {
    let (mut sim, rules, mut source) = fixture();
    let mut sounds = crate::audio::events::SoundEventQueue::default();
    source.planning.set_active(
        true,
        Some(sim.client_world()),
        Some(&rules),
        &mut source.selection_state,
        &mut sounds,
    );
    assert!(source.planning.active());
    let saved = serialized_capture(&source, &sim, &rules);
    assert!(
        !saved.modes().planning,
        "active YR PlanMgr mode is not a saved Display cursor mode"
    );

    // Imported earlier VERA view data may contain this bit. It must not
    // reactivate Q, even though native Mouse raw load retains a DIFFERENT
    // legacy Display waypoint byte. Reset6370B0 leaves637AA0 false.
    let mut encoded = serde_json::to_value(saved).unwrap();
    encoded["modes"]["planning"] = serde_json::json!(true);
    let saved: SavedLocalView = serde_json::from_value(encoded).unwrap();
    let owner = sim.session().current_house().unwrap();
    sim.queue_command(CommandEnvelope::new(
        owner,
        2,
        Command::Stop { entity_id: 1 },
    ));
    let queued = sim.pending_command_snapshot();
    let prepared = PreparedSavedLocalView::new(saved, &sim, &rules).unwrap();
    let mut outgoing = MatchInputState::new(Default::default());
    outgoing.planning.set_active(
        true,
        Some(sim.client_world()),
        Some(&rules),
        &mut outgoing.selection_state,
        &mut sounds,
    );
    assert!(outgoing.planning.active());
    outgoing.planning.node_deleted(99, Some(7));
    assert_eq!(outgoing.planning.highlighted_node(), Some(7));
    commit(prepared, &mut outgoing);
    assert!(!outgoing.planning.active());
    assert_eq!(outgoing.planning.highlighted_node(), None);
    assert_eq!(
        sim.pending_command_snapshot(),
        queued,
        "restoration cannot enqueue PLANCOMMIT into the incoming world"
    );
    assert!(!serialized_capture(&outgoing, &sim, &rules).modes().planning);
}

#[test]
fn saved_view_replaces_reused_ids_and_preserves_order_and_raw_bookmarks() {
    let (sim, rules, mut source) = fixture();
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/native_id_snapshot.json",
    ))
    .unwrap();
    let rows = corpus["scenario_bookmarks"].as_array().unwrap();
    assert_eq!(rows.len(), 3);
    let clock_corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/storage_oracle/saved_game_layout.json",
    ))
    .unwrap();
    let clocks = clock_corpus["postload_clock_reset"].as_array().unwrap();
    assert_eq!(clocks.len(), 3);
    for clock in clocks {
        assert_eq!(clock["group_last_slot"], -1);
    }
    for row in rows {
        let input_words: [[i16; 2]; 4] = serde_json::from_value(row["input"].clone()).unwrap();
        let expected: [[i16; 2]; 4] = serde_json::from_value(row["loaded"].clone()).unwrap();
        source
            .view_bookmarks
            .restore_saved_cells(input_words.map(|cell| cell.map(|v| v as u16)));
        let saved = serialized_capture(&source, &sim, &rules);
        let mut outgoing = MatchInputState::new(Default::default());
        outgoing.selection_order = vec![1, 3];
        outgoing.selection_order_pending = true;
        outgoing.follow_target = Some(1);
        outgoing.last_control_group_press = Some((9, std::time::Instant::now()));
        outgoing.view_bookmarks.seed_all(9, 9);
        // This owner restores only established saved facts. A future input
        // lifecycle change must not be smuggled in as blanket initialization.
        outgoing.keys_held.insert(winit::keyboard::KeyCode::KeyA);
        outgoing.zoom_level = 2.0;
        outgoing.zoom_target = 2.0;
        let prepared = PreparedSavedLocalView::new(saved, &sim, &rules).unwrap();
        commit(prepared, &mut outgoing);
        assert_eq!(outgoing.selection_order, [3, 1]);
        assert!(!outgoing.selection_order_pending);
        assert_eq!(sim.projected_control_groups()[0], [2, 3]);
        assert_eq!(sim.projected_control_groups()[9], [1]);
        assert!(
            sim.projected_control_groups()[1..9]
                .iter()
                .all(Vec::is_empty)
        );
        assert!(
            serde_json::to_value(serialized_capture(&outgoing, &sim, &rules))
                .unwrap()
                .get("control_groups")
                .is_none(),
            "the entity snapshot is the only group owner"
        );
        assert_eq!(outgoing.follow_target, Some(3));
        assert_eq!(outgoing.last_control_group_press, None);
        assert_eq!(
            outgoing
                .view_bookmarks
                .saved_cells()
                .map(|cell| cell.map(|v| v as i16)),
            expected,
        );
        assert!(outgoing.keys_held.contains(&winit::keyboard::KeyCode::KeyA));
        assert_eq!(outgoing.zoom_level, 2.0);
        assert_eq!(outgoing.zoom_target, 2.0);
    }
}

#[test]
fn pending_selection_survives_load_until_the_existing_queue_owner_drains_it() {
    let (mut sim, rules, mut input) = fixture();
    input.selection_order = vec![2, 1];
    input.selection_order_pending = true;
    let owner = sim.session().current_house().unwrap();
    sim.queue_command(CommandEnvelope::new(
        owner,
        2,
        Command::Select {
            entity_ids: vec![2, 1],
            additive: false,
        },
    ));
    let queued_before = save_codec::serialize(&sim.pending_command_snapshot()).unwrap();
    let saved = serialized_capture(&input, &sim, &rules);
    assert_eq!(saved.selection_order(), [2, 1]);
    assert!(saved.selection_order_pending());
    let prepared = PreparedSavedLocalView::new(saved, &sim, &rules).unwrap();
    let mut restored = MatchInputState::new(Default::default());
    commit(prepared, &mut restored);
    assert_eq!(restored.selection_order, [2, 1]);
    assert!(restored.selection_order_pending);
    assert_eq!(
        save_codec::serialize(&sim.pending_command_snapshot()).unwrap(),
        queued_before
    );
    assert!(
        !sim.entities()
            .get(2)
            .unwrap()
            .seldom
            .selection
            .is_selected()
    );
    assert!(
        sim.entities()
            .get(3)
            .unwrap()
            .seldom
            .selection
            .is_selected()
    );

    // Model the existing queue receiver draining/refusing this command. The
    // shared reconciliation closes pending mode against committed flags;
    // persistence itself neither applies selection nor invents admission.
    sim.session_mut_for_test().set_tick_for_test(1);
    assert_eq!(sim.take_due_commands().len(), 1);
    let saved = serialized_capture(&restored, &sim, &rules);
    assert!(!saved.selection_order_pending());
    assert_eq!(saved.selection_order(), [1, 3]);
    PreparedSavedLocalView::new(saved, &sim, &rules).unwrap();
}

#[test]
fn malformed_local_view_is_rejected_before_the_outgoing_input_changes() {
    let (sim, rules, input) = fixture();
    let saved = serialized_capture(&input, &sim, &rules);
    let original = serde_json::to_value(&saved).unwrap();
    let cases = [
        ("selection_order", serde_json::json!([3, 3, 1])),
        ("selection_order", serde_json::json!([3, 99])),
        ("selection_order", serde_json::json!([3])),
        ("selection_order_pending", serde_json::json!(true)),
        ("follow_target", serde_json::json!(99)),
        (
            "modes",
            serde_json::json!({"repair": false, "sell": false, "planning": false,
                "targeting": {"SuperWeapon": "MissingSuper"}}),
        ),
        (
            "modes",
            serde_json::json!({"repair": false, "sell": false, "planning": false,
                "targeting": {"BuildingPlacement":
                    {"type_id": "UNIT", "product_id": 99, "owner": "local"}}}),
        ),
        (
            "modes",
            serde_json::json!({"repair": false, "sell": false, "planning": false,
                "targeting": {"BuildingPlacement":
                    {"type_id": "MissingType", "product_id": 1, "owner": "local"}}}),
        ),
        (
            "modes",
            serde_json::json!({"repair": false, "sell": false, "planning": false,
                "targeting": {"BuildingPlacement":
                    {"type_id": "UNIT", "product_id": 1, "owner": "nobody"}}}),
        ),
    ];
    for (key, value) in cases {
        let mut malformed = original.clone();
        malformed[key] = value;
        let malformed: SavedLocalView = serde_json::from_value(malformed).unwrap();
        assert!(
            PreparedSavedLocalView::new(malformed, &sim, &rules).is_err(),
            "{key}"
        );
        assert_eq!(serialized_capture(&input, &sim, &rules), saved);
    }
}

#[test]
fn capture_prunes_departed_references_but_preserves_saved_idle_follow() {
    let (sim, rules, mut input) = fixture();
    input.follow_target = Some(99);
    let saved = serialized_capture(&input, &sim, &rules);
    assert_eq!(sim.projected_control_groups()[0], [2, 3]);
    assert_eq!(saved.follow_target(), None);
    assert_eq!(input.follow_target, Some(99), "capture is read-only");
    let prepared = PreparedSavedLocalView::new(saved, &sim, &rules).unwrap();
    input.follow_target = Some(1);
    commit(prepared, &mut input);
    assert_eq!(input.follow_target, None);
}

/// MouseLoad5BDF70 replaces the raw Display body before no-init6AC840;
/// neither that constructor nor the postload/TabInit6D03A0 chain clears the
/// loaded selected Super+11B8 or Repair/Sell +11B0/+11B1. Loading an idle save
/// therefore replaces an outgoing armed mode even when Options was opened
/// without canceling it.
#[test]
fn idle_saved_view_replaces_outgoing_superweapon_targeting_repair_and_power() {
    let (sim, rules, source) = fixture();
    let saved = serialized_capture(&source, &sim, &rules);
    let mut outgoing = MatchInputState::new(Default::default());
    outgoing.targeting_mode = Some(TargetingMode::SuperWeapon("OutgoingSuper".into()));
    let mut sidebar = SidebarGadgetState::new();
    sidebar.repair_mode_on = true;
    sidebar.power_mode_on = true;

    PreparedSavedLocalView::new(saved, &sim, &rules)
        .unwrap()
        .commit_into(&mut outgoing, &mut sidebar);

    assert_eq!(outgoing.targeting_mode, None);
    assert!(!sidebar.repair_mode_on && !sidebar.sell_mode_on && !sidebar.power_mode_on);
}

/// MouseLoad swizzles the incoming placement object/type at 5BE101/5BE112.
/// An idle save has neither pointer; the old world's preview is only a
/// derived presentation cache and cannot remain armed in the new world.
#[test]
fn idle_saved_view_replaces_outgoing_building_placement_and_preview() {
    let (sim, rules, source) = fixture();
    let saved = serialized_capture(&source, &sim, &rules);
    let mut outgoing = MatchInputState::new(Default::default());
    let owner = sim.session().current_house().unwrap();
    assert!(outgoing.begin_building_placement("UNIT", 1, owner));
    outgoing.building_placement_preview = Some(crate::sim::production::BuildingPlacementPreview {
        rx: 10,
        ry: 20,
        width: 1,
        height: 1,
        valid: true,
        in_build_area: true,
        foundation_visible: true,
        reason: None,
        cells: vec![crate::sim::production::BuildingPlacementCell {
            coord: (10, 20),
            valid: true,
            level: 0,
            slope: 0,
        }],
        wall_autofill_cells: vec![],
    });
    outgoing
        .submit_building_placement(&mut crate::app::sidebar_projection::SidebarModel::default());
    assert!(outgoing.begin_building_placement("UNIT", 3, owner));

    commit(
        PreparedSavedLocalView::new(saved, &sim, &rules).unwrap(),
        &mut outgoing,
    );

    assert_eq!(outgoing.targeting_mode, None);
    assert!(outgoing.building_placement_preview.is_none());
    assert!(outgoing.building_placement_view().saved_retry.is_none());
}

/// Display+11B8 survives the no-init/load chain. A saved selection must also
/// survive; unconditionally clearing modes would only fix the idle case.
#[test]
fn saved_superweapon_targeting_survives_roundtrip_without_charge_admission() {
    let (sim, _, mut source) = fixture();
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n1=UNIT\n[UNIT]\nStrength=100\n\
         [SuperWeaponTypes]\n1=SavedSuper\n[SavedSuper]\nType=LightningStorm\n",
    ))
    .unwrap();
    source.targeting_mode = Some(TargetingMode::SuperWeapon("SavedSuper".into()));
    let saved = serialized_capture(&source, &sim, &rules);
    let mut outgoing = MatchInputState::new(Default::default());

    commit(
        PreparedSavedLocalView::new(saved, &sim, &rules).unwrap(),
        &mut outgoing,
    );

    assert_eq!(outgoing.targeting_mode, source.targeting_mode);
}

/// The swizzled placement product/type and House index +11AC, the
/// foundation latch +0x1174/+0x1181, and the Repair/Sell bytes, come back as
/// saved; the preview is recomputed later.
#[test]
fn saved_placement_and_sell_mode_survive_roundtrip() {
    let (sim, rules, mut source) = fixture();
    let owner = sim.session().current_house().unwrap();
    assert!(source.begin_building_placement("UNIT", 1, owner));
    source.foundation_latch =
        crate::app::input::state::FoundationLatch::from_saved(Some(((8, 4), false)));
    let saved = serialized_capture(&source, &sim, &rules);
    let mut outgoing = MatchInputState::new(Default::default());
    commit(
        PreparedSavedLocalView::new(saved, &sim, &rules).unwrap(),
        &mut outgoing,
    );
    assert_eq!(outgoing.targeting_mode, source.targeting_mode);
    assert_eq!(outgoing.building_placement_issuer(), Some(owner));
    assert!(outgoing.building_placement_preview.is_none());
    assert_eq!(outgoing.foundation_latch, source.foundation_latch);

    let (_, _, idle) = fixture();
    let mut selling = SidebarGadgetState::new();
    selling.sell_mode_on = true;
    let saved = serialized_capture_with(&idle, &selling, &sim, &rules);
    let mut sidebar = SidebarGadgetState::new();
    sidebar.repair_mode_on = true;
    PreparedSavedLocalView::new(saved, &sim, &rules)
        .unwrap()
        .commit_into(&mut outgoing, &mut sidebar);
    assert!(sidebar.sell_mode_on && !sidebar.repair_mode_on);
    assert_eq!(outgoing.targeting_mode, None);
}

/// MouseLoad 5BDF70 restores TabClass IsCommandBarOpen (+0x5544) with the raw
/// Mouse body, so a bar saved closed stays closed over an outgoing open bar.
#[test]
fn saved_closed_command_bar_survives_roundtrip() {
    let (sim, rules, idle) = fixture();
    let mut closed = SidebarGadgetState::new();
    closed.command_bar_closed = true;
    let saved = serialized_capture_with(&idle, &closed, &sim, &rules);
    let mut sidebar = SidebarGadgetState::new();
    let mut outgoing = MatchInputState::new(Default::default());
    PreparedSavedLocalView::new(saved, &sim, &rules)
        .unwrap()
        .commit_into(&mut outgoing, &mut sidebar);
    assert!(sidebar.command_bar_closed);
}
