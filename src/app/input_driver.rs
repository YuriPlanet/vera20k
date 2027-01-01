//! Entry-layer in-game input and chat driver (`Layer::Entry`).
//!
//! Coordinates cross-layer routing for in-game mouse buttons, keyboard edges,
//! IME/touch chat actions, skirmish cheat commands/spawn placement, and chat
//! side-effect application (`UiSounds`, minimap beacon radar events, shared
//! `/pause`/`/resume`, and WOL chat translation). Pure message/chat state
//! machines live in `app::input::messages` and `app::input::chat`
//! (`Layer::Messages`); pure tactical input lives in `app::input::*`
//! (`Layer::Input`).

use winit::event::{ElementState, MouseButton};
use winit::keyboard::{Key, NamedKey};

use crate::app::AppState;
use crate::app::PlatformState;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::state::FrontendState;
use crate::app::in_game_dispatch::{chrome_mouse_button, minimap_mouse, tactical_mouse};
use crate::app::input::chat::{self, AiLevel, ChatEffects, SkirmishCommand, parse_skirmish_command};
use crate::app::input::dispatch::{clamp_tactical_drag_endpoint, is_shift_held};
use crate::app::input::hotkeys;
use crate::app::input::precedence::{ModalPage, modal_page};
use crate::app::match_runtime::session::SessionMode;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::sidebar_actions::{
    handle_left_sw_bar_pointer, per_factory_bar_action,
};
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::strings::Strings;
use crate::app::types::InGameKeyEdge;
use crate::app::ui_sound::{UiSounds, play_ui_sounds};
use crate::sim::skirmish_cheats::SkirmishCheat;

fn apply_radar_events(match_state: &mut MatchState, radar_events: &[(u16, u16)]) {
    if radar_events.is_empty() {
        return;
    }
    let Some(runtime) = match_state.sim_runtime.runtime() else {
        return;
    };
    let tick = runtime.simulation.session().tick();
    let rules = &runtime.resources.rules;
    let Some(minimap) = match_state.match_presentation.radar_mut().minimap_mut() else {
        return;
    };
    for &(rx, ry) in radar_events {
        minimap.admit_radar_event(
            crate::sim::radar::RadarEventRequest::new(
                crate::sim::radar::RadarEventType::BeaconPlaced,
                rx,
                ry,
            ),
            tick,
            Some(rules),
        );
    }
}

fn apply_chat_effects(state: &mut AppState, effects: ChatEffects) {
    apply_radar_events(&mut state.match_state, &effects.radar_events);
    play_ui_sounds(
        crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            ),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        ),
        state.process_assets.audio_catalog(),
        &mut state.audio.sfx_player,
        effects.sounds,
    );
    for name in effects.add_friends {
        crate::app::shell_wol::buddies::add_in_match(
            state.frontend.wol.as_mut(),
            &mut state.frontend.wol_buddies,
            name,
        );
    }
    if effects.cancel_skirmish_spawn {
        let rules_source = crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        );
        cancel_skirmish_spawn(
            &state.platform,
            &state.renderer,
            &state.diag,
            &state.frontend,
            &mut state.match_state,
            rules_source,
            &state.shell_rules,
            &state.settings,
        );
    }
    for want in effects.pause_commands {
        let mut sounds = UiSounds::default();
        let rules_source = crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        );
        let match_ending = state.match_state.scenario_exit.is_some()
            || state.match_state.scenario_outcome.is_some();
        let scroll_text = state
            .frontend
            .multiplayer_shell_runtime
            .scroll_text(state.match_state.session_mode());
        let ctx = crate::app::input::messages::MessageEnv::from_parts(
            &state.platform,
            &state.renderer,
            &state.diag,
            state.frontend.chrome.screen(),
            scroll_text,
            state.match_state.match_presentation.sidebar_layout_spec(),
            &state.match_state.match_diagnostics,
            &state.match_state.sim_runtime,
            state.match_state.match_presentation.house_color_map(),
            rules_source,
            &state.shell_rules,
            &state.settings,
        )
        .ctx(&state.match_state.sim_runtime, &mut state.match_state.messages);
        crate::app::input::pause_menu::chat_command(
            &state.platform.window,
            &state.match_state.sim_runtime,
            &mut state.match_state.live_network,
            match_ending,
            ctx,
            &mut sounds,
            want,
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
    for line in effects.skirmish_commands {
        let reply = skirmish_command(state, &line).unwrap_or_else(crate::i18n::tr);
        let rules_source = crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        );
        let mut ctx = state.match_state.message_ctx(
            &state.platform,
            &state.renderer,
            &state.diag,
            &state.frontend,
            rules_source,
            &state.shell_rules,
            &state.settings,
        );
        crate::app::input::messages::post_selection_navigation_text(&mut ctx, &reply);
    }
    if !effects.watcher_chats.is_empty()
        && let Some(visit) = state.frontend.wol.as_mut()
    {
        let mut rate_limited = false;
        for line in effects.watcher_chats {
            if visit.send_watch_chat(&line)
                == crate::app::shell_wol::live_service::WatchChatSend::RateLimited
            {
                rate_limited = true;
            }
        }
        if rate_limited {
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            );
            let mut ctx = state.match_state.message_ctx(
                &state.platform,
                &state.renderer,
                &state.diag,
                &state.frontend,
                rules_source,
                &state.shell_rules,
                &state.settings,
            );
            crate::app::input::messages::post_silent_grey_notice(
                &mut ctx,
                &crate::i18n::tr("VERA:LobbyPleaseWait"),
            );
        }
    }
}

/// Skirmish chat follows the active local match, including its ordinary input locks.
fn skirmish_input_available(match_state: &MatchState) -> bool {
    let mode = match_state.session_mode();
    mode == SessionMode::Skirmish
        && !match_state.match_diagnostics.is_replay_playback()
        && !match_state.control.frame_stopped()
        && !match_state.paused()
        && !match_state.sim_runtime.campaign_input_locked(mode)
        && !match_state.sim_runtime.house_outcome_wait_pending()
}

pub(crate) fn chat_key_edge(state: &mut AppState, edge: &InGameKeyEdge<'_>) -> bool {
    let rules_source = crate::app::shell_rules::RulesSource::of(
        state.frontend.chrome.shell_route(),
        state.frontend.chrome.screen(),
    );
    let session_mode = state.match_state.session_mode();
    let scroll_text = state
        .frontend
        .multiplayer_shell_runtime
        .scroll_text(session_mode);
    let modifiers = state.match_state.input.hotkey_modifiers();
    let skirmish_available = skirmish_input_available(&state.match_state);
    let spawn_cancel_available = chat::spawn_cancel_allowed(
        session_mode,
        state.match_state.match_diagnostics.is_replay_playback(),
        state.match_state.control.frame_stopped(),
        state.match_state.paused(),
        state.match_state.sim_runtime.campaign_input_locked(session_mode),
        state.match_state.sim_runtime.house_outcome_wait_pending(),
    );
    let skirmish_cheats_enabled = state.settings.skirmish_cheats();
    let skirmish_spawn_armed = state.match_state.input.skirmish_spawn().is_some();
    let mut effects = ChatEffects::default();
    let consumed = {
        let match_state = &mut state.match_state;
        let rules = crate::app::shell_rules::active_rules(
            rules_source,
            &state.shell_rules,
            match_state.sim_runtime.rules(),
        );
        let parts = match_state.match_presentation.selection_parts_mut();
        let mut ctx = crate::app::input::messages::MessageCtx::from_parts(
            &state.platform,
            &state.renderer,
            &state.diag,
            state.frontend.chrome.screen(),
            scroll_text,
            parts.sidebar_layout_spec,
            &match_state.match_diagnostics,
            &match_state.sim_runtime,
            parts.house_color_map,
            rules,
            &mut match_state.messages,
            &state.settings,
        );
        chat::key_edge(
            &mut ctx,
            &mut match_state.session,
            parts.beacons,
            &state.platform.ime,
            &state.strings,
            session_mode,
            modifiers,
            skirmish_available,
            spawn_cancel_available,
            skirmish_cheats_enabled,
            skirmish_spawn_armed,
            edge,
            &mut effects,
        )
    };
    apply_chat_effects(state, effects);
    consumed
}

pub(crate) fn watcher_chat_key_edge(
    platform: &crate::app::PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    diag: &crate::app::diagnostics::state::DiagnosticsState,
    frontend: &mut crate::app::frontend::state::FrontendState,
    match_state: &mut MatchState,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &crate::app::strings::Strings,
    settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    edge: &InGameKeyEdge<'_>,
) -> bool {
    let can_watch_chat = frontend
        .wol
        .as_ref()
        .and_then(crate::app::shell_wol::WolVisit::live_service)
        .is_some_and(|service| service.watching().is_some() || service.spawned_watch().is_some());
    if !can_watch_chat && !match_state.messages.editing() {
        return false;
    }
    let rules_source = crate::app::shell_rules::RulesSource::of(
        frontend.chrome.shell_route(),
        frontend.chrome.screen(),
    );
    let session_mode = match_state.session_mode();
    let scroll_text = frontend
        .multiplayer_shell_runtime
        .scroll_text(session_mode);
    let modifiers = match_state.input.hotkey_modifiers();
    let watcher_name = (!frontend.wol_account.nickname().is_empty())
        .then(|| frontend.wol_account.nickname().to_owned());
    let mut effects = ChatEffects::default();
    let consumed = {
        let rules = crate::app::shell_rules::active_rules(
            rules_source,
            shell_rules,
            match_state.sim_runtime.rules(),
        );
        let parts = match_state.match_presentation.selection_parts_mut();
        let mut ctx = crate::app::input::messages::MessageCtx::from_parts(
            platform,
            renderer,
            diag,
            frontend.chrome.screen(),
            scroll_text,
            parts.sidebar_layout_spec,
            &match_state.match_diagnostics,
            &match_state.sim_runtime,
            parts.house_color_map,
            rules,
            &mut match_state.messages,
            settings,
        );
        chat::watcher_key_edge(
            &mut ctx,
            strings,
            modifiers,
            watcher_name.as_deref(),
            edge,
            &mut effects,
        )
    };
    if !effects.watcher_chats.is_empty()
        && let Some(visit) = frontend.wol.as_mut()
    {
        let mut rate_limited = false;
        for line in effects.watcher_chats {
            if visit.send_watch_chat(&line)
                == crate::app::shell_wol::live_service::WatchChatSend::RateLimited
            {
                rate_limited = true;
            }
        }
        if rate_limited {
            let mut ctx = match_state.message_ctx(
                platform,
                renderer,
                diag,
                frontend,
                rules_source,
                shell_rules,
                settings,
            );
            crate::app::input::messages::post_silent_grey_notice(
                &mut ctx,
                &crate::i18n::tr("VERA:LobbyPleaseWait"),
            );
        }
    }
    if consumed {
        platform.window.request_redraw();
    }
    consumed
}

pub(crate) fn chat_commit_text(state: &mut AppState, text: &str) {
    let rules_source = crate::app::shell_rules::RulesSource::of(
        state.frontend.chrome.shell_route(),
        state.frontend.chrome.screen(),
    );
    let session_mode = state.match_state.session_mode();
    let scroll_text = state
        .frontend
        .multiplayer_shell_runtime
        .scroll_text(session_mode);
    let mut effects = ChatEffects::default();
    {
        let match_state = &mut state.match_state;
        let rules = crate::app::shell_rules::active_rules(
            rules_source,
            &state.shell_rules,
            match_state.sim_runtime.rules(),
        );
        let parts = match_state.match_presentation.selection_parts_mut();
        let mut ctx = crate::app::input::messages::MessageCtx::from_parts(
            &state.platform,
            &state.renderer,
            &state.diag,
            state.frontend.chrome.screen(),
            scroll_text,
            parts.sidebar_layout_spec,
            &match_state.match_diagnostics,
            &match_state.sim_runtime,
            parts.house_color_map,
            rules,
            &mut match_state.messages,
            &state.settings,
        );
        chat::commit_text(
            &mut ctx,
            &mut match_state.session,
            parts.beacons,
            &state.platform.ime,
            &state.strings,
            session_mode,
            text,
            &mut effects,
        );
    }
    apply_chat_effects(state, effects);
}

pub(crate) fn chat_composition_changed(
    ime: &crate::app::types::ImeState,
    match_state: &mut MatchState,
) {
    let session_mode = match_state.session_mode();
    let mut radar_events = Vec::new();
    chat::composition_changed(
        ime,
        &mut match_state.messages,
        match_state.match_presentation.beacons_mut(),
        &match_state.sim_runtime,
        &mut match_state.session,
        session_mode,
        &mut radar_events,
    );
    apply_radar_events(match_state, &radar_events);
}

fn collect_chat_right_button(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    settings: &RetailOptionsProfile,
) -> ChatEffects {
    let rules_source =
        crate::app::shell_rules::RulesSource::of(frontend.chrome.shell_route(), frontend.chrome.screen());
    let session_mode = match_state.session_mode();
    let scroll_text = frontend.multiplayer_shell_runtime.scroll_text(session_mode);
    let mut effects = ChatEffects::default();
    let rules = crate::app::shell_rules::active_rules(
        rules_source,
        shell_rules,
        match_state.sim_runtime.rules(),
    );
    let parts = match_state.match_presentation.selection_parts_mut();
    let mut ctx = crate::app::input::messages::MessageCtx::from_parts(
        platform,
        renderer,
        diag,
        frontend.chrome.screen(),
        scroll_text,
        parts.sidebar_layout_spec,
        &match_state.match_diagnostics,
        &match_state.sim_runtime,
        parts.house_color_map,
        rules,
        &mut match_state.messages,
        settings,
    );
    chat::right_button(
        &mut ctx,
        &mut match_state.session,
        parts.beacons,
        &platform.ime,
        strings,
        session_mode,
        &mut effects,
    );
    effects
}

#[cfg(any(
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
pub(crate) fn chat_open_touch_edit(state: &mut AppState) -> bool {
    let rules_source = crate::app::shell_rules::RulesSource::of(
        state.frontend.chrome.shell_route(),
        state.frontend.chrome.screen(),
    );
    let session_mode = state.match_state.session_mode();
    let scroll_text = state
        .frontend
        .multiplayer_shell_runtime
        .scroll_text(session_mode);
    let skirmish_available = skirmish_input_available(&state.match_state);
    let watching = state.match_state.is_watching();
    let watcher_name = (!state.frontend.wol_account.nickname().is_empty())
        .then(|| state.frontend.wol_account.nickname().to_owned());
    let mut effects = ChatEffects::default();
    let opened = {
        let match_state = &mut state.match_state;
        let rules = crate::app::shell_rules::active_rules(
            rules_source,
            &state.shell_rules,
            match_state.sim_runtime.rules(),
        );
        let mut ctx = crate::app::input::messages::MessageCtx::from_parts(
            &state.platform,
            &state.renderer,
            &state.diag,
            state.frontend.chrome.screen(),
            scroll_text,
            match_state.match_presentation.sidebar_layout_spec(),
            &match_state.match_diagnostics,
            &match_state.sim_runtime,
            match_state.match_presentation.house_color_map(),
            rules,
            &mut match_state.messages,
            &state.settings,
        );
        chat::open_touch_edit(
            &mut ctx,
            &match_state.session,
            &state.strings,
            watching,
            watcher_name.as_deref(),
            skirmish_available,
            &mut effects,
        )
    };
    apply_chat_effects(state, effects);
    opened
}

#[cfg(any(
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
pub(crate) fn chat_send_line(state: &mut AppState, text: &str) {
    let rules_source = crate::app::shell_rules::RulesSource::of(
        state.frontend.chrome.shell_route(),
        state.frontend.chrome.screen(),
    );
    let session_mode = state.match_state.session_mode();
    let scroll_text = state
        .frontend
        .multiplayer_shell_runtime
        .scroll_text(session_mode);
    let skirmish_available = skirmish_input_available(&state.match_state);
    let watching = state.match_state.is_watching();
    let watcher_name = (!state.frontend.wol_account.nickname().is_empty())
        .then(|| state.frontend.wol_account.nickname().to_owned());
    let mut effects = ChatEffects::default();
    {
        let match_state = &mut state.match_state;
        let rules = crate::app::shell_rules::active_rules(
            rules_source,
            &state.shell_rules,
            match_state.sim_runtime.rules(),
        );
        let parts = match_state.match_presentation.selection_parts_mut();
        let mut ctx = crate::app::input::messages::MessageCtx::from_parts(
            &state.platform,
            &state.renderer,
            &state.diag,
            state.frontend.chrome.screen(),
            scroll_text,
            parts.sidebar_layout_spec,
            &match_state.match_diagnostics,
            &match_state.sim_runtime,
            parts.house_color_map,
            rules,
            &mut match_state.messages,
            &state.settings,
        );
        chat::send_line(
            &mut ctx,
            &mut match_state.session,
            parts.beacons,
            &state.platform.ime,
            &state.strings,
            session_mode,
            watching,
            watcher_name.as_deref(),
            skirmish_available,
            text,
            &mut effects,
        );
    }
    apply_chat_effects(state, effects);
}

#[cfg(any(target_os = "android", target_os = "horizon"))]
pub(crate) fn chat_backspace(state: &mut AppState) {
    let rules_source = crate::app::shell_rules::RulesSource::of(
        state.frontend.chrome.shell_route(),
        state.frontend.chrome.screen(),
    );
    let session_mode = state.match_state.session_mode();
    let scroll_text = state
        .frontend
        .multiplayer_shell_runtime
        .scroll_text(session_mode);
    let mut effects = ChatEffects::default();
    {
        let match_state = &mut state.match_state;
        let rules = crate::app::shell_rules::active_rules(
            rules_source,
            &state.shell_rules,
            match_state.sim_runtime.rules(),
        );
        let parts = match_state.match_presentation.selection_parts_mut();
        let mut ctx = crate::app::input::messages::MessageCtx::from_parts(
            &state.platform,
            &state.renderer,
            &state.diag,
            state.frontend.chrome.screen(),
            scroll_text,
            parts.sidebar_layout_spec,
            &match_state.match_diagnostics,
            &match_state.sim_runtime,
            parts.house_color_map,
            rules,
            &mut match_state.messages,
            &state.settings,
        );
        chat::backspace(
            &mut ctx,
            &mut match_state.session,
            parts.beacons,
            &state.platform.ime,
            &state.strings,
            session_mode,
            &mut effects,
        );
    }
    apply_chat_effects(state, effects);
}

#[cfg(target_os = "android")]
pub(crate) fn chat_send_touch(state: &mut AppState) -> bool {
    let rules_source = crate::app::shell_rules::RulesSource::of(
        state.frontend.chrome.shell_route(),
        state.frontend.chrome.screen(),
    );
    let session_mode = state.match_state.session_mode();
    let scroll_text = state
        .frontend
        .multiplayer_shell_runtime
        .scroll_text(session_mode);
    let mut effects = ChatEffects::default();
    let sent = {
        let match_state = &mut state.match_state;
        let rules = crate::app::shell_rules::active_rules(
            rules_source,
            &state.shell_rules,
            match_state.sim_runtime.rules(),
        );
        let parts = match_state.match_presentation.selection_parts_mut();
        let mut ctx = crate::app::input::messages::MessageCtx::from_parts(
            &state.platform,
            &state.renderer,
            &state.diag,
            state.frontend.chrome.screen(),
            scroll_text,
            parts.sidebar_layout_spec,
            &match_state.match_diagnostics,
            &match_state.sim_runtime,
            parts.house_color_map,
            rules,
            &mut match_state.messages,
            &state.settings,
        );
        chat::send_touch(
            &mut ctx,
            &mut match_state.session,
            parts.beacons,
            &state.platform.ime,
            &state.strings,
            session_mode,
            &mut effects,
        )
    };
    apply_chat_effects(state, effects);
    sent
}

pub(crate) fn chat_receive_packet(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &mut FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
    name: &str,
    color: i32,
    text: &str,
    scope: crate::net::lan_messages::ingame::ChatScope,
) {
    let units = {
        let mut ctx = match_state.message_ctx(
            platform,
            renderer,
            diag,
            frontend,
            rules_source,
            shell_rules,
            settings,
        );
        chat::receive_packet(&mut ctx, sounds, name, color, text, scope)
    };
    if units.is_empty() {
        // Nothing to translate: the chat box has muted the player.
        return;
    }
    crate::app::shell_wol::translation::received(
        frontend.wol.as_mut(),
        settings,
        &units,
        false,
        crate::app::shell_wol::translation::TranslatedLine::Match {
            name: name.to_owned(),
            color,
            scope,
        },
    );
}

fn ready_skirmish_cheats(state: &mut AppState) -> Result<(), &'static str> {
    if !skirmish_input_available(&state.match_state) {
        return Err("VERA:CheatUnavailable");
    }
    if !state.settings.skirmish_cheats() {
        return Err("VERA:CheatDisabled");
    }
    crate::app::match_runtime::sim_tick_driver::finish_threaded_frame(state);
    skirmish_input_available(&state.match_state)
        .then_some(())
        .ok_or("VERA:CheatUnavailable")
}

fn skirmish_command(state: &mut AppState, line: &str) -> Result<String, &'static str> {
    ready_skirmish_cheats(state)?;
    match parse_skirmish_command(line)? {
        SkirmishCommand::Help => Ok(crate::i18n::tr("VERA:CheatHelp")),
        SkirmishCommand::TogglePanel => {
            if !state.match_state.cheat_panel().admitted() {
                return Err("VERA:CheatUnavailable");
            }
            if state.match_state.cheat_panel_mut().toggle_open() {
                Ok("Cheat Panel opened.".to_owned())
            } else {
                Ok("Cheat Panel closed.".to_owned())
            }
        }
        SkirmishCommand::Apply(command) => {
            apply_skirmish_cheat(&mut state.match_state, &state.process_assets, command)
        }
        SkirmishCommand::Ai { level, house } => {
            skirmish_ai_difficulty(&mut state.match_state, &state.settings, level, house)
        }
        SkirmishCommand::AiIncome(pct) => {
            skirmish_set_ai_income(&mut state.match_state, &state.settings, pct)
        }
        SkirmishCommand::ToggleOre => skirmish_toggle_ore(&mut state.match_state, &state.settings),
        SkirmishCommand::ToggleMoney => {
            skirmish_toggle_infinite_money(&mut state.match_state, &state.settings)
        }
        SkirmishCommand::ToggleBuild => {
            skirmish_toggle_instant_build(&mut state.match_state, &state.settings)
        }
        SkirmishCommand::BuildAnywhere(requested) => {
            skirmish_set_build_anywhere(&mut state.match_state, &state.settings, requested)
        }
        SkirmishCommand::ToggleReveal => {
            skirmish_toggle_reveal(&mut state.match_state, &state.settings)
        }
        SkirmishCommand::TogglePower => {
            skirmish_toggle_infinite_power(&mut state.match_state, &state.settings)
        }
        SkirmishCommand::ToggleRepair => {
            skirmish_toggle_auto_repair(&mut state.match_state, &state.settings)
        }
        SkirmishCommand::Elite => {
            skirmish_promote_selected(&mut state.match_state, &state.settings)
        }
        SkirmishCommand::Place(order) => {
            let rt = state
                .match_state
                .sim_runtime
                .home_runtime()
                .ok_or("VERA:CheatUnavailable")?;
            let object = crate::sim::skirmish_cheats::skirmish_placeable_type(
                &rt.resources.rules,
                order.type_id(),
                order.count(),
            )?;
            let prompt = crate::i18n::tr_fill(
                "VERA:CheatChooseSpawnCell",
                &[("count", &order.count()), ("unit", &object.id)],
            );
            // A button held while typing cannot confirm the new order.
            state.match_state.input.cancel_tactical_drag();
            crate::app::input::chrome_input::cancel(&mut state.match_state.match_presentation);
            if state
                .match_state
                .input
                .targeting_mode()
                .and_then(crate::app::types::TargetingMode::as_super_weapon)
                .is_some()
            {
                state.match_state.input.clear_targeting_mode();
                state
                    .match_state
                    .input
                    .armed_super_weapon_building_mut()
                    .clear();
            }
            if object.category == crate::rules::object_type::ObjectCategory::Building {
                if let Some(owner) = rt.simulation.session().current_house() {
                    state
                        .match_state
                        .input
                        .arm_cheat_building_placement(object.id.clone(), owner);
                }
            } else {
                state.match_state.input.clear_targeting_mode();
            }
            *state.match_state.input.skirmish_spawn_slot_mut() = Some(order);
            Ok(prompt)
        }
    }
}

fn skirmish_ai_houses(
    sim: &crate::sim::world::Simulation,
) -> Vec<(String, String, crate::sim::house_state::HouseDifficulty)> {
    let policy = sim.session().rule_policy();
    let mut computers = Vec::new();
    for house in sim.houses().in_order() {
        let id = house.name();
        let key = sim.interner().resolve(id).to_owned();
        if house.is_controlled_by_human(policy)
            || house.is_defeated()
            || house.multiplay_passive()
            || sim.session().is_observer_house(id)
            || matches!(
                key.as_str(),
                "Neutral" | "Civilian" | "Passive" | "Special"
            )
        {
            continue;
        }
        computers.push((
            key,
            sim.house_display_name(id).to_owned(),
            house.difficulty(),
        ));
    }
    computers
}

/// `/ai` lists the computer houses or moves one (or all) to another
/// difficulty. The change is a trainer write, so it needs the offline trainer
/// gate and closes replay recording instead of entering the command stream.
fn skirmish_ai_difficulty(
    match_state: &mut MatchState,
    settings: &RetailOptionsProfile,
    level: Option<AiLevel>,
    house: Option<String>,
) -> Result<String, &'static str> {
    use crate::app::match_runtime::{sim_host::SimWrite, sim_tick};
    use crate::sim::house_state::HouseDifficulty;

    // `skirmish_command` finished the threaded frame (`ready_skirmish_cheats`).
    if !offline_trainer_spawn_available(match_state, settings) {
        return Err("VERA:CheatUnavailable");
    }
    // Read-only snapshot first: a bad target must not close replay recording.
    let computers: Vec<(String, String, HouseDifficulty)> = {
        let Some(home) = match_state.sim_runtime.home_runtime() else {
            return Err("VERA:CheatUnavailable");
        };
        skirmish_ai_houses(&home.simulation)
    };
    let Some(level) = level else {
        if computers.is_empty() {
            return Ok("AI: no computer players".to_owned());
        }
        let listing = computers
            .iter()
            .map(|(_, display, difficulty)| {
                format!("{display}={}", difficulty_label(*difficulty))
            })
            .collect::<Vec<_>>()
            .join(", ");
        return Ok(format!("AI: {listing}"));
    };
    let difficulty = match level {
        AiLevel::Easy => HouseDifficulty::Easy,
        AiLevel::Normal => HouseDifficulty::Normal,
        AiLevel::Hard => HouseDifficulty::Hard,
    };
    let matching: Vec<(String, String, HouseDifficulty)> = computers
        .into_iter()
        .filter(|(_, display, _)| {
            house
                .as_deref()
                .is_none_or(|target| display.eq_ignore_ascii_case(target))
        })
        .collect();
    if matching.is_empty() {
        return Err("VERA:CheatUsage");
    }
    // A selection that changes nothing must not close the replay segment.
    let targets: Vec<(String, String)> = matching
        .into_iter()
        .filter(|(_, _, current)| *current != difficulty)
        .map(|(key, display, _)| (key, display))
        .collect();
    if targets.is_empty() {
        return Ok(format!(
            "AI difficulty: {} already",
            difficulty_label(difficulty)
        ));
    }
    let trainer_ready = match_state
        .sim_runtime
        .home_runtime()
        .is_some_and(|home| home.simulation.trainer_available());
    if !trainer_ready {
        return Err("VERA:CheatUnavailable");
    }
    let modified = match_state
        .sim_runtime
        .home_runtime()
        .is_some_and(|home| home.simulation.trainer_modified());
    if !modified {
        sim_tick::close_home_replay_segment_for_new_timeline(
            &match_state.sim_runtime,
            &mut match_state.match_diagnostics,
            match_state.control.frame_stopped(),
        );
    }
    let Some(rt) = match_state.sim_runtime.write_sim(SimWrite::Debug) else {
        return Err("VERA:CheatUnavailable");
    };
    for (target, display) in &targets {
        if let Err(error) =
            rt.simulation
                .trainer_set_ai_difficulty(target, difficulty, &rt.resources.rules)
        {
            log::warn!("AI difficulty change for {display} refused: {error}");
            return Err("VERA:CheatUnavailable");
        }
    }
    Ok(format!(
        "AI difficulty: {} for {}",
        difficulty_label(difficulty),
        targets
            .iter()
            .map(|(_, display)| display.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    ))
}

fn difficulty_label(difficulty: crate::sim::house_state::HouseDifficulty) -> &'static str {
    use crate::sim::house_state::HouseDifficulty;
    match difficulty {
        HouseDifficulty::Easy => "easy",
        HouseDifficulty::Normal => "normal",
        HouseDifficulty::Hard => "hard",
    }
}

/// Applies one trainer-flag edit from chat. The offline gate and the
/// authority check run before any replay cut, so a refused edit leaves the
/// recording intact.
fn skirmish_edit_trainer_flags(
    match_state: &mut MatchState,
    settings: &RetailOptionsProfile,
    mutate: impl FnOnce(&mut crate::sim::cheats::CheatFlags) -> String,
) -> Result<String, &'static str> {
    use crate::app::match_runtime::{sim_host::SimWrite, sim_tick};

    // `skirmish_command` finished the threaded frame (`ready_skirmish_cheats`).
    if !offline_trainer_spawn_available(match_state, settings) {
        return Err("VERA:CheatUnavailable");
    }
    let sim = &match_state
        .sim_runtime
        .home_runtime()
        .ok_or("VERA:CheatUnavailable")?
        .simulation;
    if !sim.trainer_available() {
        return Err("VERA:CheatUnavailable");
    }
    let current = sim.cheat_flags();
    let mut flags = current;
    let message = mutate(&mut flags);
    // Repeating a setting, such as /ai income 100 at default, keeps recording.
    if flags == current {
        return Ok(message);
    }
    if !sim.trainer_modified() {
        sim_tick::close_home_replay_segment_for_new_timeline(
            &match_state.sim_runtime,
            &mut match_state.match_diagnostics,
            match_state.control.frame_stopped(),
        );
    }
    let Some(rt) = match_state.sim_runtime.write_sim(SimWrite::Debug) else {
        return Err("VERA:CheatUnavailable");
    };
    rt.simulation
        .set_cheat_flags(flags)
        .map_err(|_| "VERA:CheatUnavailable")?;
    rt.simulation.apply_debug_tools(&rt.resources.rules);
    Ok(message)
}

fn on_off(value: bool) -> &'static str {
    if value { "on" } else { "off" }
}

/// `/ore` toggles infinite ore: a harvester cut still fills the hold, but the
/// cell keeps its density so the field never runs dry.
fn skirmish_toggle_ore(
    match_state: &mut MatchState,
    settings: &RetailOptionsProfile,
) -> Result<String, &'static str> {
    skirmish_edit_trainer_flags(match_state, settings, |flags| {
        flags.infinite_ore = !flags.infinite_ore;
        format!("Infinite ore: {}", on_off(flags.infinite_ore))
    })
}

/// `/build` toggles instant build for the local player.
fn skirmish_toggle_instant_build(
    match_state: &mut MatchState,
    settings: &RetailOptionsProfile,
) -> Result<String, &'static str> {
    skirmish_edit_trainer_flags(match_state, settings, |flags| {
        flags.instant_build = !flags.instant_build;
        format!("Instant build: {}", on_off(flags.instant_build))
    })
}

/// `/reveal` toggles persistent full-map visibility: the renderer, radar and
/// selection treat every cell as seen and every unit as visible while the
/// trainer admits the match. `/spysat` stays the one-shot reveal.
fn skirmish_toggle_reveal(
    match_state: &mut MatchState,
    settings: &RetailOptionsProfile,
) -> Result<String, &'static str> {
    skirmish_edit_trainer_flags(match_state, settings, |flags| {
        flags.reveal_map = !flags.reveal_map;
        format!("Full map: {}", on_off(flags.reveal_map))
    })
}

/// `/build anywhere open|close` sets the trainer's build-anywhere switch; the
/// bare form toggles it. Placement still keeps occupancy and map bounds.
fn skirmish_set_build_anywhere(
    match_state: &mut MatchState,
    settings: &RetailOptionsProfile,
    requested: Option<bool>,
) -> Result<String, &'static str> {
    skirmish_edit_trainer_flags(match_state, settings, |flags| {
        flags.build_anywhere = requested.unwrap_or(!flags.build_anywhere);
        format!("Build anywhere: {}", on_off(flags.build_anywhere))
    })
}

/// `/power` keeps the local house's assessed power above its drain, the same
/// switch the panel's Infinite Power card flips.
fn skirmish_toggle_infinite_power(
    match_state: &mut MatchState,
    settings: &RetailOptionsProfile,
) -> Result<String, &'static str> {
    skirmish_edit_trainer_flags(match_state, settings, |flags| {
        flags.infinite_power = !flags.infinite_power;
        format!("Infinite power: {}", on_off(flags.infinite_power))
    })
}

/// `/repair` keeps the local house's damaged structures healing every tick.
fn skirmish_toggle_auto_repair(
    match_state: &mut MatchState,
    settings: &RetailOptionsProfile,
) -> Result<String, &'static str> {
    skirmish_edit_trainer_flags(match_state, settings, |flags| {
        flags.auto_repair = !flags.auto_repair;
        format!("Auto repair: {}", on_off(flags.auto_repair))
    })
}

/// `/money` without an amount toggles the infinite-money top-up; a target of
/// the maximum keeps the balance from ever running short.
fn skirmish_toggle_infinite_money(
    match_state: &mut MatchState,
    settings: &RetailOptionsProfile,
) -> Result<String, &'static str> {
    skirmish_edit_trainer_flags(match_state, settings, |flags| {
        flags.infinite_money = !flags.infinite_money;
        if flags.infinite_money && flags.money_target <= 0 {
            flags.money_target = crate::sim::cheats::MAX_MONEY_TARGET;
        }
        format!("Infinite money: {}", on_off(flags.infinite_money))
    })
}

/// `/ai income <pct>` scales what a computer house is paid for a refinery
/// deposit; 0 (or 100) restores the retail payment. The scale is read at each
/// deposit, so it applies at once and needs no per-house write.
fn skirmish_set_ai_income(
    match_state: &mut MatchState,
    settings: &RetailOptionsProfile,
    pct: u16,
) -> Result<String, &'static str> {
    use crate::sim::cheats::{AI_INCOME_PCT_MAX, AI_INCOME_PCT_MIN};
    skirmish_edit_trainer_flags(match_state, settings, |flags| {
        // 0 restores retail; the retained percent is clamped here so the reply
        // reports the value the flags will actually hold.
        let percent = if pct == 0 {
            100
        } else {
            pct.clamp(AI_INCOME_PCT_MIN, AI_INCOME_PCT_MAX)
        };
        flags.ai_income_pct = (percent != 100).then_some(percent);
        format!("AI income: {percent}%")
    })
}

/// `/elite` promotes the selected units of the local player to Elite (three
/// stars), the same trainer action the cheat panel's button requests.
fn skirmish_promote_selected(
    match_state: &mut MatchState,
    settings: &RetailOptionsProfile,
) -> Result<String, &'static str> {
    use crate::app::match_runtime::{sim_host::SimWrite, sim_tick};
    use crate::sim::cheats::TrainerAction;

    // `skirmish_command` finished the threaded frame (`ready_skirmish_cheats`).
    if !offline_trainer_spawn_available(match_state, settings) {
        return Err("VERA:CheatUnavailable");
    }
    let sim = &match_state
        .sim_runtime
        .home_runtime()
        .ok_or("VERA:CheatUnavailable")?
        .simulation;
    if !sim.trainer_available() {
        return Err("VERA:CheatUnavailable");
    }
    if !sim.trainer_can_promote_selected() {
        return Ok("No selected units to promote".to_owned());
    }
    if !sim.trainer_modified() {
        sim_tick::close_home_replay_segment_for_new_timeline(
            &match_state.sim_runtime,
            &mut match_state.match_diagnostics,
            match_state.control.frame_stopped(),
        );
    }
    let Some(rt) = match_state.sim_runtime.write_sim(SimWrite::Debug) else {
        return Err("VERA:CheatUnavailable");
    };
    rt.simulation
        .request_trainer_action(TrainerAction::PromoteSelected)
        .map_err(|_| "VERA:CheatUnavailable")?;
    rt.simulation.apply_debug_tools(&rt.resources.rules);
    Ok("Promoted the selected units to Elite".to_owned())
}

fn cancel_skirmish_spawn(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    settings: &RetailOptionsProfile,
) -> bool {
    if match_state.input.skirmish_spawn_slot_mut().take().is_none() {
        return false;
    }
    if match_state.input.cheat_building_placement() {
        match_state.input.clear_targeting_mode();
    }
    match_state.input.tactical_mouse_mut().release();
    let cancelled = crate::i18n::tr("VERA:CheatSpawnCancelled");
    match_state.cheat_panel_mut().set_status(cancelled.clone());
    let mut ctx = match_state.message_ctx(
        platform,
        renderer,
        diag,
        frontend,
        rules_source,
        shell_rules,
        settings,
    );
    crate::app::input::messages::post_selection_navigation_text(&mut ctx, &cancelled);
    true
}

/// Consume the whole placement gesture before gadgets, selection and unit orders.
/// A right drag still pans the view, and a right click cancels.
fn skirmish_spawn_mouse(state: &mut AppState, button: MouseButton, pressed: bool) -> bool {
    if state.match_state.input.skirmish_spawn().is_none() {
        return false;
    }
    let mouse = state.match_state.input.tactical_mouse_mut();
    match (button, pressed) {
        (MouseButton::Left, _) if mouse.right_held() => {}
        (MouseButton::Left, true) => {
            if crate::app::input::camera::spawn_pointer_world_point(
                &state.platform,
                &state.renderer,
                state.frontend.chrome.screen(),
                &state.match_state.input,
                state.match_state.match_presentation.sidebar_layout_spec(),
                &state.settings,
                state.match_state.pointer_over_chrome(),
                &state.match_state.sim_runtime,
            )
            .is_some()
            {
                state.match_state.input.tactical_mouse_mut().begin_left_press();
            } else {
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                );
                let mut ctx = state.match_state.message_ctx(
                    &state.platform,
                    &state.renderer,
                    &state.diag,
                    &state.frontend,
                    rules_source,
                    &state.shell_rules,
                    &state.settings,
                );
                crate::app::input::messages::post_selection_navigation_text(
                    &mut ctx,
                    &crate::i18n::tr("VERA:CheatPointAtMap"),
                );
            }
        }
        (MouseButton::Left, false) if mouse.end_left_press() => {
            let result = place_skirmish_spawn(state);
            if !matches!(result, Err("VERA:CheatPointAtMap")) {
                *state.match_state.input.skirmish_spawn_slot_mut() = None;
                if state.match_state.input.cheat_building_placement() {
                    state.match_state.input.clear_targeting_mode();
                }
            }
            let feedback = result.unwrap_or_else(crate::i18n::tr);
            state
                .match_state
                .cheat_panel_mut()
                .set_status(feedback.clone());
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            );
            let mut ctx = state.match_state.message_ctx(
                &state.platform,
                &state.renderer,
                &state.diag,
                &state.frontend,
                rules_source,
                &state.shell_rules,
                &state.settings,
            );
            crate::app::input::messages::post_selection_navigation_text(&mut ctx, &feedback);
        }
        (MouseButton::Right, true) => {
            let cursor = state.match_state.input.cursor_position();
            state
                .match_state
                .input
                .tactical_mouse_mut()
                .begin_right_drag(cursor);
        }
        (MouseButton::Right, false) if mouse.end_right_press() == Some(true) => {
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            );
            cancel_skirmish_spawn(
                &state.platform,
                &state.renderer,
                &state.diag,
                &state.frontend,
                &mut state.match_state,
                rules_source,
                &state.shell_rules,
                &state.settings,
            );
        }
        (MouseButton::Left | MouseButton::Right, false) => {}
        _ => return false,
    }
    true
}

fn offline_trainer_spawn_available(
    match_state: &MatchState,
    settings: &RetailOptionsProfile,
) -> bool {
    let mode = match_state.session_mode();
    matches!(mode, SessionMode::Campaign | SessionMode::Skirmish)
        && settings.skirmish_cheats()
        && !match_state.match_diagnostics.is_replay_playback()
        && match_state.live_network.is_none()
        && !match_state.control.frame_stopped()
        && !match_state.paused()
        && !match_state.sim_runtime.campaign_input_locked(mode)
        && !match_state.sim_runtime.house_outcome_wait_pending()
        && match_state.scenario_exit.is_none()
        && match_state.scenario_outcome.is_none()
}

fn place_skirmish_spawn(state: &mut AppState) -> Result<String, &'static str> {
    use crate::app::match_runtime::sim_tick;
    // Preserve the point in the displayed camera before joining an outstanding tick.
    let (x, y) = crate::app::input::camera::spawn_pointer_world_point(
        &state.platform,
        &state.renderer,
        state.frontend.chrome.screen(),
        &state.match_state.input,
        state.match_state.match_presentation.sidebar_layout_spec(),
        &state.settings,
        state.match_state.pointer_over_chrome(),
        &state.match_state.sim_runtime,
    )
    .ok_or("VERA:CheatPointAtMap")?;
    // Offline Campaign spawns and spawns targeted at another house route
    // through the offline trainer, while self-targeted offline Skirmish spawns
    // preserve the replay-recorded SkirmishCheat path.
    let is_campaign = state.match_state.session_mode() == SessionMode::Campaign;
    let has_target_house = state
        .match_state
        .input
        .skirmish_spawn()
        .is_some_and(|order| order.target_house().is_some());
    let use_trainer = is_campaign || has_target_house;
    if use_trainer {
        if !offline_trainer_spawn_available(&state.match_state, &state.settings) {
            return Err("VERA:CheatUnavailable");
        }
        crate::app::match_runtime::sim_tick_driver::finish_threaded_frame(state);
        if !offline_trainer_spawn_available(&state.match_state, &state.settings) {
            return Err("VERA:CheatUnavailable");
        }
    } else {
        ready_skirmish_cheats(state)?;
    }
    let sim = &state
        .match_state
        .sim_runtime
        .home_runtime()
        .ok_or("VERA:CheatUnavailable")?
        .simulation;
    let terrain = sim_tick::tactical_cells(sim).ok_or("VERA:CheatPointAtMap")?;
    let cell = sim_tick::world_point_to_cell(x, y, Some(terrain));
    let order = state
        .match_state
        .input
        .skirmish_spawn()
        .ok_or("VERA:CheatUnavailable")?;
    if use_trainer {
        let type_id = order.type_id().to_owned();
        let count = order.count();
        let target_house = order.target_house().map(str::to_owned);
        let target_label = order.target_label().map(str::to_owned);
        // Pre-validate read-only so rejected placements (e.g. map border,
        // defeated recipient) never terminate replay recording or take a write lock.
        let Some(home) = state.match_state.sim_runtime.home_runtime() else {
            return Err("VERA:CheatUnavailable");
        };
        home.simulation.can_trainer_spawn_units(
            &type_id,
            count,
            Some(cell),
            target_house.as_deref(),
            &home.resources.rules,
        )?;
        if !home.simulation.trainer_modified() {
            sim_tick::close_home_replay_segment_for_new_timeline(
                &state.match_state.sim_runtime,
                &mut state.match_state.match_diagnostics,
                state.match_state.control.frame_stopped(),
            );
        }
        let Some(rt) = state
            .match_state
            .sim_runtime
            .write_sim(crate::app::match_runtime::sim_host::SimWrite::Debug)
        else {
            return Err("VERA:CheatUnavailable");
        };
        let effect = rt.simulation.trainer_spawn_units(
            &type_id,
            count,
            Some(cell),
            target_house.as_deref(),
            &rt.resources.rules,
        )?;
        return Ok(match effect {
            crate::sim::skirmish_cheats::CheatEffect::Spawned {
                placed,
                requested,
                type_id,
            } => {
                if let Some(label) = target_label {
                    crate::i18n::tr_fill(
                        "VERA:CheatSpawnFor",
                        &[
                            ("placed", &placed),
                            ("count", &requested),
                            ("unit", &type_id),
                            ("name", &label),
                        ],
                    )
                } else {
                    crate::i18n::tr_fill(
                        "VERA:CheatSpawn",
                        &[
                            ("placed", &placed),
                            ("count", &requested),
                            ("unit", &type_id),
                        ],
                    )
                }
            }
            _ => String::new(),
        });
    }
    // The replay owns the confirmed order. Keep the cursor armed if the map
    // rejects the cell, so the player can click again without retyping.
    let command = SkirmishCheat::SpawnAt {
        type_id: order.type_id().to_owned(),
        count: order.count(),
        cell,
    };
    apply_skirmish_cheat(&mut state.match_state, &state.process_assets, command)
}

fn apply_skirmish_cheat(
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    command: SkirmishCheat,
) -> Result<String, &'static str> {
    use crate::app::match_runtime::{sim_host::SimWrite, sim_tick};
    use crate::i18n::{tr, tr_fill};
    use crate::sim::skirmish_cheats::CheatEffect;
    sim_tick::prepare_replay_recording(
        &mut match_state.sim_runtime,
        &match_state.session,
        &match_state.startup,
        &mut match_state.match_diagnostics,
        match_state.map_meta.source(),
        match_state.map_meta.hash(),
        match_state
            .live_network
            .as_ref()
            .is_some_and(|live| live.dispatches_every_frame()),
        process_assets,
    );
    let Some(rt) = match_state.sim_runtime.write_sim(SimWrite::Command) else {
        return Err("VERA:CheatUnavailable");
    };
    let result = match match_state.match_diagnostics.replay_log_mut() {
        Some(log) => log.apply_skirmish_cheat(&mut rt.simulation, &rt.resources.rules, command),
        None => rt
            .simulation
            .apply_skirmish_cheat(&command, &rt.resources.rules),
    };
    Ok(match result? {
        CheatEffect::Money(amount) => tr_fill("VERA:CheatMoney", &[("amount", &amount)]),
        CheatEffect::SpySat => tr("VERA:CheatSpySat"),
        CheatEffect::Spawned {
            placed,
            requested,
            type_id,
        } => tr_fill(
            "VERA:CheatSpawn",
            &[
                ("placed", &placed),
                ("count", &requested),
                ("unit", &type_id),
            ],
        ),
    })
}

/// VERA improvement (`[General] ClearHeldScrollKeysOnPause=`, default true)
/// and NPatch (NPExt item 95, #2941): whether a key release clears held scroll
/// key state even when the pause gate refuses the edge. Defaults to `true` when
/// no rules are loaded yet; setting `ClearHeldScrollKeysOnPause=no` runs
/// gamemd's path unchanged (unless `NPatch=yes`).
fn should_clear_held_scroll_keys_on_pause(rules: Option<&crate::rules::ruleset::RuleSet>) -> bool {
    rules.is_none_or(|rules| rules.npatch_fixes() || rules.general.clear_held_scroll_keys_on_pause)
}

fn suppress_key_during_chrono_screen(
    chrono_screen_active: bool,
    pressed: bool,
    physical: winit::keyboard::KeyCode,
    input: &mut crate::app::input::state::MatchInputState,
) -> bool {
    if !chrono_screen_active {
        return false;
    }
    if !pressed {
        input.release_held_key(physical);
        if let Some(scroll_key) = hotkeys::physical_scroll_key(physical) {
            input.release_held_key(scroll_key);
        }
    }
    true
}

/// Whether a command bound to a Switch controller button runs now, as a key
/// press would run its hotkey: the player is in the match, on the
/// battlefield, with nothing paused, locked or being typed.
#[cfg(target_os = "horizon")]
pub(crate) fn pad_command_admitted(
    match_state: &MatchState,
    layer: crate::app::input::precedence::InputLayer,
) -> bool {
    use crate::app::input::precedence::{InputLayer, ScreenPage};
    layer == InputLayer::Screen(ScreenPage::Battlefield)
        && !match_state.paused()
        && !match_state.is_input_locked()
        && !match_state.is_watching()
        && !match_state.match_diagnostics.is_replay_playback()
        && !match_state.messages.editing()
        && !match_state.cheat_panel().is_typing()
        && !match_state
            .sim_runtime
            .runtime()
            .is_some_and(|rt| rt.simulation.session().chrono_screen_active())
}

// A MacBook's Delete key sends Backspace. A plain press on a selected beacon
// takes priority over starting chat or label editing. Once typing, the editor
// owns Backspace, including repeats.
fn mac_beacon_delete(
    edge: &InGameKeyEdge<'_>,
    modifiers: winit::keyboard::ModifiersState,
    editing: bool,
    beacons: &crate::app::match_runtime::beacons::BeaconManager,
) -> Option<hotkeys::HotkeyResolution> {
    (edge.state.is_pressed()
        && !edge.repeat
        && matches!(edge.logical, Key::Named(NamedKey::Backspace))
        && modifiers.is_empty()
        && !editing
        && beacons.selected().is_some())
    .then_some(hotkeys::HotkeyResolution::Fallback(
        hotkeys::HotkeyFallback::DeleteSelectedBeacon,
    ))
}

pub(crate) fn in_game_key_edge(
    state: &mut AppState,
    edge: InGameKeyEdge<'_>,
    paused_at_event: bool,
) {
    // Releases must clear custom scroll state even when chat or a pause owns
    // the key. Forget its old direction before resolving a new press as well.
    if state
        .match_state
        .input
        .camera_scroll_keys_mut()
        .release(edge.physical)
    {
        state.match_state.input.release_held_key(edge.physical);
    }
    // The Formation Line key comes up whoever owns the edge, as above; so
    // does the ferry's waypoint key.
    if !edge.state.is_pressed() {
        let rules_source = crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        );
        let rules = crate::app::shell_rules::active_rules(
            rules_source,
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        );
        crate::app::input::ferry::via_key_edge(
            &mut state.match_state.input,
            &mut state.match_state.match_audio,
            rules,
            edge.physical,
            false,
        );
        state
            .match_state
            .input
            .formation_line_mut()
            .release_key(edge.physical);
        state.match_state.input.release_move_together(edge.physical);
    }
    // VERA improvement (`[General] ClearHeldScrollKeysOnPause=`, default true)
    // and NPatch (NPExt item 95, #2941): a release clears the held key even
    // when the pause gate refuses the edge, so a key held when the match
    // is paused or detached cannot leave camera scroll running afterwards.
    if should_clear_held_scroll_keys_on_pause(crate::app::shell_rules::active_rules(
        crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        ),
        &state.shell_rules,
        state.match_state.sim_runtime.rules(),
    )) && !edge.state.is_pressed()
    {
        state.match_state.input.release_held_key(edge.physical);
        if let Some(scroll_key) = hotkeys::physical_scroll_key(edge.physical) {
            state.match_state.input.release_held_key(scroll_key);
        }
    }
    // Floating offline Cheat Panel text inputs own keys while focused so
    // typing numbers or unit IDs never triggers gameplay hotkeys, while
    // respecting the match's pause/lock/menu gates and still allowing the
    // CheatPanel toggle chord (Ctrl+Alt+C) to close the panel immediately.
    let menu_open = state.match_state.menus.is_open();
    let locked_at_event = state.match_state.is_input_locked();
    if state.match_state.cheat_panel().is_typing()
        && !paused_at_event
        && !locked_at_event
        && !menu_open
    {
        if !edge.state.is_pressed() {
            state.match_state.input.release_held_key(edge.physical);
            if let Some(scroll_key) = hotkeys::physical_scroll_key(edge.physical) {
                state.match_state.input.release_held_key(scroll_key);
            }
            return;
        }
        let binding_key =
            hotkeys::binding_logical_key(edge.logical, edge.unmodified, edge.location);
        if state.match_state.input.hotkey_bindings().resolve_event(
            binding_key,
            edge.location,
            state.match_state.input.hotkey_modifiers(),
        ) == hotkeys::HotkeyResolution::Command(hotkeys::HotkeyCommand::CheatPanel)
        {
            if !edge.repeat {
                let facts = state.match_state.cheat_admission_facts();
                crate::app::cheat_panel_runtime::toggle_open(
                    state.frontend.chrome.screen(),
                    facts,
                    state.match_state.cheat_panel_mut(),
                    &state.settings,
                );
            }
            return;
        }
        let modifiers = state.match_state.input.hotkey_modifiers();
        let ctrl_or_meta = modifiers.control_key() || modifiers.super_key();
        let (sim_runtime, input, panel) = state.match_state.cheat_input_parts_mut();
        if crate::app::cheat_panel_runtime::key_press_while_typing(
            sim_runtime,
            input,
            panel,
            menu_open,
            edge.logical,
            edge.text,
            ctrl_or_meta,
        ) {
            return;
        }
    }
    // Only an already active Copilot may use this emergency OFF route.
    // Do not enable from paused/locked/chat/modal input. The ordinary
    // registered hotkey below still handles normal enable/disable + HUD.
    if state.match_state.sim_runtime.copilot_active() && edge.state.is_pressed() && !edge.repeat
        && (paused_at_event || locked_at_event || menu_open || state.match_state.messages.editing())
        && state.match_state.input.hotkey_bindings().resolve_event(
            hotkeys::binding_logical_key(edge.logical, edge.unmodified, edge.location),
            edge.location, state.match_state.input.hotkey_modifiers(),
        ) == hotkeys::HotkeyResolution::Command(hotkeys::HotkeyCommand::Copilot)
    {
        state.match_state.sim_runtime.stop_copilot();
        state.match_state.refresh_network_controller_keys();
        log::info!(target: "copilot", "emergency OFF — manual control");
        return;
    }
    let beacon_shortcut = if cfg!(target_os = "macos") {
        mac_beacon_delete(
            &edge,
            state.match_state.input.hotkey_modifiers(),
            state.match_state.messages.editing(),
            state.match_state.match_presentation.beacons(),
        )
    } else {
        None
    };
    if beacon_shortcut.is_none() && chat_key_edge(state, &edge) {
        if !edge.state.is_pressed() {
            state.match_state.input.release_held_key(edge.physical);
            if let Some(scroll_key) = hotkeys::physical_scroll_key(edge.physical) {
                state.match_state.input.release_held_key(scroll_key);
            }
        }
        return;
    }
    // Gameplay hotkey, planning, and type-select queries read the live world;
    // keep any off-map lookups off the simulation's shared fallback cell.
    let _input = state.process_assets.shared_cell_dummy.detach();
    // Shared pause keeps network chat usable without admitting gameplay keys.
    // Local modal/capture filtering has already happened in the window owner.
    if !hotkeys::input_admitted_while_paused(paused_at_event, edge.logical) {
        return;
    }
    // During the chrono-screen transition, retail suppresses all gameplay key
    // events, including Escape; still clear held keys on release.
    let chrono_screen_active = state
        .match_state
        .sim_runtime
        .runtime()
        .is_some_and(|rt| rt.simulation.session().chrono_screen_active());
    if suppress_key_during_chrono_screen(
        chrono_screen_active,
        edge.state.is_pressed(),
        edge.physical,
        &mut state.match_state.input,
    ) {
        return;
    }
    let is_escape = matches!(edge.logical, Key::Named(NamedKey::Escape));
    let locked = state.match_state.is_input_locked();
    // Desktop keeps the panel open behind the Esc menu so its toggle stays accessible.
    if is_escape
        && edge.state.is_pressed()
        && !edge.repeat
        && !locked
        && !paused_at_event
    {
        let menu_open = state.match_state.menus.is_open();
        if crate::app::cheat_panel_runtime::key_escape(
            state.match_state.cheat_panel_mut(),
            menu_open,
        ) {
            return;
        }
    }
    // Esc dismisses a client module's node before the game's own Escape
    // (RFC 0001 section 10, `Dismiss`).
    if is_escape
        && edge.state.is_pressed()
        && !edge.repeat
        && !locked
        && !paused_at_event
        && crate::app::ui_modules::key_escape(
            &mut state.match_state.ui_modules,
            &state.match_state.match_presentation,
        )
    {
        return;
    }
    if is_escape
        && edge.state.is_pressed()
        && !edge.repeat
        && !locked
        && !paused_at_event
        && !state.match_state.menus.is_open()
        && state.match_state.input.cancel_unit_target()
    {
        state.platform.window.request_redraw();
        return;
    }
    if is_escape
        && edge.state.is_pressed()
        && !edge.repeat
        && !locked
        && !paused_at_event
        && !state.match_state.menus.is_open()
        && state.match_state.match_presentation.unit_panel().escape_closes()
    {
        state.match_state.input.reset_order_latches();
        state.match_state.input.guard_zone_mut().disarm();
        state.match_state.input.ferry_mut().disarm();
        state.match_state.match_presentation.cancel_unit_panel_gesture();
        let source = crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        );
        apply_panel_selection(
            state.match_state.selection_ctx(
                &state.platform,
                &state.renderer,
                &state.diag,
                &state.frontend,
                source,
                &state.shell_rules,
                &state.settings,
            ),
            state.process_assets.audio_catalog(),
            &mut state.audio.sfx_player,
            Vec::new(),
        );
        return;
    }
    let binding_key = hotkeys::binding_logical_key(edge.logical, edge.unmodified, edge.location);
    let mut resolution = beacon_shortcut.unwrap_or_else(|| {
        state.match_state.input.hotkey_bindings().resolve_play_event(
            binding_key,
            edge.location,
            state.match_state.input.hotkey_modifiers(),
            state.match_state.input.controller_keys()
                || state.match_state.sim_runtime.copilot_active(),
        )
    });
    // EncodeAndEnqueue54F200 admits Escape while A8ED9C is set and refuses
    // other buffered keys. ProcessCommand55DF80 then falls back to Options
    // for the Escape base key even if its ordinary binding cannot execute.
    if locked && is_escape {
        resolution = hotkeys::HotkeyResolution::Command(hotkeys::HotkeyCommand::Options);
    }
    // VERA ferry: while its drop click is armed, the Planning Mode key marks
    // the clicks that add waypoints and does not open Planning Mode.
    if state.match_state.input.ferry().armed()
        && !locked
        && !paused_at_event
        && resolution == hotkeys::HotkeyResolution::Command(hotkeys::HotkeyCommand::PlanningMode)
    {
        if edge.state.is_pressed() {
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            );
            let rules = crate::app::shell_rules::active_rules(
                rules_source,
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            );
            crate::app::input::ferry::via_key_edge(
                &mut state.match_state.input,
                &mut state.match_state.match_audio,
                rules,
                edge.physical,
                true,
            );
        }
        return;
    }
    let owned_planning_release =
        !edge.state.is_pressed() && state.match_state.input.planning().owns_key(edge.physical);
    if owned_planning_release || !locked || is_escape {
        let rules_source = crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        );
        let planning_consumed = {
            let (input, mut bus, match_audio, _) = state.match_state.planning_ctx(
                &state.platform,
                &state.renderer,
                &state.diag,
                &state.frontend,
                rules_source,
                &state.shell_rules,
                &state.settings,
            );
            crate::app::input::planning_mode::key_edge(
                input,
                &mut bus,
                match_audio,
                &state.strings,
                resolution,
                edge.physical,
                edge.state,
                edge.repeat,
            )
        };
        let consumed = planning_consumed || {
            let mut sounds = UiSounds::default();
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            );
            let consumed = crate::app::in_game_dispatch::hotkeys::handle_type_select_key_edge(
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
                resolution,
                edge.physical,
                edge.state,
                edge.repeat,
            );
            play_ui_sounds(
                crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
                    ),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                ),
                state.process_assets.audio_catalog(),
                &mut state.audio.sfx_player,
                sounds,
            );
            consumed
        };
        if edge.state.is_pressed()
            && !edge.repeat
            && !consumed
            && !locked
            && !paused_at_event
            && resolution
                == hotkeys::HotkeyResolution::Command(hotkeys::HotkeyCommand::MoveTogether)
        {
            state.match_state.input.press_move_together(edge.physical);
        }
        // VERA formation line: its key is held, not run.
        if edge.state.is_pressed()
            && !consumed
            && !locked
            && !paused_at_event
            && resolution
                == hotkeys::HotkeyResolution::Command(hotkeys::HotkeyCommand::FormationLine)
        {
            state
                .match_state
                .input
                .formation_line_mut()
                .press_key(edge.physical);
        }
        if edge.state.is_pressed() && !edge.repeat && !consumed {
            crate::app::in_game_dispatch::hotkeys::handle_hotkey_pressed(
                &mut state.platform,
                &state.config,
                &mut state.renderer,
                &mut state.diag,
                &mut state.shell_art,
                &mut state.frontend,
                &mut state.dialogs,
                &state.shell_layout,
                &mut state.maps,
                &mut state.match_state,
                &state.shell_rules,
                &state.process_assets,
                &mut state.strings,
                &mut state.audio,
                &mut state.persistence,
                &mut state.settings,
                resolution,
                edge.physical,
            );
        }
    }
    // A key no game hotkey holds goes to the client modules' hotkeys: game
    // hotkeys win (RFC 0001 section 10).
    if edge.state.is_pressed()
        && !edge.repeat
        && !locked
        && !paused_at_event
        && resolution == hotkeys::HotkeyResolution::Unhandled
    {
        let modifiers = state.match_state.input.hotkey_modifiers();
        crate::app::ui_modules::key_unused(
            &mut state.match_state.ui_modules,
            binding_key,
            edge.location,
            modifiers,
        );
    }
    // Paused capture changes no held-key state, even on the closing Escape.
    if paused_at_event {
        return;
    }
    if edge.state.is_pressed() {
        if let Some(scroll_key) = hotkeys::camera_command_key(resolution)
            && !locked
        {
            state
                .match_state
                .input
                .camera_scroll_keys_mut()
                .press(edge.physical, scroll_key);
            state.match_state.input.press_held_key(edge.physical);
        } else if let Some(scroll_key) = hotkeys::fallback_scroll_key(resolution)
            && !locked
        {
            state.match_state.input.press_held_key(scroll_key);
        } else if hotkeys::physical_scroll_key(edge.physical).is_none() {
            state.match_state.input.press_held_key(edge.physical);
        }
    } else {
        // Release clears an admitted scroll flag even after a binding/NumLock change.
        state.match_state.input.release_held_key(edge.physical);
        if let Some(scroll_key) = hotkeys::fallback_scroll_key(resolution)
            .or_else(|| hotkeys::physical_scroll_key(edge.physical))
        {
            state.match_state.input.release_held_key(scroll_key);
        }
    }
}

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
    // Any button lets go of the chat box's scrollbar, wherever the cursor is
    // by then; nothing else saw the press that took it.
    if state.match_state.messages.chat_box().dragging() {
        let now_ms = state
            .match_state
            .match_diagnostics
            .presentation_now_ms(&state.diag, &state.match_state.sim_runtime);
        let released = state.match_state.messages.chat_box_mut().release_bar(now_ms);
        if released && button == MouseButton::Left && !btn_state.is_pressed() {
            return;
        }
    }
    // The window path routes these pages in its own handler from the same
    // decision (`input::precedence`); captures enter here directly.
    let rules = crate::app::shell_rules::active_rules(
        crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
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
            state.frontend.chrome.screen(),
            &mut state.dialogs,
            &state.match_state.sim_runtime,
            &mut state.match_state.input,
            &mut state.match_state.match_presentation,
            &mut state.match_state.network_failure,
            &mut sounds,
            button,
            btn_state.is_pressed(),
        );
        play_ui_sounds(
            crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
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
    crate::app::input::commands::reconcile_paid_super_weapon_cursor(
        &state.match_state.input,
        &mut state.match_state.sim_runtime,
        &state.match_state.match_diagnostics,
        state.match_state.live_network.as_ref(),
    );
}

enum PanelDispatch {
    Select(Vec<u64>),
    Hotkey(hotkeys::HotkeyCommand),
    Flight { jets: Vec<u64>, order: u8 },
}

/// Resolve a release against its original selection. Targeting belongs to
/// match input. The mouse driver forwards selection and hotkey requests.
fn take_panel_dispatch(world: &mut MatchState) -> Option<PanelDispatch> {
    use crate::app::input::state::UnitTarget;
    use crate::app::presentation::unit_panel::{Action, Command};

    let action = world.match_presentation.take_unit_panel_action()?;
    let current = crate::app::input::dispatch::selected_in_order(
        &world.input,
        &world.sim_runtime,
        world.sim_runtime.rules(),
    );
    if !world.match_presentation.unit_panel().selection_matches(&current) {
        return None;
    }
    let input = &mut world.input;
    let attack = input.attack_move_chord();
    let fire = input.force_fire_armed();
    input.reset_order_latches();
    if !matches!(action, Action::Issue(Command::Zone)) {
        input.guard_zone_mut().disarm();
    }
    if !matches!(action, Action::Issue(Command::Ferry)) {
        input.ferry_mut().disarm();
    }
    match action {
        Action::Issue(Command::Advance) => {
            if !attack {
                input.arm_unit_target(UnitTarget::Advance);
            }
            None
        }
        Action::Issue(Command::ForceFire) => {
            if !fire {
                input.arm_unit_target(UnitTarget::ForceFire);
            }
            None
        }
        Action::Issue(Command::Load(load)) => Some(PanelDispatch::Flight {
            jets: current,
            order: load as u8,
        }),
        Action::Issue(Command::Return) => Some(PanelDispatch::Flight {
            jets: current,
            order: 3,
        }),
        Action::Issue(order) => order.hotkey().map(PanelDispatch::Hotkey),
        Action::Isolate(_) | Action::Dismiss => {
            // Dismiss clears the selection so clicking the same unit can
            // immediately reopen it at the player's last position.
            world.match_presentation.cancel_unit_panel_gesture();
            let ids = if let Action::Isolate(ids) = action {
                ids
            } else {
                Vec::new()
            };
            Some(PanelDispatch::Select(ids))
        }
    }
}

pub(crate) fn issue_flight_orders(world: &mut MatchState) {
    use crate::app::input::commands::{preferred_command_owner, try_schedule_command};
    let orders = world.input.flight_orders_mut();
    if !orders.pending() {
        return;
    }
    let Some(owner) = preferred_command_owner(&world.sim_runtime) else {
        return;
    };
    let frame = crate::app::ui_modules::message_frame(
        &world.sim_runtime,
        world.live_network.as_ref(),
    );
    let source = world
        .sim_runtime
        .runtime()
        .map_or(0, |runtime| runtime.simulation.flight_message_source());
    orders.issue(&owner, frame, |data| {
        let submit = || {
            try_schedule_command(
                &mut world.sim_runtime,
                &world.match_diagnostics,
                world.live_network.as_ref(),
                &owner,
                crate::sim::command::Command::ModuleMessage { source, data },
            )
            .is_some()
        };
        match world.ui_modules.as_mut() {
            Some(ui) => ui.try_mod_message(frame, submit),
            None => submit(),
        }
    });
}

fn apply_panel_selection(
    mut ctx: crate::app::input::dispatch::SelectionCtx<'_>,
    catalog: Option<&crate::app::process_assets::ProcessAudioCatalog>,
    sfx_player: &mut Option<crate::audio::sfx::SfxPlayer>,
    ids: Vec<u64>,
) {
    let mut sounds = UiSounds::default();
    crate::app::input::dispatch::queue_selection_snapshot_command(
        &mut ctx,
        &mut sounds,
        ids,
        false,
    );
    play_ui_sounds(ctx.bus.rules(), catalog, sfx_player, sounds);
}

fn handle_mouse_input_inner(state: &mut AppState, button: MouseButton, btn_state: ElementState) {
    use crate::app::input::chrome_input::ChromeRoute;
    let pressed = btn_state.is_pressed();
    state
        .match_state
        .input
        .tactical_mouse_mut()
        .record_physical_button(button, pressed);
    let rules = crate::app::shell_rules::active_rules(
        crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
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
                crate::app::dropship_screen::release_pointer(
                    state.match_state.dropship_screen.as_mut(),
                    state.match_state.sim_runtime.runtime(),
                );
                crate::app::input::chrome_input::cancel(&mut state.match_state.match_presentation);
            }
            let mut sounds = UiSounds::default();
            crate::app::input::connection::mouse(
                &state.platform,
                &state.renderer,
                state.frontend.chrome.screen(),
                &state.match_state.sim_runtime,
                &state.match_state.input,
                &state.match_state.match_presentation,
                &mut state.match_state.session,
                &mut state.match_state.network_wait,
                &mut state.match_state.menus,
                rules,
                &state.strings,
                &mut sounds,
                &state.settings,
                button,
                pressed,
            );
            play_ui_sounds(
                crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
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
            crate::app::menus_driver::keyboard_input(
                state,
                crate::app::input::keyboard::KeyboardInput::Button(button, pressed),
            );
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
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        );
        let frontend_view = state
            .frontend
            .presentation_view(state.match_state.session_mode());
        crate::app::input::layout_edit::mouse(
            &state.platform,
            &state.config,
            &state.renderer,
            &state.diag,
            frontend_view,
            &mut state.match_state.presentation_mut(),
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
        if !pressed {
            state.match_state.input.cancel_tactical_drag();
            crate::app::input::chrome_input::cancel(&mut state.match_state.match_presentation);
            state.match_state.cheat_panel_mut().cancel_gesture();
        }
        match state.match_state.menus.in_game_menu() {
            crate::ui::pause_menu::InGameMenuState::SavedGame(_) => {
                if button == MouseButton::Left {
                    crate::app::App::saved_game_input(
                        state,
                        crate::app::shell_saved_games::SavedGameInput::InGamePointer(Some(pressed)),
                    );
                }
            }
            // PR 2270: a right click sells (command 2).
            crate::ui::pause_menu::InGameMenuState::DropshipLoadout
                if button == MouseButton::Right && pressed =>
            {
                let screen = state.frontend.chrome.screen();
                let (x, y) = state
                    .match_state
                    .input
                    .window_cursor_position(state.renderer.tactical_zoom(screen));
                let size = [
                    state.renderer.render_width(screen) as i32,
                    state.renderer.render_height(screen) as i32,
                ];
                crate::app::dropship_driver::with_screen(
                    &mut state.match_state,
                    &state.process_assets,
                    &mut state.audio,
                    |screen, keys, rules| {
                        screen.right_click([x.round() as i32, y.round() as i32], size, keys, rules)
                    },
                );
            }
            menu if button == MouseButton::Left => {
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                );
                crate::app::menus_driver::in_game_pointer(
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
    if state.match_state.is_input_locked() {
        state.match_state.cheat_panel_mut().cancel_gesture();
        return;
    }
    // Release a held unit key or grip before picking the overlay under
    // the new pointer position. New clicks still go to higher overlays first.
    let panel_button = match button {
        MouseButton::Left => Some(0),
        MouseButton::Right => Some(1),
        MouseButton::Middle => Some(2),
        _ => None,
    };
    let point = (
        state.match_state.input.cursor_x(),
        state.match_state.input.cursor_y(),
    );
    let presentation = &mut state.match_state.match_presentation;
    if (!pressed || presentation.unit_panel().control_grabbed())
        && panel_button.is_some_and(|index| presentation.unit_panel_button(point, index, pressed))
    {
        // Use the same private fallback cell as keyboard order dispatch.
        let _input = state.process_assets.shared_cell_dummy.detach();
        let source = crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        );
        match take_panel_dispatch(&mut state.match_state) {
            Some(PanelDispatch::Select(ids)) => apply_panel_selection(
                state.match_state.selection_ctx(
                    &state.platform,
                    &state.renderer,
                    &state.diag,
                    &state.frontend,
                    source,
                    &state.shell_rules,
                    &state.settings,
                ),
                state.process_assets.audio_catalog(),
                &mut state.audio.sfx_player,
                ids,
            ),
            Some(PanelDispatch::Flight { jets, order }) => {
                let world = &mut state.match_state;
                if let Some(owner) =
                    crate::app::input::commands::preferred_command_owner(&world.sim_runtime)
                {
                    world.input.flight_orders_mut().enqueue(&owner, &jets, order);
                    issue_flight_orders(world);
                }
            }
            Some(PanelDispatch::Hotkey(hotkey)) => {
                crate::app::in_game_dispatch::hotkeys::dispatch_retail_hotkey(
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
                    source,
                    &state.shell_rules,
                    &state.process_assets,
                    &mut state.strings,
                    &mut state.audio,
                    &state.persistence,
                    &mut state.settings,
                    hotkey,
                );
            }
            None => {}
        }
        state.platform.window.request_redraw();
        return;
    }
    // Offline floating Cheat Panel sits above the battlefield and sidebar:
    // clicks inside it (or on its collapsed chip) never leak into gameplay.
    let menu_open = state.match_state.menus.is_open();
    {
        let (sim_runtime, input, panel) = state.match_state.cheat_input_parts_mut();
        if crate::app::cheat_panel_runtime::pointer_button(
            &state.renderer,
            state.frontend.chrome.screen(),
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
    if state.process_assets.shared_cell_dummy.detached(|| {
        crate::app::ui_modules::pointer_button(
            &state.platform,
            &state.renderer,
            state.frontend.chrome.screen(),
            &mut state.match_state.ui_modules,
            &state.match_state.input,
            &state.match_state.sim_runtime,
            &mut state.match_state.match_presentation,
            &state.settings,
            button,
            pressed,
        )
    }) {
        return;
    }
    if pressed
        && let Some(index) = panel_button
        && state
            .match_state
            .match_presentation
            .unit_panel_button(point, index, true)
    {
        state.platform.window.request_redraw();
        return;
    }
    // The stock tactical handler has no middle-button case. VERA's optional
    // wheel zoom takes a press over the battlefield as its reset.
    if button == MouseButton::Middle {
        if pressed {
            crate::app::input::camera::middle_press_resets_view_distance(
                &state.platform,
                &state.renderer,
                state.frontend.chrome.screen(),
                &mut state.match_state.input,
                state.match_state.match_presentation.sidebar_layout_spec(),
                &state.settings,
            );
        }
        return;
    }
    // MessageList::Input 0x005D4510 ends an open chat edit on the right
    // button, press or release, and leaves the click to the game.
    if button == MouseButton::Right {
        let effects = collect_chat_right_button(
            &state.platform,
            &state.renderer,
            &state.diag,
            &state.frontend,
            &mut state.match_state,
            &state.shell_rules,
            &state.strings,
            &state.settings,
        );
        apply_chat_effects(state, effects);
    }
    if skirmish_spawn_mouse(state, button, pressed) {
        return;
    }
    // Tactical and sidebar clicks read the live world; keep any off-map
    // lookups off the simulation's shared fallback cell.
    let _input = state.process_assets.shared_cell_dummy.detach();
    // VERA `PerFactoryQueues=yes`: the bottom production bar lies over the
    // command bar and takes its own clicks.
    let cursor = (
        state.match_state.input.cursor_x(),
        state.match_state.input.cursor_y(),
    );
    let shift = is_shift_held(&state.match_state.input);
    let tab = state.match_state.match_presentation.sidebar().active_tab();
    let six_tabs = state.match_state.match_presentation.sidebar_layout_spec().six_tabs;
    if let Some(action) = state.match_state.match_presentation.sidebar_mut().per_factory_bar_mut().press(
        cursor,
        button == MouseButton::Left,
        pressed,
        shift,
        tab,
        six_tabs,
        crate::app::match_runtime::frame_pacer::wall_clock_ms(),
    ) {
        if let Some(action) = action {
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            );
            let mut sounds = UiSounds::default();
            let frontend_view = state
                .frontend
                .presentation_view(state.match_state.session_mode());
            per_factory_bar_action(
                &state.platform,
                &mut state.renderer,
                &state.diag,
                frontend_view,
                &mut state.match_state.presentation_mut(),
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
        state.frontend.chrome.shell_route(),
        state.frontend.chrome.screen(),
    );
    let left_sw_frontend = state
        .frontend
        .presentation_view(state.match_state.session_mode());
    let handled_left_sw = pressed
        && handle_left_sw_bar_pointer(
            &state.platform,
            &state.renderer,
            &state.diag,
            left_sw_frontend,
            &mut state.match_state.presentation_mut(),
            left_sw_rules_source,
            &state.shell_rules,
            &state.process_assets,
            &state.strings,
            &mut state.audio.sfx_player,
            &state.settings,
            button,
            pressed,
        );
    if !handled_left_sw
        && pressed
        && !state.platform.capture.map_picture()
        && !state.platform.capture.running()
        && let Some(effects) = chat_box_pointer(
            &state.platform,
            &state.renderer,
            &state.diag,
            &state.frontend,
            &mut state.match_state,
            &state.shell_rules,
            &state.strings,
            &state.settings,
            button,
        )
    {
        apply_chat_effects(state, effects);
        return;
    }
    if !handled_left_sw {
        match chrome_mouse_button(
            &mut state.platform,
            &state.config,
            &mut state.renderer,
            &mut state.diag,
            &mut state.shell_art,
            &mut state.frontend,
            &mut state.dialogs,
            &state.shell_layout,
            &mut state.maps,
            &mut state.match_state,
            &state.shell_rules,
            &state.process_assets,
            &mut state.strings,
            &mut state.audio,
            &mut state.persistence,
            &mut state.settings,
            button,
            pressed,
        ) {
            ChromeRoute::Tactical => {
                // On pointer release, chrome/minimap captures already ran above;
                // swallow non-drag releases over the left bar while letting
                // active tactical/minimap drags release cleanly.
                let swallow_overlay_release = !pressed
                    && !state.platform.capture.map_picture()
                    && !state.platform.capture.running()
                    && state.match_state.input.captured_cursor().is_none()
                    && !state.match_state.input.minimap_press_active()
                    && (state
                        .match_state
                        .messages
                        .chat_box()
                        .hit(
                            state.match_state.input.cursor_x() as i32,
                            state.match_state.input.cursor_y() as i32,
                        )
                        .is_some()
                        || (state.settings.effective_left_sw_bar()
                            && state
                                .match_state
                                .match_presentation
                                .sidebar()
                                .projection()
                                .view()
                                .is_some()
                            && state
                                .match_state
                                .match_presentation
                                .sidebar_mut()
                                .left_sw_bar_mut()
                                .contains_point(
                                    state.match_state.input.cursor_x(),
                                    state.match_state.input.cursor_y(),
                                )));
                if swallow_overlay_release {
                    return;
                }
                let mut sounds = UiSounds::default();
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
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
                            state.frontend.chrome.shell_route(),
                            state.frontend.chrome.screen(),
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
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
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
                            state.frontend.chrome.shell_route(),
                            state.frontend.chrome.screen(),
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
        state.frontend.chrome.shell_route(),
        state.frontend.chrome.screen(),
    );
    let frontend_view = state
        .frontend
        .presentation_view(state.match_state.session_mode());
    crate::app::presentation::sidebar_render::refresh_sidebar_projection(
        &state.platform,
        &state.renderer,
        &state.diag,
        frontend_view,
        &mut state.match_state.presentation_mut(),
        rules_source,
        &state.shell_rules,
        &state.process_assets,
        &state.strings,
        &mut state.audio,
        &state.settings,
    );
}

/// Handle cursor-move behavior while in-game.
///
/// While a minimap press is held the camera does NOT follow (gamemd ignores
/// held minimap motion); the move is swallowed so it can't start a selection
/// drag. Otherwise this updates the unit-selection drag rectangle.
pub(crate) fn handle_cursor_moved_in_game(state: &mut AppState) {
    // Cursor motion reads the live world for hover, action and preview
    // queries; keep any off-map lookups off the simulation's shared fallback cell.
    let _input = state.process_assets.shared_cell_dummy.detach();
    if state.match_state.messages.chat_box_on() {
        // VERA's chat box opens while the game's cursor is over it.
        let x = state.match_state.input.cursor_x() as i32;
        let y = state.match_state.input.cursor_y() as i32;
        let now_ms = state
            .match_state
            .match_diagnostics
            .presentation_now_ms(&state.diag, &state.match_state.sim_runtime);
        state
            .match_state
            .messages
            .chat_box_mut()
            .point_at(x, y, now_ms);
    }
    let rules = crate::app::shell_rules::active_rules(
        crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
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
                state.frontend.chrome.screen(),
                &mut state.dialogs,
                &state.match_state.sim_runtime,
                &mut state.match_state.input,
                &mut state.match_state.match_presentation,
                &mut state.match_state.network_failure,
                &mut sounds,
            );
            play_ui_sounds(
                crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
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
            crate::app::input::connection::cursor_moved(
                &state.platform,
                &state.renderer,
                state.frontend.chrome.screen(),
                &state.match_state.sim_runtime,
                &state.match_state.input,
                &state.match_state.match_presentation,
                &mut state.match_state.session,
                &mut state.match_state.network_wait,
                &mut state.match_state.menus,
                rules,
                &state.strings,
                &mut sounds,
                &state.settings,
            );
            play_ui_sounds(
                crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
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
            crate::app::menus_driver::keyboard_input(
                state,
                crate::app::input::keyboard::KeyboardInput::Move,
            );
            return;
        }
        Some(ModalPage::ShellError | ModalPage::ShellMessageBox) | None => {}
    }
    // An active grip owns the whole drag, including the strip, sidebar
    // and points outside the original panel. Never begin a map band here.
    if state
        .match_state
        .match_presentation
        .unit_panel()
        .control_grabbed()
    {
        let cursor = (
            state.match_state.input.cursor_x(),
            state.match_state.input.cursor_y(),
        );
        if state.match_state.paused() || state.match_state.is_input_locked() {
            state
                .match_state
                .match_presentation
                .cancel_unit_panel_gesture();
        } else {
            state
                .match_state
                .match_presentation
                .unit_panel_motion(cursor);
        }
        state.platform.window.request_redraw();
        return;
    }
    // Floating offline Cheat Panel tracks hover & free dragging before sidebar
    // chrome hover so dragging over the sidebar never flickers sidebar buttons
    // and requests an immediate redraw for silky-smooth motion.
    if !state.match_state.paused()
        && !state.match_state.is_input_locked()
        && !crate::app::input::layout_edit::active(&state.match_state.match_presentation)
    {
        let menu_open = state.match_state.menus.is_open();
        let (input, panel) = state.match_state.input_and_cheat_panel_mut();
        if crate::app::cheat_panel_runtime::pointer_moved(
            &state.renderer,
            state.frontend.chrome.screen(),
            input,
            panel,
            menu_open,
        ) {
            state.platform.window.request_redraw();
            return;
        }
    }
    // A client module's node that holds the pointer (`Draggable`, RFC 0001
    // section 10) takes the whole move: the sidebar under it hovers nothing.
    if crate::app::ui_modules::holds_pointer(&state.match_state.ui_modules)
        && !state.match_state.paused()
        && !state.match_state.is_input_locked()
    {
        crate::app::ui_modules::pointer_moved(
            &state.platform,
            &state.renderer,
            state.frontend.chrome.screen(),
            &mut state.match_state.ui_modules,
            &state.match_state.input,
            &state.match_state.sim_runtime,
            &state.match_state.match_presentation,
            &state.settings,
        );
        state.platform.window.request_redraw();
        return;
    }
    // The chrome's hover and its held button's pushed look follow the
    // cursor (G7, G22 rows 2/3), the layout edit mode included.
    if !state.match_state.paused() {
        let rules_source = crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        );
        let frontend_view = state
            .frontend
            .presentation_view(state.match_state.session_mode());
        crate::app::input::chrome_input::refresh_pointer(
            &state.platform,
            &state.renderer,
            frontend_view,
            &mut state.match_state.presentation_mut(),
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
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        );
        let frontend_view = state
            .frontend
            .presentation_view(state.match_state.session_mode());
        crate::app::input::layout_edit::cursor_moved(
            &state.platform,
            &state.renderer,
            &state.diag,
            frontend_view,
            &mut state.match_state.presentation_mut(),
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
        match state.match_state.menus.in_game_menu() {
            crate::ui::pause_menu::InGameMenuState::SavedGame(_) => {
                crate::app::App::saved_game_input(
                    state,
                    crate::app::shell_saved_games::SavedGameInput::InGamePointer(None),
                );
            }
            menu => {
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                );
                crate::app::menus_driver::in_game_pointer(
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
    crate::app::ui_modules::pointer_moved(
        &state.platform,
        &state.renderer,
        state.frontend.chrome.screen(),
        &mut state.match_state.ui_modules,
        &state.match_state.input,
        &state.match_state.sim_runtime,
        &state.match_state.match_presentation,
        &state.settings,
    );
    // Minimap: gamemd re-centers only on press edges and ignores held motion
    // A finger drag on either Android radar or the browser HUD moves the
    // camera and consumes the release without an order.
    #[cfg(any(
        target_os = "android",
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    ))]
    if state.match_state.input.minimap_press_button() == Some(MouseButton::Left)
        && (cfg!(target_os = "android") || crate::touch_hud::active())
        && state.match_state.input.cursor_from_touch()
        && !state.match_state.is_input_locked()
    {
        state.match_state.input.note_minimap_drag();
        let rules_source = crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        );
        state.match_state.centre_view_from_minimap_cursor(
            &state.platform,
            &mut state.renderer,
            &state.frontend,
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
    if state.match_state.is_input_locked() {
        return;
    }
    let clamped_endpoint = clamp_tactical_drag_endpoint(
        state.match_state.input.cursor_x(),
        state.match_state.input.cursor_y(),
        crate::app::input::camera::tactical_viewport_px(
            &state.platform,
            &state.renderer,
            state.frontend.chrome.screen(),
            state.match_state.match_presentation.sidebar_layout_spec(),
            &state.settings,
        ),
    );

    // VERA formation line: the drag adds to the line, clamped to the
    // battlefield like the band box's corner.
    if state.match_state.input.formation_line().drawing() {
        let world = crate::app::input::camera::screen_point_to_world(
            &state.match_state.input,
            clamped_endpoint.0,
            clamped_endpoint.1,
        );
        state.match_state.input.formation_line_mut().extend(world);
        return;
    }

    // Activation arms the rectangle and nothing else. The call gamemd makes at
    // that moment is a cursor-shape setter, not an unselect — the selection is
    // only replaced on the release, and only when the box caught something.
    // The threshold is measured from the live mouse point. Once active, the
    // rendered/stored endpoint is restricted to the tactical surface.
    let (cx, cy) = state.match_state.input.cursor_position();
    state
        .match_state
        .input
        .selection_state_mut()
        .update_drag_clamped(cx, cy, clamped_endpoint);
}

/// After a draw, put what it settled on at the pointer: the shape it offered,
/// else the `arrow`, else nothing (`Layer::Entry` half of `hardware_cursor`).
pub(crate) fn show_hardware_cursor(
    platform: &mut crate::app::PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    screen: &crate::ui::game_screen::GameScreen,
    match_state: &crate::app::match_runtime::state::MatchState,
    menu_cursor_scale: f32,
    run: &dyn crate::app::RunHost,
    arrow: bool,
) {
    use crate::app::input::hardware_cursor::{CursorFrame, HardwareCursor, Shape, Shown};
    use crate::app::types::CursorId;

    let offered = platform.hardware_cursor.take_offer();
    let next = match offered
        .filter(|offer| offer.on_plane && !arrow)
        .and_then(|offer| {
            let scale = menu_cursor_scale
                * crate::app::input::hardware_cursor::zoom_scale(renderer, screen);
            let backing = platform.window.scale_factor();
            let presentation = &match_state.match_presentation;
            let (art, id, frame) = match offer.frame {
                CursorFrame::Shell => (presentation.shell_cursor()?, CursorId::Default, 0),
                CursorFrame::Battlefield(id, frame) => {
                    (presentation.atlases().software_cursor()?, id, frame)
                }
            };
            let shape = Shape {
                id,
                frame,
                art: art.art_id(),
                scale: scale.to_bits(),
                backing: backing.to_bits(),
            };
            let cursor = &mut platform.hardware_cursor;
            if cursor.has_image(shape) {
                return Some(shape);
            }
            cursor.register_image(
                run.event_loop(),
                shape,
                art.os_image(id, frame, scale),
                backing,
            )
        }) {
        Some(shape) => Shown::Game(shape),
        None if arrow => Shown::Arrow,
        None => Shown::Hidden,
    };
    HardwareCursor::apply(platform, next);
}

fn apply_watch_view_switched(
    platform: &crate::app::PlatformState,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    sfx_player: &mut Option<crate::audio::sfx::SfxPlayer>,
    switched: crate::app::match_runtime::watching::WatchViewSwitched,
) {
    match_state
        .match_presentation
        .sidebar_mut().projection_mut()
        .model
        .reset_cameo_seed();
    match_state.refresh_relation_colors();
    match_state.control.set_sandbox_full_visibility(switched.whole_map);
    let presentation = &mut match_state.match_presentation;
    if let Some(shroud) = presentation.atlases_mut().shroud_buffer_mut() {
        shroud.mark_stale();
    }
    if let Some(minimap) = presentation.radar_mut().minimap_mut() {
        minimap.mark_stale();
    }
    crate::app::presentation::building_anim::set_local_tactical_radar(
        &mut match_state.presentation_mut(),
        sfx_player,
        switched.radar_available,
    );
    platform.window.request_redraw();
}

/// Entry coordinator for a watcher's own keys (Escape/Tab).
pub(crate) fn watching_key(
    platform: &crate::app::PlatformState,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    sfx_player: &mut Option<crate::audio::sfx::SfxPlayer>,
    code: winit::keyboard::KeyCode,
    pressed: bool,
    repeat: bool,
) -> bool {
    let outcome = crate::app::match_runtime::watching::key_parts(
        &mut match_state.sim_runtime,
        &match_state.session,
        match_state.live_network.as_mut(),
        rules_source,
        shell_rules,
        code,
        pressed,
        repeat,
    );
    if let Some(switched) = outcome.switched {
        apply_watch_view_switched(platform, match_state, sfx_player, switched);
    }
    outcome.handled
}

/// Entry coordinator for a watcher's mouse button edges.
pub(crate) fn watching_mouse(
    platform: &crate::app::PlatformState,
    renderer: &mut crate::app::renderer_state::RendererState,
    frontend: &crate::app::frontend::state::FrontendState,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    button: winit::event::MouseButton,
    pressed: bool,
) {
    let over_minimap = crate::app::presentation::sidebar_render::is_cursor_over_minimap(
        platform,
        renderer,
        frontend.chrome.screen(),
        &match_state.sim_runtime,
        &match_state.input,
        &match_state.match_presentation,
        crate::app::shell_rules::active_rules(
            rules_source,
            shell_rules,
            match_state.sim_runtime.rules(),
        ),
        settings,
    );
    let over_battlefield = !over_minimap
        && crate::app::input::camera::cursor_over_battlefield(
            platform,
            renderer,
            frontend.chrome.screen(),
            &match_state.input,
            match_state.match_presentation.sidebar_layout_spec(),
            settings,
        );
    match crate::app::match_runtime::watching::mouse_parts(
        &mut match_state.input,
        over_minimap,
        over_battlefield,
        button,
        pressed,
    ) {
        crate::app::match_runtime::watching::WatchMouseAction::None => {}
        crate::app::match_runtime::watching::WatchMouseAction::CentreRadarAtCursor => {
            match_state.centre_view_from_minimap_cursor(
                platform,
                renderer,
                frontend,
                rules_source,
                shell_rules,
                settings,
            );
        }
        crate::app::match_runtime::watching::WatchMouseAction::ResetViewDistance => {
            crate::app::input::camera::middle_press_resets_view_distance(
                platform,
                renderer,
                frontend.chrome.screen(),
                &mut match_state.input,
                match_state.match_presentation.sidebar_layout_spec(),
                settings,
            );
        }
    }
}

/// Every watcher starts on the observer's sidebar, with the whole map and radar.
pub(crate) fn begin_watching_on_observers_view(
    platform: &crate::app::PlatformState,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    sfx_player: &mut Option<crate::audio::sfx::SfxPlayer>,
) {
    let live_present = match_state.live_network.is_some();
    if let Some(switched) = crate::app::match_runtime::watching::switch_view_parts(
        &mut match_state.sim_runtime,
        &match_state.session,
        live_present,
        rules_source,
        shell_rules,
        crate::app::match_runtime::watching::WatchView::Observer,
    ) {
        apply_watch_view_switched(platform, match_state, sfx_player, switched);
    }
    log::info!(
        "Watching from the observer's view: whole map {}",
        match_state.watching_whole_map()
    );
}

pub(crate) fn begin_replay_observer_view(
    platform: &crate::app::PlatformState,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    sfx_player: &mut Option<crate::audio::sfx::SfxPlayer>,
) {
    let live_present = match_state.live_network.is_some();
    if let Some(switched) = crate::app::match_runtime::watching::switch_view_parts(
        &mut match_state.sim_runtime,
        &match_state.session,
        live_present,
        rules_source,
        shell_rules,
        crate::app::match_runtime::watching::WatchView::ReplayObserver,
    ) {
        apply_watch_view_switched(platform, match_state, sfx_player, switched);
    }
}

/// The mouse wheel over the open chat box scrolls its history; true when the
/// box took it.
pub(crate) fn handle_chat_box_wheel(match_state: &mut MatchState, lines: f32) -> bool {
    if !match_state.messages.chat_box_on() {
        return false;
    }
    let x = match_state.input.cursor_x() as i32;
    let y = match_state.input.cursor_y() as i32;
    let chat_box = match_state.messages.chat_box_mut();
    if chat_box.hit(x, y).is_none() {
        return false;
    }
    chat_box.turn_wheel(lines);
    true
}

/// The experimental chat box's share of a mouse press: what the caller must
/// carry out when the box took it, else `None`. Over the idle box only the input
/// bar takes clicks; the rest of it lets them through to the battlefield.
/// Releases go on to the chrome, which swallows those over the box with the
/// other overlays'.
#[allow(clippy::too_many_arguments)]
fn chat_box_pointer(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    button: MouseButton,
) -> Option<ChatEffects> {
    if !match_state.messages.chat_box_on() {
        return None;
    }
    let x = match_state.input.cursor_x() as i32;
    let y = match_state.input.cursor_y() as i32;
    let Some(hit) = match_state.messages.chat_box().hit(x, y) else {
        // The battlefield's click closes a name's menu and still counts.
        let now_ms = match_state
            .match_diagnostics
            .presentation_now_ms(diag, &match_state.sim_runtime);
        match_state.messages.chat_box_mut().close_menu(now_ms);
        return None;
    };
    if !matches!(button, MouseButton::Left | MouseButton::Right) {
        return Some(ChatEffects::default());
    }
    if hit == crate::ui::chat_box::ChatBoxHit::Bar && button == MouseButton::Left {
        match_state.messages.chat_box_mut().press_bar(y);
        return Some(ChatEffects::default());
    }
    let rules_source = crate::app::shell_rules::RulesSource::of(
        frontend.chrome.shell_route(),
        frontend.chrome.screen(),
    );
    let session_mode = match_state.session_mode();
    let scroll_text = frontend
        .multiplayer_shell_runtime
        .scroll_text(session_mode);
    let mut effects = ChatEffects::default();
    {
        let rules = crate::app::shell_rules::active_rules(
            rules_source,
            shell_rules,
            match_state.sim_runtime.rules(),
        );
        let parts = match_state.match_presentation.selection_parts_mut();
        let mut ctx = crate::app::input::messages::MessageCtx::from_parts(
            platform,
            renderer,
            diag,
            frontend.chrome.screen(),
            scroll_text,
            parts.sidebar_layout_spec,
            &match_state.match_diagnostics,
            &match_state.sim_runtime,
            parts.house_color_map,
            rules,
            &mut match_state.messages,
            settings,
        );
        if button == MouseButton::Right {
            let (wol, buddies) = (frontend.wol.as_ref(), &frontend.wol_buddies);
            let account = &frontend.wol_account;
            chat::box_right_click(&mut ctx, &match_state.session, &hit, (x, y), |name| {
                crate::app::shell_wol::buddies::can_add_in_match(wol, buddies, name, account)
            });
        } else {
            chat::box_pointer(
                &mut ctx,
                &match_state.session,
                strings,
                session_mode,
                hit,
                &mut effects,
            );
        }
    }
    Some(effects)
}

#[cfg(all(test, tests_app_input_d_z))]
mod tests {
    use super::{
        should_clear_held_scroll_keys_on_pause, skirmish_ai_houses,
        suppress_key_during_chrono_screen,
    };

    #[test]
    fn slash_ai_list_and_targets_use_the_stored_name_for_repeated_houses() {
        use crate::sim::house_state::{HouseDifficulty, HouseState};
        use crate::sim::world::Simulation;

        let mut sim = Simulation::new();
        let first = sim.intern("GDI");
        let duplicate = sim.intern("\0HOUSE:1:GDI");
        let mut first_house = HouseState::new(first, 0, None, false, 1000, 10);
        first_house.set_difficulty_for_test(HouseDifficulty::Easy);
        sim.houses_mut_for_test().register(first_house);
        let mut second = HouseState::new(duplicate, 0, None, false, 1000, 10);
        second.initialize_scenario_name("GDI");
        second.set_difficulty_for_test(HouseDifficulty::Hard);
        sim.houses_mut_for_test().register(second);

        let houses = skirmish_ai_houses(&sim);
        assert_eq!(
            houses,
            vec![
                ("GDI".to_owned(), "GDI".to_owned(), HouseDifficulty::Easy),
                (
                    "\0HOUSE:1:GDI".to_owned(),
                    "GDI".to_owned(),
                    HouseDifficulty::Hard
                ),
            ]
        );
    }

    #[test]
    fn mac_delete_requires_a_selected_beacon_and_leaves_text_edits_alone() {
        use crate::app::input::hotkeys::{HotkeyFallback, HotkeyResolution};
        use crate::app::match_runtime::beacons::BeaconManager;
        use crate::app::types::InGameKeyEdge;
        use winit::event::ElementState;
        use winit::keyboard::{Key, KeyCode, KeyLocation, ModifiersState, NamedKey};

        let key = Key::Named(NamedKey::Backspace);
        let mut edge = InGameKeyEdge {
            physical: KeyCode::Backspace,
            logical: &key,
            unmodified: &key,
            location: KeyLocation::Standard,
            state: ElementState::Pressed,
            repeat: false,
            text: None,
        };
        let plain = ModifiersState::empty();
        let mut beacons = BeaconManager::default();
        let slot = beacons.store(0, [128, 128, 0], None).unwrap();
        assert_eq!(super::mac_beacon_delete(&edge, plain, false, &beacons), None);
        beacons.set_selected(0, slot);
        let resolve = |edge: &InGameKeyEdge<'_>, modifiers, editing| {
            super::mac_beacon_delete(edge, modifiers, editing, &beacons)
        };
        // The general Delete command can remove a retained planning waypoint.
        assert_eq!(
            resolve(&edge, plain, false),
            Some(HotkeyResolution::Fallback(
                HotkeyFallback::DeleteSelectedBeacon
            ))
        );
        assert_eq!(resolve(&edge, plain, true), None);
        assert_eq!(resolve(&edge, ModifiersState::CONTROL, false), None);
        edge.repeat = true;
        assert_eq!(resolve(&edge, plain, false), None);
        edge.repeat = false;
        edge.state = ElementState::Released;
        assert_eq!(resolve(&edge, plain, false), None);
        edge.state = ElementState::Pressed;
        edge.logical = &Key::Named(NamedKey::Enter);
        assert_eq!(resolve(&edge, plain, false), None);
    }

    #[test]
    fn clear_held_scroll_keys_on_pause_switch_honors_default_no_and_npatch() {
        use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};

        assert!(
            should_clear_held_scroll_keys_on_pause(None),
            "no active rules defaults to clearing held scroll keys on pause"
        );
        let default_rules = RuleSet::from_ini(&IniFile::from_str("[General]\n")).unwrap();
        assert!(should_clear_held_scroll_keys_on_pause(Some(&default_rules)));

        let mut stock_rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nClearHeldScrollKeysOnPause=no\n",
        ))
        .unwrap();
        assert!(!should_clear_held_scroll_keys_on_pause(Some(&stock_rules)));

        stock_rules.set_npatch_fixes_for_test(true);
        assert!(should_clear_held_scroll_keys_on_pause(Some(&stock_rules)));
    }

    #[test]
    fn chrono_screen_suppresses_escape_and_keys_while_releasing_held_keys() {
        use crate::app::input::state::MatchInputState;
        use winit::keyboard::KeyCode;

        let mut input = MatchInputState::new(Default::default());
        assert!(!suppress_key_during_chrono_screen(
            false,
            true,
            KeyCode::Escape,
            &mut input
        ));

        input.press_held_key(KeyCode::Escape);
        input.press_held_key(KeyCode::ArrowUp);
        assert!(input.is_key_held(KeyCode::Escape));
        assert!(input.is_key_held(KeyCode::ArrowUp));

        // While chrono screen is active, presses (including Escape) are suppressed
        // and releases still clear held-key state.
        assert!(suppress_key_during_chrono_screen(
            true,
            true,
            KeyCode::Escape,
            &mut input
        ));
        assert!(input.is_key_held(KeyCode::Escape));
        assert!(suppress_key_during_chrono_screen(
            true,
            false,
            KeyCode::Escape,
            &mut input
        ));
        assert!(!input.is_key_held(KeyCode::Escape));
        assert!(suppress_key_during_chrono_screen(
            true,
            false,
            KeyCode::ArrowUp,
            &mut input
        ));
        assert!(!input.is_key_held(KeyCode::ArrowUp));
    }
}
