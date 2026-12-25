//! Cross-layer in-game dispatch orchestrator (`Layer::Entry`).
//!
//! Coordinates battlefield clicks, band-box releases, minimap clicks, chrome
//! mouse button effects, sidebar actions, layout button commands, pause/options
//! menu opens, and keyboard hotkeys (`hotkeys`) using disjoint owner borrows
//! (zero `&mut AppState` takers).

pub(crate) mod hotkeys;

use winit::event::{ElementState, MouseButton};

use crate::app::PlatformState;
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::state::FrontendState;
use crate::app::input::chrome_input::{self, ChromeEffect, ChromeRoute, SidebarScroll};
use crate::app::input::commands::{place_ready_building_at_cell, preferred_local_owner_name};
use crate::app::input::context_order::{ContextClick, ContextOrderTarget, try_queue_context_order};
use crate::app::input::dispatch::{
    ClickActionRoute, HELD_TYPE_SELECT_VOICE_POLICY, LeftUp,
    ORDINARY_SELECTION_ACTION_LINE_POLICY, ORDINARY_SELECTION_VOICE_POLICY,
    TYPE_SELECT_TAP_ACTION_LINE_POLICY, apply_selection_action_line_policy,
    apply_selection_mutation, band_caught_drawn_object, clamp_tactical_drag_endpoint, is_alt_held,
    is_ctrl_held, is_shift_held, left_click_can_issue_orders, queue_deploy_undeploy_for_selected,
    queue_selection_snapshot_command, route_click_action_before_type_select,
    selected_stable_ids_in_order, selection_navigation, unselect_all,
};
use crate::app::input::entity_pick::{
    SelectionMutation, compute_box_selection_snapshot_for_source,
    compute_click_selection_snapshot_for_source, compute_double_click_type_select,
    compute_type_select_box_mutation, compute_type_select_click_mutation,
    map_entity_creation_order,
    pick_entity_at_point,
};
use crate::app::input::sidebar_eva;
use crate::app::input::state::SelectAction;
use crate::app::maps::Maps;
use crate::app::match_runtime::sim_host::SimWrite;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::layout_parts::ButtonCommand;
use crate::app::presentation::sidebar_actions::{press_super_weapon, sidebar_cameo_press};
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::strings::Strings;
use crate::app::ui_sound::{UiSounds, play_ui_sounds};
use crate::ui::shell::controller::DialogController;
use crate::ui::sidebar::SidebarAction;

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
    if match_state.is_input_locked() {
        return;
    }
    match button {
        MouseButton::Left => {
            let outside = crate::app::input::camera::cursor_outside_map(
                &match_state.input,
                &match_state.sim_runtime,
            );
            if btn_state.is_pressed() {
                if outside {
                    return;
                }
                let refused = {
                    let (input, mut bus, match_audio, sidebar_layout_spec) = match_state
                        .planning_ctx(
                            platform,
                            renderer,
                            diag,
                            frontend,
                            rules_source,
                            shell_rules,
                            settings,
                        );
                    crate::app::input::planning_mode::refuse_press_at_cursor(
                        platform,
                        renderer,
                        frontend.chrome.screen(),
                        input,
                        &mut bus,
                        match_audio,
                        sidebar_layout_spec,
                        strings,
                        settings,
                    )
                };
                if refused {
                    return;
                }
                // PlanMgr's press 0x0063A5A0 also takes a press inside the
                // hover node's rectangle (AC4CCC), arming AC4C38 and returning
                // 1 (0x0063A736), so LeftDown never arms a band. RESIDUAL:
                // natively it skips the capture too; here the capture is kept
                // so the release still reaches `connect_at_cursor`.
                let pressed_hover_node = crate::app::input::planning_mode::hover_node(
                    platform,
                    renderer,
                    frontend.chrome.screen(),
                    &match_state.input,
                    &match_state.sim_runtime,
                    match_state.match_presentation.sidebar_layout_spec(),
                    crate::app::shell_rules::active_rules(
                        rules_source,
                        shell_rules,
                        match_state.sim_runtime.rules(),
                    ),
                    settings,
                );
                crate::app::input::planning_mode::note_left_press(
                    &mut match_state.input,
                    pressed_hover_node,
                );
                let press_on_hover_node = pressed_hover_node.is_some();
                // gamemd takes the mouse capture on the press edge whether or
                // not the band drag arms: the modal gates live inside the
                // drag-arm helper 0x004AC310, not around the capture. The
                // capture is what freezes edge auto-scroll for the gesture.
                //
                // It refuses to arm at all when the shared capture byte is
                // already held, so a left press landing mid right-drag records
                // only the physical button. See `TacticalMouseState`.
                if !match_state.input.tactical_mouse_mut().begin_left_press() {
                    return;
                }
                // LeftDown 0x004AC310 has no planning test, so a drag off the
                // hover node in Planning Mode makes a band box.
                if press_on_hover_node
                    || match_state.input.targeting_mode().is_some()
                    || match_state
                        .match_presentation
                        .sidebar_mut().gadgets_mut()
                        .repair_mode_on
                    || match_state
                        .match_presentation
                        .sidebar_mut().gadgets_mut()
                        .sell_mode_on
                    // LeftDown 0x004AC310 also refuses the band in power mode
                    // (+0x11B2, 0x004AC31A).
                    || match_state
                        .match_presentation
                        .sidebar_mut().gadgets_mut()
                        .power_mode_on
                    // The held-drag 4AC380 never starts a band in beacon
                    // mode (4AC3A3). RESIDUAL (kept by the maintainer): past
                    // 4 px it raises the band flag (0x004AC496..0x004AC4B7), so
                    // the release takes the band path over the last band's
                    // rectangle and places no beacon when that stale rectangle
                    // catches an object.
                    || crate::app::input::beacon::mode_active(
                        match_state.match_presentation.sidebar().gadgets(),
                    )
                    // VERA ferry: the armed click names the drop spot.
                    || match_state.input.ferry().armed()
                    // VERA guard zone: the armed click names the area to guard.
                    || match_state.input.guard_zone().armed()
                {
                    return; // suppress selection drag while a targeting / repair / sell / power / beacon mode is active
                }
                // VERA formation line: with its key held and a group
                // selected, the drag draws a line and no band box.
                if begin_formation_line(match_state, rules_source, shell_rules) {
                    return;
                }
                let (cx, cy) = match_state.input.cursor_position();
                match_state.input.selection_state_mut().begin_drag(cx, cy);
            } else {
                // Case 0x202 gates the whole release on the same shared capture
                // byte and does NOT test which button set it. With the byte
                // clear it exits having done nothing; with it set it runs
                // BandBox_LeftUp and drops the capture, whichever button was
                // holding it. See `TacticalMouseState::end_left_press`.
                // VERA formation line: the drag ends with the button,
                // whether or not the capture below is still held.
                let formation = match_state.input.formation_line_mut().finish();
                if !match_state.input.tactical_mouse_mut().end_left_press() {
                    return;
                }
                // Release capture even in the black border. A selection drag
                // can end there, but never turn it into a map command.
                if outside && !match_state.input.selection_state().is_band_box_active() {
                    match_state.input.selection_state_mut().cancel_drag();
                    return;
                }
                // A drawn line or block orders the group; a line too short
                // to be one is the ordinary click below.
                if let Some(path) = formation
                    && path.is_order()
                    && {
                        let (input, _, _, mut bus, match_audio, target_lines) = match_state
                            .context_order_ctx(
                                platform,
                                renderer,
                                diag,
                                frontend,
                                rules_source,
                                shell_rules,
                                settings,
                            );
                        crate::app::input::context_order::queue_formation_line(
                            input,
                            &mut bus,
                            match_audio,
                            target_lines,
                            strings,
                            sounds,
                            &path,
                        )
                    }
                {
                    // As BandBox_LeftUp ends the attack-move mode (`0x00731CF0`).
                    match_state.input.reset_order_latches();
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
                    frontend.chrome.screen(),
                    &mut match_state.input,
                    &match_state.sim_runtime,
                    match_state.match_presentation.sidebar_layout_spec(),
                    crate::app::shell_rules::active_rules(
                        rules_source,
                        shell_rules,
                        match_state.sim_runtime.rules(),
                    ),
                    settings,
                );
                // Otherwise the native right press has no game effect: it
                // records the pan anchor and takes the capture, and only does
                // that when no other button already holds it. Everything the
                // player sees happens on the release edge.
                if match_state.input.tactical_mouse().press_may_arm() {
                    let cursor = match_state.input.cursor_position();
                    match_state.input.tactical_mouse_mut().begin_right_drag(cursor);
                }
            } else {
                // 0x0069338A: PlanMgr's release 0x0063AB00 precedes the
                // capture test.
                crate::app::input::planning_mode::right_release(
                    &mut match_state.input,
                    &match_state.sim_runtime,
                    crate::app::shell_rules::active_rules(
                        rules_source,
                        shell_rules,
                        match_state.sim_runtime.rules(),
                    ),
                );
                if let Some(is_click) = match_state.input.tactical_mouse_mut().end_right_press() {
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
                    match_state.input.selection_state_mut().cancel_drag();
                    // VERA formation line: and a line being drawn.
                    match_state.input.formation_line_mut().cancel();
                }
            }
        }
        _ => {}
    }
}

/// VERA formation line (`input::formation_line`): start one at the cursor
/// when its key is held and at least two units that take a point are
/// selected (`input::context_order::formation_unit_count`). Fewer leave
/// the press to the band box, so the key alone never blocks selecting.
fn begin_formation_line(
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
) -> bool {
    if !match_state.input.formation_line().key_held() {
        return false;
    }
    let selected = crate::app::input::context_order::formation_unit_count(
        &match_state.input,
        &match_state.sim_runtime,
        crate::app::shell_rules::active_rules(
            rules_source,
            shell_rules,
            match_state.sim_runtime.rules(),
        ),
    );
    if selected < 2 {
        return false;
    }
    let world = crate::app::input::camera::screen_point_to_world(
        &match_state.input,
        match_state.input.cursor_x(),
        match_state.input.cursor_y(),
    );
    // Shift held as well: the drag is a block's front row.
    let block = match_state.input.hotkey_modifiers().shift_key();
    match_state
        .input
        .formation_line_mut()
        .begin(world, selected, block);
    true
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
    match_state.input.reset_order_latches();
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
                &match_state.input,
                &match_state.sim_runtime,
                match_state.input.cursor_x(),
                match_state.input.cursor_y(),
            ),
            LeftUp::Radar { target, .. } => target.cell,
        };
        let (input, match_audio, mut bus) = match_state.input_command_bus(
            platform,
            renderer,
            diag,
            frontend,
            rules_source,
            shell_rules,
            settings,
        );
        if let Some(product_id) =
            place_ready_building_at_cell(input, &mut bus, match_audio, sounds, &type_id, cell)
        {
            match_state
                .match_presentation
                .sidebar_mut().projection_mut()
                .model
                .clear_ready_building(product_id);
        }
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
        let effects = {
            let (mut ctx, gadgets, session, mode) = match_state.beacon_place_ctx(
                platform,
                renderer,
                diag,
                frontend,
                rules_source,
                shell_rules,
                settings,
            );
            crate::app::input::beacon::place_at_cell(
                &mut ctx,
                gadgets,
                session,
                mode,
                strings,
                sounds,
                target.cell,
            )
        };
        match_state.apply_beacon_minimap_effects(effects);
        return;
    }
    // The selection's dispatch, each object asking its own What_Action
    // (`Selection__DispatchMultiUnitOrder @ 0x004AE750`, at `0x004ABF94`), a
    // superweapon action included; for one SPECIAL_PLACE follows
    // (`0x004AC20C`). The radar never hands over a Select action, so a click
    // the dispatch leaves to selection selects nothing.
    {
        let (input, painted_anchors, sandbox_full_visibility, mut bus, match_audio, target_lines) =
            match_state.context_order_ctx(
                platform,
                renderer,
                diag,
                frontend,
                rules_source,
                shell_rules,
                settings,
            );
        try_queue_context_order(
            config,
            input,
            painted_anchors,
            sandbox_full_visibility,
            &mut bus,
            match_audio,
            target_lines,
            strings,
            sounds,
            ContextOrderTarget::Radar(target),
            true,
        );
    }
    if let Some(action) = super_weapon
        && let Some(armed) = match_state
            .input
            .armed_super_weapon_type()
            .map(str::to_owned)
    {
        crate::app::input::commands::launch_super_weapon_at_cell(
            &mut match_state.input,
            &mut match_state.sim_runtime,
            &match_state.match_diagnostics,
            match_state.live_network.as_ref(),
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
        crate::app::shell_rules::active_rules(
            rules_source,
            shell_rules,
            match_state.sim_runtime.rules(),
        ),
        match_state.input.selection_order(),
        match_state.input.selection_order_pending(),
    )
    .is_empty();
    match match_state.input.tactical_pointer_mode(
        match_state.match_presentation.sidebar().gadgets(),
        selection_empty,
    ) {
        crate::app::input::state::TacticalPointerMode::SuperWeapon(section) => {
            let section = section.to_owned();
            let over_minimap_or_sidebar = match_state.cursor_over_minimap_or_sidebar(
                platform,
                renderer,
                frontend,
                rules_source,
                shell_rules,
                settings,
            );
            crate::app::input::commands::launch_super_weapon_at_cursor(
                config,
                &mut match_state.input,
                match_state.match_presentation.effects().unit_motion().painted_anchors(),
                match_state.control.sandbox_full_visibility(),
                &mut match_state.sim_runtime,
                &match_state.match_diagnostics,
                match_state.live_network.as_ref(),
                rules_source,
                shell_rules,
                over_minimap_or_sidebar,
                &section,
            );
            return;
        }
        crate::app::input::state::TacticalPointerMode::RepairSell => {
            let (input, painted_anchors, sandbox_full_visibility, gadgets, mut bus) = match_state
                .pick_command_bus(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    rules_source,
                    shell_rules,
                    settings,
                );
            crate::app::input::commands::try_repair_sell_mode_click(
                config,
                input,
                painted_anchors,
                sandbox_full_visibility,
                gadgets,
                &mut bus,
                sounds,
            );
            return;
        }
        crate::app::input::state::TacticalPointerMode::Power => {
            let (input, painted_anchors, sandbox_full_visibility, _gadgets, mut bus) = match_state
                .pick_command_bus(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    rules_source,
                    shell_rules,
                    settings,
                );
            crate::app::input::power_mode::click(
                config,
                input,
                painted_anchors,
                sandbox_full_visibility,
                &mut bus,
                sounds,
            );
            return;
        }
        crate::app::input::state::TacticalPointerMode::Ordinary => {}
    }
    // VERA ferry: the armed click sets the selected transports' route, a
    // left-button tool in both control schemes like the ones around it.
    if crate::app::input::ferry::drop_click(&mut match_state.input, &match_state.sim_runtime) {
        return;
    }
    // VERA guard zone: the armed click assigns the selected units to guard
    // the clicked area (ground area defense or air patrol & rearm).
    if crate::app::input::guard_zone::zone_click(
        &mut match_state.input,
        &mut match_state.sim_runtime,
        &mut match_state.match_audio,
        &match_state.match_diagnostics,
        match_state.live_network.as_ref(),
    ) {
        return;
    }
    // Planning-node editing stays a left-button tool in both control schemes,
    // like explicit placement and targeting above; ordinary planned missions
    // use the configured order button through the context owner below.
    let planning_connected = {
        let (input, mut bus, _, sidebar_layout_spec) = match_state.planning_ctx(
            platform,
            renderer,
            diag,
            frontend,
            rules_source,
            shell_rules,
            settings,
        );
        crate::app::input::planning_mode::connect_at_cursor(
            platform,
            renderer,
            frontend.chrome.screen(),
            input,
            &mut bus,
            sidebar_layout_spec,
            strings,
            settings,
        )
    };
    if planning_connected {
        return;
    }
    // Past PlanMgr's release (0x00693225), DetermineAction answers 0x3C in
    // beacon mode with nothing selected (0x006929AF); the release places
    // the beacon (0x004AC033).
    if selection_empty
        && crate::app::input::beacon::mode_active(
            match_state.match_presentation.sidebar().gadgets(),
        )
    {
        let cell = crate::app::input::camera::screen_point_to_world_cell(
            &match_state.input,
            &match_state.sim_runtime,
            match_state.input.cursor_x(),
            match_state.input.cursor_y(),
        );
        let effects = {
            let (mut ctx, gadgets, session, mode) = match_state.beacon_place_ctx(
                platform,
                renderer,
                diag,
                frontend,
                rules_source,
                shell_rules,
                settings,
            );
            crate::app::input::beacon::place_at_cell(
                &mut ctx,
                gadgets,
                session,
                mode,
                strings,
                sounds,
                cell,
            )
        };
        match_state.apply_beacon_minimap_effects(effects);
        return;
    }
    // Only an active band box owns a clamped tactical endpoint.
    // A pending press is still an ordinary click at the actual
    // release point, including after sticky capture routing.
    let release_point = if match_state.input.selection_state().is_band_box_active() {
        clamp_tactical_drag_endpoint(
            match_state.input.cursor_x(),
            match_state.input.cursor_y(),
            crate::app::input::camera::tactical_viewport_px(
                platform,
                renderer,
                frontend.chrome.screen(),
                match_state.match_presentation.sidebar_layout_spec(),
                settings,
            ),
        )
    } else {
        (match_state.input.cursor_x(), match_state.input.cursor_y())
    };
    let mut action: SelectAction = match_state
        .input
        .selection_state_mut()
        .end_drag(release_point.0, release_point.1);
    let band_release = matches!(action, SelectAction::BoxSelect(..));
    if band_release {
        // BandBox_LeftUp4ABCF0 -> StartTimer70D150 precedes the
        // empty-catch bail and click fallthrough. The old
        // selection therefore flashes even when the box is empty.
        // Evidence: tools/procedural_drawing_oracle/action_lines.
        apply_selection_action_line_policy(
            &match_state.sim_runtime,
            match_state.match_presentation.effects_mut().target_lines_mut(),
            ORDINARY_SELECTION_ACTION_LINE_POLICY,
        );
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
                frontend.chrome.screen(),
                match_state.presentation_view(),
                settings,
            );
        if band_caught_drawn_object(
            config,
            &match_state.input,
            &match_state.sim_runtime,
            Some(match_state.match_presentation.effects().unit_motion().painted_anchors()),
            match_state.control.sandbox_full_visibility(),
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
    if matches!(action, SelectAction::Click(..))
        && crate::app::input::camera::cursor_outside_map(
            &match_state.input,
            &match_state.sim_runtime,
        )
    {
        return;
    }
    // A click over a beacon with nothing selected answers 0x3D
    // (0x006927C5); the release selects the beacon (0x004ABE88).
    if let SelectAction::Click(sx, sy) = action
        && selection_empty
    {
        let world_point =
            crate::app::input::camera::screen_point_to_world(&match_state.input, sx, sy);
        let cell = crate::app::input::camera::screen_point_to_world_cell(
            &match_state.input,
            &match_state.sim_runtime,
            sx,
            sy,
        );
        if crate::app::input::beacon::beacon_at_cell(
            match_state.match_presentation.beacons(),
            config,
            &match_state.sim_runtime,
            Some(match_state.match_presentation.effects().unit_motion().painted_anchors()),
            match_state.control.sandbox_full_visibility(),
            crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                match_state.sim_runtime.rules(),
            ),
            world_point,
            cell,
        ) {
            let mut ctx = match_state.selection_ctx(
                platform,
                renderer,
                diag,
                frontend,
                rules_source,
                shell_rules,
                settings,
            );
            crate::app::input::beacon::select_at_cell(&mut ctx, sounds, cell);
            return;
        }
    }
    // TypeSelect modifies only actions that already resolved as
    // selection/toggle. Ground move, attack, and every other
    // context action keep their ordinary priority while T is held.
    let type_select_held = match_state.input.type_select().held();
    // A resolved context dispatch consumes the click even when its receiver
    // admits no command. A release that answered Select or 0 takes the pick
    // without Shift's toggle.
    let pick_toggles = match route_click_action_before_type_select(
        action,
        left_click_can_issue_orders(&match_state.input, settings),
        |sx, sy| {
            let (input, painted_anchors, sandbox_full_visibility, mut bus, match_audio, target_lines) =
                match_state.context_order_ctx(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    rules_source,
                    shell_rules,
                    settings,
                );
            Some(try_queue_context_order(
                config,
                input,
                painted_anchors,
                sandbox_full_visibility,
                &mut bus,
                match_audio,
                target_lines,
                strings,
                sounds,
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
            && !match_state.input.attack_move_chord();
        let window_point = renderer
            .tactical_zoom(frontend.chrome.screen())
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
            let mut ctx = match_state.selection_ctx(
                platform,
                renderer,
                diag,
                frontend,
                rules_source,
                shell_rules,
                settings,
            );
            apply_selection_mutation(
                &mut ctx,
                sounds,
                mutation,
                ORDINARY_SELECTION_VOICE_POLICY,
            );
            apply_selection_action_line_policy(
                &match_state.sim_runtime,
                match_state.match_presentation.effects_mut().target_lines_mut(),
                TYPE_SELECT_TAP_ACTION_LINE_POLICY,
            );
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
                frontend.chrome.screen(),
                match_state.presentation_view(),
                settings,
            );
        let current_selection = selected_stable_ids_in_order(
            match_state.sim_runtime.runtime().map(|rt| &rt.simulation),
            crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                match_state.sim_runtime.rules(),
            ),
            match_state.input.selection_order(),
            match_state.input.selection_order_pending(),
        );
        let map_order = map_entity_creation_order(sim.entities());
        let held_type_select = type_select_held;
        let scope_order = if match_state.input.type_select().across_map() {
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
                    crate::app::match_runtime::tactical_queries::tactical_entity_encounter_order(
                        sim,
                        crate::app::shell_rules::active_rules(
                            rules_source,
                            shell_rules,
                            match_state.sim_runtime.rules(),
                        ),
                    );
                let world_x: f32 = sx / match_state.input.zoom_level() + match_state.input.camera_x();
                let world_y: f32 = sy / match_state.input.zoom_level() + match_state.input.camera_y();
                let fog_ref = if match_state.control.sandbox_full_visibility() {
                    None
                } else {
                    Some(sim.fog())
                };
                if held_type_select {
                    let picked = pick_entity_at_point(
                        match_state.presented_world(
                            config,
                            crate::app::shell_rules::active_rules(
                                rules_source,
                                shell_rules,
                                match_state.sim_runtime.rules(),
                            ),
                            sim,
                        ),
                        &click_order,
                        fog_ref,
                        preferred_local_owner_name(&match_state.sim_runtime).as_deref(),
                        world_x,
                        world_y,
                        Some(sim.interner()),
                        sim.resolved_terrain(),
                    );
                    queued_selection = if let Some(clicked_id) = picked {
                        Some(compute_type_select_click_mutation(
                            sim,
                            scope_order,
                            &current_selection,
                            clicked_id,
                            pick_toggles,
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
                        ))
                    } else {
                        compute_click_selection_snapshot_for_source(
                            match_state.presented_world(
                                config,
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
                            preferred_local_owner_name(&match_state.sim_runtime).as_deref(),
                            world_x,
                            world_y,
                            pick_toggles,
                            crate::app::shell_rules::active_rules(
                                rules_source,
                                shell_rules,
                                match_state.sim_runtime.rules(),
                            ),
                            Some(sim.interner()),
                            sim.resolved_terrain(),
                        )
                    };
                    held_type_select_batch = true;
                } else {
                    queued_selection = compute_click_selection_snapshot_for_source(
                        match_state.presented_world(
                            config,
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
                        preferred_local_owner_name(&match_state.sim_runtime).as_deref(),
                        world_x,
                        world_y,
                        pick_toggles,
                        crate::app::shell_rules::active_rules(
                            rules_source,
                            shell_rules,
                            match_state.sim_runtime.rules(),
                        ),
                        Some(sim.interner()),
                        sim.resolved_terrain(),
                    );
                }
            }
            SelectAction::BoxSelect(min_x, min_y, max_x, max_y) => {
                let fog_ref = if match_state.control.sandbox_full_visibility() {
                    None
                } else {
                    Some((sim.fog(), sim.house_alliances().as_map()))
                };
                let z = match_state.input.zoom_level();
                let (min_x, min_y, max_x, max_y) = (
                    min_x / z + match_state.input.camera_x(),
                    min_y / z + match_state.input.camera_y(),
                    max_x / z + match_state.input.camera_x(),
                    max_y / z + match_state.input.camera_y(),
                );
                if held_type_select {
                    queued_selection = Some(compute_type_select_box_mutation(
                        match_state.presented_world(
                            config,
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
                        preferred_local_owner_name(&match_state.sim_runtime).as_deref(),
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
                        match_state
                            .match_presentation
                            .toggles()
                            .type_select_use_ifv_mode(),
                    ));
                    held_type_select_batch = true;
                } else {
                    let preflight_order = band_preflight_order
                        .as_deref()
                        .unwrap_or(screen_order.as_slice());
                    queued_selection = compute_box_selection_snapshot_for_source(
                        match_state.presented_world(
                            config,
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
                        preferred_local_owner_name(&match_state.sim_runtime).as_deref(),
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
                    );
                }
            }
            SelectAction::None => {}
        }
    }
    if let Some(mutation) = queued_selection {
        if held_type_select_batch {
            if mutation.select.is_empty() {
                let mut ctx = match_state.selection_ctx(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    rules_source,
                    shell_rules,
                    settings,
                );
                apply_selection_mutation(
                    &mut ctx,
                    sounds,
                    mutation,
                    ORDINARY_SELECTION_VOICE_POLICY,
                );
            } else {
                let prior = match_state.input.set_selection_voice_enabled(false);
                let mut ctx = match_state.selection_ctx(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    rules_source,
                    shell_rules,
                    settings,
                );
                apply_selection_mutation(
                    &mut ctx,
                    sounds,
                    mutation,
                    HELD_TYPE_SELECT_VOICE_POLICY,
                );
                match_state.input.set_selection_voice_enabled(prior);
            }
        } else {
            let mut ctx = match_state.selection_ctx(
                platform,
                renderer,
                diag,
                frontend,
                rules_source,
                shell_rules,
                settings,
            );
            apply_selection_mutation(
                &mut ctx,
                sounds,
                mutation,
                ORDINARY_SELECTION_VOICE_POLICY,
            );
        }
        // Click-select4ABE83 starts separately. A band release
        // already started before its empty-catch decision above.
        if !band_release {
            apply_selection_action_line_policy(
                &match_state.sim_runtime,
                match_state.match_presentation.effects_mut().target_lines_mut(),
                ORDINARY_SELECTION_ACTION_LINE_POLICY,
            );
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
        crate::app::match_runtime::tactical_queries::tactical_entity_encounter_order(sim, rules);
    let screen_order = crate::app::presentation::instances::tactical_screen_entity_encounter_order(
        platform,
        renderer,
        frontend.chrome.screen(),
        match_state.presentation_view(),
        settings,
    );
    let world_x = sx / match_state.input.zoom_level() + match_state.input.camera_x();
    let world_y = sy / match_state.input.zoom_level() + match_state.input.camera_y();
    let fog = (!match_state.control.sandbox_full_visibility())
        .then_some((sim.fog(), sim.house_alliances().as_map()));
    compute_double_click_type_select(
        match_state.presented_world(config, rules, sim),
        &click_order,
        &screen_order,
        fog,
        preferred_local_owner_name(&match_state.sim_runtime).as_deref(),
        world_x,
        world_y,
        rules,
        Some(sim.interner()),
        match_state
            .match_presentation
            .toggles()
            .type_select_use_ifv_mode(),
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
    _strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
) -> bool {
    if match_state
        .input
        .cancel_pointer_mode(match_state.match_presentation.sidebar_mut().gadgets_mut())
    {
        return true;
    }
    // RightUp4AAE47: beacon mode is the last rung before Unselect_All.
    if crate::app::input::beacon::mode_active(
        match_state.match_presentation.sidebar().gadgets(),
    ) {
        let (mut ctx, gadgets, _) = match_state.selection_and_gadgets_ctx(
            platform,
            renderer,
            diag,
            frontend,
            rules_source,
            shell_rules,
            settings,
        );
        crate::app::input::beacon::set_place_beacon_mode(
            &mut ctx,
            gadgets,
            sounds,
            crate::app::input::beacon::BeaconModeRequest::Off,
            None,
        );
        return true;
    }
    // VERA ferry / guard zone: an armed click is one more mode a right click ends.
    match_state.input.ferry_mut().disarm() || match_state.input.guard_zone_mut().disarm()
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
        if crate::app::input::camera::cursor_outside_map(
            &match_state.input,
            &match_state.sim_runtime,
        ) {
            return;
        }
        let cursor = (match_state.input.cursor_x(), match_state.input.cursor_y());
        {
            let (input, painted_anchors, sandbox_full_visibility, mut bus, match_audio, target_lines) =
                match_state.context_order_ctx(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    rules_source,
                    shell_rules,
                    settings,
                );
            try_queue_context_order(
                config,
                input,
                painted_anchors,
                sandbox_full_visibility,
                &mut bus,
                match_audio,
                target_lines,
                strings,
                sounds,
                ContextOrderTarget::ScreenPoint(cursor.0, cursor.1),
                true,
            );
        }
        match_state.input.reset_order_latches();
    } else {
        let mut ctx = match_state.selection_ctx(
            platform,
            renderer,
            diag,
            frontend,
            rules_source,
            shell_rules,
            settings,
        );
        unselect_all(&mut ctx, sounds);
    }
}

/// Route a minimap press after left-button targeting. Classic right-click
/// navigates immediately. In right-click order mode keep the press until
/// release so the ordinary cancellation path can consume it before a move.
fn minimap_press_centers_view(
    input: &mut crate::app::input::state::MatchInputState,
    button: MouseButton,
    right_click_orders: bool,
    over_image: bool,
) -> bool {
    if button == MouseButton::Right {
        if right_click_orders {
            crate::app::input::radar::begin_order_press(input, over_image, button);
            return false;
        }
        input.cancel_unit_target();
    }
    true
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
    if match_state.is_input_locked() {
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
    let radar_snapshot = {
        let active_rules = crate::app::shell_rules::active_rules(
            rules_source,
            shell_rules,
            match_state.sim_runtime.rules(),
        );
        match_state.radar_cursor_snapshot(platform, renderer, frontend, active_rules, settings)
    };
    match (button, btn_state.is_pressed()) {
        (MouseButton::Left, true)
            if right_click_orders && match_state.input.minimap_press_active() => {}
        #[cfg(any(
            target_os = "android",
            all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
        ))]
        (MouseButton::Left, true)
            if match_state.input.touch_mapper().minimap_drag(
                match_state.input.cursor_from_touch(),
                cfg!(target_os = "android"),
            ) =>
        {
            if crate::app::input::radar::begin_order_press(
                &mut match_state.input,
                radar_snapshot.over_minimap_image,
                MouseButton::Left,
            ) {
                match_state.input.note_minimap_drag();
                match_state.centre_view_from_minimap_cursor(
                    platform,
                    renderer,
                    frontend,
                    rules_source,
                    shell_rules,
                    settings,
                );
            }
        }
        (MouseButton::Left, true)
            if left_click_can_issue_orders(&match_state.input, settings)
                || match_state.input.targeting_mode().is_some()
                || crate::app::input::radar::minimap_beacon_armed(
                    &match_state.input,
                    &match_state.sim_runtime,
                    match_state.control.sandbox_full_visibility(),
                    match_state.match_presentation.sidebar().gadgets(),
                    crate::app::shell_rules::active_rules(
                        rules_source,
                        shell_rules,
                        match_state.sim_runtime.rules(),
                    ),
                    crate::app::shell_rules::active_overlays(
                        shell_rules,
                        match_state.sim_runtime.rules(),
                    ),
                    settings,
                    radar_snapshot,
                ) =>
        {
            if crate::app::input::radar::begin_context_press(
                &mut match_state.input,
                &match_state.sim_runtime,
                match_state.control.sandbox_full_visibility(),
                match_state.match_presentation.sidebar().gadgets(),
                crate::app::shell_rules::active_rules(
                    rules_source,
                    shell_rules,
                    match_state.sim_runtime.rules(),
                ),
                crate::app::shell_rules::active_overlays(
                    shell_rules,
                    match_state.sim_runtime.rules(),
                ),
                settings,
                radar_snapshot,
            ) {
                match_state.centre_view_from_minimap_cursor(
                    platform,
                    renderer,
                    frontend,
                    rules_source,
                    shell_rules,
                    settings,
                );
            }
        }
        (MouseButton::Left | MouseButton::Right, true) => {
            if minimap_press_centers_view(
                &mut match_state.input,
                button,
                right_click_orders,
                radar_snapshot.over_minimap_image,
            ) {
                match_state.centre_view_from_minimap_cursor(
                    platform,
                    renderer,
                    frontend,
                    rules_source,
                    shell_rules,
                    settings,
                );
            }
        }
        (MouseButton::Left, false) => {
            if let Some(click) = crate::app::input::radar::finish_order_press(
                &mut match_state.input,
                &match_state.sim_runtime,
                match_state.control.sandbox_full_visibility(),
                match_state.match_presentation.sidebar().gadgets(),
                crate::app::shell_rules::active_rules(
                    rules_source,
                    shell_rules,
                    match_state.sim_runtime.rules(),
                ),
                crate::app::shell_rules::active_overlays(
                    shell_rules,
                    match_state.sim_runtime.rules(),
                ),
                settings,
                radar_snapshot,
                MouseButton::Left,
            ) {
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
                    click,
                );
            }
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
            } else if let Some(click) = crate::app::input::radar::finish_order_press(
                &mut match_state.input,
                &match_state.sim_runtime,
                match_state.control.sandbox_full_visibility(),
                match_state.match_presentation.sidebar().gadgets(),
                crate::app::shell_rules::active_rules(
                    rules_source,
                    shell_rules,
                    match_state.sim_runtime.rules(),
                ),
                crate::app::shell_rules::active_overlays(
                    shell_rules,
                    match_state.sim_runtime.rules(),
                ),
                settings,
                radar_snapshot,
                MouseButton::Right,
            ) {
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
                    click,
                );
            }
        }
        _ => {}
    }
}

pub(crate) fn apply_sidebar_action(
    platform: &mut PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    diag: &DiagnosticsState,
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
    action: SidebarAction,
) {
    apply_sidebar_action_inner(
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
        action,
    );
    crate::app::input::commands::reconcile_paid_super_weapon_cursor(
        &match_state.input,
        &mut match_state.sim_runtime,
        &match_state.match_diagnostics,
        match_state.live_network.as_ref(),
    );
}

fn apply_sidebar_action_inner(
    platform: &mut PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    diag: &DiagnosticsState,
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
    action: SidebarAction,
) {
    if match_state.is_input_locked() {
        return;
    }
    match action {
        SidebarAction::None => {}
        // `RadarClass::AI @ 0x00653850`: input 0x80F3 (OPTBTN) writes
        // in-scenario state 1, the options menu; 0x80F2 (DIPLOBTN) goes
        // through the diplomacy owner's state 8/9 choice.
        SidebarAction::OpenPauseMenu => open_pause_menu(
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
        SidebarAction::OpenDiplomacy => crate::app::menus_driver::open_diplomacy(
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
            crate::app::input::diplomacy::DiplomacyRequest::SidebarButton,
        ),
        SidebarAction::SelectTab(tab) => {
            // Retained strips own their rows; changing tabs only selects a strip.
            match_state.match_presentation.sidebar_mut().set_active_tab(tab);
        }
        SidebarAction::CameoPress {
            type_id,
            category,
            right,
            shift,
            endless,
            at_build_limit,
        } => {
            let press = if right {
                sidebar_eva::CameoPress::Right { shift }
            } else {
                sidebar_eva::CameoPress::Left
            };
            let mut sounds = UiSounds::default();
            let frontend_view = frontend.presentation_view(match_state.session_mode());
            sidebar_cameo_press(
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
                &type_id,
                category,
                press,
                at_build_limit,
                shift,
                endless,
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
        SidebarAction::SuperWeaponPress { section, right } => {
            let mut sounds = UiSounds::default();
            let frontend_view = frontend.presentation_view(match_state.session_mode());
            press_super_weapon(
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
                &section,
                right,
                true,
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
        SidebarAction::ToggleRepairMode | SidebarAction::ToggleSellMode => {
            use crate::ui::sidebar::gadget_flash::SelectionMode;
            match_state.input.cancel_unit_target();
            let mode = if matches!(action, SidebarAction::ToggleRepairMode) {
                SelectionMode::Repair
            } else {
                SelectionMode::Sell
            };
            let has_building = match_state.sim_runtime.runtime().is_some_and(|runtime| {
                crate::app::match_runtime::tactical_queries::local_has_manageable_building(
                    &runtime.simulation,
                )
            });
            let placement_armed = match_state.input.armed_building_type().is_some();
            if match_state
                .match_presentation
                .sidebar_mut().gadgets_mut()
                .toggle_selection_mode(mode, placement_armed, i32::from(has_building))
            {
                // NPatch (NPExt item 89, #2940): either selection-mode toggle
                // also drops the bare Super pointer.
                if crate::app::shell_rules::active_rules(
                    rules_source,
                    shell_rules,
                    match_state.sim_runtime.rules(),
                )
                .is_some_and(|rules| rules.npatch_fixes())
                    && match_state.input.armed_super_weapon_type().is_some()
                {
                    match_state.input.clear_targeting_mode();
                }
                let mut sounds = UiSounds::default();
                let mut ctx = match_state.selection_ctx(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    rules_source,
                    shell_rules,
                    settings,
                );
                queue_selection_snapshot_command(&mut ctx, &mut sounds, Vec::new(), false);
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
        SidebarAction::Deploy => {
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
            queue_deploy_undeploy_for_selected(input, &mut bus, match_audio, strings, &mut sounds);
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
}

/// Route a mouse press/release edge to the chrome and apply any resulting
/// `Layer::Entry` effect before finalizing pressed visuals and hover tooltips.
pub(crate) fn chrome_mouse_button(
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
    button: MouseButton,
    pressed: bool,
) -> ChromeRoute {
    let rules_source =
        crate::app::shell_rules::RulesSource::of(frontend.chrome.shell_route(), frontend.chrome.screen());
    let frontend_view = frontend.presentation_view(match_state.session_mode());
    let step = chrome_input::route_mouse_button(
        platform,
        renderer,
        frontend_view,
        &mut match_state.presentation_mut(),
        rules_source,
        shell_rules,
        process_assets,
        strings,
        audio,
        settings,
        button,
        pressed,
    );
    match step.effect {
        ChromeEffect::None => {}
        ChromeEffect::ScrollArrow {
            down,
            request_redraw,
        } => {
            chrome_input::scroll_sidebar(
                platform,
                renderer,
                diag,
                frontend_view,
                &mut match_state.presentation_mut(),
                shell_rules,
                process_assets,
                strings,
                audio,
                settings,
                SidebarScroll::Arrow(down),
            );
            if request_redraw {
                platform.window.request_redraw();
            }
        }
        ChromeEffect::SidebarAction { action, post_sound } => {
            apply_sidebar_action(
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
                action,
            );
            if let Some(sound) = post_sound {
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    frontend.chrome.shell_route(),
                    frontend.chrome.screen(),
                );
                play_ui_sounds(
                    crate::app::shell_rules::active_rules(
                        rules_source,
                        shell_rules,
                        match_state.sim_runtime.rules(),
                    ),
                    process_assets.audio_catalog(),
                    &mut audio.sfx_player,
                    sound.into(),
                );
            }
        }
        ChromeEffect::CommandBar { command, right } => {
            hotkeys::dispatch_command_bar(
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
                right,
            );
        }
        ChromeEffect::ButtonCommand { command, right } => {
            run_button_command(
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
                command,
                right,
            );
        }
    }
    if let Some(hovered_before) = step.hovered_before {
        chrome_input::finish_mouse_button(&mut match_state.match_presentation, hovered_before);
    }
    step.route
}

/// Give `command` as its key or its command-bar button would: an added
/// button's, a `[VeraUI]` map button's, or a built-in button's the layout
/// gives another command.
pub(crate) fn run_button_command(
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
    command: ButtonCommand,
    right: bool,
) {
    match command {
        ButtonCommand::Bar(id) => {
            let rules_source =
                crate::app::shell_rules::RulesSource::of(frontend.chrome.shell_route(), frontend.chrome.screen());
            hotkeys::dispatch_command_bar(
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
                id,
                right,
            );
        }
        ButtonCommand::Hotkey(command) => hotkeys::handle_hotkey_pressed(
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
            crate::app::input::hotkeys::HotkeyResolution::Command(command),
            // The key matters only to the developer chords of an unbound key.
            winit::keyboard::KeyCode::F24,
        ),
    }
}

/// Apply one deferred action emitted by `app::mobile_hud::step_next_command`.
#[cfg(any(
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
pub(crate) fn apply_mobile_hud_dispatch(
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
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &mut Strings,
    audio: &mut AppAudioRuntime,
    persistence: &PersistenceState,
    settings: &mut RetailOptionsProfile,
    dispatch: crate::app::mobile_hud::HudDispatch,
) -> Option<String> {
    let rules_source =
        crate::app::shell_rules::RulesSource::of(frontend.chrome.shell_route(), frontend.chrome.screen());
    match dispatch {
        crate::app::mobile_hud::HudDispatch::Sidebar(action) => {
            apply_sidebar_action(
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
                action,
            );
            None
        }
        crate::app::mobile_hud::HudDispatch::CommandBar(bar) => {
            hotkeys::dispatch_command_bar(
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
                bar,
                false,
            );
            None
        }
        crate::app::mobile_hud::HudDispatch::Hotkey(command) => {
            if !match_state.is_input_locked() {
                hotkeys::dispatch_retail_hotkey(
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
                );
            }
            None
        }
        crate::app::mobile_hud::HudDispatch::CombatSelect { kind } => {
            if !match_state.is_input_locked() {
                hotkeys::dispatch_retail_hotkey(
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
                    crate::app::input::hotkeys::HotkeyCommand::CombatantSelect,
                );
            }
            kind
        }
    }
}

// Native 653952 -> GameState1 -> 48C9BA/4F10E0 opens the pause menu.
// The button and ordinary Options hotkey share this modal entry.
pub(crate) fn open_pause_menu(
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

pub(crate) fn handle_options_hotkey(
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
    debug_assert!(!match_state.menus.is_open());
    if match_state.control.debug_pause() {
        match_state.control.set_debug_pause(false);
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

#[cfg(all(test, tests_app))]
mod unit_panel_tests {
    use super::{MouseButton, minimap_press_centers_view};
    use crate::app::input::state::{MatchInputState, UnitTarget};
    use crate::ui::sidebar::gadget_flash::SidebarGadgetState;

    #[test]
    fn minimap_right_click_cancels_panel_target_on_the_navigation_or_order_edge() {
        let mut input = MatchInputState::new(Default::default());
        let mut sidebar = SidebarGadgetState::default();
        let right = MouseButton::Right;
        input.replace_selection_order(vec![1, 3], false);
        for target in [UnitTarget::ForceFire, UnitTarget::Advance] {
            input.arm_unit_target(target);
            assert!(minimap_press_centers_view(&mut input, right, false, true));
            assert!(!input.minimap_press_active());
            assert!(!input.cancel_unit_target());
            assert_eq!(input.selection_order(), &[1, 3]);

            input.arm_unit_target(target);
            assert!(!minimap_press_centers_view(&mut input, right, true, true));
            assert_eq!(input.minimap_press_button(), Some(right));
            assert!(input.cancel_pointer_mode(&mut sidebar));
            input.cancel_minimap_press();
            assert!(!input.finish_minimap_press(right));
            assert!(!input.cancel_unit_target());
            assert_eq!(input.selection_order(), &[1, 3]);
        }
    }
}
