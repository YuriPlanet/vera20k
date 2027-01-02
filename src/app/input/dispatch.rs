//! In-game input dispatch primitives (`Layer::Input`): selection policies and
//! ordered-selection mutations, unit-order hotkeys (`Stop`, `Guard`, `Scatter`,
//! `Deploy`), control groups, selection navigation, pure click/band/silo
//! helpers, and developer overlay/black-cell helpers.
//!
//! Cross-layer in-game mouse/hotkey orchestration lives in
//! `crate::app::in_game_dispatch` (`Layer::Entry`); sidebar/cameo presentation
//! actions live in `crate::app::presentation::sidebar_actions`
//! (`Layer::Presentation`).

use crate::app::input::state::MatchInputState;
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::types::PaintedAnchors;
#[cfg(test)]
use crate::app::input::entity_pick::SelectionMutation;
#[cfg(test)]
use crate::sim::command::Command;
use crate::app::input::state::SelectAction;

#[cfg(all(test, tests_app_input_d_z))]
#[path = "area_guard_tests.rs"]
mod area_guard_tests;

#[cfg(all(test, tests_app_input_d_z))]
#[path = "player_scatter_tests.rs"]
mod player_scatter_tests;

#[cfg(all(test, tests_app_input_d_z))]
#[path = "mcv_group_tests.rs"]
mod mcv_group_tests;

mod control_groups;
mod dev_tools;
mod selection;
mod unit_orders;

// Sibling input modules the parts reach as `super::<module>`.
use super::{commands, context_order, transport_orders};

pub use control_groups::{
    GroupPress, GroupPressAction, handle_control_group_command, queue_control_group_assignment,
};
#[cfg(any(all(test, tests_app_input_d_z), feature = "test-support"))]
pub use control_groups::{
    control_group_press_action, schedule_control_group_assignment, team_selection,
    team_walk_members,
};
pub use dev_tools::report_black_cell_causes;
#[cfg(feature = "dev-overlays")]
pub use dev_tools::{
    cycle_terrain_cost_speed_type, request_debug_frame_step_if_paused, toggle_debug_overlay,
    toggle_debug_pause_flags,
};
pub use selection::{
    KeyModifiers, SelectionCtx, apply_selection_action_line_policy, apply_selection_mutation,
    is_alt_held, is_ctrl_held, is_shift_held, queue_selection_snapshot_command,
    reconcile_selection_order_after_sim, selected_in_order, selected_stable_ids_in_order,
    selection_order_for_world, unselect_all, unselect_all_keeping_beacons,
};
#[cfg(all(test, tests_app_input_d_z))]
use selection::{
    apply_selection_action_line_policy_at_frame, frame_selects, insert_selected_id_by_role,
    reconcile_selection_order_for_sim, resolve_selection_mutation, selection_voice_recipients,
};
#[cfg(all(test, tests_app_input_d_z))]
use unit_orders::{
    deploy_key_command, deploy_key_commands, deploy_key_commands_filtered, queue_area_guard_orders,
    queue_scatter_orders, queue_stop_orders,
};
pub use unit_orders::{
    Deployment, panel_deployment, queue_deploy_undeploy_for_selected, queue_guard_for_selected,
    queue_scatter_for_selected, queue_stop_for_selected, stop_qualifies,
};

#[path = "selection_navigation.rs"]
pub mod selection_navigation;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClickActionRoute<T> {
    ContextOrder(T),
    Selection,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionVoicePolicy {
    FirstAdded,
    /// The team walks clear the latch after the first Select they *call*,
    /// whatever it returns (Recall `0x00731344`/`0x00731369`, AddTeam
    /// `0x0073156C`/`0x00731572`, CenterCamera `0x00731481`/`0x00731487`),
    /// so a refused first member leaves the walk silent.
    FirstAttempted,
    EveryAdded,
    Suppressed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionActionLinePolicy {
    Start,
    Preserve,
}

pub const ORDINARY_SELECTION_VOICE_POLICY: SelectionVoicePolicy =
    SelectionVoicePolicy::FirstAdded;
pub const TYPE_SELECT_TAP_VOICE_POLICY: SelectionVoicePolicy =
    SelectionVoicePolicy::EveryAdded;
pub const TEAM_SELECTION_VOICE_POLICY: SelectionVoicePolicy =
    SelectionVoicePolicy::FirstAttempted;
pub const HELD_TYPE_SELECT_VOICE_POLICY: SelectionVoicePolicy =
    SelectionVoicePolicy::Suppressed;
pub const ORDINARY_SELECTION_ACTION_LINE_POLICY: SelectionActionLinePolicy =
    SelectionActionLinePolicy::Start;
pub const TYPE_SELECT_TAP_ACTION_LINE_POLICY: SelectionActionLinePolicy =
    SelectionActionLinePolicy::Preserve;

/// Ask the context action before applying selection/TypeSelect. Raw Shift
/// cannot bypass WhatAction: Ctrl+Shift cancels the selection modifier, and
/// Shift over bare ground is still Move (Techno700706..70071B/700B03).
/// The context owner returns a selection click for Shift over an object.
pub fn route_click_action_before_type_select<T>(
    action: SelectAction,
    context_orders: bool,
    resolve_context_order: impl FnOnce(f32, f32) -> Option<T>,
) -> ClickActionRoute<T> {
    if !context_orders {
        return ClickActionRoute::Selection;
    }
    let SelectAction::Click(sx, sy) = action else {
        return ClickActionRoute::Selection;
    };
    resolve_context_order(sx, sy)
        .map(ClickActionRoute::ContextOrder)
        .unwrap_or(ClickActionRoute::Selection)
}

/// VERA-only input mapping. Explicit attack-move and force-command chords
/// still accept a left-click target; an ordinary left click only selects.
pub fn left_click_can_issue_orders(
    input: &MatchInputState,
    options_profile: &RetailOptionsProfile,
) -> bool {
    !options_profile.right_click_orders()
        || input.attack_move_chord()
        || is_ctrl_held(input)
        || is_alt_held(input)
}

/// What reaches `DisplayClass::BandBox_LeftUp @ 0x004AB9B0`.
#[derive(Debug, Clone, Copy)]
pub enum LeftUp {
    /// A tactical left release that held the capture, at the cursor. The
    /// release resolves its own pick and action (`0x00693271..0x0069328B`).
    Tactical,
    /// The radar's release (`0x00653D58`): `GetObjectAtRadarPixel`'s pick
    /// and, when the action the radar kept is a superweapon's, that action
    /// ([`crate::app::input::radar`]).
    Radar {
        target: crate::render::radar::NativeRadarInputTarget,
        /// The target cell is a radar estimate.
        contact: bool,
        super_weapon: Option<crate::app::input::commands::PlaceAction<'static>>,
        /// VERA minimap beacons: the radar answered the beacon action
        /// ([`crate::app::input::radar::with_minimap_beacon`]).
        beacon: bool,
    },
}

/// Did the band rectangle cover any drawn object? Screen-space rectangle in, the
/// native "is the box empty" answer out.
pub fn band_caught_drawn_object(
    config: &crate::app::config::Config,
    input: &MatchInputState,
    sim_runtime: &SimHost,
    painted_anchors: Option<&PaintedAnchors>,
    sandbox_full_visibility: bool,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    encounter_order: &[u64],
    min_x: f32,
    min_y: f32,
    max_x: f32,
    max_y: f32,
) -> bool {
    let Some(sim) = sim_runtime.runtime().map(|rt| &rt.simulation) else {
        return false;
    };
    let z = input.zoom_level();
    let world = crate::app::input::entity_pick::presented_for(
        config,
        sim_runtime,
        sandbox_full_visibility,
        painted_anchors,
        rules,
        sim,
    );
    crate::app::input::entity_pick::band_rect_contains_drawn_object(
        world,
        encounter_order,
        min_x / z + input.camera_x(),
        min_y / z + input.camera_y(),
        max_x / z + input.camera_x(),
        max_y / z + input.camera_y(),
    )
}

/// Clamp a live or released tactical drag endpoint to the tactical viewport.
pub fn clamp_tactical_drag_endpoint(
    cursor_x: f32,
    cursor_y: f32,
    (left, top, width, height): (u32, u32, u32, u32),
) -> (f32, f32) {
    let (left, top) = (left as f32, top as f32);
    (
        cursor_x.clamp(left, left + width.saturating_sub(1) as f32),
        cursor_y.clamp(top, top + height.saturating_sub(1) as f32),
    )
}

/// The factory a structure tab hotkey hands Manual_Place4FB840 with the
/// tab's ready building `held`: its `ObjectClass::FindFactory(0, 0)`
/// (`0x005F5C20`), or with Ares (0, 1), a powered one
/// (Set{Structure,Defense}TabCommandClass_Execute_Power, Ares.dll
/// `10025150`/`10025130`, hooks `0x00535DB6`/`0x00535E76`).
pub fn ready_tab_factory(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    held: u64,
) -> Option<u64> {
    sim.object_find_factory(rules, held, false, rules.ares_form())
}

/// Restrict a multi-silo superweapon view to the readiness of the clicked silo
/// (`building_id`) so clicking a still-charging silo `#2` refuses cleanly via
/// the native/Ares refusal path instead of firing ready silo `#1`.
pub fn mask_view_for_silo(
    view: &mut crate::sim::superweapon::SuperWeaponView,
    building_id: Option<u64>,
    ares: bool,
) {
    let Some(bid) = building_id else {
        return;
    };
    if view.building_shots.len() < 2 {
        return;
    }
    let shot_ready = view
        .building_shots
        .iter()
        .find(|shot| shot.building_id == bid)
        .is_some_and(|shot| shot.is_ready);
    if !shot_ready {
        view.is_ready = false;
        view.can_fire = false;
        if ares && view.ares_refusal.is_none() {
            view.ares_refusal = Some(crate::sim::superweapon::AresCameoRefusal::NotReady);
        }
    }
}

#[cfg(all(test, tests_app_input_d_z))]
mod drag_tests {
    use super::clamp_tactical_drag_endpoint;
    use crate::app::input::state::{BandBoxState, SelectAction};

    #[test]
    fn item82_captured_drag_live_and_release_endpoints_stop_at_tactical_rect() {
        let tactical = (0, 0, 632, 568);
        let endpoint = clamp_tactical_drag_endpoint(950.0, 650.0, tactical);
        assert_eq!(endpoint, (631.0, 567.0));
        // A battlefield a layout sets in from the frame's corner clamps to
        // its own rectangle.
        let moved = (168, 32, 632, 568);
        assert_eq!(
            clamp_tactical_drag_endpoint(10.0, 5.0, moved),
            (168.0, 32.0)
        );
        assert_eq!(
            clamp_tactical_drag_endpoint(950.0, 650.0, moved),
            (799.0, 599.0)
        );

        let mut band_box = BandBoxState::new();
        band_box.begin_drag(100.0, 100.0);
        band_box.update_drag_clamped(950.0, 650.0, endpoint);
        assert!(band_box.is_band_box_active());
        assert_eq!(band_box.drag_rect(), Some((100.0, 100.0, 631.0, 567.0)));
        let SelectAction::BoxSelect(min_x, min_y, max_x, max_y) =
            band_box.end_drag(endpoint.0, endpoint.1)
        else {
            panic!("active drag must end as a box selection");
        };
        assert_eq!((min_x, min_y, max_x, max_y), (100.0, 100.0, 631.0, 567.0));

        // Pressing near the sidebar and dragging past the activation threshold
        // into the sidebar must activate using the live pointer while keeping
        // the displayed and released drag rectangle clamped inside the tactical
        // viewport.
        let mut edge_box = BandBoxState::new();
        edge_box.begin_drag(630.0, 100.0);
        let clamped_edge = clamp_tactical_drag_endpoint(660.0, 100.0, tactical);
        assert_eq!(clamped_edge, (631.0, 100.0));
        edge_box.update_drag_clamped(660.0, 100.0, clamped_edge);
        assert!(
            edge_box.is_band_box_active(),
            "live pointer past sidebar edge must cross the band-box threshold"
        );
        assert_eq!(
            edge_box.drag_rect(),
            Some((630.0, 100.0, 631.0, 100.0)),
            "displayed drag rectangle must stay clamped inside the tactical rect"
        );
        let SelectAction::BoxSelect(min_x, min_y, max_x, max_y) =
            edge_box.end_drag(clamped_edge.0, clamped_edge.1)
        else {
            panic!("active near-sidebar drag must end as a clamped box selection");
        };
        assert_eq!((min_x, min_y, max_x, max_y), (630.0, 100.0, 631.0, 100.0));
    }
}

#[cfg(all(test, tests_app_input_d_z))]
mod item83_selection_order_tests;

#[cfg(all(test, tests_app_input_d_z))]
mod selection_trigger_tests;

#[cfg(all(test, tests_app_input_d_z))]
mod deploy_key_tests;

#[cfg(all(test, tests_app_input_d_z))]
mod stand_order_tests;

#[cfg(all(test, tests_app_input_d_z))]
mod stop_command_tests {
    use crate::audio::events::GameSoundEvent;
    use crate::sim::command::Command;

    /// `Selection__IssueStopCommand @ 0x00730EA0` stops an own unit and then
    /// plays the retail StopSound (read at `0x0066ADE3`). An enemy alone
    /// does not qualify but still gets the cue; an empty selection gets
    /// nothing (`0x00730EAB`).
    #[test]
    fn stop_issues_to_qualifying_units_then_plays_its_retail_cue() {
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let rules = &retail.rules;
        let stop_sound = rules.general.stop_sound.clone();
        assert!(
            stop_sound
                .as_deref()
                .is_some_and(|name| name.eq_ignore_ascii_case("CommandBar"))
        );
        let mut sim = crate::sim::world::Simulation::new();
        for (index, (name, human)) in [("Americans", true), ("Russians", false)]
            .into_iter()
            .enumerate()
        {
            let id = sim.intern(name);
            let mut house =
                crate::sim::house_state::HouseState::new(id, index as u8, None, human, 0, 10);
            house.set_player_control_for_test(human);
            sim.houses_mut_for_test().register(house);
        }
        let owner = sim.interner().get("Americans").unwrap();
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(owner));
        let own = sim
            .spawn_object("MTNK", "Americans", 10, 10, 0, rules)
            .unwrap();
        let enemy = sim
            .spawn_object("HTNK", "Russians", 12, 10, 0, rules)
            .unwrap();
        let cue = |sounds: &[GameSoundEvent]| matches!(sounds, [GameSoundEvent::UiSound { sound_id }] if Some(sound_id.name_in(rules)) == stop_sound.as_deref());

        assert!(cue(&super::queue_stop_orders(&mut sim, rules, vec![own])));
        let stops: Vec<_> = sim
            .pending_command_snapshot()
            .into_iter()
            .map(|envelope| envelope.payload)
            .collect();
        assert!(matches!(stops.as_slice(), [Command::Stop { entity_id }] if *entity_id == own));

        assert!(cue(&super::queue_stop_orders(&mut sim, rules, vec![enemy])));
        assert_eq!(sim.pending_command_snapshot().len(), 1);
        assert!(super::queue_stop_orders(&mut sim, rules, Vec::new()).is_empty());
    }
}

#[cfg(all(test, tests_app_input_d_z))]
mod modifier_tests {
    use super::KeyModifiers;

    /// A bare-key command fires only with no modifier held; the dispatcher
    /// rejects it under Ctrl, Alt or Shift and then looks for a chord binding
    /// that stock does not have.
    #[test]
    fn bare_key_bindings_require_no_modifier() {
        let bare = KeyModifiers::default();
        assert!(bare.none());
        assert!(!bare.any());
        for m in [
            KeyModifiers {
                shift: true,
                ..Default::default()
            },
            KeyModifiers {
                ctrl: true,
                ..Default::default()
            },
            KeyModifiers {
                alt: true,
                ..Default::default()
            },
        ] {
            assert!(m.any(), "{m:?} should block a bare-key binding");
            assert!(!m.none());
        }
    }

    #[test]
    fn exact_modifier_sets_do_not_overlap() {
        let ctrl_shift = KeyModifiers {
            shift: true,
            ctrl: true,
            alt: false,
        };
        assert!(!ctrl_shift.only_ctrl());
        assert!(!ctrl_shift.only_shift());
        assert!(!ctrl_shift.only_alt());
        assert!(ctrl_shift.dev_chord());
    }
}

#[cfg(all(test, tests_app_input_d_z))]
mod context_click_route_tests {
    use super::*;

    #[test]
    fn click_modifiers_are_resolved_before_selection() {
        // This boundary previously skipped the resolver for every raw Shift
        // click, including Ctrl+Shift attack-move and Shift ground Move.
        let mut resolved = 0;
        let route =
            route_click_action_before_type_select(SelectAction::Click(12.0, 34.0), true, |x, y| {
                resolved += 1;
                assert_eq!((x, y), (12.0, 34.0));
                Some("admitted context action")
            });
        assert_eq!(resolved, 1);
        assert_eq!(
            route,
            ClickActionRoute::ContextOrder("admitted context action")
        );
        let selection = route_click_action_before_type_select::<()>(
            SelectAction::Click(12.0, 34.0),
            true,
            |_, _| None,
        );
        assert_eq!(selection, ClickActionRoute::Selection);
        assert_eq!(
            route_click_action_before_type_select::<()>(SelectAction::None, true, |_, _| panic!(
                "a box/empty selection action is not a context click"
            )),
            ClickActionRoute::Selection
        );
    }

    #[test]
    fn right_click_orders_leave_an_ordinary_left_click_to_selection() {
        assert_eq!(
            route_click_action_before_type_select::<()>(
                SelectAction::Click(12.0, 34.0),
                false,
                |_, _| panic!("with Right-Click Orders a plain left click only selects"),
            ),
            ClickActionRoute::Selection
        );
    }

    #[test]
    fn mask_view_for_silo_refuses_charging_silo_while_another_is_ready() {
        use crate::sim::superweapon::{
            AresCameoRefusal, SuperWeaponBuildingShot, SuperWeaponDisplay, SuperWeaponStatus,
            SuperWeaponView,
        };
        let base = SuperWeaponView {
            type_id: crate::sim::intern::InternedId::default(),
            use_ai_targeting: false,
            display_name: "Nuclear Strike".to_owned(),
            progress: 1.0,
            display: SuperWeaponDisplay {
                stage: 54,
                draw_progress: false,
                status: Some(SuperWeaponStatus::Ready),
            },
            is_ready: true,
            is_online: true,
            should_flash_tab: true,
            can_fire: true,
            can_afford: true,
            constraints_blocked: false,
            ares_refusal: None,
            ready_shots: 1,
            building_shots: vec![
                SuperWeaponBuildingShot {
                    building_id: 101,
                    progress: 1.0,
                    display: SuperWeaponDisplay {
                        stage: 54,
                        draw_progress: false,
                        status: Some(SuperWeaponStatus::Ready),
                    },
                    is_ready: true,
                    frames_left: 0,
                },
                SuperWeaponBuildingShot {
                    building_id: 102,
                    progress: 0.4,
                    display: SuperWeaponDisplay {
                        stage: 22,
                        draw_progress: true,
                        status: None,
                    },
                    is_ready: false,
                    frames_left: 5400,
                },
            ],
            ares_show_cameo: true,
            phobos_tab_index: 1,
        };

        // Clicking ready silo #1 (101) keeps `can_fire == true`.
        let mut ready_silo = base.clone();
        mask_view_for_silo(&mut ready_silo, Some(101), true);
        assert!(ready_silo.can_fire);
        assert!(ready_silo.is_ready);
        assert_eq!(ready_silo.ares_refusal, None);

        // Clicking charging silo #2 (102) refuses instead of firing silo #1.
        let mut charging_silo = base;
        mask_view_for_silo(&mut charging_silo, Some(102), true);
        assert!(!charging_silo.can_fire);
        assert!(!charging_silo.is_ready);
        assert_eq!(charging_silo.ares_refusal, Some(AresCameoRefusal::NotReady));
    }
}

#[cfg(all(test, tests_app_input_d_z))]
#[path = "building_occupant_deploy_tests.rs"]
mod building_occupant_deploy_tests;
