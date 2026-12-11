//! Keyboard command dispatch: TypeSelect key edges, one-shot hotkey presses,
//! sidebar tab and ready-building commands, window commands, super weapon and
//! command-bar buttons, the pause and options menus, and the home-camera jump.

#[cfg(feature = "dev-overlays")]
use super::KeyModifiers;
#[cfg(feature = "dev-overlays")]
use super::handle_dev_hotkey_pressed;
use super::selection_navigation;
use super::{
    GroupPress, GroupPressAction, TYPE_SELECT_TAP_ACTION_LINE_POLICY, TYPE_SELECT_TAP_VOICE_POLICY,
    WheelAction, apply_selection_action_line_policy, apply_selection_mutation,
    apply_sidebar_action, handle_control_group_command, push_local_eva,
    queue_control_group_assignment, queue_deploy_undeploy_for_selected, queue_guard_for_selected,
    queue_scatter_for_selected, queue_selection_snapshot_command, queue_stop_for_selected,
    selected_stable_ids_in_order, sidebar_scroll_command,
};
use crate::app::AppState;
use crate::app::PlatformState;
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::diagnostics::performance_overlay::PerformanceOverlay;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::state::FrontendState;
use crate::app::input::commands::{
    preferred_command_owner, preferred_local_owner_name, queue_house_cheer,
};
use crate::app::input::entity_pick::{
    compute_type_select_tap_with_playfield, map_entity_creation_order,
};
use crate::app::input::hotkeys::{HotkeyCommand, HotkeyFallback, HotkeyResolution};
use crate::app::input::sidebar_eva;
use crate::app::maps::Maps;
use crate::app::match_runtime::sim_host::SimWrite;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::strings::Strings;
use crate::app::types::OrderMode;
use crate::app::ui_sound::{UiSound, UiSounds, play_ui_sounds};
use crate::ui::shell::controller::DialogController;
use crate::ui::sidebar::{SidebarAction, SidebarTab};
use winit::event::ElementState;

/// Handle one-shot gameplay hotkeys (called on key press, not held).
///
/// **Modifier matching is exact for all but five commands.** Every stock binding
/// names a precise modifier set, and a bare-key command is normally rejected
/// while Shift, Ctrl or Alt is held — so holding Ctrl to force-fire or Alt to
/// force-move and tapping a letter does nothing instead of firing Stop or
/// Deploy. The exceptions are the five classes that override
/// `CommandClass::AcceptsModifiers`; see `hotkeys::HotkeyCommand`. TypeSelect is
/// one of them, so Shift+T still reaches this tap/hold machinery.
///
/// Dev/debug functions live behind the Ctrl+Shift chord, which stock binds
/// nothing to, so bare keys stay free for stock game hotkeys.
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
        match_state.input.type_select.press(
            physical_code,
            crate::util::time::Instant::now(),
            repeat,
        );
        return true;
    }
    if !is_type_select && !match_state.input.type_select.owns_key(physical_code) {
        return false;
    }
    let execute_tap = match_state
        .input
        .type_select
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

fn execute_type_select_tap(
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
    match_state.input.type_select.prepare_tap_scope();
    let result = {
        let Some(sim) = match_state.sim_runtime.runtime().map(|rt| &rt.simulation) else {
            return;
        };
        let screen_order =
            crate::app::presentation::instances::tactical_screen_entity_encounter_order(
                platform,
                renderer,
                &frontend.screen,
                match_state,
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
            &match_state.input.selection_order,
            match_state.input.selection_order_pending,
        );
        let fog = (!match_state.sandbox_full_visibility)
            .then_some((sim.fog(), sim.house_alliances().as_map()));
        compute_type_select_tap_with_playfield(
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
            match_state.input.type_select.across_map,
            sim.playfield_bounds().is_some(),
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
        .type_select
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
        &mut match_state.match_presentation.target_lines,
        TYPE_SELECT_TAP_ACTION_LINE_POLICY,
    );
}

pub(crate) fn handle_hotkey_pressed(
    state: &mut AppState,
    resolution: HotkeyResolution,
    physical_code: winit::keyboard::KeyCode,
) {
    if crate::app::match_runtime::sim_tick::network_failure_pending(
        &state.frontend.screen,
        state.match_state.frame_stopped,
        &state.match_state.sim_runtime,
    ) {
        return;
    }
    handle_hotkey_pressed_inner(state, resolution, physical_code);
    super::commands::reconcile_paid_super_weapon_cursor(
        &state.match_state.input,
        &mut state.match_state.sim_runtime,
        &state.match_state.match_diagnostics,
        state.match_state.live_network.as_ref(),
    );
}

fn handle_hotkey_pressed_inner(
    state: &mut AppState,
    resolution: HotkeyResolution,
    physical_code: winit::keyboard::KeyCode,
) {
    if state.match_state.is_input_locked()
        && resolution != HotkeyResolution::Command(HotkeyCommand::Options)
    {
        return;
    }
    match resolution {
        HotkeyResolution::Command(command) => {
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.shell_route,
                &state.frontend.screen,
            );
            dispatch_retail_hotkey(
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
                &state.process_assets,
                &mut state.strings,
                &mut state.audio,
                &state.persistence,
                &mut state.settings,
                command,
            )
        }
        HotkeyResolution::Fallback(HotkeyFallback::DiplomacyDialog) => {
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.shell_route,
                &state.frontend.screen,
            );
            crate::app::input::diplomacy::open(
                &mut state.platform,
                &state.config,
                &state.renderer,
                &mut state.shell_art,
                &mut state.frontend,
                &mut state.dialogs,
                &state.shell_layout,
                &mut state.match_state,
                rules_source,
                &state.shell_rules,
                &state.process_assets,
                &state.strings,
                &mut state.audio,
                &state.persistence,
                &mut state.settings,
                crate::app::input::diplomacy::DiplomacyRequest::Hotkey,
            );
        }
        HotkeyResolution::Fallback(HotkeyFallback::UnitTabBackward) => {
            if state.settings.effective_six_tabs() {
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.shell_route,
                    &state.frontend.screen,
                );
                let mut sounds = UiSounds::default();
                let index = unit_tab_cycle_index(&state.match_state, &state.settings, true);
                select_sidebar_tab_command(
                    &state.platform,
                    &state.renderer,
                    &state.diag,
                    &state.frontend,
                    &mut state.match_state,
                    rules_source,
                    &state.shell_rules,
                    &state.strings,
                    &mut sounds,
                    &state.settings,
                    index,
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
        }
        HotkeyResolution::Fallback(
            HotkeyFallback::ArrowLeft
            | HotkeyFallback::ArrowUp
            | HotkeyFallback::ArrowRight
            | HotkeyFallback::ArrowDown,
        ) => {}
        HotkeyResolution::Unhandled => {
            #[cfg(feature = "dev-overlays")]
            if KeyModifiers::from_modifiers_state(state.match_state.input.hotkey_modifiers)
                .dev_chord()
            {
                handle_dev_hotkey_pressed(state, physical_code);
            }
            // Builds without `dev-overlays` (release) carry no dev chord.
            #[cfg(not(feature = "dev-overlays"))]
            let _ = physical_code;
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

/// The tab index the unit-tab key (R) selects. With the experimental six
/// tabs it cycles: the next enabled one of Vehicles (3), Aircraft (4) and
/// Naval (5) after the current one, `back` (Shift) going the other way, or
/// the first enabled one from any other tab. Otherwise the unit tab, 3.
fn unit_tab_cycle_index(
    match_state: &MatchState,
    settings: &RetailOptionsProfile,
    back: bool,
) -> i32 {
    const CYCLE: [(SidebarTab, i32); 3] = [
        (SidebarTab::Vehicle, 3),
        (SidebarTab::Aircraft, 4),
        (SidebarTab::Naval, 5),
    ];
    if !settings.effective_six_tabs() {
        return 3;
    }
    let projection = &match_state.match_presentation.sidebar_projection.model;
    let enabled = |tab: SidebarTab| projection.six_tab_has_entries(tab);
    let current = match_state.match_presentation.active_sidebar_tab;
    let Some(at) = CYCLE.iter().position(|&(tab, _)| tab == current) else {
        return CYCLE
            .iter()
            .find(|&&(tab, _)| enabled(tab))
            .map_or(3, |&(_, index)| index);
    };
    (1..CYCLE.len())
        .map(|step| {
            let i = if back {
                (at + CYCLE.len() - step) % CYCLE.len()
            } else {
                (at + step) % CYCLE.len()
            };
            CYCLE[i]
        })
        .find(|&(tab, _)| enabled(tab))
        .map_or(CYCLE[at].1, |(_, index)| index)
}

/// One `Set{Structure,Defense,Infantry,Unit}TabCommandClass::Execute`
/// (535D90/535E50/535F10/535FA0).
///
/// `StripClass::HasEntries` 6ABAC0 gates the switch: a strip with no retained
/// entry refuses the command outright, so the active tab does not move — VERA
/// reaches the same gate through the retained strip that also drives
/// `SidebarModel::selectable_tab`. Structures and Defense then run
/// their completed-building tail; a tab that is already active still runs it,
/// because native only skips the switch, not the tail.
fn select_sidebar_tab_command(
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
    index: i32,
) {
    if match_state.is_input_locked() {
        return;
    }
    // The experimental six tabs: 3, 4 and 5 are Vehicles, Aircraft and Naval.
    let tab = if settings.effective_six_tabs() && matches!(index, 3..=5) {
        let target = match index {
            3 => SidebarTab::Vehicle,
            4 => SidebarTab::Aircraft,
            5 => SidebarTab::Naval,
            _ => return,
        };
        let projection = &match_state.match_presentation.sidebar_projection.model;
        if !projection.six_tab_has_entries(target) {
            return;
        }
        target
    } else {
        let Some(tab) = match_state
            .match_presentation
            .sidebar_projection
            .model
            .selectable_tab(index)
        else {
            return;
        };
        tab
    };
    match_state.match_presentation.active_sidebar_tab = tab;
    if matches!(tab, SidebarTab::Building | SidebarTab::Defense) {
        place_ready_building_for_tab(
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
            tab,
        );
    }
}

/// The tail of the Structures and Defense tab commands: Building7342A0 and
/// Building7342B0 hand the tab's completed building to
/// `ObjectClass::FindFactory` 5F5C20 (0,0), with Ares (0,1)
/// ([`ready_tab_factory`]), and `HouseClass::Begin_Building_Placement`
/// 4FB840. Native registers exactly one such building per structure tab
/// (`BuildingClass::SetSidebarTabObject` 734250 by the type's BuildCat),
/// which is this owner's ready building for that tab. A client module's
/// `BeginPlacement` (RFC 0001 0.3.0) arms it the same way.
pub(crate) fn place_ready_building_for_tab(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    _strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
    tab: SidebarTab,
) {
    let Some(owner_name) = preferred_command_owner(&match_state.sim_runtime) else {
        return;
    };
    let ready_target = {
        let Some(runtime) = match_state.sim_runtime.runtime() else {
            return;
        };
        let sim = &runtime.simulation;
        let rules = &runtime.resources.rules;
        let Some(owner_id) = sim.interner().get(&owner_name) else {
            return;
        };
        match_state
            .match_presentation
            .sidebar_projection
            .model
            .ready_building_for_tab(sim, owner_id, tab)
            .and_then(|(type_id, held)| {
                // Manual_Place4FB840 refuses a null factory; placement start
                // centres the foundation on it.
                let builder = ready_tab_factory(sim, rules, held)?;
                Some((
                    owner_id,
                    held,
                    builder,
                    sim.interner().resolve(type_id).to_string(),
                ))
            })
    };
    let Some((owner_id, held, builder, held_type)) = ready_target else {
        return;
    };
    if match_state
        .input
        .begin_building_placement(&held_type, held, owner_id)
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
        let mut ctx = match_state.selection_ctx(
            platform,
            renderer,
            diag,
            frontend,
            rules_source,
            shell_rules,
            settings,
        );
        queue_selection_snapshot_command(&mut ctx, sounds, Vec::new(), false);
        let gadgets = &mut match_state.match_presentation.sidebar_gadget_state;
        gadgets.disable_cursor_modes();
    }
}

/// The factory a structure tab hotkey hands Manual_Place4FB840 with the
/// tab's ready building `held`: its `ObjectClass::FindFactory(0, 0)`
/// (`0x005F5C20`), or with Ares (0, 1), a powered one
/// (Set{Structure,Defense}TabCommandClass_Execute_Power, Ares.dll
/// `10025150`/`10025130`, hooks `0x00535DB6`/`0x00535E76`).
pub(in crate::app::input) fn ready_tab_factory(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    held: u64,
) -> Option<u64> {
    sim.object_find_factory(rules, held, false, rules.ares_form())
}

/// Placement start centres the foundation on the Cell of `factory`, the
/// product's `ObjectClass::FindFactory` (0, 0) (`0x005F5C20`) that
/// `HouseClass::Begin_Building_Placement @ 0x004FB840` was handed, at its
/// Location (`ObjectClass::Get_Cell_Packed @ 0x0041BEA0`, at `0x004FB8FE`).
pub(super) fn centre_placement_on_factory(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    settings: &RetailOptionsProfile,
    factory: u64,
) {
    use crate::app::input::camera::update_building_placement_preview;
    use crate::app::match_runtime::sim_tick::FoundationCentre;
    let Some(cell) = match_state.sim_runtime.runtime().and_then(|runtime| {
        let sim = &runtime.simulation;
        let location =
            crate::sim::movement::ground_pose::object_location(sim.entities().get(factory)?, None);
        Some((
            crate::util::lepton::lepton_to_cell_packed(location.x) as u16,
            crate::util::lepton::lepton_to_cell_packed(location.y) as u16,
        ))
    }) else {
        return;
    };
    let (input, world) = match_state.camera_mut();
    update_building_placement_preview(
        platform,
        renderer,
        &frontend.screen,
        input,
        world,
        rules_source,
        shell_rules,
        settings,
        FoundationCentre::Cell(cell),
    );
}

fn dispatch_retail_hotkey(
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
    let mut sounds = UiSounds::default();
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
                    &frontend.screen,
                    match_state,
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
                    &frontend.screen,
                    match_state,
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
                    &frontend.screen,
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
            match_state.input.cursor_coordinates = !match_state.input.cursor_coordinates;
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
            let (input, match_audio, mut bus) = match_state.input_command_bus(
                platform,
                renderer,
                diag,
                frontend,
                rules_source,
                shell_rules,
                settings,
            );
            queue_deploy_undeploy_for_selected(input, &mut bus, match_audio, strings, &mut sounds);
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
            frontend,
            match_state,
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
            frontend,
            match_state,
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
            frontend,
            match_state,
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
            let index = unit_tab_cycle_index(match_state, settings, false);
            select_sidebar_tab_command(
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
                index,
            )
        }
        // The experimental six tabs' Aircraft and Naval tabs: VERA commands
        // without a default key.
        HotkeyCommand::AircraftTab => select_sidebar_tab_command(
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
            4,
        ),
        HotkeyCommand::NavalTab => select_sidebar_tab_command(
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
                .minimap
                .as_mut()
                .and_then(|minimap| minimap.cycle_radar_event(crate::util::time::Instant::now()));
            if let Some((rx, ry)) = event {
                let (input, world) = match_state.camera_mut();
                crate::app::input::camera::center_camera_on_cell(
                    platform,
                    renderer,
                    &frontend.screen,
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
                    &frontend.screen,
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
            match_state.input.retail_screenshot_requested = true;
            platform.window.request_redraw();
        }
        HotkeyCommand::View(slot) => {
            let (input, world) = match_state.camera_mut();
            crate::app::input::camera::recall_view_bookmark(
                platform,
                renderer,
                &frontend.screen,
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
                &frontend.screen,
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
                HotkeyCommand::TeamAddSelect(_) => GroupPress::Fixed(GroupPressAction::AddToSelection),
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
                    &frontend.screen,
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
            &frontend.screen,
            match_state,
            settings,
            WheelAction::SidebarUp,
        ),
        HotkeyCommand::SidebarDown => sidebar_scroll_command(
            platform,
            renderer,
            &frontend.screen,
            match_state,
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
                frontend,
                match_state,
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
                &frontend.screen,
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
                let mode = match_state.session_mode();
                let effects = crate::app::input::beacon::delete_selected(
                    &mut match_state.match_presentation.beacons,
                    &match_state.sim_runtime,
                    &mut match_state.session,
                    mode,
                );
                match_state.apply_beacon_minimap_effects(effects);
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
                    &frontend.screen,
                    match_state,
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
        HotkeyCommand::ToggleAlliance => crate::app::input::diplomacy::toggle_alliance_hotkey(
            match_state,
            rules_source,
            shell_rules,
        ),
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
            let mode = match_state.session_mode();
            let (mut ctx, gadgets, _) = match_state.selection_and_gadgets_ctx(
                platform,
                renderer,
                diag,
                frontend,
                rules_source,
                shell_rules,
                settings,
            );
            crate::app::input::beacon::execute_command(&mut ctx, gadgets, mode, &mut sounds);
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
                    frontend,
                    match_state,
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
                    frontend,
                    match_state,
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
                match_state,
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
            frontend,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            settings,
        ),
        // VERA: show or hide the countdown above every provider building.
        // Presentation only, and saved under the same `[VERA]` key the old
        // Options box wrote, so a match's choice seeds the next scenario.
        HotkeyCommand::SuperweaponTimers => {
            let timers = &mut match_state.match_presentation.superweapon_building_timers;
            *timers = !*timers;
            let on = *timers;
            settings.show_superweapon_building_timers(on);
            crate::app::persistence::options::persist_options_profile(config, settings);
            log::info!(
                "Super weapon building timers: {}",
                if on { "shown" } else { "hidden" }
            );
        }
        // VERA: show or hide the convenience help rows (repair/reload and
        // future lines) above friendly buildings and units. Presentation only,
        // and saved under the same `[VERA]` key the Options box writes, so a
        // match's choice seeds the next scenario.
        HotkeyCommand::ConvenienceHelp => {
            let help = &mut match_state.match_presentation.convenience_help;
            *help = !*help;
            let on = *help;
            settings.show_convenience_help(on);
            match_state
                .match_presentation
                .frame_cache
                .show_status_rows(&match_state.sim_runtime, on);
            crate::app::persistence::options::persist_options_profile(config, settings);
            log::info!("Convenience help: {}", if on { "shown" } else { "hidden" });
        }
        // A held key: `input::keyboard::in_game_key_edge` tracks it.
        HotkeyCommand::FormationLine => {}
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
        // VERA: toggle relation colours — recolour the world's units and
        // buildings, the minimap dots and the super-weapon timers by each
        // house's relation to the local observer (self = blue, ally = green,
        // enemy = red, neutral unchanged), so a player in a large melee can tell
        // who is who. Pure presentation: it never touches the simulation, so it
        // cannot affect determinism, networking, or replays.
        HotkeyCommand::RelationColors => {
            let presentation = &mut match_state.match_presentation;
            presentation.relation_colors = !presentation.relation_colors;
            // Both toggles write the same override map, so turning one on
            // turns the other off rather than leaving the last word to the
            // rebuild order.
            if presentation.relation_colors {
                presentation.team_colors = false;
            }
            match_state.refresh_relation_colors();
        }
        // VERA: turn HD art on or off at once (the HD art over the world and
        // the HD sidebar). The same setting as the Options list, saved like
        // Convenience Help's key, so the next match keeps it. The zoom stays
        // as it is either way, for comparing. Pure presentation.
        HotkeyCommand::ToggleHdArt => {
            // Without an HD art pack there is nothing to show: say what it
            // needs and change nothing.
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
            crate::app::persistence::options::persist_options_profile(config, settings);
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
        // VERA: toggle team colours — draw every house by its launch team, so
        // one team shares one colour on the map and the radar. Unlike the
        // relation toggle this groups by the match's real teams, which never
        // change, and not by the alliance graph, which does. Pure
        // presentation, like the relation toggle.
        HotkeyCommand::TeamColours => {
            let presentation = &mut match_state.match_presentation;
            presentation.team_colors = !presentation.team_colors;
            if presentation.team_colors {
                presentation.relation_colors = false;
            }
            match_state.refresh_relation_colors();
            // The toggle is silent when no house carries a team, which is
            // what a player who never picked teams sees; name it in the log
            // rather than leaving "the key did nothing".
            let recoloured = match_state
                .match_presentation
                .relation_color_map
                .as_ref()
                .map_or(0, |map| {
                    let plain = &match_state.match_presentation.house_color_map;
                    map.iter()
                        .filter(|(owner, color)| plain.get(*owner) != Some(*color))
                        .count()
                });
            log::info!(
                "VERA team colours {}: {recoloured} house(s) recoloured",
                if match_state.match_presentation.team_colors {
                    "on"
                } else {
                    "off"
                }
            );
        }
    }
    play_ui_sounds(
        crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules()),
        process_assets.audio_catalog(),
        &mut audio.sfx_player,
        sounds,
    );
}

/// The Performance Stats boxes follow the panel the keys showed or hid.
fn follow_performance_stats(
    frontend: &mut FrontendState,
    presentation: &mut MatchPresentationState,
    shown: bool,
) {
    if let Some(dialog) = frontend.options_dialog.as_mut() {
        dialog.sync_performance_stats(shown);
    }
    if let Some(page) = presentation.options_page.as_mut() {
        page.dialog.sync_performance_stats(shown);
    }
    crate::app::App::shell_menu_follow_performance_stats(&mut frontend.shell_message_box, shown);
    log::info!(
        "Performance stats: {}",
        if shown { "shown" } else { "hidden" }
    );
}

/// VERA's every-screen commands ([`HotkeyBindings::window_command`]): from the
/// window owner's key handling on every screen, or from a battle's hotkey
/// dispatch for a binding on a typing key.
///
/// [`HotkeyBindings::window_command`]: crate::app::input::hotkeys::HotkeyBindings::window_command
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
            follow_performance_stats(frontend, &mut match_state.match_presentation, shown);
        }
        // The rows are the panel's: asking for them while it is hidden
        // shows it.
        HotkeyCommand::ThreadStats => {
            let rows = performance_overlay.toggle_thread_rows();
            if rows && !performance_overlay.is_visible() {
                performance_overlay.set_visible(true);
                follow_performance_stats(frontend, &mut match_state.match_presentation, true);
            }
            log::info!("Thread stats: {}", if rows { "shown" } else { "hidden" });
        }
        HotkeyCommand::StringKeys => crate::app::shell_main_menu::toggle_string_keys_view(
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

/// Restrict a multi-silo superweapon view to the readiness of the clicked silo
/// (`building_id`) so clicking a still-charging silo `#2` refuses cleanly via
/// the native/Ares refusal path instead of firing ready silo `#1`.
pub(crate) fn mask_view_for_silo(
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

/// A superweapon cameo press. Phobos's `FireTacticalSW` keys call
/// `LaunchSuper` without the `GUIBuildSound` its button's `Action` plays, so
/// they pass `gui_sound: false`.
pub(super) fn press_super_weapon(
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
    section: &str,
    right: bool,
    gui_sound: bool,
) {
    press_super_weapon_slot(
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
        section,
        None,
        right,
        gui_sound,
    );
}

/// A superweapon cameo press optionally scoped to a specific silo building id
/// (used by the experimental Left Support Powers bar's 1-building-1-slot grid).
pub(super) fn press_super_weapon_slot(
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
    section: &str,
    building_id: Option<u64>,
    right: bool,
    gui_sound: bool,
) {
    let ares =
        crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules())
            .is_some_and(crate::rules::ruleset::RuleSet::ares_form);
    let selection = (|| {
        let runtime = match_state.sim_runtime.runtime()?;
        let sim = &runtime.simulation;
        let rules = &runtime.resources.rules;
        let owner = sim.control_projection().local_command_house()?;
        let type_id = sim.interner().get(section)?;
        let mut view = crate::sim::superweapon::superweapon_views_for_owner(sim, rules, &owner)
            .into_iter()
            .find(|view| view.type_id == type_id)?;
        if !right {
            mask_view_for_silo(&mut view, building_id, ares);
        }
        Some((view, rules.super_weapon(section)?.action.clone()))
    })();
    let click = super::superweapon_cameo::press(
        &mut match_state.input,
        &mut match_state.match_presentation.sidebar_gadget_state,
        selection.as_ref().map(|(view, _)| view),
        selection.as_ref().and_then(|(_, action)| action.as_deref()),
        right,
    );
    if gui_sound && click.gui_sound() {
        sounds.push(UiSound::GuiBuild);
    }
    match click {
        super::superweapon_cameo::SuperWeaponClick::Refused
            if selection.as_ref().is_some_and(|(view, _)| {
                if ares {
                    view.ares_refusal
                        == Some(crate::sim::superweapon::AresCameoRefusal::InsufficientFunds)
                } else {
                    view.can_fire && !view.can_afford
                }
            }) =>
        {
            let cue = crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                match_state.sim_runtime.rules(),
            )
            .and_then(|rules| {
                rules
                    .super_weapon(section)
                    .map(|sw| crate::sim::superweapon::financial_type(rules, sw))
            })
            .and_then(|sw| sw.insufficient_funds_eva.clone());
            if let Some(cue) = cue {
                push_local_eva(&mut match_state.match_audio, &cue);
            }
        }
        super::superweapon_cameo::SuperWeaponClick::Target => {
            match_state
                .input
                .armed_super_weapon_building
                .arm(section, building_id);
            let mut ctx = match_state.selection_ctx(
                platform,
                renderer,
                diag,
                frontend,
                rules_source,
                shell_rules,
                settings,
            );
            queue_selection_snapshot_command(&mut ctx, sounds, Vec::new(), false);
            // When the Rules were read the Ares way (`RuleSet::ares_form`),
            // Ares 10034D60 (hook 6AAF9D) plays the type's EVA.SelectTarget,
            // whose constructor default is the stock literal.
            let cue = if ares {
                crate::app::shell_rules::active_rules(
                    rules_source,
                    shell_rules,
                    match_state.sim_runtime.rules(),
                )
                .and_then(|rules| rules.super_weapon(section))
                .and_then(|sw| sw.select_target_eva.clone())
            } else {
                Some(sidebar_eva::EVA_SELECT_TARGET.to_owned())
            };
            if let Some(cue) = cue {
                push_local_eva(&mut match_state.match_audio, &cue);
            }
        }
        super::superweapon_cameo::SuperWeaponClick::Launch(sw_type_id) => {
            match_state.input.armed_super_weapon_building.clear();
            if let Some(owner) = preferred_command_owner(&match_state.sim_runtime) {
                crate::app::input::commands::queue_super_weapon_click_from_building(
                    &mut match_state.sim_runtime,
                    &match_state.match_diagnostics,
                    match_state.live_network.as_ref(),
                    &owner,
                    sw_type_id,
                    building_id,
                    (0, 0),
                );
            }
        }
        _ => {
            if right {
                match_state.input.armed_super_weapon_building.clear();
            }
        }
    }
    if ares
        && click == super::superweapon_cameo::SuperWeaponClick::Refused
        && let Some(refusal) = selection.as_ref().and_then(|(view, _)| view.ares_refusal)
    {
        // 10034DA0: CanFire's refusal plays EVA.Impatient (default -1).
        if refusal == crate::sim::superweapon::AresCameoRefusal::NotReady
            && let Some(cue) = crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                match_state.sim_runtime.rules(),
            )
            .and_then(|rules| rules.super_weapon(section))
            .and_then(|sw| sw.impatient_eva.clone())
        {
            push_local_eva(&mut match_state.match_audio, &cue);
        }
        let mut ctx = match_state.message_ctx(
            platform,
            renderer,
            diag,
            frontend,
            rules_source,
            shell_rules,
            settings,
        );
        crate::app::input::messages::post_ares_superweapon_refusal(
            &mut ctx,
            strings,
            sounds,
            section,
            refusal,
        );
    }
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
                    &frontend.screen,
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
            match_state.input.queued_order_mode = OrderMode::AttackMove;
            return;
        }
        6 => HotkeyCommand::GuardObject,
        // TabClass::Action6D0742 calls Enter_Beacon_Placement_Mode731A30
        // directly, without the key's GameMode gate.
        7 => {
            let mut sounds = UiSounds::default();
            let (mut ctx, gadgets, _) = match_state.selection_and_gadgets_ctx(
                platform,
                renderer,
                diag,
                frontend,
                rules_source,
                shell_rules,
                settings,
            );
            crate::app::input::beacon::enter_placement_mode(&mut ctx, gadgets, &mut sounds);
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

/// The browser touch HUD's buttons (`app::mobile_hud`) take the keys' own
/// endpoints, so a button does exactly what its key does.
#[cfg(any(
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
pub(crate) fn dispatch_hud_hotkey(state: &mut AppState, command: HotkeyCommand) {
    if state.match_state.is_input_locked() {
        return;
    }
    let rules_source = crate::app::shell_rules::RulesSource::of(
        state.frontend.shell_route,
        &state.frontend.screen,
    );
    dispatch_retail_hotkey(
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
        &state.process_assets,
        &mut state.strings,
        &mut state.audio,
        &state.persistence,
        &mut state.settings,
        command,
    );
}

/// The browser touch HUD's double tap on a unit: the TypeSelect key's tap,
/// every object of the selected types on the screen.
#[cfg(any(
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
pub(crate) fn dispatch_hud_type_select(state: &mut AppState) {
    let mut sounds = UiSounds::default();
    let rules_source = crate::app::shell_rules::RulesSource::of(
        state.frontend.shell_route,
        &state.frontend.screen,
    );
    execute_type_select_tap(
        &state.platform,
        &state.renderer,
        &state.diag,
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
}

// Native 653952 -> GameState1 -> 48C9BA/4F10E0 opens the pause menu.
// The button and ordinary Options hotkey share this modal entry.
pub(super) fn open_pause_menu(
    platform: &mut PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    audio: &mut AppAudioRuntime,
    persistence: &PersistenceState,
    settings: &mut RetailOptionsProfile,
) {
    // Two states have no tick left to consume the event below: a network
    // match that is waiting for the relay to resume, and a result that is
    // already published and waiting for the losing commander's clip (no frame
    // follows a published result). Both open the same dialog directly, so the
    // button and the Options hotkey keep working there.
    if match_state.multiplayer_paused()
        || crate::app::commander_feedback::verdict_is_waiting_for_clip(
            &match_state.match_presentation,
        )
    {
        // No future EventClass tail exists until the relay resumes. Open the
        // same local dialog directly so its shared Resume remains reachable.
        crate::app::App::enter_in_game_menu_state(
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
            crate::ui::pause_menu::InGameMenuState::Menu,
        );
        return;
    }
    if let Some(runtime) = match_state.sim_runtime.write_sim(SimWrite::Command) {
        // Queue_Options647040 does not open the dialog. Its accepted local
        // OPTIONS event requests GameState1 at the due EventClass tail.
        let _ = runtime.simulation.queue_options_request();
    }
}

fn handle_options_hotkey(
    platform: &mut PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    audio: &mut AppAudioRuntime,
    persistence: &PersistenceState,
    settings: &mut RetailOptionsProfile,
) {
    // Only Escape reaches a hotkey while paused, and the in-game menu takes
    // Escape whenever it is open, so the only pause seen here is the debug one.
    debug_assert!(!match_state.match_presentation.in_game_menu.is_open());
    if match_state.debug_pause {
        match_state.debug_pause = false;
        platform.frame_pacer.reset_for_immediate_frame();
        log::info!("Game resumed");
    } else {
        // Options535BE0/5372D0 and unconsumed Escape55E079 both request
        // GameState1. Deactivate683EB0/4AEAD0 tears down drag/capture without
        // dropping current building placement or repair/sell. Source:
        // tools/sidebar_oracle/cameo_order.md, ready-building histories.
        open_pause_menu(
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
        );
    }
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
        crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules())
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
        &frontend.screen,
        input,
        world,
        rules_source,
        shell_rules,
        settings,
        coord,
    );
}
