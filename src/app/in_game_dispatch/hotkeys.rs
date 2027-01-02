//! Keyboard command dispatch (`Layer::Entry`): TypeSelect key edges, one-shot
//! hotkey presses, window commands, command-bar slots, the home-camera jump,
//! and the Ctrl+Shift developer hotkey chord.

use winit::event::ElementState;
#[cfg(feature = "dev-overlays")]
use winit::keyboard::KeyCode;

use super::{apply_sidebar_action, handle_options_hotkey};
use crate::app::PlatformState;
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::diagnostics::performance_overlay::PerformanceOverlay;
use crate::app::diagnostics::state::DiagnosticsState;
#[cfg(feature = "dev-overlays")]
use crate::app::diagnostics::state::{DebugFrameStep, DebugOverlay};
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::state::FrontendState;
use crate::app::input::commands::{preferred_local_owner_name, queue_house_cheer};
#[cfg(feature = "dev-overlays")]
use crate::app::input::dispatch::KeyModifiers;
use crate::app::input::dispatch::{
    GroupPress, GroupPressAction, TYPE_SELECT_TAP_ACTION_LINE_POLICY, TYPE_SELECT_TAP_VOICE_POLICY,
    apply_selection_action_line_policy, apply_selection_mutation, handle_control_group_command,
    queue_control_group_assignment, queue_deploy_undeploy_for_selected, queue_guard_for_selected,
    queue_scatter_for_selected, queue_stop_for_selected, selected_stable_ids_in_order,
    selection_navigation,
};
use crate::app::input::entity_pick::{
    compute_type_select_tap, map_entity_creation_order,
};
use crate::app::input::hotkeys::{HotkeyCommand, HotkeyFallback, HotkeyResolution};
use crate::app::maps::Maps;
#[cfg(feature = "dev-overlays")]
use crate::app::match_runtime::frame_pacer::LocalFramePacer;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::sidebar_actions::{
    WheelAction, press_super_weapon, select_sidebar_tab_command, sidebar_scroll_command,
};
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::strings::Strings;
use crate::app::types::OrderMode;
use crate::app::ui_sound::{UiSound, UiSounds, play_ui_sounds};
use crate::ui::shell::controller::DialogController;
use crate::ui::sidebar::SidebarAction;

/// Handle TypeSelect key press/release edges.
pub(crate) fn handle_type_select_key_edge(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
    resolution: HotkeyResolution,
    physical_code: winit::keyboard::KeyCode,
    element_state: ElementState,
    repeat: bool,
) -> bool {
    if match_state.is_input_locked() {
        return false;
    }
    let is_type_select = resolution == HotkeyResolution::Command(HotkeyCommand::TypeSelect);
    if element_state.is_pressed() {
        if !is_type_select {
            return false;
        }
        match_state.input.type_select_mut().press(
            physical_code,
            crate::util::time::Instant::now(),
            repeat,
        );
        return true;
    }
    if !is_type_select && !match_state.input.type_select().owns_key(physical_code) {
        return false;
    }
    let execute_tap = match_state
        .input
        .type_select_mut()
        .release(physical_code, crate::util::time::Instant::now());
    if execute_tap {
        execute_type_select_tap(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            rules_source,
            shell_rules,
            strings,
            sounds,
            settings,
        );
    }
    true
}

pub(crate) fn execute_type_select_tap(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
) {
    // `TypeSelectCommand::ExecuteTap @ 0x00732950` does nothing at all while
    // A8B538 is set (0x00732961), the defeat guard P, Health and Y share.
    if match_state
        .sim_runtime
        .runtime()
        .is_some_and(|rt| !selection_navigation::selection_navigation_allowed(&rt.simulation))
    {
        return;
    }
    match_state.input.type_select_mut().prepare_tap_scope();
    let result = {
        let Some(sim) = match_state.sim_runtime.runtime().map(|rt| &rt.simulation) else {
            return;
        };
        let screen_order =
            crate::app::presentation::instances::tactical_screen_entity_encounter_order(
                platform,
                renderer,
                frontend.chrome.screen(),
                match_state.presentation_view(),
                settings,
            );
        let map_order = map_entity_creation_order(sim.entities());
        let current = selected_stable_ids_in_order(
            match_state.sim_runtime.runtime().map(|rt| &rt.simulation),
            crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                match_state.sim_runtime.rules(),
            ),
            match_state.input.selection_order(),
            match_state.input.selection_order_pending(),
        );
        let fog = (!match_state.control.sandbox_full_visibility())
            .then_some((sim.fog(), sim.house_alliances().as_map()));
        compute_type_select_tap(
            sim,
            &screen_order,
            &map_order,
            &current,
            fog,
            preferred_local_owner_name(&match_state.sim_runtime).as_deref(),
            crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                match_state.sim_runtime.rules(),
            ),
            Some(sim.interner()),
            match_state
                .match_presentation
                .toggles()
                .type_select_use_ifv_mode(),
            match_state.input.type_select().across_map(),
        )
    };
    let outcome = result.outcome;
    let across_map = result.across_map;
    let mut sel_ctx = match_state.selection_ctx(
        platform,
        renderer,
        diag,
        frontend,
        rules_source,
        shell_rules,
        settings,
    );
    apply_selection_mutation(
        &mut sel_ctx,
        sounds,
        result.mutation,
        TYPE_SELECT_TAP_VOICE_POLICY,
    );
    match_state
        .input
        .type_select_mut()
        .finish_tap(outcome, across_map);
    let mut ctx = match_state.message_ctx(
        platform,
        renderer,
        diag,
        frontend,
        rules_source,
        shell_rules,
        settings,
    );
    crate::app::input::messages::post_type_select_feedback(&mut ctx, strings, outcome.csf_key());
    // Native marks the tactical display dirty here but does not start action
    // lines. The visible-window event loop already requests a redraw from
    // `about_to_wait`, so the tap needs no duplicate redraw request.
    apply_selection_action_line_policy(
        &match_state.sim_runtime,
        match_state.match_presentation.effects_mut().target_lines_mut(),
        TYPE_SELECT_TAP_ACTION_LINE_POLICY,
    );
}

fn delete_selected_beacon(match_state: &mut MatchState) {
    let mode = match_state.session_mode();
    let effects = crate::app::input::beacon::delete_selected(
        match_state.match_presentation.beacons_mut(),
        &match_state.sim_runtime,
        &mut match_state.session,
        mode,
    );
    match_state.apply_beacon_minimap_effects(effects);
}

pub(crate) fn handle_hotkey_pressed(
    platform: &mut PlatformState,
    config: &crate::app::config::Config,
    renderer: &mut RendererState,
    diag: &mut DiagnosticsState,
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &mut Maps,
    match_state: &mut MatchState,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &mut Strings,
    audio: &mut AppAudioRuntime,
    persistence: &mut PersistenceState,
    settings: &mut RetailOptionsProfile,
    resolution: HotkeyResolution,
    physical_code: winit::keyboard::KeyCode,
) {
    if crate::app::match_runtime::sim_tick::network_failure_pending(
        frontend.chrome.screen(),
        match_state.control.frame_stopped(),
        &match_state.sim_runtime,
    ) {
        return;
    }
    handle_hotkey_pressed_inner(
        platform,
        config,
        renderer,
        diag,
        shell_art,
        frontend,
        dialogs,
        shell_layout,
        maps,
        match_state,
        shell_rules,
        process_assets,
        strings,
        audio,
        persistence,
        settings,
        resolution,
        physical_code,
    );
    crate::app::input::commands::reconcile_paid_super_weapon_cursor(
        &match_state.input,
        &mut match_state.sim_runtime,
        &match_state.match_diagnostics,
        match_state.live_network.as_ref(),
    );
}

fn handle_hotkey_pressed_inner(
    platform: &mut PlatformState,
    config: &crate::app::config::Config,
    renderer: &mut RendererState,
    diag: &mut DiagnosticsState,
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &mut Maps,
    match_state: &mut MatchState,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &mut Strings,
    audio: &mut AppAudioRuntime,
    persistence: &mut PersistenceState,
    settings: &mut RetailOptionsProfile,
    resolution: HotkeyResolution,
    physical_code: winit::keyboard::KeyCode,
) {
    if match_state.is_input_locked()
        && resolution != HotkeyResolution::Command(HotkeyCommand::Options)
    {
        return;
    }
    match resolution {
        HotkeyResolution::Command(command) => {
            let rules_source =
                crate::app::shell_rules::RulesSource::of(frontend.chrome.shell_route(), frontend.chrome.screen());
            dispatch_retail_hotkey(
                platform,
                config,
                renderer,
                diag,
                shell_art,
                frontend,
                dialogs,
                shell_layout,
                maps,
                match_state,
                rules_source,
                shell_rules,
                process_assets,
                strings,
                audio,
                persistence,
                settings,
                command,
            )
        }
        // Backspace targets the selected beacon even if a waypoint is highlighted.
        HotkeyResolution::Fallback(HotkeyFallback::DeleteSelectedBeacon) => {
            delete_selected_beacon(match_state);
        }
        HotkeyResolution::Fallback(HotkeyFallback::DiplomacyDialog) => {
            let rules_source =
                crate::app::shell_rules::RulesSource::of(frontend.chrome.shell_route(), frontend.chrome.screen());
            crate::app::menus_driver::open_diplomacy(
                platform,
                config,
                renderer,
                shell_art,
                frontend,
                dialogs,
                shell_layout,
                match_state,
                rules_source,
                shell_rules,
                process_assets,
                strings,
                audio,
                persistence,
                settings,
                crate::app::input::diplomacy::DiplomacyRequest::Hotkey,
            );
        }
        HotkeyResolution::Fallback(HotkeyFallback::UnitTabBackward) => {
            if match_state.match_presentation.sidebar_layout_spec().six_tabs {
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    frontend.chrome.shell_route(),
                    frontend.chrome.screen(),
                );
                let mut sounds = UiSounds::default();
                let index = match_state.match_presentation.sidebar().unit_tab_cycle_index(true);
                let frontend_view = frontend.presentation_view(match_state.session_mode());
                select_sidebar_tab_command(
                    platform,
                    renderer,
                    diag,
                    frontend_view,
                    &mut match_state.presentation_mut(),
                    rules_source,
                    shell_rules,
                    strings,
                    &mut sounds,
                    settings,
                    index,
                );
                play_ui_sounds(
                    crate::app::shell_rules::active_rules(
                        rules_source,
                        shell_rules,
                        match_state.sim_runtime.rules(),
                    ),
                    process_assets.audio_catalog(),
                    &mut audio.sfx_player,
                    sounds,
                );
            }
        }
        HotkeyResolution::Fallback(
            HotkeyFallback::ArrowLeft
            | HotkeyFallback::ArrowUp
            | HotkeyFallback::ArrowRight
            | HotkeyFallback::ArrowDown,
        ) => {}
        HotkeyResolution::Unhandled => {
            #[cfg(feature = "dev-overlays")]
            if KeyModifiers::from_modifiers_state(match_state.input.hotkey_modifiers()).dev_chord() {
                handle_dev_hotkey_pressed(
                    platform,
                    config,
                    renderer,
                    diag,
                    shell_art,
                    frontend,
                    dialogs,
                    shell_layout,
                    match_state,
                    shell_rules,
                    process_assets,
                    strings,
                    audio,
                    persistence,
                    settings,
                    physical_code,
                );
            }
            // Builds without `dev-overlays` (release) carry no dev chord.
            #[cfg(not(feature = "dev-overlays"))]
            let _ = physical_code;
        }
    }
    let rules_source =
        crate::app::shell_rules::RulesSource::of(frontend.chrome.shell_route(), frontend.chrome.screen());
    let frontend_view = frontend.presentation_view(match_state.session_mode());
    crate::app::presentation::sidebar_render::refresh_sidebar_projection(
        platform,
        renderer,
        diag,
        frontend_view,
        &mut match_state.presentation_mut(),
        rules_source,
        shell_rules,
        process_assets,
        strings,
        audio,
        settings,
    );
}

/// Pure presentation and camera hotkeys allowed while watching a live match or
/// playing back a replay (never issues orders or mutates simulation state).
pub(crate) fn viewer_presentation_command(
    resolution: HotkeyResolution,
) -> Option<HotkeyCommand> {
    match resolution {
        HotkeyResolution::Command(
            command @ (HotkeyCommand::PerformanceStats
            | HotkeyCommand::ThreadStats
            | HotkeyCommand::LockCursor
            | HotkeyCommand::FullScreen
            | HotkeyCommand::StringKeys
            | HotkeyCommand::SuperweaponTimers
            | HotkeyCommand::ConvenienceHelp
            | HotkeyCommand::RelationColors
            | HotkeyCommand::TeamColours
            | HotkeyCommand::ToggleHdArt
            | HotkeyCommand::CenterOnRadarEvent),
        ) => Some(command),
        _ => None,
    }
}

pub(crate) fn dispatch_retail_hotkey(
    platform: &mut PlatformState,
    config: &crate::app::config::Config,
    renderer: &mut RendererState,
    diag: &DiagnosticsState,
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &mut Maps,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &mut Strings,
    audio: &mut AppAudioRuntime,
    persistence: &PersistenceState,
    settings: &mut RetailOptionsProfile,
    command: HotkeyCommand,
) {
    if crate::app::input::hotkeys::is_controller_command(command)
        && !match_state.input.controller_keys()
        && !match_state.sim_runtime.copilot_active()
    {
        return;
    }
    let mut sounds = UiSounds::default();
    if matches!(
        command,
        HotkeyCommand::Ferry
            | HotkeyCommand::GuardZone
            | HotkeyCommand::PlanningMode
            | HotkeyCommand::PlaceBeacon
    ) {
        match_state.input.cancel_unit_target();
    }
    match command {
        // Held camera commands are sampled by queue_keyboard_scroll.
        HotkeyCommand::CameraUp
        | HotkeyCommand::CameraDown
        | HotkeyCommand::CameraLeft
        | HotkeyCommand::CameraRight => {}
        HotkeyCommand::HealthNav => {
            let kind = crate::app::types::CategoryNavigationKind::Health;
            let rules = crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                match_state.sim_runtime.rules(),
            );
            let screen_order = if selection_navigation::needs_screen_order_for_category(
                &match_state.input,
                &match_state.sim_runtime,
                rules,
                kind,
            ) {
                crate::app::presentation::instances::tactical_screen_entity_encounter_order(
                    platform,
                    renderer,
                    frontend.chrome.screen(),
                    match_state.presentation_view(),
                    settings,
                )
            } else {
                Vec::new()
            };
            let (mut ctx, _, target_lines) = match_state.selection_and_gadgets_ctx(
                platform,
                renderer,
                diag,
                frontend,
                rules_source,
                shell_rules,
                settings,
            );
            selection_navigation::execute_category_navigation(
                &mut ctx,
                target_lines,
                &screen_order,
                strings,
                &mut sounds,
                kind,
            );
        }
        HotkeyCommand::CombatantSelect => {
            let screen_order = if match_state.sim_runtime.runtime().is_some_and(|rt| {
                selection_navigation::selection_navigation_allowed(&rt.simulation)
            }) {
                crate::app::presentation::instances::tactical_screen_entity_encounter_order(
                    platform,
                    renderer,
                    frontend.chrome.screen(),
                    match_state.presentation_view(),
                    settings,
                )
            } else {
                Vec::new()
            };
            let (mut ctx, _, target_lines) = match_state.selection_and_gadgets_ctx(
                platform,
                renderer,
                diag,
                frontend,
                rules_source,
                shell_rules,
                settings,
            );
            selection_navigation::execute_combatant_selection(
                &mut ctx,
                target_lines,
                &screen_order,
                strings,
                &mut sounds,
            );
        }
        HotkeyCommand::NextObject | HotkeyCommand::PreviousObject => {
            let direction = if command == HotkeyCommand::NextObject {
                selection_navigation::ObjectDirection::Next
            } else {
                selection_navigation::ObjectDirection::Previous
            };
            let selected = {
                let (mut ctx, gadgets, _) = match_state.selection_and_gadgets_ctx(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    rules_source,
                    shell_rules,
                    settings,
                );
                selection_navigation::execute_object_navigation(
                    &mut ctx,
                    gadgets,
                    &mut sounds,
                    direction,
                )
            };
            if selected {
                let (input, world) = match_state.camera_mut();
                crate::app::input::camera::center_view_on_selection(
                    platform,
                    renderer,
                    frontend.chrome.screen(),
                    input,
                    world,
                    rules_source,
                    shell_rules,
                    settings,
                );
                platform.window.request_redraw();
            }
        }
        HotkeyCommand::CursorCheat => {
            // 537EF0: flag only; the next mouse move refreshes the tooltip.
            match_state.input.toggle_cursor_coordinates();
        }
        HotkeyCommand::StopObject => {
            let (input, match_audio, mut bus) = match_state.input_command_bus(
                platform,
                renderer,
                diag,
                frontend,
                rules_source,
                shell_rules,
                settings,
            );
            queue_stop_for_selected(input, &mut bus, match_audio, strings, &mut sounds);
        }
        HotkeyCommand::DeployObject => {
            let priority_deploy_filtering =
                match_state.match_presentation.priority_deploy_filtering();
            let (input, match_audio, mut bus) = match_state.input_command_bus(
                platform,
                renderer,
                diag,
                frontend,
                rules_source,
                shell_rules,
                settings,
            );
            queue_deploy_undeploy_for_selected(
                input,
                &mut bus,
                match_audio,
                strings,
                &mut sounds,
                priority_deploy_filtering,
            );
        }
        HotkeyCommand::GuardObject => {
            let (input, match_audio, mut bus) = match_state.input_command_bus(
                platform,
                renderer,
                diag,
                frontend,
                rules_source,
                shell_rules,
                settings,
            );
            queue_guard_for_selected(input, &mut bus, match_audio, strings, &mut sounds);
        }
        // Set{Structure,Defense,Infantry,Unit}TabCommandClass::Execute
        // 535D90/535E50/535F10/535FA0: the target strip must hold an entry, and
        // the two structure tabs then place their completed building.
        HotkeyCommand::StructureTab => select_sidebar_tab_command(
            platform,
            renderer,
            diag,
            frontend.presentation_view(match_state.session_mode()),
            &mut match_state.presentation_mut(),
            rules_source,
            shell_rules,
            strings,
            &mut sounds,
            settings,
            0,
        ),
        HotkeyCommand::DefenseTab => select_sidebar_tab_command(
            platform,
            renderer,
            diag,
            frontend.presentation_view(match_state.session_mode()),
            &mut match_state.presentation_mut(),
            rules_source,
            shell_rules,
            strings,
            &mut sounds,
            settings,
            1,
        ),
        HotkeyCommand::InfantryTab => select_sidebar_tab_command(
            platform,
            renderer,
            diag,
            frontend.presentation_view(match_state.session_mode()),
            &mut match_state.presentation_mut(),
            rules_source,
            shell_rules,
            strings,
            &mut sounds,
            settings,
            2,
        ),
        // With the experimental six tabs R cycles Vehicles, Aircraft and
        // Naval (Shift+R backwards via `HotkeyFallback::UnitTabBackward`);
        // with four it is the unit tab.
        HotkeyCommand::UnitTab => {
            let index = match_state.match_presentation.sidebar().unit_tab_cycle_index(false);
            select_sidebar_tab_command(
                platform,
                renderer,
                diag,
                frontend.presentation_view(match_state.session_mode()),
                &mut match_state.presentation_mut(),
                rules_source,
                shell_rules,
                strings,
                &mut sounds,
                settings,
                index,
            )
        }
        // The experimental six tabs' Aircraft and Naval tabs: VERA commands
        // without a default key.
        HotkeyCommand::AircraftTab => select_sidebar_tab_command(
            platform,
            renderer,
            diag,
            frontend.presentation_view(match_state.session_mode()),
            &mut match_state.presentation_mut(),
            rules_source,
            shell_rules,
            strings,
            &mut sounds,
            settings,
            4,
        ),
        HotkeyCommand::NavalTab => select_sidebar_tab_command(
            platform,
            renderer,
            diag,
            frontend.presentation_view(match_state.session_mode()),
            &mut match_state.presentation_mut(),
            rules_source,
            shell_rules,
            strings,
            &mut sounds,
            settings,
            5,
        ),
        // TypeSelect owns both edges in `handle_type_select_key_edge`.
        HotkeyCommand::TypeSelect => {}
        HotkeyCommand::ToggleRepair => apply_sidebar_action(
            platform,
            config,
            renderer,
            diag,
            shell_art,
            frontend,
            dialogs,
            shell_layout,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            persistence,
            settings,
            SidebarAction::ToggleRepairMode,
        ),
        HotkeyCommand::ToggleSell => apply_sidebar_action(
            platform,
            config,
            renderer,
            diag,
            shell_art,
            frontend,
            dialogs,
            shell_layout,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            persistence,
            settings,
            SidebarAction::ToggleSellMode,
        ),
        HotkeyCommand::CenterBase => jump_camera_to_base(
            platform,
            renderer,
            frontend,
            match_state,
            rules_source,
            shell_rules,
            settings,
        ),
        HotkeyCommand::CenterOnRadarEvent => {
            // Native's eight-cell review ring lives in RadarClass and holds
            // the cell of every accepted event, whatever its type.
            let event = match_state
                .match_presentation
                .radar_mut()
                .minimap_mut()
                .and_then(|minimap| minimap.cycle_radar_event(crate::util::time::Instant::now()));
            if let Some((rx, ry)) = event {
                let (input, world) = match_state.camera_mut();
                crate::app::input::camera::center_camera_on_cell(
                    platform,
                    renderer,
                    frontend.chrome.screen(),
                    input,
                    world,
                    settings,
                    rx,
                    ry,
                );
                // With a building armed, its foundation follows the cursor's
                // new Cell (`Center_View_On_Radar_Event`, `0x00734200`).
                crate::app::input::camera::update_building_placement_preview(
                    platform,
                    renderer,
                    frontend.chrome.screen(),
                    input,
                    world,
                    rules_source,
                    shell_rules,
                    settings,
                    crate::app::match_runtime::sim_tick::FoundationCentre::Cursor,
                );
            }
        }
        HotkeyCommand::ScreenCapture => {
            match_state.input.request_retail_screenshot();
            platform.window.request_redraw();
        }
        HotkeyCommand::View(slot) => {
            let (input, world) = match_state.camera_mut();
            crate::app::input::camera::recall_view_bookmark(
                platform,
                renderer,
                frontend.chrome.screen(),
                input,
                world,
                rules_source,
                shell_rules,
                settings,
                slot,
            );
        }
        HotkeyCommand::SetView(slot) => {
            let (input, world) = match_state.camera_mut();
            crate::app::input::camera::set_view_bookmark(
                platform,
                renderer,
                frontend.chrome.screen(),
                input,
                world,
                settings,
                slot,
            );
        }
        HotkeyCommand::TeamSelect(slot)
        | HotkeyCommand::TeamAddSelect(slot)
        | HotkeyCommand::TeamCreate(slot)
        | HotkeyCommand::TeamCenter(slot) => {
            let press = match command {
                HotkeyCommand::TeamSelect(_) => GroupPress::Key,
                HotkeyCommand::TeamAddSelect(_) => {
                    GroupPress::Fixed(GroupPressAction::AddToSelection)
                }
                HotkeyCommand::TeamCreate(_) => GroupPress::Fixed(GroupPressAction::Assign),
                HotkeyCommand::TeamCenter(_) => GroupPress::Fixed(GroupPressAction::Center),
                _ => unreachable!(),
            };
            let center = {
                let (mut ctx, gadgets, target_lines) = match_state.selection_and_gadgets_ctx(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    rules_source,
                    shell_rules,
                    settings,
                );
                handle_control_group_command(
                    &mut ctx,
                    gadgets,
                    target_lines,
                    &mut sounds,
                    slot,
                    press,
                )
            };
            if center {
                let (input, world) = match_state.camera_mut();
                crate::app::input::camera::center_view_on_selection(
                    platform,
                    renderer,
                    frontend.chrome.screen(),
                    input,
                    world,
                    rules_source,
                    shell_rules,
                    settings,
                );
            }
        }
        // Native SidebarUp/Down execute SidebarClass::Scroll 0x6A6A00 on the
        // active strip (up=true/false, tab -1), as the wheel does.
        HotkeyCommand::SidebarUp => sidebar_scroll_command(
            platform,
            renderer,
            frontend.chrome.screen(),
            &mut match_state.presentation_mut(),
            settings,
            WheelAction::SidebarUp,
        ),
        HotkeyCommand::SidebarDown => sidebar_scroll_command(
            platform,
            renderer,
            frontend.chrome.screen(),
            &mut match_state.presentation_mut(),
            settings,
            WheelAction::SidebarDown,
        ),
        // VERA: Esc leaves the layout edit mode without saving, before it
        // would open the menu.
        HotkeyCommand::Options
            if crate::app::input::layout_edit::active(&match_state.match_presentation)
                && !match_state.paused() =>
        {
            crate::app::input::layout_edit::cancel(
                platform,
                config,
                renderer,
                diag,
                frontend.presentation_view(match_state.session_mode()),
                &mut match_state.presentation_mut(),
                rules_source,
                shell_rules,
                process_assets,
                strings,
                audio,
                settings,
            )
        }
        HotkeyCommand::Options => handle_options_hotkey(
            platform,
            config,
            renderer,
            shell_art,
            frontend,
            dialogs,
            shell_layout,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            persistence,
            settings,
        ),
        HotkeyCommand::CenterView => {
            let (input, world) = match_state.camera_mut();
            crate::app::input::camera::center_view_on_selection(
                platform,
                renderer,
                frontend.chrome.screen(),
                input,
                world,
                rules_source,
                shell_rules,
                settings,
            );
        }
        HotkeyCommand::Follow => crate::app::input::camera::toggle_follow_target(
            &mut match_state.input,
            &match_state.sim_runtime,
            rules_source,
            shell_rules,
        ),
        HotkeyCommand::PlanningMode => {
            let (input, mut bus, match_audio, _) = match_state.planning_ctx(
                platform,
                renderer,
                diag,
                frontend,
                rules_source,
                shell_rules,
                settings,
            );
            crate::app::input::planning_mode::toggle(input, &mut bus, match_audio, strings, false);
        }
        // DeleteCommand731A10: the retained planning node, else the selected beacon.
        HotkeyCommand::Delete => {
            if !crate::app::input::planning_mode::delete_highlighted(
                &match_state.input,
                &mut match_state.sim_runtime,
            ) {
                delete_selected_beacon(match_state);
            }
        }
        HotkeyCommand::ScatterObject => {
            let (input, match_audio, mut bus) = match_state.input_command_bus(
                platform,
                renderer,
                diag,
                frontend,
                rules_source,
                shell_rules,
                settings,
            );
            queue_scatter_for_selected(input, &mut bus, match_audio, strings, &mut sounds);
        }
        HotkeyCommand::AllToCheer => {
            queue_house_cheer(&mut match_state.input, &mut match_state.sim_runtime)
        }
        HotkeyCommand::VeterancyNav => {
            let kind = crate::app::types::CategoryNavigationKind::Veterancy;
            let rules = crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                match_state.sim_runtime.rules(),
            );
            let screen_order = if selection_navigation::needs_screen_order_for_category(
                &match_state.input,
                &match_state.sim_runtime,
                rules,
                kind,
            ) {
                crate::app::presentation::instances::tactical_screen_entity_encounter_order(
                    platform,
                    renderer,
                    frontend.chrome.screen(),
                    match_state.presentation_view(),
                    settings,
                )
            } else {
                Vec::new()
            };
            let (mut ctx, _, target_lines) = match_state.selection_and_gadgets_ctx(
                platform,
                renderer,
                diag,
                frontend,
                rules_source,
                shell_rules,
                settings,
            );
            selection_navigation::execute_category_navigation(
                &mut ctx,
                target_lines,
                &screen_order,
                strings,
                &mut sounds,
                kind,
            );
        }
        HotkeyCommand::ToggleAlliance => {
            crate::app::input::diplomacy::toggle_alliance_hotkey(
                &mut match_state.sim_runtime,
                &match_state.input,
                rules_source,
                shell_rules,
            );
        }
        // `TauntCommandClass::Execute 0x00536350`; the command's +4
        // parameter is the catalog's `n + 1`.
        HotkeyCommand::Taunt(n) => {
            let mode = match_state.session_mode();
            crate::app::input::taunt::execute(
                &mut frontend.multiplayer_shell_runtime,
                mode,
                &mut match_state.session,
                &match_state.sim_runtime,
                match_state.messages.chat(),
                process_assets,
                audio,
                n as u8 + 1,
                crate::app::match_runtime::frame_pacer::wall_clock_ms(),
            );
        }
        HotkeyCommand::PlaceBeacon => {
            let (mut ctx, gadgets, session, mode) = match_state.beacon_place_ctx(
                platform,
                renderer,
                diag,
                frontend,
                rules_source,
                shell_rules,
                settings,
            );
            let effects = crate::app::input::beacon::execute_command(
                &mut ctx,
                gadgets,
                session,
                mode,
                &mut sounds,
            );
            match_state.apply_beacon_minimap_effects(effects);
        }
        HotkeyCommand::FireTacticalSw(index) => {
            if crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                match_state.sim_runtime.rules(),
            )
            .is_some_and(|rules| rules.phobos() && rules.sw_sidebar.keys_enabled)
                && let Some(entry) = crate::app::presentation::sw_sidebar::positional_entry(
                    &match_state.match_presentation,
                    index,
                )
            {
                let type_id = entry.type_id.clone();
                let mut sounds = UiSounds::default();
                press_super_weapon(
                    platform,
                    renderer,
                    diag,
                    frontend.presentation_view(match_state.session_mode()),
                    &mut match_state.presentation_mut(),
                    rules_source,
                    shell_rules,
                    strings,
                    &mut sounds,
                    settings,
                    &type_id,
                    false,
                    false,
                );
                play_ui_sounds(
                    crate::app::shell_rules::active_rules(
                        rules_source,
                        shell_rules,
                        match_state.sim_runtime.rules(),
                    ),
                    process_assets.audio_catalog(),
                    &mut audio.sfx_player,
                    sounds,
                );
            }
        }
        HotkeyCommand::ToggleSwSidebar => {
            if crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                match_state.sim_runtime.rules(),
            )
            .is_some_and(|rules| rules.phobos() && rules.sw_sidebar.toggle_key_enabled)
                && crate::app::presentation::sw_sidebar::toggle(&mut match_state.match_presentation)
            {
                play_ui_sounds(
                    crate::app::shell_rules::active_rules(
                        rules_source,
                        shell_rules,
                        match_state.sim_runtime.rules(),
                    ),
                    process_assets.audio_catalog(),
                    &mut audio.sfx_player,
                    UiSound::GuiMainButton.into(),
                );
                crate::app::presentation::sidebar_render::refresh_sidebar_projection(
                    platform,
                    renderer,
                    diag,
                    frontend.presentation_view(match_state.session_mode()),
                    &mut match_state.presentation_mut(),
                    rules_source,
                    shell_rules,
                    process_assets,
                    strings,
                    audio,
                    settings,
                );
            }
        }
        HotkeyCommand::AutoLoad => {
            let mode = match_state.session_mode();
            let (input, _, mut bus) = match_state.input_command_bus(
                platform,
                renderer,
                diag,
                frontend,
                rules_source,
                shell_rules,
                settings,
            );
            crate::app::input::smart_command::hotkey_pressed(input, mode, &mut bus, &mut sounds);
        }
        HotkeyCommand::FpsCounter => {
            crate::app::presentation::ares_tactical_text::execute_fps_counter(
                &mut match_state.presentation_mut(),
                rules_source,
                shell_rules,
            )
        }
        HotkeyCommand::TogglePower => {
            let (mut ctx, gadgets, _) = match_state.selection_and_gadgets_ctx(
                platform,
                renderer,
                diag,
                frontend,
                rules_source,
                shell_rules,
                settings,
            );
            crate::app::input::power_mode::execute_command(&mut ctx, gadgets, &mut sounds);
        }
        // A chord runs in the window owner before this dispatch; a binding on
        // a typing key reaches here, after the chat edit.
        HotkeyCommand::PerformanceStats
        | HotkeyCommand::ThreadStats
        | HotkeyCommand::LockCursor
        | HotkeyCommand::FullScreen
        | HotkeyCommand::StringKeys => run_window_command(
            platform,
            &mut renderer.performance_overlay,
            frontend,
            maps,
            match_state,
            rules_source,
            shell_rules,
            strings,
            settings,
            command,
        ),
        // VERA: the mouse drags the interface's parts until Save, or until
        // the key comes again and puts them back.
        HotkeyCommand::LayoutEdit => crate::app::input::layout_edit::toggle(
            platform,
            config,
            renderer,
            diag,
            frontend.presentation_view(match_state.session_mode()),
            &mut match_state.presentation_mut(),
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            settings,
        ),
        // VERA: show or hide the countdown above every provider building.
        HotkeyCommand::SuperweaponTimers => {
            let on = match_state
                .match_presentation
                .toggles_mut()
                .toggle_superweapon_building_timers();
            settings.show_superweapon_building_timers(on);
            crate::app::persistence::options::persist_options_profile_mut(config, settings);
            log::info!(
                "Super weapon building timers: {}",
                if on { "shown" } else { "hidden" }
            );
        }
        // VERA: show or hide the convenience help rows above friendly buildings and units.
        HotkeyCommand::ConvenienceHelp => {
            let on = match_state
                .match_presentation
                .toggle_convenience_help(&match_state.sim_runtime);
            settings.show_convenience_help(on);
            crate::app::persistence::options::persist_options_profile_mut(config, settings);
            log::info!("Convenience help: {}", if on { "shown" } else { "hidden" });
        }
        HotkeyCommand::CopilotBeacon | HotkeyCommand::CopilotClearBeacon
        | HotkeyCommand::CopilotBeaconPriority | HotkeyCommand::CopilotPause
        | HotkeyCommand::CopilotDelegateAll | HotkeyCommand::CopilotDelegateSelected => {
            use crate::app::match_runtime::sim_host::CopilotEdit;
            let result=(||->Result<String,String> {
                if !match_state.sim_runtime.copilot_active() || match_state.is_watching()
                    || match_state.is_input_locked() || match_state.match_diagnostics.is_replay_playback() {
                    return Err("Copilot edits unavailable".into());
                }
                let edit=match command {
                    HotkeyCommand::CopilotBeacon=>{
                        if !crate::app::input::camera::cursor_over_battlefield(platform,renderer,frontend.chrome.screen(),
                            &match_state.input,match_state.match_presentation.sidebar_layout_spec(),settings)
                            || crate::app::input::camera::cursor_outside_map(&match_state.input,&match_state.sim_runtime) {
                            return Err("Point at a battlefield cell".into());
                        }
                        let (x,y)=crate::app::input::camera::screen_point_to_world_cell(&match_state.input,&match_state.sim_runtime,
                            match_state.input.cursor_x(),match_state.input.cursor_y());
                        CopilotEdit::SetCell(x,y)
                    }
                    HotkeyCommand::CopilotClearBeacon=>CopilotEdit::Clear,
                    HotkeyCommand::CopilotBeaconPriority=>CopilotEdit::CyclePriority,
                    HotkeyCommand::CopilotPause=>CopilotEdit::Pause,
                    HotkeyCommand::CopilotDelegateAll=>CopilotEdit::All,
                    HotkeyCommand::CopilotDelegateSelected=>{
                        let selected=selected_stable_ids_in_order(match_state.sim_runtime.runtime().map(|rt|&rt.simulation),
                            match_state.sim_runtime.rules(),match_state.input.selection_order(),match_state.input.selection_order_pending());
                        CopilotEdit::Only(selected.into_iter().collect())
                    }
                    _=>unreachable!(),
                };
                match_state.sim_runtime.edit_copilot(edit)
            })();
            let message=result.unwrap_or_else(|error|format!("Copilot: {error}"));
            log::info!(target:"copilot","{message}");
            let mut ctx=match_state.message_ctx(platform,renderer,diag,frontend,rules_source,shell_rules,settings);
            crate::app::input::messages::post_module_message(&mut ctx,strings,&mut sounds,&message,None);
        }
        HotkeyCommand::Copilot => {
            let active = match_state.sim_runtime.copilot_active();
            let result = if !active && (match_state.match_diagnostics.is_replay_playback()
                || match_state.is_watching() || match_state.is_input_locked()) {
                Err("Copilot is unavailable in this match state".to_owned())
            } else {
                match_state.sim_runtime.toggle_copilot(match_state.live_network.as_mut(),
                    || Box::new(WasmCopilot::default()))
            };
            match_state.refresh_network_controller_keys();
            let message = result.unwrap_or_else(|error| format!("Copilot OFF: {error}"));
            log::info!(target: "copilot", "{message}");
            let mut ctx = match_state.message_ctx(platform, renderer, diag, frontend,
                rules_source, shell_rules, settings);
            crate::app::input::messages::post_module_message(&mut ctx, strings, &mut sounds, &message, None);
        }
        HotkeyCommand::CheatPanel => {
            let facts = match_state.cheat_admission_facts();
            crate::app::cheat_panel_runtime::toggle_open(
                frontend.chrome.screen(),
                facts,
                match_state.cheat_panel_mut(),
                settings,
            );
        }
        // A held key: `input_driver::in_game_key_edge` tracks it.
        HotkeyCommand::FormationLine | HotkeyCommand::MoveTogether => {}
        HotkeyCommand::FormationLock => {
            let mut sounds = UiSounds::default();
            let (input, _, mut bus) = match_state.input_command_bus(
                platform,
                renderer,
                diag,
                frontend,
                rules_source,
                shell_rules,
                settings,
            );
            crate::app::input::context_order::toggle_formation_lock(input, &mut bus, &mut sounds);
            play_ui_sounds(
                crate::app::shell_rules::active_rules(
                    rules_source,
                    shell_rules,
                    match_state.sim_runtime.rules(),
                ),
                process_assets.audio_catalog(),
                &mut audio.sfx_player,
                sounds,
            );
        }
        // VERA: the next left click names the drop spot.
        HotkeyCommand::Ferry => crate::app::input::ferry::hotkey_pressed(
            &mut match_state.input,
            &match_state.sim_runtime,
        ),
        // VERA: the next left click names the guard zone (ground defense / air patrol).
        HotkeyCommand::GuardZone => crate::app::input::guard_zone::hotkey_pressed(
            &mut match_state.input,
            &match_state.sim_runtime,
        ),
        // VERA: the selected factories take turns being primary; with
        // `PerFactoryQueues=yes` there is no primary factory.
        HotkeyCommand::RotatePrimary
            if crate::app::input::per_factory::is_enabled(&match_state.sim_runtime) => {}
        HotkeyCommand::RotatePrimary => {
            let mut sounds = UiSounds::default();
            let (input, match_audio, mut bus) = match_state.input_command_bus(
                platform,
                renderer,
                diag,
                frontend,
                rules_source,
                shell_rules,
                settings,
            );
            crate::app::input::primary_rotation::hotkey_pressed(
                input,
                match_audio,
                &mut bus,
                &mut sounds,
            );
            play_ui_sounds(
                crate::app::shell_rules::active_rules(
                    rules_source,
                    shell_rules,
                    match_state.sim_runtime.rules(),
                ),
                process_assets.audio_catalog(),
                &mut audio.sfx_player,
                sounds,
            );
        }
        HotkeyCommand::RelationColors => {
            match_state
                .match_presentation
                .colors_mut()
                .toggle_relation_colors();
            match_state.refresh_relation_colors();
        }
        HotkeyCommand::ToggleHdArt => {
            if !crate::render::hd_art::pack_available() {
                let mut sounds = UiSounds::default();
                let mut ctx = match_state.message_ctx(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    rules_source,
                    shell_rules,
                    settings,
                );
                crate::app::input::messages::post_hd_art(&mut ctx, &mut sounds, None);
                play_ui_sounds(
                    crate::app::shell_rules::active_rules(
                        rules_source,
                        shell_rules,
                        match_state.sim_runtime.rules(),
                    ),
                    process_assets.audio_catalog(),
                    &mut audio.sfx_player,
                    sounds,
                );
                return;
            }
            let on = !crate::app::presentation::sidebar_surface::hd_art_on(settings).0;
            settings.show_hd_art(on);
            crate::app::persistence::options::persist_options_profile_mut(config, settings);
            let mut sounds = UiSounds::default();
            let mut ctx = match_state.message_ctx(
                platform,
                renderer,
                diag,
                frontend,
                rules_source,
                shell_rules,
                settings,
            );
            crate::app::input::messages::post_hd_art(&mut ctx, &mut sounds, Some(on));
            play_ui_sounds(
                crate::app::shell_rules::active_rules(
                    rules_source,
                    shell_rules,
                    match_state.sim_runtime.rules(),
                ),
                process_assets.audio_catalog(),
                &mut audio.sfx_player,
                sounds,
            );
            log::info!("HD art: {}", if on { "on" } else { "off" });
        }
        HotkeyCommand::TeamColours => {
            match_state
                .match_presentation
                .colors_mut()
                .toggle_team_colors();
            match_state.refresh_relation_colors();
            let colors = match_state.match_presentation.colors();
            let recoloured = colors.recoloured_house_count();
            log::info!(
                "VERA team colours {}: {recoloured} house(s) recoloured",
                if colors.team_colors_enabled() {
                    "on"
                } else {
                    "off"
                }
            );
        }
    }
    play_ui_sounds(
        crate::app::shell_rules::active_rules(
            rules_source,
            shell_rules,
            match_state.sim_runtime.rules(),
        ),
        process_assets.audio_catalog(),
        &mut audio.sfx_player,
        sounds,
    );
}

/// The Performance Stats boxes follow the panel the keys showed or hid.
fn follow_performance_stats(
    frontend: &mut FrontendState,
    menus: &mut crate::app::input::menus_state::MatchMenusState,
    shown: bool,
) {
    if let Some(dialog) = frontend.main_menu.options_dialog_mut() {
        dialog.sync_performance_stats(shown);
    }
    if let Some(page) = menus.options_page_mut() {
        page.dialog.sync_performance_stats(shown);
    }
    crate::app::shell_menu::shell_menu_follow_performance_stats(
        frontend.main_menu.shell_message_box_mut(),
        shown,
    );
    log::info!(
        "Performance stats: {}",
        if shown { "shown" } else { "hidden" }
    );
}

/// VERA's every-screen commands (`HotkeyBindings::window_command`): from the
/// window owner's key handling on every screen, or from a battle's hotkey
/// dispatch for a binding on a typing key.
pub(crate) fn run_window_command(
    platform: &mut PlatformState,
    performance_overlay: &mut PerformanceOverlay,
    frontend: &mut FrontendState,
    maps: &mut Maps,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &mut Strings,
    options_profile: &RetailOptionsProfile,
    command: HotkeyCommand,
) {
    match command {
        HotkeyCommand::LockCursor => platform.toggle_cursor_confinement(),
        // A capture keeps its fixed surface.
        HotkeyCommand::FullScreen if !platform.capture.running() => {
            let full_screen = platform.window.fullscreen().is_none();
            crate::app::App::set_full_screen(platform, options_profile, full_screen);
        }
        HotkeyCommand::PerformanceStats => {
            let shown = performance_overlay.toggle();
            follow_performance_stats(frontend, &mut match_state.menus, shown);
        }
        // The rows are the panel's: asking for them while it is hidden
        // shows it.
        HotkeyCommand::ThreadStats => {
            let rows = performance_overlay.toggle_thread_rows();
            if rows && !performance_overlay.is_visible() {
                performance_overlay.set_visible(true);
                follow_performance_stats(frontend, &mut match_state.menus, true);
            }
            log::info!("Thread stats: {}", if rows { "shown" } else { "hidden" });
        }
        HotkeyCommand::StringKeys => crate::app::shell_driver::toggle_string_keys_view(
            &platform.window,
            frontend,
            maps,
            match_state,
            rules_source,
            shell_rules,
            strings,
        ),
        _ => return,
    }
    platform.window.request_redraw();
}

/// Native command-bar IDs use the same command endpoints as keyboard input.
/// Team right-click clears its group (6D0660); the other source actions reuse
/// the existing input owners rather than introducing a second gameplay path.
pub(crate) fn dispatch_command_bar(
    platform: &mut PlatformState,
    config: &crate::app::config::Config,
    renderer: &mut RendererState,
    diag: &DiagnosticsState,
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &mut Maps,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &mut Strings,
    audio: &mut AppAudioRuntime,
    persistence: &PersistenceState,
    settings: &mut RetailOptionsProfile,
    command: usize,
    right: bool,
) {
    if match_state.is_input_locked() {
        return;
    }
    let action = match command {
        0..=2 => {
            let group = command + 1;
            if right {
                queue_control_group_assignment(&mut match_state.sim_runtime, group, Vec::new());
                return;
            }
            let mut sounds = UiSounds::default();
            let center = {
                let (mut ctx, gadgets, target_lines) = match_state.selection_and_gadgets_ctx(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    rules_source,
                    shell_rules,
                    settings,
                );
                handle_control_group_command(
                    &mut ctx,
                    gadgets,
                    target_lines,
                    &mut sounds,
                    group,
                    GroupPress::CommandBar,
                )
            };
            if center {
                let (input, world) = match_state.camera_mut();
                crate::app::input::camera::center_view_on_selection(
                    platform,
                    renderer,
                    frontend.chrome.screen(),
                    input,
                    world,
                    rules_source,
                    shell_rules,
                    settings,
                );
            }
            play_ui_sounds(
                crate::app::shell_rules::active_rules(
                    rules_source,
                    shell_rules,
                    match_state.sim_runtime.rules(),
                ),
                process_assets.audio_catalog(),
                &mut audio.sfx_player,
                sounds,
            );
            return;
        }
        3 => {
            let mut sounds = UiSounds::default();
            execute_type_select_tap(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                rules_source,
                shell_rules,
                strings,
                &mut sounds,
                settings,
            );
            play_ui_sounds(
                crate::app::shell_rules::active_rules(
                    rules_source,
                    shell_rules,
                    match_state.sim_runtime.rules(),
                ),
                process_assets.audio_catalog(),
                &mut audio.sfx_player,
                sounds,
            );
            return;
        }
        4 => HotkeyCommand::DeployObject,
        5 => {
            match_state.input.set_queued_order_mode(OrderMode::AttackMove);
            return;
        }
        6 => HotkeyCommand::GuardObject,
        // TabClass::Action6D0742 calls Enter_Beacon_Placement_Mode731A30
        // directly, without the key's GameMode gate.
        7 => {
            match_state.input.cancel_unit_target();
            let mut sounds = UiSounds::default();
            let (mut ctx, gadgets, session, mode) = match_state.beacon_place_ctx(
                platform,
                renderer,
                diag,
                frontend,
                rules_source,
                shell_rules,
                settings,
            );
            let effects = crate::app::input::beacon::enter_placement_mode(
                &mut ctx,
                gadgets,
                session,
                mode,
                &mut sounds,
            );
            match_state.apply_beacon_minimap_effects(effects);
            play_ui_sounds(
                crate::app::shell_rules::active_rules(
                    rules_source,
                    shell_rules,
                    match_state.sim_runtime.rules(),
                ),
                process_assets.audio_catalog(),
                &mut audio.sfx_player,
                sounds,
            );
            return;
        }
        8 => HotkeyCommand::StopObject,
        9 => {
            match_state.input.cancel_unit_target();
            let (input, mut bus, match_audio, _) = match_state.planning_ctx(
                platform,
                renderer,
                diag,
                frontend,
                rules_source,
                shell_rules,
                settings,
            );
            crate::app::input::planning_mode::toggle(input, &mut bus, match_audio, strings, true);
            return;
        }
        10 => HotkeyCommand::AllToCheer,
        // VERA's own buttons (`command_bar::VERA_COMMANDS`): the view back
        // at its stock zoom, the attack-move mode, no selection.
        11 => {
            let (input, world) = match_state.camera_mut();
            crate::app::input::camera::reset_view_distance(
                platform,
                renderer,
                frontend.chrome.screen(),
                input,
                world.sidebar_layout_spec,
                settings,
            );
            return;
        }
        12 => {
            match_state.input.toggle_attack_move_mode();
            return;
        }
        13 => {
            let mut sounds = UiSounds::default();
            {
                let (mut ctx, _, _) = match_state.selection_and_gadgets_ctx(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    rules_source,
                    shell_rules,
                    settings,
                );
                crate::app::input::dispatch::unselect_all(&mut ctx, &mut sounds);
            }
            play_ui_sounds(
                crate::app::shell_rules::active_rules(
                    rules_source,
                    shell_rules,
                    match_state.sim_runtime.rules(),
                ),
                process_assets.audio_catalog(),
                &mut audio.sfx_player,
                sounds,
            );
            return;
        }
        _ => return,
    };
    dispatch_retail_hotkey(
        platform,
        config,
        renderer,
        diag,
        shell_art,
        frontend,
        dialogs,
        shell_layout,
        maps,
        match_state,
        rules_source,
        shell_rules,
        process_assets,
        strings,
        audio,
        persistence,
        settings,
        action,
    );
}

/// Home7315A0 is shared with TAction145. The client's map query forks
/// Dummy writes so a local H press cannot change authoritative simulation.
fn jump_camera_to_base(
    platform: &PlatformState,
    renderer: &mut RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    settings: &RetailOptionsProfile,
) {
    let coord = match_state.sim_runtime.runtime().and_then(|runtime| {
        let cells = runtime
            .simulation
            .resolved_terrain()
            .map(crate::map::resolved_terrain::NativeCellQuery::isolated);
        crate::app::shell_rules::active_rules(
            rules_source,
            shell_rules,
            match_state.sim_runtime.rules(),
        )
        .and_then(|rules| {
            runtime
                .simulation
                .home_camera_coordinate(rules, cells.as_ref())
        })
    });
    let (input, world) = match_state.camera_mut();
    crate::app::input::camera::apply_home_camera(
        platform,
        renderer,
        frontend.chrome.screen(),
        input,
        world,
        rules_source,
        shell_rules,
        settings,
        coord,
    );
}

#[cfg(feature = "dev-overlays")]
fn request_debug_frame_step(frame_step: &mut DebugFrameStep, match_state: &MatchState) {
    crate::app::input::dispatch::request_debug_frame_step_if_paused(
        frame_step,
        match_state.paused(),
    );
}

#[cfg(feature = "dev-overlays")]
fn toggle_debug_pause(frame_pacer: &mut LocalFramePacer, match_state: &mut MatchState) {
    let other_paused = match_state.paused_excluding_debug_pause();
    crate::app::input::dispatch::toggle_debug_pause_flags(
        frame_pacer,
        match_state.control.debug_pause_mut(),
        other_paused,
    );
}

/// Dev/debug hotkeys require Ctrl+Shift, a chord stock binds to no command.
///
/// Gated on `dev-overlays`: every arm here is a diagnostic, a sandbox cheat or
/// a developer shortcut, and none of them is reachable from the retail UI path.
#[cfg(feature = "dev-overlays")]
fn handle_dev_hotkey_pressed(
    platform: &mut PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    diag: &mut DiagnosticsState,
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    match_state: &mut MatchState,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    audio: &mut AppAudioRuntime,
    persistence: &mut PersistenceState,
    settings: &mut RetailOptionsProfile,
    code: winit::keyboard::KeyCode,
) {
    match code {
        KeyCode::KeyM => {
            crate::app::persistence::commands::quicksave(
                platform,
                renderer,
                frontend.chrome.screen(),
                match_state,
                persistence,
                settings,
                audio,
                diag,
                process_assets,
            );
        }
        KeyCode::KeyN => {
            crate::app::persistence::commands::quickload(platform, persistence);
        }
        KeyCode::F5 => {
            // Diagnostic shortcut shares the retail browser and modal owner.
            let rules_source =
                crate::app::shell_rules::RulesSource::of(frontend.chrome.shell_route(), frontend.chrome.screen());
            crate::app::App::open_saved_game_browser(
                platform,
                config,
                renderer,
                shell_art,
                frontend,
                dialogs,
                shell_layout,
                match_state,
                rules_source,
                shell_rules,
                process_assets,
                strings,
                audio,
                persistence,
                settings,
                crate::ui::skirmish_shell::SavedSeedMode::Load,
            );
        }
        // Interim order-mode arms until the stock click modifiers
        // (Ctrl+Shift+click attack move, beacon key) are implemented.
        KeyCode::KeyA => {
            match_state.input.set_queued_order_mode(OrderMode::AttackMove);
            log::info!("Order mode armed: AttackMove");
        }
        KeyCode::KeyB => {
            match_state.input.set_queued_order_mode(OrderMode::Move);
        }
        KeyCode::KeyL => {
            crate::app::input::dispatch::toggle_debug_overlay(
                &mut diag.overlays,
                DebugOverlay::CellGrid,
            );
        }
        KeyCode::KeyK => {
            crate::app::input::dispatch::toggle_debug_overlay(
                &mut diag.overlays,
                DebugOverlay::Heightmap,
            );
        }
        KeyCode::F9 | KeyCode::KeyP => {
            crate::app::input::dispatch::toggle_debug_overlay(
                &mut diag.overlays,
                DebugOverlay::TerrainCosts,
            );
        }
        KeyCode::KeyO => {
            crate::app::input::dispatch::toggle_debug_overlay(
                &mut diag.overlays,
                DebugOverlay::FootPath,
            );
        }
        KeyCode::BracketRight => {
            crate::app::input::dispatch::cycle_terrain_cost_speed_type(
                &mut diag.overlays,
                &match_state.sim_runtime,
                true,
            );
        }
        KeyCode::BracketLeft => {
            crate::app::input::dispatch::cycle_terrain_cost_speed_type(
                &mut diag.overlays,
                &match_state.sim_runtime,
                false,
            );
        }
        KeyCode::F10 | KeyCode::KeyV => {
            #[cfg(feature = "debug-tools")]
            {
                let live_network_present = match_state.live_network.is_some();
                let frame_stopped = match_state.control.frame_stopped();
                crate::app::debug_tools::toggle_reveal(
                    &match_state.session,
                    live_network_present,
                    &mut match_state.sim_runtime,
                    &mut match_state.match_diagnostics,
                    frame_stopped,
                    match_state.control.sandbox_full_visibility_mut(),
                );
            }
            #[cfg(not(feature = "debug-tools"))]
            {
                let next = !match_state.control.sandbox_full_visibility();
                match_state.control.set_sandbox_full_visibility(next);
                log::info!(
                    "Fog of war: {}",
                    if next {
                        "OFF (full visibility)"
                    } else {
                        "ON"
                    }
                );
            }
        }
        #[cfg(feature = "debug-tools")]
        KeyCode::KeyX => {
            crate::app::debug_tools::toggle_inspector(&mut match_state.sim_runtime)
        }
        KeyCode::F8 => {
            crate::app::input::dispatch::report_black_cell_causes(
                match_state.match_presentation.map_view().terrain_grid(),
                match_state.match_presentation.atlases().tile_atlas(),
                &match_state.sim_runtime,
                match_state.control.sandbox_full_visibility(),
            );
        }
        KeyCode::KeyJ => {
            toggle_debug_pause(&mut platform.frame_pacer, match_state);
        }
        KeyCode::Period if match_state.paused() => {
            request_debug_frame_step(&mut diag.frame_step, match_state);
        }
        KeyCode::Equal | KeyCode::NumpadAdd | KeyCode::Minus | KeyCode::NumpadSubtract
            if crate::app::match_runtime::sim_tick::debug_speed_allowed(
                match_state.session_mode(),
                match_state.live_network.is_some(),
            ) =>
        {
            let faster = matches!(code, KeyCode::Equal | KeyCode::NumpadAdd);
            let speed = platform.frame_pacer.change_debug_speed(faster);
            let rules_source =
                crate::app::shell_rules::RulesSource::of(frontend.chrome.shell_route(), frontend.chrome.screen());
            let mut ctx = match_state.message_ctx(
                platform,
                renderer,
                diag,
                frontend,
                rules_source,
                shell_rules,
                settings,
            );
            crate::app::input::messages::post_selection_navigation_text(
                &mut ctx,
                &format!("Debug speed {speed}x"),
            );
        }
        _ => {}
    }
}


/// Concrete extension-runtime injection; app-match itself depends only on
/// the lower simulation crate and never links the Wasm host.
#[derive(Default)]
struct WasmCopilot(crate::sim::ext_modules::player_proxy::Session);
impl crate::app::match_runtime::sim_host::CopilotDriver for WasmCopilot {
    fn active(&self) -> bool { self.0.active() }
    fn edit_intent(&mut self,sim:&crate::sim::world::Simulation,
        edit:crate::app::match_runtime::sim_host::CopilotEdit)->Result<String,String> {
        use crate::app::match_runtime::sim_host::CopilotEdit as E;
        use crate::sim::ext_modules::player_proxy::PlayerEdit as P;
        self.0.edit_intent(sim,match edit {
            E::SetCell(x,y)=>P::SetCell(x,y),E::CyclePriority=>P::CyclePriority,E::Clear=>P::Clear,
            E::Pause=>P::Pause,E::All=>P::All,E::Only(ids)=>P::Only(ids),
        })
    }
    fn start(&mut self, sim: &crate::sim::world::Simulation) -> Result<String, String> {
        #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
        {
            use std::io::Read;
            use crate::sim::ext_modules::player_proxy::{Permissions, PlayerAuthority, Refusal};
            PlayerAuthority::check_offline(sim).map_err(|e| match e {
                Refusal::AutomationNotAllowed => "Turn on Allow Automation in Options, Extensions first".to_owned(),
                e => format!("Copilot unavailable: {e:?}"),
            })?;
            // Environment configuration alone never starts a controller.
            // This path is reached only by the explicit local Copilot toggle.
            if let Some(path)=std::env::var_os("VERA20K_BRIDGE_PROGRAM") {
                if std::env::var_os("VERA20K_COPILOT_WASM").is_some() {
                    return Err("Choose one local controller: Bridge or Wasm".into());
                }
                let path=std::path::PathBuf::from(path);
                if !path.is_absolute() || !path.is_file(){return Err("Bridge program must be a trusted absolute executable path".into());}
                let mut program = std::process::Command::new(path);
                // Keep unrelated environment settings out of the controller.
                // A player-selected native program still runs as the player.
                program.env_clear();
                for key in ["PATH", "SystemRoot", "WINDIR", "TEMP", "TMP", "TMPDIR", "LANG", "LC_ALL"] {
                    if let Some(value) = std::env::var_os(key) {
                        program.env(key, value);
                    }
                }
                if let Some(script)=std::env::var_os("VERA20K_BRIDGE_SCRIPT") {
                    let script=std::path::PathBuf::from(script);
                    if !script.is_absolute() || !script.is_file(){return Err("Bridge script must be a trusted absolute path".into());}
                    program.arg(script);
                }
                let profile_text=match std::env::var("VERA20K_BRIDGE_PROFILE") {
                    Ok(text)=>text,
                    Err(std::env::VarError::NotPresent)=>"standard".into(),
                    Err(_)=>return Err("Invalid Bridge profile encoding".into()),
                };
                let profile=crate::sim::ext_modules::bridge_policy::BridgeProfile::parse(&profile_text)?;
                // Profile is frozen by the trusted host at explicit start.
                // It is not read from LLM output or from the child protocol.
                self.0.start_external_profile(sim,program,profile)?;
                return Ok(format!("External Bridge ON — {}; toggle to stop",profile.description()));
            }
            let path = std::env::var_os("VERA20K_COPILOT_WASM").ok_or("Set VERA20K_COPILOT_WASM to a trusted guest file")?;
            let domains = std::env::var("VERA20K_COPILOT_DOMAINS").unwrap_or_else(|_| "forces".into());
            let mut allowed = Permissions::NONE;
            for domain in domains.split(',') {
                allowed = allowed.union(match domain.trim() {
                    "forces" => Permissions::FORCES, "production" => Permissions::PRODUCTION,
                    "placement" => Permissions::PLACEMENT, "abilities" => Permissions::ABILITIES,
                    _ => return Err(format!("Unknown Copilot delegation: {domain}")),
                });
            }
            let limit = crate::map::ext_module_pack::MAX_MODULE_BYTES;
            let file = std::fs::File::open(path).map_err(|e| format!("Copilot guest: {e}"))?;
            if !file.metadata().map_err(|e| e.to_string())?.is_file() { return Err("Copilot guest must be a regular file".into()); }
            let mut bytes = Vec::new();
            file.take(limit as u64 + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
            if bytes.len() > limit { return Err("Copilot guest exceeds module size limit".into()); }
            self.0.start(sim, &bytes, allowed)?;
            Ok(format!("Copilot ON — delegated: {domains}; toggle again to stop"))
        }
        #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
        { let _ = sim; Err("Copilot requires a desktop runtime".into()) }
    }
    fn start_network(&mut self,sim:&crate::sim::world::Simulation,
        live:&mut crate::net::live_commands::LiveCommandSession)->Result<String,String> {
        #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
        {
            if std::env::var_os("VERA20K_BRIDGE_PROGRAM").is_some() || std::env::var_os("VERA20K_BRIDGE_PROFILE").is_some() {
                return Err("External Bridge is not authorized in LAN".into());
            }
            // Production LAN uses the reviewed immutable bytes, not an
            // environment path reopened after the players agreed.
            let bytes=live.local_automation_guest().ok_or("No local certified Lobby Guest")?.to_vec();
            self.0.start_network(sim,live,&bytes)?;
            Ok("Copilot ON — certified LAN Move only; toggle to retire for this match".into())
        }
        #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
        { let _=(sim,live); Err("Copilot requires a desktop runtime".into()) }
    }
    fn stop(&mut self) { self.0.stop(); }
    fn take_fault(&mut self) -> Option<String> { self.0.take_fault() }
    fn before_frame(&mut self, sim: &mut crate::sim::world::Simulation, rules: &crate::rules::ruleset::RuleSet,
        selected: std::collections::BTreeSet<u64>, manual_busy: bool) { self.0.before_frame(sim, rules, selected, manual_busy); }
    fn observe_native(&mut self, sim: &crate::sim::world::Simulation, record: &crate::sim::command::CommandRecord, applied: bool) {
        self.0.observe_native(sim, record, applied);
    }
    fn finish_frame(&mut self, committed: bool) { self.0.finish_frame(committed); }
}
