//! In-game input handling. This file owns mouse dispatch (tactical clicks,
//! band-box release, minimap, cursor motion) and the selection policies its
//! callers share; the rest lives in child modules: `sidebar` (wheel, cameo and
//! sidebar actions), `hotkey_dispatch` (keyboard commands), `selection` (the
//! ordered selection and its mutations), `unit_orders` (Stop, Guard, Scatter,
//! Deploy), `control_groups` (digit and team keys) and `dev_tools`.
//!
//! Context-sensitive order resolution (click → command) lives in
//! `input::context_order`. This file handles raw input dispatch and UI state.
//!
//! ## Dependency rules
//! - Part of the app layer — may depend on everything.

use winit::event::{ElementState, MouseButton};

use crate::app::AppState;
use crate::app::frontend::state::FrontendState;
use crate::app::input::commands::{place_ready_building_at_cell, preferred_local_owner_name};
use crate::app::input::context_order::{ContextClick, ContextOrderTarget, try_queue_context_order};
use crate::app::input::entity_pick::{
    SelectionMutation, compute_box_selection_snapshot_with_playfield,
    compute_click_selection_snapshot_with_playfield,
    compute_double_click_type_select_with_playfield,
    compute_type_select_box_mutation_with_playfield,
    compute_type_select_click_mutation_with_playfield, map_entity_creation_order,
    pick_entity_at_point,
};
use crate::app::input::precedence::{ModalPage, modal_page};
use crate::app::input::state::MatchInputState;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::types::OrderMode;
use crate::app::ui_sound::{UiSound, UiSounds, play_ui_sounds};
#[cfg(test)]
use crate::sim::command::Command;
use crate::sim::selection::SelectAction;
use crate::ui::shell::controller::DialogController;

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
mod hotkey_dispatch;
mod selection;
pub(crate) mod sidebar;
mod unit_orders;

// Sibling input modules the parts reach as `super::<module>`.
use super::{build_repeat, commands, context_order, superweapon_cameo, transport_orders};

use crate::app::PlatformState;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::renderer_state::RendererState;
use crate::app::strings::Strings;
pub(crate) use control_groups::GroupPressAction;
use control_groups::{GroupPress, handle_control_group_command, queue_control_group_assignment};
#[cfg(all(test, tests_app_input_d_z))]
use control_groups::{
    control_group_press_action, schedule_control_group_assignment, team_selection,
    team_walk_members,
};
#[cfg(feature = "dev-overlays")]
use dev_tools::handle_dev_hotkey_pressed;
pub(crate) use dev_tools::report_black_cell_causes;
#[cfg(feature = "debug-tools")]
pub(crate) use dev_tools::{
    cycle_terrain_cost_speed_type, request_debug_frame_step, toggle_debug_overlay,
    toggle_debug_pause,
};
use hotkey_dispatch::{
    centre_placement_on_factory, open_pause_menu, press_super_weapon, press_super_weapon_slot,
};
pub(crate) use hotkey_dispatch::{
    dispatch_command_bar, handle_hotkey_pressed, handle_type_select_key_edge,
    place_ready_building_for_tab, run_window_command,
};
#[cfg(any(
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
pub(crate) use hotkey_dispatch::{dispatch_hud_hotkey, dispatch_hud_type_select};
pub(crate) use selection::{
    CommittedSelection, KeyModifiers, is_alt_held, is_ctrl_held, is_shift_held,
    queue_selection_snapshot_command, reconcile_selection_order_after_sim, selected_in_order,
    selected_stable_ids_in_order, selection_order_for_world,
};
use selection::{apply_selection_action_line_policy, apply_selection_mutation};
#[cfg(all(test, tests_app_input_d_z))]
use selection::{
    apply_selection_action_line_policy_at_frame, insert_selected_id_by_role, logic_selects,
    reconcile_selection_order_for_sim, resolve_selection_mutation, selection_voice_recipients,
};
pub(super) use sidebar::local_has_manageable_building;
#[cfg(test)]
pub(crate) use sidebar::wheel_action;
pub(crate) use sidebar::{
    WheelAction, apply_sidebar_action, local_queue_view, push_local_eva, sidebar_scroll_command,
    wheel_notch,
};
#[cfg(all(test, tests_app_input_d_z))]
use unit_orders::deploy_key_command;
#[cfg(all(test, tests_app_input_d_z))]
use unit_orders::{
    deploy_key_commands, queue_area_guard_orders, queue_scatter_orders, queue_stop_orders,
};
use unit_orders::{
    queue_deploy_undeploy_for_selected, queue_guard_for_selected, queue_scatter_for_selected,
    queue_stop_for_selected,
};

/// Handle mouse button press/release for selection and move commands.
///
/// The match's chrome runs FIRST (study G22/A8, `input::chrome_input`): its
/// buttons and cameos fire/consume there; the full-tactical catcher and the
/// minimap region decide WHICH body runs (the regions are sticky, so a drag
/// stays bound to its region across the sidebar boundary). A `NotConsumed`
/// click hits no live control and does nothing; empty-sidebar / off-window
/// clicks do nothing (gamemd's sidebar-body gadget swallows them, A6). The middle
/// button has no tactical behavior; with VERA's wheel zoom on, its press over
/// the battlefield resets the view distance. Right-press is owned by the tactical catcher
/// (viewport-only), so right-clicking dead sidebar chrome no longer deselects —
/// matching gamemd.
pub(crate) fn handle_mouse_input(
    state: &mut AppState,
    button: MouseButton,
    btn_state: ElementState,
) {
    // The window path routes these pages in its own handler from the same
    // decision (`input::precedence`); captures enter here directly.
    let rules = crate::app::shell_rules::active_rules(
        crate::app::shell_rules::RulesSource::of(
            state.frontend.shell_route,
            &state.frontend.screen,
        ),
        &state.shell_rules,
        state.match_state.sim_runtime.rules(),
    );
    if modal_page(
        &state.platform,
        &state.renderer,
        &state.shell_art,
        &state.frontend,
        &state.movie_player,
        &state.movies,
        &state.match_state,
        rules,
        &state.settings,
        &state.saved_games,
    ) == Some(ModalPage::NetworkFailure)
    {
        let mut sounds = UiSounds::default();
        crate::app::match_runtime::network_failure::mouse(
            &state.platform,
            &state.renderer,
            &state.frontend,
            &mut state.dialogs,
            &mut state.match_state,
            &mut sounds,
            button,
            btn_state.is_pressed(),
        );
        play_ui_sounds(
            crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    state.frontend.shell_route,
                    &state.frontend.screen,
                ),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            ),
            state.process_assets.audio_catalog(),
            &mut state.audio.sfx_player,
            sounds,
        );
        return;
    }
    handle_mouse_input_inner(state, button, btn_state);
    super::commands::reconcile_paid_super_weapon_cursor(&mut state.match_state);
}

fn handle_mouse_input_inner(state: &mut AppState, button: MouseButton, btn_state: ElementState) {
    use crate::app::input::chrome_input::ChromeRoute;
    let pressed = btn_state.is_pressed();
    state
        .match_state
        .input
        .tactical_mouse
        .record_physical_button(button, pressed);
    let rules = crate::app::shell_rules::active_rules(
        crate::app::shell_rules::RulesSource::of(
            state.frontend.shell_route,
            &state.frontend.screen,
        ),
        &state.shell_rules,
        state.match_state.sim_runtime.rules(),
    );
    match modal_page(
        &state.platform,
        &state.renderer,
        &state.shell_art,
        &state.frontend,
        &state.movie_player,
        &state.movies,
        &state.match_state,
        rules,
        &state.settings,
        &state.saved_games,
    ) {
        // 0xEA is pushed over the game and any open page.
        Some(ModalPage::NetworkWait) => {
            if !pressed {
                state.match_state.input.cancel_tactical_drag();
                crate::app::input::chrome_input::cancel(&mut state.match_state.match_presentation);
            }
            let mut sounds = UiSounds::default();
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.shell_route,
                &state.frontend.screen,
            );
            crate::app::input::connection::mouse(
                &state.platform,
                &state.renderer,
                &state.frontend,
                &mut state.match_state,
                rules_source,
                &state.shell_rules,
                &state.strings,
                &mut sounds,
                &state.settings,
                button,
                pressed,
            );
            play_ui_sounds(
                crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        state.frontend.shell_route,
                        &state.frontend.screen,
                    ),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                ),
                state.process_assets.audio_catalog(),
                &mut state.audio.sfx_player,
                sounds,
            );
            return;
        }
        Some(ModalPage::Keyboard) => {
            crate::app::input::keyboard::mouse(state, button, pressed);
            return;
        }
        // The shell error card is main-menu only.
        Some(ModalPage::ShellError | ModalPage::NetworkFailure | ModalPage::ShellMessageBox)
        | None => {}
    }
    // VERA: in the layout edit mode the mouse moves the interface's parts and
    // reaches nothing else in the match.
    if crate::app::input::layout_edit::active(&state.match_state.match_presentation)
        && !state.match_state.paused()
    {
        let rules_source = crate::app::shell_rules::RulesSource::of(
            state.frontend.shell_route,
            &state.frontend.screen,
        );
        crate::app::input::layout_edit::mouse(
            &state.platform,
            &state.config,
            &state.renderer,
            &state.diag,
            &state.frontend,
            &mut state.match_state,
            rules_source,
            &state.shell_rules,
            &state.process_assets,
            &state.strings,
            &mut state.audio,
            &state.settings,
            button,
            pressed,
        );
        return;
    }
    // Paused in-game Options overlay owns the mouse: route press/release/checkbox/
    // Back here and CONSUME the click so it never reaches the tactical viewport or
    // a gadget (no unit orders behind the overlay). KD-6.
    if state.match_state.paused() {
        // VERA-internal (gamemd has no pause overlay; gamemd equivalent
        // UNCHECKED): a release that arrives while the overlay owns the mouse
        // never reaches the tactical body, so the whole gesture is dropped
        // here — not just the capture byte. Leaving a minimap press or the
        // band drag active would freeze edge auto-scroll and swallow every
        // cursor move for the rest of the match. `enter_in_game_menu_state`
        // already tore the gesture down on the way into the modal; this
        // catches releases that arrive afterwards (debug pause and any path
        // that skips that owner). The chrome's capture goes with the menu's
        // reset of `dialog_ui`, and a dialog on it owns the pointer; a debug
        // pause with neither drops it here.
        if !pressed {
            state.match_state.input.cancel_tactical_drag();
            crate::app::input::chrome_input::cancel(&mut state.match_state.match_presentation);
            state.match_state.cheat_panel_mut().cancel_gesture();
        }
        match state.match_state.match_presentation.in_game_menu {
            crate::ui::pause_menu::InGameMenuState::SavedGame(_) => {
                if button == MouseButton::Left {
                    crate::app::App::saved_game_mouse(state, pressed);
                }
            }
            menu if button == MouseButton::Left => {
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.shell_route,
                    &state.frontend.screen,
                );
                crate::app::input::dialog_page::in_game_pointer(
                    &mut state.platform,
                    &state.config,
                    &mut state.renderer,
                    &state.diag,
                    &mut state.shell_art,
                    &mut state.frontend,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &mut state.maps,
                    &mut state.match_state,
                    rules_source,
                    &state.shell_rules,
                    &mut state.process_assets,
                    &mut state.strings,
                    &mut state.audio,
                    &state.persistence,
                    &mut state.settings,
                    menu,
                    Some(pressed),
                );
            }
            _ => {}
        }
        return;
    }
    // ScrollHandleMouse6930A0 refuses ordinary pointer messages while the
    // Scenario input lock is active; capture cancellation already ran in46.
    if crate::app::input::campaign_input::is_locked(&state.match_state) {
        state.match_state.cheat_panel_mut().cancel_gesture();
        return;
    }
    // Offline floating Cheat Panel sits above the battlefield and sidebar:
    // clicks inside it (or on its collapsed chip) never leak into gameplay.
    let menu_open = state.match_state.match_presentation.in_game_menu.is_open();
    {
        let (sim_runtime, input, panel) = state.match_state.cheat_input_parts_mut();
        if crate::app::cheat_panel_runtime::pointer_button(
            &state.renderer,
            &state.frontend.screen,
            sim_runtime,
            input,
            panel,
            menu_open,
            button,
            pressed,
        ) {
            return;
        }
    }
    // Client module nodes lie over the match: a press on a clickable one, a
    // press that dismisses one, or a map click a module captures never
    // reaches the chrome or the battlefield (RFC 0001 section 10).
    if crate::app::ui_modules::pointer_button(state, button, pressed) {
        return;
    }
    // The stock tactical handler has no middle-button case. VERA's optional
    // wheel zoom takes a press over the battlefield as its reset.
    if button == MouseButton::Middle {
        if pressed {
            crate::app::input::camera::middle_press_resets_view_distance(
                &state.platform,
                &state.renderer,
                &state.frontend.screen,
                &mut state.match_state,
                &state.settings,
            );
        }
        return;
    }
    // MessageList::Input 0x005D4510 ends an open chat edit on the right
    // button, press or release, and leaves the click to the game.
    if button == MouseButton::Right {
        crate::app::input::chat::right_button(state);
    }
    if super::chat::skirmish_spawn_mouse(state, button, pressed) {
        return;
    }
    // VERA `PerFactoryQueues=yes`: the bottom production bar lies over the
    // command bar and takes its own clicks.
    let cursor = (
        state.match_state.input.cursor_x,
        state.match_state.input.cursor_y,
    );
    let shift = is_shift_held(&state.match_state.input);
    let tab = state.match_state.match_presentation.active_sidebar_tab;
    if let Some(action) = state.match_state.match_presentation.per_factory_bar.press(
        cursor,
        button == MouseButton::Left,
        pressed,
        shift,
        tab,
        state.settings.effective_six_tabs(),
        crate::app::match_runtime::frame_pacer::wall_clock_ms(),
    ) {
        if let Some(action) = action {
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.shell_route,
                &state.frontend.screen,
            );
            let mut sounds = UiSounds::default();
            per_factory_bar_action(
                &state.platform,
                &mut state.renderer,
                &state.diag,
                &state.frontend,
                &mut state.match_state,
                rules_source,
                &state.shell_rules,
                &state.strings,
                &mut sounds,
                &state.settings,
                action,
            );
            play_ui_sounds(
                crate::app::shell_rules::active_rules(
                    rules_source,
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                ),
                state.process_assets.audio_catalog(),
                &mut state.audio.sfx_player,
                sounds,
            );
        }
        return;
    }
    let left_sw_rules_source = crate::app::shell_rules::RulesSource::of(
        state.frontend.shell_route,
        &state.frontend.screen,
    );
    let handled_left_sw = pressed
        && handle_left_sw_bar_pointer(
            &state.platform,
            &state.renderer,
            &state.diag,
            &state.frontend,
            &mut state.match_state,
            left_sw_rules_source,
            &state.shell_rules,
            &state.process_assets,
            &state.strings,
            &mut state.audio.sfx_player,
            &state.settings,
            button,
            pressed,
        );
    if !handled_left_sw {
        match crate::app::input::chrome_input::mouse_button(state, button, pressed) {
            ChromeRoute::Tactical => {
                // On pointer release, chrome/minimap captures already ran above;
                // swallow non-drag releases over the left bar while letting
                // active tactical/minimap drags release cleanly.
                let swallow_left_sw_release = !pressed
                    && !state.platform.capture.map_picture()
                    && !state.platform.capture.running()
                    && state.settings.effective_left_sw_bar()
                    && state
                        .match_state
                        .match_presentation
                        .sidebar_projection
                        .view()
                        .is_some()
                    && state.match_state.input.captured_cursor().is_none()
                    && !state.match_state.input.minimap_press_active()
                    && state
                        .match_state
                        .match_presentation
                        .left_sw_bar
                        .contains_point(
                            state.match_state.input.cursor_x,
                            state.match_state.input.cursor_y,
                        );
                if swallow_left_sw_release {
                    return;
                }
                let mut sounds = UiSounds::default();
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.shell_route,
                    &state.frontend.screen,
                );
                tactical_mouse(
                    &state.platform,
                    &state.config,
                    &state.renderer,
                    &state.diag,
                    &state.frontend,
                    &state.dialogs,
                    &mut state.match_state,
                    rules_source,
                    &state.shell_rules,
                    &state.strings,
                    &mut sounds,
                    &state.settings,
                    button,
                    btn_state,
                );
                play_ui_sounds(
                    crate::app::shell_rules::active_rules(
                        crate::app::shell_rules::RulesSource::of(
                            state.frontend.shell_route,
                            &state.frontend.screen,
                        ),
                        &state.shell_rules,
                        state.match_state.sim_runtime.rules(),
                    ),
                    state.process_assets.audio_catalog(),
                    &mut state.audio.sfx_player,
                    sounds,
                );
            }
            ChromeRoute::Minimap => {
                let mut sounds = UiSounds::default();
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.shell_route,
                    &state.frontend.screen,
                );
                minimap_mouse(
                    &state.platform,
                    &state.config,
                    &mut state.renderer,
                    &state.diag,
                    &state.frontend,
                    &state.dialogs,
                    &mut state.match_state,
                    rules_source,
                    &state.shell_rules,
                    &state.strings,
                    &mut sounds,
                    &state.settings,
                    button,
                    btn_state,
                );
                play_ui_sounds(
                    crate::app::shell_rules::active_rules(
                        crate::app::shell_rules::RulesSource::of(
                            state.frontend.shell_route,
                            &state.frontend.screen,
                        ),
                        &state.shell_rules,
                        state.match_state.sim_runtime.rules(),
                    ),
                    state.process_assets.audio_catalog(),
                    &mut state.audio.sfx_player,
                    sounds,
                );
            }
            // Consumed (chrome/cameo/control button) → handled by the chrome.
            // NotConsumed → the click hit no live control; nothing to do (every
            // in-game surface is on the chrome).
            ChromeRoute::Consumed | ChromeRoute::NotConsumed => {}
        }
    }
    let rules_source = crate::app::shell_rules::RulesSource::of(
        state.frontend.shell_route,
        &state.frontend.screen,
    );
    crate::app::presentation::sidebar_render::refresh_sidebar_projection(
        &state.platform,
        &state.renderer,
        &state.diag,
        &state.frontend,
        &mut state.match_state,
        rules_source,
        &state.shell_rules,
        &state.process_assets,
        &state.strings,
        &mut state.audio,
        &state.settings,
    );
}

/// Handle pointer button press/release over the experimental Left Support
/// Powers & Superweapons sidebar. Returns `true` when the event was consumed
/// so it never falls through to the battlefield.
fn handle_left_sw_bar_pointer(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &crate::app::process_assets::ProcessAssets,
    strings: &Strings,
    sfx_player: &mut Option<crate::audio::sfx::SfxPlayer>,
    settings: &RetailOptionsProfile,
    button: MouseButton,
    pressed: bool,
) -> bool {
    if !pressed
        || platform.capture.map_picture()
        || platform.capture.running()
        || !settings.effective_left_sw_bar()
        || match_state
            .match_presentation
            .sidebar_projection
            .view()
            .is_none()
    {
        return false;
    }
    let x = match_state.input.cursor_x;
    let y = match_state.input.cursor_y;
    let Some(hit) = match_state.match_presentation.left_sw_bar.hit_test(x, y) else {
        return false;
    };
    let mut sounds = UiSounds::default();
    match hit {
        crate::ui::left_sw_bar::LeftSwBarHit::ToggleCollapse => {
            if button == MouseButton::Left {
                match_state.match_presentation.left_sw_bar.toggle_expanded();
                sounds.push(UiSound::GuiMainButton);
            }
        }
        crate::ui::left_sw_bar::LeftSwBarHit::ClickSlot { slot_index } => {
            let slot_target = match_state
                .match_presentation
                .left_sw_bar
                .entry(slot_index)
                .map(|entry| (entry.type_id.clone(), entry.building_id));
            if let Some((section, building_id)) = slot_target
                && matches!(button, MouseButton::Left | MouseButton::Right)
            {
                let right = button == MouseButton::Right;
                press_super_weapon_slot(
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
                    &section,
                    if right { None } else { building_id },
                    right,
                    true,
                );
            }
        }
        crate::ui::left_sw_bar::LeftSwBarHit::PanelBackground => {}
    }
    play_ui_sounds(
        crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules()),
        process_assets.audio_catalog(),
        sfx_player,
        sounds,
    );
    true
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ClickActionRoute<T> {
    ContextOrder(T),
    Selection,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SelectionVoicePolicy {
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
enum SelectionActionLinePolicy {
    Start,
    Preserve,
}

const ORDINARY_SELECTION_VOICE_POLICY: SelectionVoicePolicy = SelectionVoicePolicy::FirstAdded;

/// VERA `PerFactoryQueues=yes`: a click on the bottom production bar changes
/// the map selection, the only owner of what the bar shows, centres the
/// camera on a factory, or places a ready structure from its yard.
fn per_factory_bar_action(
    platform: &PlatformState,
    renderer: &mut RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
    action: crate::ui::per_factory::BarAction,
) {
    use crate::ui::per_factory::BarAction;
    let select = |clear: bool, deselect: Vec<u64>, select: Vec<u64>| SelectionMutation {
        clear,
        deselect,
        select,
    };
    let (mutation, jump) = match action {
        BarAction::BackToAll(factories) => (select(false, factories, Vec::new()), false),
        BarAction::SelectOnly(building) => (select(true, Vec::new(), vec![building]), false),
        BarAction::Add(building) => (select(false, Vec::new(), vec![building]), false),
        BarAction::Deselect(building) => (select(false, vec![building], Vec::new()), false),
        BarAction::Jump(building) => (select(true, Vec::new(), vec![building]), true),
        BarAction::Place(yard, category) => {
            place_ready_at_factory(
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
                yard,
                category,
            );
            return;
        }
    };
    apply_selection_mutation(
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
        mutation,
        ORDINARY_SELECTION_VOICE_POLICY,
    );
    // A double click: the CenterView move onto the one factory now selected.
    if jump {
        crate::app::input::camera::center_view_on_selection(
            platform,
            renderer,
            frontend,
            match_state,
            rules_source,
            shell_rules,
            settings,
        );
    }
}

/// Enter placement of `held`, a finished `held_type` building `owner_id`
/// holds, from `builder`: the ready cameo's arm after its builder search
/// (`sidebar::sidebar_cameo_press`), which the per-factory bar's ready tile
/// takes too ([`place_ready_at_factory`]).
pub(super) fn begin_ready_placement(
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
    held_type: &str,
    held: u64,
    owner_id: crate::sim::intern::InternedId,
    builder: u64,
) {
    // ManualPlace4FB852 refuses while any building placement is pending.
    if match_state
        .input
        .begin_building_placement(held_type, held, owner_id)
    {
        centre_placement_on_factory(
            platform,
            renderer,
            frontend,
            match_state,
            rules_source,
            shell_rules,
            settings,
            builder,
        );
        // ManualPlace4FB881 calls UnselectAll48DC90 only on entry.
        // This existing owner clears immediate selection/follow and
        // schedules the authoritative membership commit. A clear has
        // no additions, so its effects do not depend on cursor mode.
        queue_selection_snapshot_command(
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
            Vec::new(),
            false,
        );
        let gadgets = &mut match_state.match_presentation.sidebar_gadget_state;
        gadgets.disable_cursor_modes();
    }
}

/// VERA `PerFactoryQueues=yes`: a click on the bottom bar's ready tile places
/// the building `yard` holds in its `category` slot, as a click on its ready
/// cameo does. Nothing happens where that cameo's builder search finds no
/// builder.
fn place_ready_at_factory(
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
    yard: u64,
    category: crate::sim::production::ProductionCategory,
) {
    let target =
        super::commands::preferred_command_owner(&match_state.sim_runtime).and_then(|owner| {
            let runtime = match_state.sim_runtime.runtime()?;
            let sim = &runtime.simulation;
            let rules = &runtime.resources.rules;
            let owner_id = sim.interner().get(&owner)?;
            let view = sim
                .production()
                .factories()
                .player_building_view(yard, category)?;
            let object = view.complete_object()?;
            let held = object.entity_id?;
            let builder =
                crate::sim::production::ready_cameo_factory(sim, rules, held).flatten()?;
            Some((
                owner_id,
                held,
                sim.interner().resolve(object.type_id).to_string(),
                builder,
            ))
        });
    if let Some((owner_id, held, held_type, builder)) = target {
        begin_ready_placement(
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
            &held_type,
            held,
            owner_id,
            builder,
        );
    }
}
const TYPE_SELECT_TAP_VOICE_POLICY: SelectionVoicePolicy = SelectionVoicePolicy::EveryAdded;
const TEAM_SELECTION_VOICE_POLICY: SelectionVoicePolicy = SelectionVoicePolicy::FirstAttempted;
const HELD_TYPE_SELECT_VOICE_POLICY: SelectionVoicePolicy = SelectionVoicePolicy::Suppressed;
const ORDINARY_SELECTION_ACTION_LINE_POLICY: SelectionActionLinePolicy =
    SelectionActionLinePolicy::Start;
const TYPE_SELECT_TAP_ACTION_LINE_POLICY: SelectionActionLinePolicy =
    SelectionActionLinePolicy::Preserve;

/// Ask the context action before applying selection/TypeSelect. Raw Shift
/// cannot bypass WhatAction: Ctrl+Shift cancels the selection modifier, and
/// Shift over bare ground is still Move (Techno700706..70071B/700B03).
/// The context owner returns a selection click for Shift over an object.
fn route_click_action_before_type_select<T>(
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
fn left_click_can_issue_orders(
    input: &MatchInputState,
    options_profile: &RetailOptionsProfile,
) -> bool {
    !options_profile.right_click_orders()
        || input.queued_order_mode == OrderMode::AttackMove
        || is_ctrl_held(input)
        || is_alt_held(input)
}

/// Tactical-viewport mouse body (routed here when the full-tactical ClickRegion
/// consumes the edge — i.e. a click in the play area, or a captured drag/release
/// that started there). Logic is the legacy handler's tactical path, unchanged;
/// the minimap-drag-end and minimap-begin checks moved to `minimap_mouse`. The
/// stock tactical path has no middle-button case, so the Rust dispatcher ignores it.
pub(crate) fn tactical_mouse(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    dialogs: &DialogController,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
    button: MouseButton,
    btn_state: ElementState,
) {
    if crate::app::input::campaign_input::is_locked(match_state) {
        return;
    }
    match button {
        MouseButton::Left => {
            if btn_state.is_pressed() {
                if crate::app::input::planning_mode::refuse_press_at_cursor(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    match_state,
                    rules_source,
                    shell_rules,
                    strings,
                    settings,
                ) {
                    return;
                }
                // PlanMgr's press 0x0063A5A0 also takes a press inside the
                // hover node's rectangle (AC4CCC), arming AC4C38 and returning
                // 1 (0x0063A736), so LeftDown never arms a band. RESIDUAL:
                // natively it skips the capture too; here the capture is kept
                // so the release still reaches `connect_at_cursor`.
                let press_on_hover_node = crate::app::input::planning_mode::hover_node(
                    platform,
                    renderer,
                    frontend,
                    match_state,
                    crate::app::shell_rules::active_rules(
                        rules_source,
                        shell_rules,
                        match_state.sim_runtime.rules(),
                    ),
                    settings,
                )
                .is_some();
                // gamemd takes the mouse capture on the press edge whether or
                // not the band drag arms: the modal gates live inside the
                // drag-arm helper 0x004AC310, not around the capture. The
                // capture is what freezes edge auto-scroll for the gesture.
                //
                // It refuses to arm at all when the shared capture byte is
                // already held, so a left press landing mid right-drag records
                // only the physical button. See `TacticalMouseState`.
                if !match_state.input.tactical_mouse.begin_left_press() {
                    return;
                }
                // LeftDown 0x004AC310 has no planning test, so a drag off the
                // hover node in Planning Mode makes a band box.
                if press_on_hover_node
                    || match_state.input.targeting_mode.is_some()
                    || match_state
                        .match_presentation
                        .sidebar_gadget_state
                        .repair_mode_on
                    || match_state
                        .match_presentation
                        .sidebar_gadget_state
                        .sell_mode_on
                    // LeftDown 0x004AC310 also refuses the band in power mode
                    // (+0x11B2, 0x004AC31A).
                    || match_state
                        .match_presentation
                        .sidebar_gadget_state
                        .power_mode_on
                    // The held-drag 4AC380 never starts a band in beacon
                    // mode (4AC3A3). RESIDUAL (kept by the maintainer): past
                    // 4 px it raises the band flag (0x004AC496..0x004AC4B7), so
                    // the release takes the band path over the last band's
                    // rectangle and places no beacon when that stale rectangle
                    // catches an object.
                    || crate::app::input::beacon::mode_active(&match_state.match_presentation)
                    // VERA ferry: the armed click names the drop spot.
                    || match_state.input.ferry.armed()
                    // VERA guard zone: the armed click names the area to guard.
                    || match_state.input.guard_zone.armed()
                {
                    return; // suppress selection drag while a targeting / repair / sell / power / beacon mode is active
                }
                // VERA formation line: with its key held and a group
                // selected, the drag draws a line and no band box.
                if begin_formation_line(match_state, rules_source, shell_rules) {
                    return;
                }
                match_state
                    .input
                    .selection_state
                    .begin_drag(match_state.input.cursor_x, match_state.input.cursor_y);
            } else {
                // Case 0x202 gates the whole release on the same shared capture
                // byte and does NOT test which button set it. With the byte
                // clear it exits having done nothing; with it set it runs
                // BandBox_LeftUp and drops the capture, whichever button was
                // holding it. See `TacticalMouseState::end_left_press`.
                // VERA formation line: the drag ends with the button,
                // whether or not the capture below is still held.
                let formation = match_state.input.formation_line.finish();
                if !match_state.input.tactical_mouse.end_left_press() {
                    return;
                }
                // A drawn line or block orders the group; a line too short
                // to be one is the ordinary click below.
                if let Some(path) = formation
                    && path.is_order()
                    && crate::app::input::context_order::queue_formation_line(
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
                        &path,
                    )
                {
                    // As BandBox_LeftUp ends the attack-move mode (`0x00731CF0`).
                    match_state.input.queued_order_mode = OrderMode::Move;
                    match_state.input.touch_force_fire = false;
                    return;
                }
                band_box_left_up(
                    platform,
                    config,
                    renderer,
                    diag,
                    frontend,
                    dialogs,
                    match_state,
                    rules_source,
                    shell_rules,
                    strings,
                    sounds,
                    settings,
                    LeftUp::Tactical,
                );
            }
        }
        MouseButton::Right => {
            if btn_state.is_pressed() {
                // PlanMgr's right press 0x0063AAC0 runs first (0x006932D0).
                crate::app::input::planning_mode::right_press(
                    platform,
                    renderer,
                    frontend,
                    match_state,
                    rules_source,
                    shell_rules,
                    settings,
                );
                // Otherwise the native right press has no game effect: it
                // records the pan anchor and takes the capture, and only does
                // that when no other button already holds it. Everything the
                // player sees happens on the release edge.
                if match_state.input.tactical_mouse.press_may_arm() {
                    match_state
                        .input
                        .tactical_mouse
                        .begin_right_drag((match_state.input.cursor_x, match_state.input.cursor_y));
                }
            } else {
                // 0x0069338A: PlanMgr's release 0x0063AB00 precedes the
                // capture test.
                crate::app::input::planning_mode::right_release(
                    match_state,
                    rules_source,
                    shell_rules,
                );
                if let Some(is_click) = match_state.input.tactical_mouse.end_right_press() {
                    // Dispatch a click only when the drag threshold was never
                    // crossed. A right drag that panned the map ends silently;
                    // the selection survives it.
                    if is_click {
                        handle_tactical_right_click(
                            platform,
                            config,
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
                    // The native release tears the band rectangle down too.
                    match_state.input.selection_state.cancel_drag();
                    // VERA formation line: and a line being drawn.
                    match_state.input.formation_line.cancel();
                }
            }
        }
        _ => {}
    }
}

/// VERA formation line (`input::formation_line`): start one at the cursor
/// when its key is held and at least two units that take a point are
/// selected ([`crate::app::input::context_order::formation_unit_count`]). Fewer leave
/// the press to the band box, so the key alone never blocks selecting.
fn begin_formation_line(
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
) -> bool {
    if !match_state.input.formation_line.key_held() {
        return false;
    }
    let selected = crate::app::input::context_order::formation_unit_count(
        match_state,
        crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules()),
    );
    if selected < 2 {
        return false;
    }
    let world = crate::app::input::camera::screen_point_to_world(
        &match_state.input,
        match_state.input.cursor_x,
        match_state.input.cursor_y,
    );
    // Shift held as well: the drag is a block's front row.
    let block = match_state.input.hotkey_modifiers.shift_key();
    match_state
        .input
        .formation_line
        .begin(world, selected, block);
    true
}

/// What reaches `DisplayClass::BandBox_LeftUp @ 0x004AB9B0`.
#[derive(Debug, Clone, Copy)]
pub(crate) enum LeftUp {
    /// A tactical left release that held the capture, at the cursor. The
    /// release resolves its own pick and action (`0x00693271..0x0069328B`).
    Tactical,
    /// The radar's release (`0x00653D58`): `GetObjectAtRadarPixel`'s pick
    /// and, when the action the radar kept is a superweapon's, that action
    /// ([`crate::app::input::radar`]).
    Radar {
        target: crate::render::radar::NativeRadarInputTarget,
        super_weapon: Option<crate::app::input::commands::PlaceAction<'static>>,
        /// VERA minimap beacons: the radar answered the beacon action
        /// ([`crate::app::input::radar::with_minimap_beacon`]).
        beacon: bool,
    },
}

/// `DisplayClass::BandBox_LeftUp @ 0x004AB9B0`. `0x00731CF0` ends the
/// attack-move mode (`0x00B0FE58`) before each of its returns
/// (`0x004ABC67`, `0x004ABC85`, `0x004AC294`), whatever the release did.
pub(crate) fn band_box_left_up(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    dialogs: &DialogController,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
    click: LeftUp,
) {
    left_up_branches(
        platform,
        config,
        renderer,
        diag,
        frontend,
        dialogs,
        match_state,
        rules_source,
        shell_rules,
        strings,
        sounds,
        settings,
        click,
    );
    match_state.input.queued_order_mode = OrderMode::Move;
    match_state.input.touch_force_fire = false;
}

fn left_up_branches(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    dialogs: &DialogController,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
    click: LeftUp,
) {
    // A pending placement takes the clicked Cell, whatever the action
    // (`0x004ABA16..0x004ABC67`).
    if let Some(type_id) = match_state.input.armed_building_type().map(str::to_owned) {
        let cell = match click {
            LeftUp::Tactical => crate::app::input::camera::screen_point_to_world_cell(
                match_state,
                match_state.input.cursor_x,
                match_state.input.cursor_y,
            ),
            LeftUp::Radar { target, .. } => target.cell,
        };
        place_ready_building_at_cell(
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
            &type_id,
            cell,
        );
        return;
    }
    let LeftUp::Radar {
        target,
        super_weapon,
        beacon,
    } = click
    else {
        tactical_left_up(
            platform,
            config,
            renderer,
            diag,
            frontend,
            dialogs,
            match_state,
            rules_source,
            shell_rules,
            strings,
            sounds,
            settings,
        );
        return;
    };
    // VERA minimap beacons: the beacon action places at the pick, as the
    // tactical release's 0x3C arm does at its Cell (0x004AC033).
    if beacon {
        crate::app::input::beacon::place_at_cell(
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
            target.cell,
        );
        return;
    }
    // The selection's dispatch, each object asking its own What_Action
    // (`Selection__DispatchMultiUnitOrder @ 0x004AE750`, at `0x004ABF94`), a
    // superweapon action included; for one SPECIAL_PLACE follows
    // (`0x004AC20C`). The radar never hands over a Select action, so a click
    // the dispatch leaves to selection selects nothing.
    //
    // RESIDUAL: BandBox_LeftUp drops a picked object whose VisualCharacter
    // is Hidden (`0x004AB9DF..0x004AB9EF`); the radar's pick is not tested.
    // Trigger: a radar dot of an object hidden from the player. Effect: the
    // order may target it. Frequency: rare.
    // RESIDUAL: the dispatch hands Cell actions other than 1, 2 and 0x33
    // the second Cell (-1,-1) (`0x004AE8FC`), which ClickedMission reads
    // only into a Planning Mode record (`0x006FFC30`); VERA has no second
    // Cell. Trigger: a kept superweapon, or a Cell Harvest, Guard or Attack,
    // in Planning Mode. Effect: that record's third target. Frequency: rare.
    try_queue_context_order(
        platform,
        config,
        renderer,
        diag,
        frontend,
        match_state,
        rules_source,
        shell_rules,
        strings,
        sounds,
        settings,
        ContextOrderTarget::Radar(target),
        true,
    );
    if let Some(action) = super_weapon
        && let Some(armed) = match_state
            .input
            .armed_super_weapon_type()
            .map(str::to_owned)
    {
        crate::app::input::commands::launch_super_weapon_at_cell(
            match_state,
            rules_source,
            shell_rules,
            &armed,
            action,
            target.cell,
        );
    }
}

/// The tactical release past the placement branch: the superweapon's
/// SPECIAL_PLACE, a planning node's connection, the band box and the click.
fn tactical_left_up(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    dialogs: &DialogController,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
) {
    // DetermineAction answers the armed superweapon's action only with
    // nothing selected (`0x00692610..0x00692673`); with a selection it is the
    // best object's What_Action, which the click below dispatches. With
    // nothing selected the dispatch has no receiver, so SPECIAL_PLACE alone
    // remains.
    let selection_empty = selected_stable_ids_in_order(
        match_state.sim_runtime.runtime().map(|rt| &rt.simulation),
        crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules()),
        &match_state.input.selection_order,
        match_state.input.selection_order_pending,
    )
    .is_empty();
    match match_state.input.tactical_pointer_mode(
        &match_state.match_presentation.sidebar_gadget_state,
        selection_empty,
    ) {
        super::state::TacticalPointerMode::SuperWeapon(section) => {
            let section = section.to_owned();
            crate::app::input::commands::launch_super_weapon_at_cursor(
                platform,
                config,
                renderer,
                frontend,
                match_state,
                rules_source,
                shell_rules,
                settings,
                &section,
            );
            return;
        }
        super::state::TacticalPointerMode::RepairSell => {
            crate::app::input::commands::try_repair_sell_mode_click(
                platform,
                config,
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
            return;
        }
        super::state::TacticalPointerMode::Power => {
            crate::app::input::power_mode::click(
                platform,
                config,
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
            return;
        }
        super::state::TacticalPointerMode::Ordinary => {}
    }
    // VERA ferry: the armed click sets the selected transports' route, a
    // left-button tool in both control schemes like the ones around it.
    if crate::app::input::ferry::drop_click(match_state) {
        return;
    }
    // VERA guard zone: the armed click assigns the selected units to guard
    // the clicked area (ground area defense or air patrol & rearm).
    if crate::app::input::guard_zone::zone_click(match_state) {
        return;
    }
    // Planning-node editing stays a left-button tool in both control schemes,
    // like explicit placement and targeting above; ordinary planned missions
    // use the configured order button through the context owner below.
    if crate::app::input::planning_mode::connect_at_cursor(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        rules_source,
        shell_rules,
        strings,
        settings,
    ) {
        return;
    }
    // Past PlanMgr's release (0x00693225), DetermineAction answers 0x3C in
    // beacon mode with nothing selected (0x006929AF); the release places
    // the beacon (0x004AC033).
    if selection_empty && crate::app::input::beacon::mode_active(&match_state.match_presentation) {
        let cell = crate::app::input::camera::screen_point_to_world_cell(
            match_state,
            match_state.input.cursor_x,
            match_state.input.cursor_y,
        );
        crate::app::input::beacon::place_at_cell(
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
            cell,
        );
        return;
    }
    // Only an active band box owns a clamped tactical endpoint.
    // A pending press is still an ordinary click at the actual
    // release point, including after sticky capture routing.
    let release_point = if match_state.input.selection_state.is_band_box_active() {
        clamp_tactical_drag_endpoint(
            match_state.input.cursor_x,
            match_state.input.cursor_y,
            crate::app::input::camera::tactical_viewport_px(
                platform,
                renderer,
                &frontend.screen,
                &match_state.match_presentation,
                settings,
            ),
        )
    } else {
        (match_state.input.cursor_x, match_state.input.cursor_y)
    };
    let mut action: SelectAction = match_state
        .input
        .selection_state
        .end_drag(release_point.0, release_point.1);
    let band_release = matches!(action, SelectAction::BoxSelect(..));
    if band_release {
        // BandBox_LeftUp4ABCF0 -> StartTimer70D150 precedes the
        // empty-catch bail and click fallthrough. The old
        // selection therefore flashes even when the box is empty.
        // Evidence: tools/procedural_drawing_oracle/action_lines.
        apply_selection_action_line_policy(match_state, ORDINARY_SELECTION_ACTION_LINE_POLICY);
    }
    // BandBox_LeftUp 0x004AB9B0 does not early-return when nothing
    // was armed: with the band flag clear it falls straight through
    // to the action dispatch. So a release whose press never armed
    // a drag -- because the shared capture byte was already held, or
    // because a cursor mode swallowed the press -- is still an
    // ordinary click at its own release point, not a no-op.
    if matches!(action, SelectAction::None) {
        action = SelectAction::Click(release_point.0, release_point.1);
    }
    let shift = is_shift_held(&match_state.input);
    // A band box that caught no drawn object leaves the selection
    // exactly as it was, and the release is handled as an ordinary
    // click at the release point — the native release only clears
    // when something was inside the rectangle.
    //
    // The whole empty/clear/fall-through block sits inside the
    // native "shift is not held" arm, and the fall-through flag is
    // the only thing that lets control reach the click/action path.
    // So a shift drag that catches nothing does nothing at all: it
    // must not walk the army to the release point.
    let mut band_preflight_order = None;
    if let SelectAction::BoxSelect(min_x, min_y, max_x, max_y) = action
        && !shift
    {
        let order =
            crate::app::presentation::instances::tactical_band_preflight_entity_encounter_order(
                platform,
                renderer,
                &frontend.screen,
                match_state,
                settings,
            );
        if band_caught_drawn_object(
            config,
            match_state,
            crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                match_state.sim_runtime.rules(),
            ),
            &order,
            min_x,
            min_y,
            max_x,
            max_y,
        ) {
            band_preflight_order = Some(order);
        } else {
            action = SelectAction::Click(release_point.0, release_point.1);
        }
    }
    // A click over a beacon with nothing selected answers 0x3D
    // (0x006927C5); the release selects the beacon (0x004ABE88).
    if let SelectAction::Click(sx, sy) = action
        && selection_empty
    {
        let cell =
            crate::app::input::camera::screen_point_to_world_cell(match_state, sx, sy);
        if crate::app::input::beacon::beacon_at_cell(match_state, cell) {
            crate::app::input::beacon::select_at_cell(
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
                cell,
            );
            return;
        }
    }
    // TypeSelect modifies only actions that already resolved as
    // selection/toggle. Ground move, attack, and every other
    // context action keep their ordinary priority while T is held.
    let type_select_held = match_state.input.type_select.held();
    // A resolved context dispatch consumes the click even when its receiver
    // admits no command. A release that answered Select or 0 takes the pick
    // without Shift's toggle.
    let pick_toggles = match route_click_action_before_type_select(
        action,
        left_click_can_issue_orders(&match_state.input, settings),
        |sx, sy| {
            Some(try_queue_context_order(
                platform,
                config,
                renderer,
                diag,
                frontend,
                match_state,
                rules_source,
                shell_rules,
                strings,
                sounds,
                settings,
                ContextOrderTarget::ScreenPoint(sx, sy),
                true,
            ))
        },
    ) {
        ClickActionRoute::ContextOrder(ContextClick::Consumed) => return,
        ClickActionRoute::ContextOrder(ContextClick::Select) => false,
        ClickActionRoute::ContextOrder(ContextClick::Pick) | ClickActionRoute::Selection => shift,
    };
    // VERA right-click orders: a second quick click on the same battlefield
    // point selects every on-screen object of the clicked object's type, the
    // modern-RTS shortcut for the T key's screen pass. It rides on the option
    // and on an ordinary selection click only: a held T, a modifier chord or
    // an armed attack-move keeps the click it already has and ends the chain,
    // so it never pairs with the next plain click. The chain records every
    // ordinary selection click, so the next one can pair with it.
    if let SelectAction::Click(sx, sy) = action {
        let ordinary = !type_select_held
            && !shift
            && !is_ctrl_held(&match_state.input)
            && !is_alt_held(&match_state.input)
            && match_state.input.queued_order_mode == OrderMode::Move;
        let window_point = renderer
            .tactical_zoom(&frontend.screen)
            .map_or((sx, sy), |zoom| zoom.source_to_window(sx, sy));
        let admitted = ordinary && settings.right_click_orders();
        let now = dialogs.now();
        let double_click = match_state.input.note_tactical_selection_click(
            admitted,
            now,
            (window_point.0.round() as i32, window_point.1.round() as i32),
        );
        if double_click
            && let Some(mutation) = double_click_type_select(
                platform,
                config,
                renderer,
                frontend,
                match_state,
                crate::app::shell_rules::active_rules(
                    rules_source,
                    shell_rules,
                    match_state.sim_runtime.rules(),
                ),
                settings,
                sx,
                sy,
            )
        {
            apply_selection_mutation(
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
                mutation,
                ORDINARY_SELECTION_VOICE_POLICY,
            );
            apply_selection_action_line_policy(match_state, TYPE_SELECT_TAP_ACTION_LINE_POLICY);
            return;
        }
    }
    let mut queued_selection: Option<SelectionMutation> = None;
    let mut held_type_select_batch = false;
    if let Some(sim) = match_state.sim_runtime.runtime().map(|rt| &rt.simulation) {
        let screen_order =
            crate::app::presentation::instances::tactical_screen_entity_encounter_order(
                platform,
                renderer,
                &frontend.screen,
                match_state,
                settings,
            );
        let current_selection = selected_stable_ids_in_order(
            match_state.sim_runtime.runtime().map(|rt| &rt.simulation),
            crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                match_state.sim_runtime.rules(),
            ),
            &match_state.input.selection_order,
            match_state.input.selection_order_pending,
        );
        let map_order = map_entity_creation_order(sim.entities());
        let held_type_select = type_select_held;
        let scope_order = if match_state.input.type_select.across_map {
            map_order.as_slice()
        } else {
            screen_order.as_slice()
        };
        match action {
            SelectAction::Click(sx, sy) => {
                // Native TacticalPick6DA380 reads the Display
                // registrations in draw order after the projected click
                // gate. The ScreenSelection list belongs to band/type
                // scope, not this pointer pick.
                let click_order =
                    crate::app::presentation::instances::tactical_entity_encounter_order(
                        sim,
                        crate::app::shell_rules::active_rules(
                            rules_source,
                            shell_rules,
                            match_state.sim_runtime.rules(),
                        ),
                    );
                let world_x: f32 = sx / match_state.input.zoom_level + match_state.input.camera_x;
                let world_y: f32 = sy / match_state.input.zoom_level + match_state.input.camera_y;
                let fog_ref = if match_state.sandbox_full_visibility {
                    None
                } else {
                    Some(sim.fog())
                };
                if held_type_select {
                    let picked = pick_entity_at_point(
                        crate::app::input::entity_pick::presented(
                            config,
                            match_state,
                            crate::app::shell_rules::active_rules(
                                rules_source,
                                shell_rules,
                                match_state.sim_runtime.rules(),
                            ),
                            sim,
                        ),
                        &click_order,
                        fog_ref,
                        preferred_local_owner_name(match_state).as_deref(),
                        world_x,
                        world_y,
                        Some(sim.interner()),
                        sim.resolved_terrain(),
                    );
                    queued_selection = if let Some(clicked_id) = picked {
                        Some(compute_type_select_click_mutation_with_playfield(
                            sim,
                            scope_order,
                            &current_selection,
                            clicked_id,
                            pick_toggles,
                            preferred_local_owner_name(match_state).as_deref(),
                            crate::app::shell_rules::active_rules(
                                rules_source,
                                shell_rules,
                                match_state.sim_runtime.rules(),
                            ),
                            Some(sim.interner()),
                            sim.playfield_bounds().is_some(),
                        ))
                    } else {
                        compute_click_selection_snapshot_with_playfield(
                            crate::app::input::entity_pick::presented(
                                config,
                                match_state,
                                crate::app::shell_rules::active_rules(
                                    rules_source,
                                    shell_rules,
                                    match_state.sim_runtime.rules(),
                                ),
                                sim,
                            ),
                            &click_order,
                            &current_selection,
                            fog_ref,
                            preferred_local_owner_name(match_state).as_deref(),
                            world_x,
                            world_y,
                            pick_toggles,
                            crate::app::shell_rules::active_rules(
                                rules_source,
                                shell_rules,
                                match_state.sim_runtime.rules(),
                            ),
                            Some(sim.interner()),
                            sim.playfield_bounds().is_some(),
                            sim.resolved_terrain(),
                        )
                    };
                    held_type_select_batch = true;
                } else {
                    queued_selection = compute_click_selection_snapshot_with_playfield(
                        crate::app::input::entity_pick::presented(
                            config,
                            match_state,
                            crate::app::shell_rules::active_rules(
                                rules_source,
                                shell_rules,
                                match_state.sim_runtime.rules(),
                            ),
                            sim,
                        ),
                        &click_order,
                        &current_selection,
                        fog_ref,
                        preferred_local_owner_name(match_state).as_deref(),
                        world_x,
                        world_y,
                        pick_toggles,
                        crate::app::shell_rules::active_rules(
                            rules_source,
                            shell_rules,
                            match_state.sim_runtime.rules(),
                        ),
                        Some(sim.interner()),
                        sim.playfield_bounds().is_some(),
                        sim.resolved_terrain(),
                    );
                }
            }
            SelectAction::BoxSelect(min_x, min_y, max_x, max_y) => {
                let fog_ref = if match_state.sandbox_full_visibility {
                    None
                } else {
                    Some((sim.fog(), sim.house_alliances().as_map()))
                };
                let z = match_state.input.zoom_level;
                let (min_x, min_y, max_x, max_y) = (
                    min_x / z + match_state.input.camera_x,
                    min_y / z + match_state.input.camera_y,
                    max_x / z + match_state.input.camera_x,
                    max_y / z + match_state.input.camera_y,
                );
                if held_type_select {
                    queued_selection = Some(compute_type_select_box_mutation_with_playfield(
                        crate::app::input::entity_pick::presented(
                            config,
                            match_state,
                            crate::app::shell_rules::active_rules(
                                rules_source,
                                shell_rules,
                                match_state.sim_runtime.rules(),
                            ),
                            sim,
                        ),
                        &screen_order,
                        scope_order,
                        &current_selection,
                        fog_ref.map(|(fog, _)| fog),
                        preferred_local_owner_name(match_state).as_deref(),
                        min_x,
                        min_y,
                        max_x,
                        max_y,
                        shift,
                        crate::app::shell_rules::active_rules(
                            rules_source,
                            shell_rules,
                            match_state.sim_runtime.rules(),
                        ),
                        Some(sim.interner()),
                        sim.playfield_bounds().is_some(),
                    ));
                    held_type_select_batch = true;
                } else {
                    let preflight_order = band_preflight_order
                        .as_deref()
                        .unwrap_or(screen_order.as_slice());
                    queued_selection = compute_box_selection_snapshot_with_playfield(
                        crate::app::input::entity_pick::presented(
                            config,
                            match_state,
                            crate::app::shell_rules::active_rules(
                                rules_source,
                                shell_rules,
                                match_state.sim_runtime.rules(),
                            ),
                            sim,
                        ),
                        preflight_order,
                        &screen_order,
                        &current_selection,
                        fog_ref,
                        preferred_local_owner_name(match_state).as_deref(),
                        min_x,
                        min_y,
                        max_x,
                        max_y,
                        shift,
                        crate::app::shell_rules::active_rules(
                            rules_source,
                            shell_rules,
                            match_state.sim_runtime.rules(),
                        ),
                        Some(sim.houses()),
                        Some(sim.interner()),
                        sim.playfield_bounds().is_some(),
                    );
                }
            }
            SelectAction::None => {}
        }
    }
    if let Some(mutation) = queued_selection {
        if held_type_select_batch {
            if mutation.select.is_empty() {
                apply_selection_mutation(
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
                    mutation,
                    ORDINARY_SELECTION_VOICE_POLICY,
                );
            } else {
                let prior = match_state.input.selection_voice_enabled;
                match_state.input.selection_voice_enabled = false;
                apply_selection_mutation(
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
                    mutation,
                    HELD_TYPE_SELECT_VOICE_POLICY,
                );
                match_state.input.selection_voice_enabled = prior;
            }
        } else {
            apply_selection_mutation(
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
                mutation,
                ORDINARY_SELECTION_VOICE_POLICY,
            );
        }
        // Click-select4ABE83 starts separately. A band release
        // already started before its empty-catch decision above.
        if !band_release {
            apply_selection_action_line_policy(match_state, ORDINARY_SELECTION_ACTION_LINE_POLICY);
        }
    }
}

/// The selection a right-click-orders double-click commits, or `None` when the
/// click found no locally controlled object (ground, an enemy, a refused
/// object), which leaves the ordinary click to decide. The screen list is the
/// T key's screen pass; there is no map-wide fallback.
fn double_click_type_select(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    settings: &RetailOptionsProfile,
    sx: f32,
    sy: f32,
) -> Option<SelectionMutation> {
    let sim = match_state.sim_runtime.runtime().map(|rt| &rt.simulation)?;
    // TypeSelect's defeat guard `0x00732961` (`A8B538`): a defeated local
    // player's shortcut leaves the plain click in charge.
    if !selection_navigation::selection_navigation_allowed(sim) {
        return None;
    }
    let click_order =
        crate::app::presentation::instances::tactical_entity_encounter_order(sim, rules);
    let screen_order = crate::app::presentation::instances::tactical_screen_entity_encounter_order(
        platform,
        renderer,
        &frontend.screen,
        match_state,
        settings,
    );
    let world_x = sx / match_state.input.zoom_level + match_state.input.camera_x;
    let world_y = sy / match_state.input.zoom_level + match_state.input.camera_y;
    let fog = (!match_state.sandbox_full_visibility)
        .then_some((sim.fog(), sim.house_alliances().as_map()));
    compute_double_click_type_select_with_playfield(
        crate::app::input::entity_pick::presented(config, match_state, rules, sim),
        &click_order,
        &screen_order,
        fog,
        preferred_local_owner_name(match_state).as_deref(),
        world_x,
        world_y,
        rules,
        Some(sim.interner()),
        sim.playfield_bounds().is_some(),
        sim.resolved_terrain(),
    )
}

/// Cancel exactly one armed cursor mode before right-click orders or deselection.
///
/// Display4AAD30's represented cursor rungs belong to MatchInputState.
/// This existing selection owner handles its final UnselectAll48DC90 rung.
fn cancel_armed_pointer_mode(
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
) -> bool {
    if match_state
        .input
        .cancel_pointer_mode(&mut match_state.match_presentation.sidebar_gadget_state)
    {
        return true;
    }
    // RightUp4AAE47: beacon mode is the last rung before Unselect_All.
    if crate::app::input::beacon::mode_active(&match_state.match_presentation) {
        crate::app::input::beacon::set_place_beacon_mode(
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
            crate::app::input::beacon::BeaconModeRequest::Off,
        );
        return true;
    }
    // VERA ferry / guard zone: an armed click is one more mode a right click ends.
    match_state.input.ferry.disarm() || match_state.input.guard_zone.disarm()
}

fn handle_tactical_right_click(
    platform: &PlatformState,
    config: &crate::app::config::Config,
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
    if cancel_armed_pointer_mode(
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
    ) {
        return;
    }
    // VERA-only alternative to Display4AAD30's final Unselect_All rung.
    // Reuse the same context owner as retail left-click orders, including
    // admission, modifiers, audio, feedback and network scheduling. Never
    // fall through to selection on a refused right-click command.
    if settings.right_click_orders() {
        try_queue_context_order(
            platform,
            config,
            renderer,
            diag,
            frontend,
            match_state,
            rules_source,
            shell_rules,
            strings,
            sounds,
            settings,
            ContextOrderTarget::ScreenPoint(match_state.input.cursor_x, match_state.input.cursor_y),
            true,
        );
        match_state.input.queued_order_mode = OrderMode::Move;
        match_state.input.touch_force_fire = false;
    } else {
        unselect_all(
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
}

/// `Unselect_All_With_Mode_Reset 0x0048DC90`: the selection's clear, whose
/// mutation also clears beacon selection.
pub(crate) fn unselect_all(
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
    queue_selection_snapshot_command(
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
        Vec::new(),
        false,
    );
}

/// Did the band rectangle cover any drawn object? Screen-space rectangle in, the
/// native "is the box empty" answer out.
fn band_caught_drawn_object(
    config: &crate::app::config::Config,
    match_state: &MatchState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    encounter_order: &[u64],
    min_x: f32,
    min_y: f32,
    max_x: f32,
    max_y: f32,
) -> bool {
    let Some(sim) = match_state.sim_runtime.runtime().map(|rt| &rt.simulation) else {
        return false;
    };
    let z = match_state.input.zoom_level;
    crate::app::input::entity_pick::band_rect_contains_drawn_object(
        crate::app::input::entity_pick::presented(config, match_state, rules, sim),
        encounter_order,
        min_x / z + match_state.input.camera_x,
        min_y / z + match_state.input.camera_y,
        max_x / z + match_state.input.camera_x,
        max_y / z + match_state.input.camera_y,
    )
}

/// Route minimap mouse edges after gadget capture has selected this region.
/// Retail input is `RadarClass::Action @ 0x006539D0`: left begins a context
/// action (or centres the camera without one), right centres the camera.
/// VERA's alternative scheme uses right for orders and ordinary left for the
/// camera. Explicit left-button targeting still uses the context action.
pub(crate) fn minimap_mouse(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &mut RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    dialogs: &DialogController,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
    button: MouseButton,
    btn_state: ElementState,
) {
    if crate::app::input::campaign_input::is_locked(match_state) {
        return;
    }
    #[cfg(any(
        target_os = "android",
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    ))]
    if button == MouseButton::Left
        && !btn_state.is_pressed()
        && match_state.input.minimap_press_button() == Some(MouseButton::Left)
        && match_state.input.take_minimap_drag()
    {
        match_state.input.cancel_minimap_press();
        return;
    }
    let right_click_orders = settings.right_click_orders();
    match (button, btn_state.is_pressed()) {
        (MouseButton::Left, true)
            if right_click_orders && match_state.input.minimap_press_active() => {}
        #[cfg(any(
            target_os = "android",
            all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
        ))]
        (MouseButton::Left, true)
            if crate::touch_hud::active()
                && match_state.input.cursor_from_touch
                && match_state.input.touch_mapper.drag_active() =>
        {
            if crate::app::input::radar::begin_order_press(
                platform,
                renderer,
                frontend,
                match_state,
                rules_source,
                shell_rules,
                settings,
                MouseButton::Left,
            ) {
                // The finger already passed the touch drag threshold: pan the
                // camera immediately and finish on release without issuing a
                // minimap order (also when RightClickOrders is enabled or a
                // second finger interrupts the drag).
                match_state.input.note_minimap_drag();
                crate::app::input::radar::centre_view_at_cursor(
                    platform,
                    renderer,
                    frontend,
                    match_state,
                    rules_source,
                    shell_rules,
                    settings,
                );
            }
        }
        (MouseButton::Left, true)
            if left_click_can_issue_orders(&match_state.input, settings)
                || match_state.input.targeting_mode.is_some()
                // VERA minimap beacons: the beacon click stays on the left
                // button, as on the battlefield, in both schemes. RESIDUAL:
                // the release asks the radar again, so a team key pressed
                // while the left button is held can turn it into the team's
                // order, as a targeting press cancelled mid-press already can.
                || crate::app::input::radar::minimap_beacon_armed(
                    platform,
                    renderer,
                    frontend,
                    match_state,
                    crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules()),
                    crate::app::shell_rules::active_overlays(shell_rules, match_state.sim_runtime.rules()),
                    settings,
                ) =>
        {
            crate::app::input::radar::begin_context_press(
                platform,
                renderer,
                frontend,
                match_state,
                rules_source,
                shell_rules,
                settings,
            );
        }
        (MouseButton::Right, true) if right_click_orders => {
            crate::app::input::radar::begin_order_press(
                platform,
                renderer,
                frontend,
                match_state,
                rules_source,
                shell_rules,
                settings,
                MouseButton::Right,
            );
        }
        (MouseButton::Left | MouseButton::Right, true) => {
            crate::app::input::radar::centre_view_at_cursor(
                platform,
                renderer,
                frontend,
                match_state,
                rules_source,
                shell_rules,
                settings,
            );
        }
        (MouseButton::Left, false) => {
            crate::app::input::radar::finish_order_press(
                platform,
                config,
                renderer,
                diag,
                frontend,
                dialogs,
                match_state,
                rules_source,
                shell_rules,
                strings,
                sounds,
                settings,
                MouseButton::Left,
            );
        }
        (MouseButton::Right, false)
            if right_click_orders
                && match_state.input.minimap_press_button() == Some(MouseButton::Right) =>
        {
            if cancel_armed_pointer_mode(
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
            ) {
                match_state.input.cancel_minimap_press();
            } else {
                crate::app::input::radar::finish_order_press(
                    platform,
                    config,
                    renderer,
                    diag,
                    frontend,
                    dialogs,
                    match_state,
                    rules_source,
                    shell_rules,
                    strings,
                    sounds,
                    settings,
                    MouseButton::Right,
                );
            }
        }
        _ => {}
    }
}

/// Handle cursor-move behavior while in-game.
///
/// While a minimap press is held the camera does NOT follow (gamemd ignores
/// held minimap motion); the move is swallowed so it can't start a selection
/// drag. Otherwise this updates the unit-selection drag rectangle.
fn clamp_tactical_drag_endpoint(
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

pub(crate) fn handle_cursor_moved_in_game(state: &mut AppState) {
    let rules = crate::app::shell_rules::active_rules(
        crate::app::shell_rules::RulesSource::of(
            state.frontend.shell_route,
            &state.frontend.screen,
        ),
        &state.shell_rules,
        state.match_state.sim_runtime.rules(),
    );
    match modal_page(
        &state.platform,
        &state.renderer,
        &state.shell_art,
        &state.frontend,
        &state.movie_player,
        &state.movies,
        &state.match_state,
        rules,
        &state.settings,
        &state.saved_games,
    ) {
        Some(ModalPage::NetworkFailure) => {
            let mut sounds = UiSounds::default();
            crate::app::match_runtime::network_failure::cursor_moved(
                &state.platform,
                &state.renderer,
                &state.frontend,
                &mut state.dialogs,
                &mut state.match_state,
                &mut sounds,
            );
            play_ui_sounds(
                crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        state.frontend.shell_route,
                        &state.frontend.screen,
                    ),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                ),
                state.process_assets.audio_catalog(),
                &mut state.audio.sfx_player,
                sounds,
            );
            return;
        }
        Some(ModalPage::NetworkWait) => {
            let mut sounds = UiSounds::default();
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.shell_route,
                &state.frontend.screen,
            );
            crate::app::input::connection::cursor_moved(
                &state.platform,
                &state.renderer,
                &state.frontend,
                &mut state.match_state,
                rules_source,
                &state.shell_rules,
                &state.strings,
                &mut sounds,
                &state.settings,
            );
            play_ui_sounds(
                crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        state.frontend.shell_route,
                        &state.frontend.screen,
                    ),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                ),
                state.process_assets.audio_catalog(),
                &mut state.audio.sfx_player,
                sounds,
            );
            return;
        }
        Some(ModalPage::Keyboard) => {
            crate::app::input::keyboard::cursor_moved(state);
            return;
        }
        Some(ModalPage::ShellError | ModalPage::ShellMessageBox) | None => {}
    }
    // Floating offline Cheat Panel tracks hover & free dragging before sidebar
    // chrome hover so dragging over the sidebar never flickers sidebar buttons
    // and requests an immediate redraw for silky-smooth motion.
    if !state.match_state.paused()
        && !crate::app::input::campaign_input::is_locked(&state.match_state)
        && !crate::app::input::layout_edit::active(&state.match_state.match_presentation)
    {
        let menu_open = state.match_state.match_presentation.in_game_menu.is_open();
        let (input, panel) = state.match_state.input_and_cheat_panel_mut();
        if crate::app::cheat_panel_runtime::pointer_moved(
            &state.renderer,
            &state.frontend.screen,
            input,
            panel,
            menu_open,
        ) {
            state.platform.window.request_redraw();
            return;
        }
    }
    // The chrome's hover and its held button's pushed look follow the
    // cursor (G7, G22 rows 2/3), the layout edit mode included.
    if !state.match_state.paused() {
        let rules_source = crate::app::shell_rules::RulesSource::of(
            state.frontend.shell_route,
            &state.frontend.screen,
        );
        crate::app::input::chrome_input::refresh_pointer(
            &state.platform,
            &state.renderer,
            &state.frontend,
            &mut state.match_state,
            rules_source,
            &state.shell_rules,
            &state.strings,
            &state.settings,
        );
    }
    // VERA: a part grabbed in the layout edit mode follows the cursor.
    if crate::app::input::layout_edit::active(&state.match_state.match_presentation)
        && !state.match_state.paused()
    {
        let rules_source = crate::app::shell_rules::RulesSource::of(
            state.frontend.shell_route,
            &state.frontend.screen,
        );
        crate::app::input::layout_edit::cursor_moved(
            &state.platform,
            &state.renderer,
            &state.diag,
            &state.frontend,
            &mut state.match_state,
            rules_source,
            &state.shell_rules,
            &state.process_assets,
            &state.strings,
            &mut state.audio,
            &state.settings,
        );
        return;
    }
    // Paused in-game Options overlay: drive a live slider drag (visual/stored only —
    // cadence applies on close, KD-8) and swallow the move so it can't begin a
    // selection drag or camera pan behind the overlay.
    if state.match_state.paused() {
        match state.match_state.match_presentation.in_game_menu {
            crate::ui::pause_menu::InGameMenuState::SavedGame(_) => {
                crate::app::App::update_saved_game_browser(state, true);
            }
            menu => {
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.shell_route,
                    &state.frontend.screen,
                );
                crate::app::input::dialog_page::in_game_pointer(
                    &mut state.platform,
                    &state.config,
                    &mut state.renderer,
                    &state.diag,
                    &mut state.shell_art,
                    &mut state.frontend,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &mut state.maps,
                    &mut state.match_state,
                    rules_source,
                    &state.shell_rules,
                    &mut state.process_assets,
                    &mut state.strings,
                    &mut state.audio,
                    &state.persistence,
                    &mut state.settings,
                    menu,
                    None,
                )
            }
        }
        return;
    }
    // Client module nodes follow the pointer (`Hover`) before the game does.
    crate::app::ui_modules::pointer_moved(state);
    // Minimap: gamemd re-centers only on press edges and ignores held motion
    // (decompile 0x006539D0: `param_1 & 0x22` early-out). The touch HUD is the
    // exception: a finger held on its small radar follows the finger, and the
    // release only finishes that pan instead of issuing a minimap order.
    #[cfg(any(
        target_os = "android",
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    ))]
    if state.match_state.input.minimap_press_button() == Some(MouseButton::Left)
        && crate::touch_hud::active()
        && state.match_state.input.cursor_from_touch
        && !crate::app::input::campaign_input::is_locked(&state.match_state)
    {
        state.match_state.input.note_minimap_drag();
        let rules_source = crate::app::shell_rules::RulesSource::of(
            state.frontend.shell_route,
            &state.frontend.screen,
        );
        crate::app::input::radar::centre_view_at_cursor(
            &state.platform,
            &mut state.renderer,
            &state.frontend,
            &mut state.match_state,
            rules_source,
            &state.shell_rules,
            &state.settings,
        );
        return;
    }
    if state.match_state.input.minimap_press_active() {
        return;
    }
    // Clamp drag position to the tactical viewport (exclude sidebar area).
    if crate::app::input::campaign_input::is_locked(&state.match_state) {
        return;
    }
    let clamped_endpoint = clamp_tactical_drag_endpoint(
        state.match_state.input.cursor_x,
        state.match_state.input.cursor_y,
        crate::app::input::camera::tactical_viewport_px(
            &state.platform,
            &state.renderer,
            &state.frontend.screen,
            &state.match_state.match_presentation,
            &state.settings,
        ),
    );

    // VERA formation line: the drag adds to the line, clamped to the
    // battlefield like the band box's corner.
    if state.match_state.input.formation_line.drawing() {
        let world = crate::app::input::camera::screen_point_to_world(
            &state.match_state.input,
            clamped_endpoint.0,
            clamped_endpoint.1,
        );
        state.match_state.input.formation_line.extend(world);
        return;
    }

    // Activation arms the rectangle and nothing else. The call gamemd makes at
    // that moment is a cursor-shape setter, not an unselect — the selection is
    // only replaced on the release, and only when the box caught something.
    // The threshold is measured from the live mouse point. Once active, the
    // rendered/stored endpoint is restricted to the tactical surface.
    state.match_state.input.selection_state.update_drag(
        state.match_state.input.cursor_x,
        state.match_state.input.cursor_y,
    );
    if state.match_state.input.selection_state.is_band_box_active() {
        state.match_state.input.selection_state.drag_current = Some(clamped_endpoint);
    }
}

#[cfg(all(test, tests_app_input_d_z))]
mod drag_tests {
    use super::clamp_tactical_drag_endpoint;
    use crate::sim::selection::{SelectAction, SelectionState};

    #[test]
    fn item82_captured_drag_live_and_release_endpoints_stop_at_tactical_rect() {
        let endpoint = clamp_tactical_drag_endpoint(950.0, 650.0, (0, 0, 632, 568));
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

        let mut selection = SelectionState::new();
        selection.begin_drag(100.0, 100.0);
        selection.update_drag(950.0, 650.0);
        selection.drag_current = Some(endpoint);
        assert_eq!(selection.drag_rect(), Some((100.0, 100.0, 631.0, 567.0)));
        let SelectAction::BoxSelect(min_x, min_y, max_x, max_y) =
            selection.end_drag(endpoint.0, endpoint.1)
        else {
            panic!("active drag must end as a box selection");
        };
        assert_eq!((min_x, min_y, max_x, max_y), (100.0, 100.0, 631.0, 567.0));
    }
}

#[path = "selection_navigation.rs"]
pub(crate) mod selection_navigation;

#[cfg(all(test, tests_app_input_d_z))]
mod wheel_tests {
    use super::{WheelAction, wheel_action, wheel_notch};

    /// One notch is one row, whichever way it turns and however large the OS
    /// reports the delta. gamemd tests only the sign of the wheel delta and then
    /// executes a command that moves the strip by exactly one.
    #[test]
    fn magnitude_never_scales_the_step() {
        for up in [0.5_f32, 1.0, 3.0, 120.0] {
            assert_eq!(wheel_action(up), WheelAction::SidebarUp, "delta {up}");
        }
        for down in [-0.5_f32, -1.0, -3.0, -120.0] {
            assert_eq!(wheel_action(down), WheelAction::SidebarDown, "delta {down}");
        }
    }

    /// The native sign test maps zero to up; the Winit adapter filters
    /// zero-motion events before that mapping.
    #[test]
    fn native_sign_test_maps_zero_to_up() {
        assert_eq!(wheel_action(0.0), WheelAction::SidebarUp);
    }

    #[test]
    fn zero_motion_events_issue_no_command() {
        assert_eq!(wheel_notch(0.0), None);
        assert_eq!(wheel_notch(-0.0), None);
        assert_eq!(wheel_notch(-1.0), Some(WheelAction::SidebarDown));
    }

    #[test]
    fn hovered_unit_cameo_matches_mobile_units_only() {
        use super::sidebar::hovered_unit_cameo;
        use crate::rules::ini_parser::IniFile;
        use crate::rules::object_type::ObjectCategory;
        use crate::rules::ruleset::RuleSet;
        use crate::sim::intern::StringInterner;
        use crate::sim::production::{BuildOption, ProductionCategory};
        use crate::ui::sidebar::cameo_order::CameoStrips;
        use crate::ui::sidebar::{
            ObserverEntry, SidebarChromeLayoutSpec, SidebarFrame, SidebarTab,
            build_sidebar_view_with_spec, gadget_flash::SidebarGadgetState,
        };

        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[BuildingTypes]\n0=GAPOWR\n1=GAPILL\n\
             [InfantryTypes]\n0=E1\n\
             [VehicleTypes]\n0=MTNK\n1=DEST\n\
             [AircraftTypes]\n0=ORCA\n\
             [GAPOWR]\nCost=800\nBuildCat=Power\n\
             [GAPILL]\nCost=500\nBuildCat=Combat\n\
             [E1]\nCost=200\n\
             [MTNK]\nCost=700\n\
             [DEST]\nCost=1000\nNaval=yes\n\
             [ORCA]\nCost=1200\n",
        ))
        .expect("parse minimal rules");

        let mut interner = StringInterner::new();
        let make_option = |interner: &mut StringInterner,
                           type_id: &str,
                           object_category: ObjectCategory,
                           queue_category: ProductionCategory,
                           at_build_limit: bool| {
            BuildOption {
                type_id: interner.intern(type_id),
                cost: 100,
                object_category,
                queue_category,
                enabled: true,
                at_build_limit,
                reason: None,
            }
        };

        let unit_options = [
            make_option(
                &mut interner,
                "E1",
                ObjectCategory::Infantry,
                ProductionCategory::Infantry,
                false,
            ),
            make_option(
                &mut interner,
                "MTNK",
                ObjectCategory::Vehicle,
                ProductionCategory::Vehicle,
                false,
            ),
            make_option(
                &mut interner,
                "DEST",
                ObjectCategory::Vehicle,
                ProductionCategory::Ship,
                true,
            ),
            make_option(
                &mut interner,
                "ORCA",
                ObjectCategory::Aircraft,
                ProductionCategory::Aircraft,
                false,
            ),
        ];
        let structure_options = [
            make_option(
                &mut interner,
                "GAPOWR",
                ObjectCategory::Building,
                ProductionCategory::Building,
                false,
            ),
            make_option(
                &mut interner,
                "GAPILL",
                ObjectCategory::Building,
                ProductionCategory::Defense,
                false,
            ),
        ];
        let gadget = SidebarGadgetState::default();
        let make_view = |tab: SidebarTab, options: &[BuildOption]| {
            let cameos = CameoStrips::layout_fixture(options, &[], &[]);
            build_sidebar_view_with_spec(
                SidebarChromeLayoutSpec::stock(),
                SidebarFrame::native(1024, 768),
                tab,
                5000,
                100,
                0,
                None,
                &[],
                options,
                &[],
                None,
                Some(&interner),
                &[],
                &gadget,
                None,
                None,
                None,
                None,
                [None; 2],
                &cameos,
            )
        };
        for (tab, expected_id, expected_cat, expected_limit) in [
            (
                SidebarTab::Infantry,
                "E1",
                ProductionCategory::Infantry,
                false,
            ),
            (
                SidebarTab::Vehicle,
                "MTNK",
                ProductionCategory::Vehicle,
                false,
            ),
            (SidebarTab::Vehicle, "DEST", ProductionCategory::Ship, true),
            (
                SidebarTab::Vehicle,
                "ORCA",
                ProductionCategory::Aircraft,
                false,
            ),
        ] {
            let mut view = make_view(tab, &unit_options);
            let item = view
                .items
                .iter_mut()
                .find(|item| item.type_id == expected_id)
                .expect("unit cameo visible");
            item.at_build_limit = expected_limit;
            let cx = item.rect.x + item.rect.w * 0.5;
            let cy = item.rect.y + item.rect.h * 0.5;

            assert_eq!(
                hovered_unit_cameo(&view, &rules, cx, cy),
                Some((expected_id.to_string(), expected_cat, expected_limit)),
                "mobile cameo {expected_id} should match"
            );
            // Outside cameo rect falls back to strip scrolling.
            assert_eq!(hovered_unit_cameo(&view, &rules, 0.0, 0.0), None);

            // Observer strip suppresses cameo wheel queuing.
            view.observer = Some(vec![ObserverEntry {
                origin: [0.0, 0.0],
                side: 0,
                country: 0,
                name: "Obs".to_string(),
                rgb: [255, 255, 255],
                lines: Vec::new(),
            }]);
            assert_eq!(hovered_unit_cameo(&view, &rules, cx, cy), None);
        }

        // Building, Defense, and Superweapon cameos return None so strip scrolling still works.
        for (tab, type_id) in [
            (SidebarTab::Building, "GAPOWR"),
            (SidebarTab::Defense, "GAPILL"),
        ] {
            let mut view = make_view(tab, &structure_options);
            let idx = view
                .items
                .iter()
                .position(|item| item.type_id == type_id)
                .expect("structure cameo visible");
            let rect = view.items[idx].rect;
            let cx = rect.x + rect.w * 0.5;
            let cy = rect.y + rect.h * 0.5;
            assert_eq!(
                hovered_unit_cameo(&view, &rules, cx, cy),
                None,
                "structure cameo {type_id} should keep strip scrolling"
            );

            view.items[idx].is_superweapon = true;
            assert_eq!(
                hovered_unit_cameo(&view, &rules, cx, cy),
                None,
                "superweapon cameo should keep strip scrolling"
            );
        }
    }
}

#[cfg(all(test, tests_app_input_d_z))]
mod item83_selection_order_tests;

#[cfg(all(test, tests_app_input_d_z))]
mod deploy_key_tests;

#[cfg(all(test, tests_app_input_d_z))]
mod control_group_tests;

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
        };

        // Clicking ready silo #1 (101) keeps `can_fire == true`.
        let mut ready_silo = base.clone();
        hotkey_dispatch::mask_view_for_silo(&mut ready_silo, Some(101), true);
        assert!(ready_silo.can_fire);
        assert!(ready_silo.is_ready);
        assert_eq!(ready_silo.ares_refusal, None);

        // Clicking charging silo #2 (102) refuses instead of firing silo #1.
        let mut charging_silo = base;
        hotkey_dispatch::mask_view_for_silo(&mut charging_silo, Some(102), true);
        assert!(!charging_silo.can_fire);
        assert!(!charging_silo.is_ready);
        assert_eq!(charging_silo.ares_refusal, Some(AresCameoRefusal::NotReady));
    }
}

#[cfg(all(test, tests_app_input_d_z))]
#[path = "building_occupant_deploy_tests.rs"]
mod building_occupant_deploy_tests;
