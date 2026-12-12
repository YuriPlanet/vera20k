// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Entry-layer driver for LAN lobby lifecycle, input, polling, and step
//! transitions (`Layer::Entry`).

use crate::app::frontend::shell_transition::{self, ShellSlideKind};
use crate::app::match_runtime::session::NetworkRoomReturn;
use crate::app::shell_lan::{self, CANCEL, LanLobbyStep, OK};
use crate::app::ui_sound::{UiSound, UiSounds, play_ui_sounds};
use crate::app::{App, AppState};
use crate::ui::lan_shell::{GAMES, LanChatLine, OBSERVER_IMAGE, OBSERVER_TOGGLE, PLAYERS};
use crate::ui::multiplayer_setup::SetupFlavor;
use crate::ui::shell::page::PageEvent;
use crate::util::time::Instant;
use winit::event::{KeyEvent, MouseButton};
use winit::keyboard::{KeyCode, PhysicalKey};

fn flush_sounds(state: &mut AppState, sounds: UiSounds) {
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

fn sync_gui(state: &mut AppState) {
    shell_lan::sync_gui(
        &state.renderer,
        state.frontend.chrome.screen(),
        state.frontend.multiplayer_shell_runtime.lan_observer(),
        &mut state.frontend.lan,
        &mut state.dialogs,
        &state.shell_layout,
    );
}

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

/// Called only after BB's ordinary teardown slide finishes.
pub(crate) fn commit_lan_back(state: &mut AppState) {
    shell_lan::commit_lan_back(
        &mut state.frontend.chrome,
        &mut state.frontend.main_menu,
        &mut state.frontend.multiplayer_shell_runtime,
        &mut state.frontend.lan,
        &mut state.dialogs,
        &mut state.match_state.lan_service,
        state.match_state.live_network.as_mut(),
        &mut state.match_state.session,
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
            commit_lan_create(state, observe);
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

pub(crate) fn commit_lan_create(state: &mut AppState, observe: bool) {
    crate::app::lan_service::force_presence(state.match_state.lan_service.as_mut());
    state.frontend.lan = None;
    super::setup::open_host_setup(state, observe);
}

/// Execute a plain-data [`LanLobbyStep`] produced by `shell_lan` (`Layer::Pages`).
pub(crate) fn apply_step(state: &mut AppState, step: LanLobbyStep) {
    match step {
        LanLobbyStep::Back => {
            App::leave_shell_dialog(state, ShellSlideKind::LanLobby, commit_lan_back)
        }
        LanLobbyStep::Create { observe } => {
            App::leave_shell_dialog(state, ShellSlideKind::LanLobby, move |state| {
                commit_lan_create(state, observe);
            })
        }
        LanLobbyStep::JoinAccepted(accepted) => {
            App::leave_shell_dialog(state, ShellSlideKind::LanLobby, move |state| {
                super::setup::open_joined_setup(
                    state,
                    accepted.local,
                    accepted.observer_row,
                    SetupFlavor::Lan,
                );
            })
        }
    }
}

fn dispatch_action(state: &mut AppState, action: crate::ui::lan_shell::LanLobbyAction) {
    let mut sounds = UiSounds::default();
    let session_mode = state.match_state.session_mode();
    let route = state.frontend.chrome.shell_route();
    let screen = state.frontend.chrome.screen().clone();
    let step = {
        let mut targets = shell_lan::ChatTargets {
            route,
            lan: Some(&mut state.frontend.lan),
            multiplayer_setup: &mut state.frontend.multiplayer_setup,
            wol: &mut state.frontend.wol,
        };
        shell_lan::dispatch(
            &state.platform,
            &state.renderer,
            &screen,
            &mut targets,
            &mut state.frontend.multiplayer_shell_runtime,
            &state.frontend.room_prefs,
            &mut state.dialogs,
            &state.shell_layout,
            &mut state.match_state.lan_service,
            &mut state.match_state.session,
            session_mode,
            &state.strings,
            &mut sounds,
            action,
        )
    };
    flush_sounds(state, sounds);
    if let Some(step) = step {
        apply_step(state, step);
    }
}

pub(crate) fn key(state: &mut AppState, event: &KeyEvent) {
    if event.state.is_pressed()
        && !shell_transition::blocks_shell_input(&state.frontend.slide_context(), &state.exit)
    {
        let code = match event.physical_key {
            PhysicalKey::Code(code) => Some(code),
            _ => None,
        };
        key_press(state, code, event.text.as_deref());
    }
}

pub(crate) fn key_press(state: &mut AppState, code: Option<KeyCode>, text: Option<&str>) {
    if state.frontend.lan.is_none() {
        return;
    }
    // The Create box and the notice take the keys through their buttons.
    if shell_lan::modal_or_creating(state.frontend.lan.as_ref()) {
        if let Some(key) = code.and_then(|code| crate::ui::shell::controller::gui_key(code, false))
        {
            sync_gui(state);
            state.dialogs.on_input(vera20k_gui::InputEvent::Key(key));
            handle_events(state);
        }
        return;
    }
    // 614B30 consumes Escape in either NewEdit; BB command 2 is not sent.
    if code == Some(KeyCode::Escape) {
        return;
    }
    sync_gui(state);
    let actions = shell_lan::key_actions(&mut state.frontend.lan, &mut state.dialogs, code, text);
    for action in actions {
        dispatch_action(state, action);
    }
}

pub(crate) fn cursor_moved(state: &mut AppState) {
    sync_gui(state);
    let (x, y) = state.match_state.input.cursor_px();
    state.dialogs.on_pointer_move(x, y);
    handle_events(state);
}

pub(crate) fn mouse(state: &mut AppState, button: MouseButton, pressed: bool) {
    if button != MouseButton::Left
        || shell_transition::blocks_shell_input(&state.frontend.slide_context(), &state.exit)
    {
        return;
    }
    sync_gui(state);
    let (x, y) = state.match_state.input.cursor_px();
    // VERA's send key: a platform without Enter sends from the chat box.
    if pressed
        && shell_lan::layout(&state.renderer.gpu, state.shell_layout.wide())
            .with_touch_send(state.platform.touch_send())
            .chat_send()
            .is_some_and(|rect| rect.contains(x, y))
    {
        key_press(state, Some(KeyCode::Enter), None);
        return;
    }
    let controller = &mut state.dialogs;
    if !pressed {
        controller.on_pointer_up(x, y);
        return handle_events(state);
    }
    // A press on an edit focuses it; one on the observer box or image
    // toggles it.
    controller.on_pointer_down(x, y);
    handle_events(state);
}

/// The widgets' events of the last input, in order: each control's cue,
/// then what it does.
fn handle_events(state: &mut AppState) {
    // The games and players lists play their own GenericClick.
    let mut sounds = UiSounds::default();
    let events =
        crate::app::shell_main_menu::shell_page_events(&mut state.dialogs, &mut sounds, false);
    flush_sounds(state, sounds);
    if events.is_empty() {
        return;
    }
    let creating = state
        .frontend
        .lan
        .as_ref()
        .is_some_and(|runtime| runtime.creating());
    for event in events {
        match event {
            PageEvent::Activated(OK | CANCEL) if creating => {
                let screen = state.frontend.chrome.screen().clone();
                let step = shell_lan::close_create_box(
                    &state.renderer,
                    &screen,
                    &state.frontend.multiplayer_shell_runtime,
                    &mut state.frontend.room_prefs,
                    &mut state.frontend.lan,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &mut state.match_state.session,
                    event == PageEvent::Activated(OK),
                );
                if let Some(step) = step {
                    apply_step(state, step);
                }
            }
            PageEvent::Activated(OK) => {
                shell_lan::acknowledge(&mut state.frontend.lan, &mut state.dialogs)
            }
            PageEvent::Activated(id)
            | PageEvent::Toggled(id @ (OBSERVER_TOGGLE | OBSERVER_IMAGE), _) => {
                let mut sounds = UiSounds::default();
                let session_mode = state.match_state.session_mode();
                let route = state.frontend.chrome.shell_route();
                let screen = state.frontend.chrome.screen().clone();
                let step = {
                    let mut targets = shell_lan::ChatTargets {
                        route,
                        lan: Some(&mut state.frontend.lan),
                        multiplayer_setup: &mut state.frontend.multiplayer_setup,
                        wol: &mut state.frontend.wol,
                    };
                    shell_lan::lobby_command(
                        &state.platform,
                        &state.renderer,
                        &screen,
                        &mut targets,
                        &mut state.frontend.multiplayer_shell_runtime,
                        &state.frontend.room_prefs,
                        &mut state.dialogs,
                        &state.shell_layout,
                        &mut state.match_state.lan_service,
                        &mut state.match_state.session,
                        session_mode,
                        &state.strings,
                        &mut sounds,
                        id,
                    )
                };
                flush_sounds(state, sounds);
                if let Some(step) = step {
                    apply_step(state, step);
                }
            }
            // A second press in time joins the selected game.
            PageEvent::Selected(GAMES, row) | PageEvent::DoubleClicked(GAMES, row) => {
                let observer = state.frontend.multiplayer_shell_runtime.lan_observer();
                let double_click = matches!(event, PageEvent::DoubleClicked(..));
                let actions = shell_lan::select_games_row(
                    &mut state.frontend.lan,
                    row as usize,
                    double_click,
                    observer,
                );
                if state.frontend.lan.is_none() {
                    continue;
                }
                for action in actions {
                    dispatch_action(state, action);
                }
                flush_sounds(state, UiSound::GenericClick.into());
            }
            // A double-click's second press only notifies LBN_DBLCLK
            // (0x0061A904..0x0061A945), which this dialog ignores.
            // RESIDUAL: native also focuses the list (SetFocus, 0x0061A9CB),
            // which would stop chat typing; VERA keeps chat focus, as for the
            // games list.
            PageEvent::Selected(PLAYERS, row) => {
                if shell_lan::select_players_row(&mut state.frontend.lan, row as usize) {
                    flush_sounds(state, UiSound::GenericClick.into());
                }
            }
            _ => {}
        }
    }
}

/// Service timeout and the lists' scrollbar repeats; the caller schedules
/// the earliest returned deadline alongside the existing shell timers.
pub(crate) fn poll(state: &mut AppState) -> Option<Instant> {
    if state.frontend.lan.is_none() {
        return None;
    }
    let mut sounds = UiSounds::default();
    let session_mode = state.match_state.session_mode();
    let deadline = {
        let mut targets = state.frontend.chat_targets();
        shell_lan::poll_pending_join(
            &state.renderer,
            &mut targets,
            &mut state.dialogs,
            &state.shell_layout,
            &state.match_state.session,
            session_mode,
            &state.strings,
            &mut sounds,
        )
    };
    flush_sounds(state, sounds);
    if state.frontend.lan.is_none() {
        return None;
    }
    if !shell_lan::on_top(&state.dialogs) {
        return deadline;
    }
    let repeat = state.dialogs.poll();
    handle_events(state);
    deadline.into_iter().chain(repeat).min()
}
