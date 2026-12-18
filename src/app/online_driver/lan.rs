// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Entry-layer driver for LAN lobby lifecycle, input, polling, and step
//! transitions (`Layer::Entry`).

use crate::app::frontend::shell_transition::{self, ShellSlideKind};
use crate::app::match_runtime::session::NetworkRoomReturn;
use crate::app::shell_lan::{self, ChatTargets, LanEffect, LanInput, LanLobbyStep, LanSurface};
use crate::app::shell_rules::active_rules;
use crate::app::ui_sound::play_ui_sounds;
use crate::app::{App, AppState};
use crate::ui::lan_shell::LanChatLine;
use crate::ui::multiplayer_setup::SetupFlavor;
use crate::util::time::Instant;
use winit::event::{KeyEvent, MouseButton};
use winit::keyboard::KeyCode;

/// Enter the LAN lobby page (`0xBB`).
pub(crate) fn open_lan_lobby(state: &mut AppState) {
    let session_mode = state.match_state.session_mode();
    shell_lan::open_lan_lobby(
        &state.platform,
        &state.renderer,
        &mut state.shell_art,
        &mut state.frontend.chrome,
        &mut state.frontend.main_menu,
        &mut state.frontend.skirmish_shell_state,
        &mut state.frontend.multiplayer_shell_runtime,
        &mut state.frontend.lan,
        &mut state.frontend.multiplayer_setup,
        &mut state.frontend.wol,
        &mut state.dialogs,
        &state.shell_layout,
        &mut state.match_state.lan_service,
        &mut state.match_state.session,
        session_mode,
        &mut state.match_state.sim_runtime,
        &mut state.shell_rules,
        &mut state.process_assets,
        &state.strings,
        &mut state.audio.sfx_player,
        &mut state.settings,
        &state.random,
    );
}

/// After a match: a new BB as always, which the host of VERA's room leaves at
/// once for the same room again, and where its guests wait to join it.
pub(crate) fn reopen_lan_room(state: &mut AppState) {
    let rematch = state.match_state.session.take_network_room_return();
    open_lan_lobby(state);
    if state.frontend.lan.is_none() {
        return;
    }
    match rematch {
        NetworkRoomReturn::LanHost
            if !crate::app::lan_service::unavailable(
                state.platform.capture.running(),
                state.match_state.lan_service.as_ref(),
            ) =>
        {
            let observe = state
                .frontend
                .multiplayer_shell_runtime
                .lan_create_observer();
            leave(state, LanLobbyStep::Create { observe });
        }
        NetworkRoomReturn::LanGuest { host, game_id, .. } => {
            let text = crate::i18n::tr_fill("VERA:LanWaitingForHost", &[("host", &host)]);
            state
                .match_state
                .session
                .wait_for_lan_room(host, game_id, Instant::now());
            let session_mode = state.match_state.session_mode();
            let mut targets = state.frontend.chat_targets();
            shell_lan::append_chat(
                &state.renderer,
                &mut targets,
                &mut state.dialogs,
                &state.shell_layout,
                &state.match_state.session,
                session_mode,
                LanChatLine {
                    text: text.encode_utf16().collect(),
                    color: u32::MAX,
                },
            );
        }
        _ => {}
    }
}

/// Slide BB out for `step`, then take it.
pub(crate) fn apply_step(state: &mut AppState, step: LanLobbyStep) {
    App::leave_shell_dialog(state, ShellSlideKind::LanLobby, move |state| {
        leave(state, step);
    });
}

/// BB has slid out for `step`: back to the main menu, or into a room.
fn leave(state: &mut AppState, step: LanLobbyStep) {
    match step {
        LanLobbyStep::Back => shell_lan::commit_lan_back(
            &mut state.frontend.chrome,
            &mut state.frontend.main_menu,
            &mut state.frontend.multiplayer_shell_runtime,
            &mut state.frontend.lan,
            &mut state.dialogs,
            &mut state.match_state.lan_service,
            state.match_state.live_network.as_mut(),
            &mut state.match_state.session,
        ),
        LanLobbyStep::Create { observe } => {
            crate::app::lan_service::force_presence(state.match_state.lan_service.as_mut());
            state.frontend.lan = None;
            super::setup::open_host_setup(state, observe);
        }
        LanLobbyStep::JoinAccepted(accepted) => {
            super::setup::open_joined_setup(
                state,
                accepted.local,
                accepted.observer_row,
                SetupFlavor::Lan,
            );
        }
    }
}

/// Route one input to BB and do what it asks, in order. A poll returns the
/// earliest deadline for the host's shell timers.
pub(crate) fn route(state: &mut AppState, input: LanInput<'_>) -> Option<Instant> {
    let surface = LanSurface {
        screen: state.frontend.chrome.screen().clone(),
        session_mode: state.match_state.session_mode(),
        pointer: state.match_state.input.cursor_px(),
        blocked: shell_transition::blocks_shell_input(&state.frontend.slide_context(), &state.exit),
    };
    let frontend = &mut state.frontend;
    let output = shell_lan::input(
        &state.platform,
        &state.renderer,
        ChatTargets {
            route: frontend.chrome.shell_route(),
            lan: Some(&mut frontend.lan),
            multiplayer_setup: &mut frontend.multiplayer_setup,
            wol: &mut frontend.wol,
        },
        &mut frontend.multiplayer_shell_runtime,
        &mut frontend.room_prefs,
        &mut state.dialogs,
        &state.shell_layout,
        &mut state.match_state.lan_service,
        &mut state.match_state.session,
        &state.strings,
        &surface,
        input,
    );
    for effect in output.effects {
        match effect {
            LanEffect::Play(sounds) => play_ui_sounds(
                active_rules(
                    state.frontend.chrome.rules_source(),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                ),
                state.process_assets.audio_catalog(),
                &mut state.audio.sfx_player,
                sounds,
            ),
            LanEffect::Step(step) => apply_step(state, step),
        }
    }
    output.deadline
}

/// The clock's turn: the join timeout and the lists' scrollbar repeats.
pub(crate) fn poll(state: &mut AppState) -> Option<Instant> {
    route(state, LanInput::Poll)
}

pub(crate) fn key(state: &mut AppState, event: &KeyEvent) {
    route(state, LanInput::Key(event));
}

pub(crate) fn key_press(state: &mut AppState, code: Option<KeyCode>, text: Option<&str>) {
    route(state, LanInput::Press(code, text));
}

pub(crate) fn cursor_moved(state: &mut AppState) {
    route(state, LanInput::Move);
}

pub(crate) fn mouse(state: &mut AppState, button: MouseButton, pressed: bool) {
    route(state, LanInput::Button(button, pressed));
}
