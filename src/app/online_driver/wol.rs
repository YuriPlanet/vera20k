// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Entry-layer driver for Westwood Online / VERA20K Online pages, service
//! events, input routing, and shell-dialog slides (`Layer::Entry`).

use crate::app::frontend::shell_transition::{self, ShellSlideKind};
use crate::app::input::precedence::{self, ScreenPage};
use crate::app::shell_route::ShellRoute;
use crate::app::shell_wol::leaf::Pointer;
use crate::app::shell_wol::{
    self, WolEffects, WolProvider, WolRuntime, WolServiceEvent, WolShellOwners, WolSlide,
};
use crate::app::ui_sound::play_ui_sounds;
use crate::app::{App, AppState};
use crate::util::time::Instant;
use winit::keyboard::KeyCode;

/// What reaches the online pages: the pointer, a key, BACK, the clock, a
/// service event, or a step the shell or a page asks for.
pub(crate) enum WolCall<'a> {
    Pointer(Pointer),
    /// A key, pressed or released, with its text.
    Key {
        code: Option<KeyCode>,
        pressed: bool,
        text: Option<&'a str>,
    },
    /// A key for the chat lobby's edits, from the input method. While the
    /// shell holds its input it does nothing.
    #[cfg(not(target_os = "android"))]
    LobbyKey(Option<KeyCode>, Option<&'a str>),
    /// Android's BACK: whether a page took it.
    #[cfg(target_os = "android")]
    Back,
    /// The wait box's reveal timer and the login drop list's scroll repeats.
    Poll,
    Service(WolServiceEvent),
    /// The online service refused request `id` with `code`.
    RequestFailed { id: u64, code: u32 },
    OpenWelcome(Option<WolProvider>),
    OpenLobby { postmatch: bool },
    ReenterAfterMatch,
    StartAborted,
    QuickMatchStartAborted,
    /// A page's slide-out has run: what it leads to.
    Commit(WolSlide),
}

/// What [`route`] answers: for the clock, the earliest deadline for the
/// host's shell timers; for BACK, whether a page took it.
#[derive(Default)]
pub(crate) struct WolReply {
    pub(crate) deadline: Option<Instant>,
    #[cfg(target_os = "android")]
    pub(crate) taken: bool,
}

/// Route one call to the online pages and do what it asks, in order: lend
/// the pages' owners once, then post in-match rows, play the cues, and
/// leave the visit, the room or the page as the effects say.
pub(crate) fn route(state: &mut AppState, call: WolCall<'_>) -> WolReply {
    let mut reply = WolReply::default();
    let call = match call {
        WolCall::RequestFailed { id, code } => {
            let session_mode = state.match_state.session_mode();
            let mut targets = state.frontend.chat_targets();
            match shell_wol::lobby::online_request_failed(
                &mut targets,
                &mut state.dialogs,
                &state.shell_layout,
                &state.match_state.session,
                session_mode,
                &state.renderer,
                id,
                code,
            ) {
                Some(event) => WolCall::Service(event),
                None => return reply,
            }
        }
        call => call,
    };
    let blocked = shell_transition::blocks_shell_input(&state.frontend.slide_context(), &state.exit);
    #[cfg(not(target_os = "android"))]
    if blocked && matches!(call, WolCall::LobbyKey(..)) {
        return reply;
    }
    let takes_input = matches!(call, WolCall::Poll | WolCall::Service(_))
        && !blocked
        && precedence::route_page(&state.frontend, &state.saved_games, &state.movies)
            == ScreenPage::Wol;
    let session_mode = state.match_state.session_mode();
    let cursor_px = state.match_state.input.cursor_px();
    let mut effects = WolEffects::default();
    let frontend = &mut state.frontend;
    let mut owners = WolShellOwners {
        chrome: &mut frontend.chrome,
        main_menu: &mut frontend.main_menu,
        skirmish_shell_state: &mut frontend.skirmish_shell_state,
        skirmish_aux: &mut frontend.skirmish_aux,
        multiplayer_shell_runtime: &mut frontend.multiplayer_shell_runtime,
        wol: &mut frontend.wol,
        launcher_sign_in: &frontend.launcher_sign_in,
        wol_account: &mut frontend.wol_account,
        lan: &mut frontend.lan,
        network_setup_protocol: &mut frontend.network_setup_protocol,
        multiplayer_setup: &mut frontend.multiplayer_setup,
        room_prefs: &mut frontend.room_prefs,
        wol_art: &mut frontend.wol_art,
        wol_buddies: &mut frontend.wol_buddies,
        wol_lobby_globals: &mut frontend.wol_lobby_globals,
        wol_preferences: &mut frontend.wol_preferences,
        login_info: &mut frontend.login_info,
        mods: &frontend.mods,
    };
    let mut rt = WolRuntime {
        platform: &mut state.platform,
        config: &state.config,
        renderer: &state.renderer,
        shell_art: &mut state.shell_art,
        dialogs: &mut state.dialogs,
        shell_layout: &state.shell_layout,
        maps: &state.maps,
        session: &mut state.match_state.session,
        session_mode,
        sim_runtime: &mut state.match_state.sim_runtime,
        lan_service: &mut state.match_state.lan_service,
        shell_rules: &mut state.shell_rules,
        process_assets: &mut state.process_assets,
        strings: &state.strings,
        settings: &mut state.settings,
        audio: &mut state.audio,
        random: &mut state.random,
        cursor_px,
    };
    let (owners, rt, fx) = (&mut owners, &mut rt, &mut effects);
    match call {
        WolCall::Pointer(pointer) => {
            shell_wol::wol_pointer(owners, rt, fx, &state.match_state.input, blocked, pointer);
        }
        WolCall::Key {
            code,
            pressed,
            text,
        } => shell_wol::wol_key(owners, rt, fx, blocked, code, pressed, text),
        #[cfg(not(target_os = "android"))]
        WolCall::LobbyKey(code, text) => shell_wol::lobby::key_press(owners, rt, fx, code, text),
        #[cfg(target_os = "android")]
        WolCall::Back => reply.taken = shell_wol::back_pressed(owners, rt, fx),
        WolCall::Poll => reply.deadline = shell_wol::poll_ui(owners, rt, fx, takes_input),
        WolCall::Service(event) => {
            shell_wol::service::service_event(owners, rt, fx, takes_input, event);
        }
        // Answered above, as the service event it makes.
        WolCall::RequestFailed { .. } => {}
        WolCall::OpenWelcome(provider) => {
            shell_wol::open_wol_welcome_page(owners, rt, fx, provider);
        }
        WolCall::OpenLobby { postmatch } => shell_wol::open_lobby(owners, rt, fx, postmatch),
        WolCall::ReenterAfterMatch => {
            shell_wol::reenter_after_match(owners, rt, fx, &state.external_launch);
        }
        WolCall::StartAborted => shell_wol::start_aborted(owners, rt, fx),
        WolCall::QuickMatchStartAborted => shell_wol::quick_match::start_aborted(owners, rt, fx),
        WolCall::Commit(slide) => commit_slide(owners, rt, fx, slide),
    }
    if !effects.in_match_rows.is_empty() || effects.in_match_connection_lost {
        let rules_source = state.frontend.chrome.rules_source();
        let mut ctx = state.match_state.message_ctx(
            &mut state.platform,
            &state.renderer,
            &state.diag,
            &state.frontend,
            rules_source,
            &state.shell_rules,
            &state.settings,
        );
        for row in &effects.in_match_rows {
            crate::app::input::messages::post_wol_row(&mut ctx, &mut effects.sounds, row);
        }
        if effects.in_match_connection_lost {
            crate::app::input::messages::post_wol_connection_lost(
                &mut ctx,
                &state.strings,
                &mut effects.sounds,
            );
        }
    }
    let slide = effects.take_slide();
    play_ui_sounds(
        crate::app::shell_rules::active_rules(
            state.frontend.chrome.rules_source(),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        ),
        state.process_assets.audio_catalog(),
        &mut state.audio.sfx_player,
        effects.sounds,
    );
    if effects.return_from_wol {
        App::return_from_wol(state);
        return reply;
    }
    if let Some(dialog) = effects.leave_setup {
        App::leave_network_setup_dialog(state, dialog);
    }
    if let Some(slide) = slide {
        App::leave_shell_dialog(state, slide_kind(&slide), move |state| {
            route(state, WolCall::Commit(slide));
        });
    }
    reply
}

fn slide_kind(slide: &WolSlide) -> ShellSlideKind {
    match slide {
        WolSlide::WelcomeToMainMenu | WolSlide::WelcomeMode(_) => ShellSlideKind::WolWelcome,
        WolSlide::LoginClose(_) => ShellSlideKind::WolLogin,
        WolSlide::MyInfoClose(_) => ShellSlideKind::WolMyInformation,
        WolSlide::OptionsClose(_) | WolSlide::OptionsOpenSound => ShellSlideKind::WolOptions,
        WolSlide::SoundBack => ShellSlideKind::WolSoundOptions,
        WolSlide::AutoLogin(_) => ShellSlideKind::WolAutoLoginQuery,
        WolSlide::AddBuddy { .. } => ShellSlideKind::WolAddBuddyQuery,
        WolSlide::Locale(_) => ShellSlideKind::WolLocale,
        WolSlide::BuddyClose(_) => ShellSlideKind::WolBuddyList,
        WolSlide::LobbyBack
        | WolSlide::LobbyOptions
        | WolSlide::LobbyRunnerSwitch(_)
        | WolSlide::LobbyHide
        | WolSlide::LobbyCreate { .. } => ShellSlideKind::WolLobby,
    }
}

/// What a page's slide-out leads to.
fn commit_slide(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
    slide: WolSlide,
) {
    match slide {
        WolSlide::WelcomeToMainMenu => effects.return_from_wol = true,
        WolSlide::WelcomeMode(mode) => shell_wol::commit_wol_action(owners, rt, effects, mode),
        WolSlide::LoginClose(result) => {
            shell_wol::commit_wol_login_close(owners, rt, effects, result);
        }
        WolSlide::MyInfoClose(control) => {
            shell_wol::my_info::commit_close(owners, rt, effects, control);
        }
        WolSlide::OptionsClose(staged) => shell_wol::options::commit_close(
            owners.wol.as_mut(),
            owners.wol_art,
            owners.wol_preferences,
            owners.multiplayer_shell_runtime,
            rt.dialogs,
            rt.config.game_config(),
            rt.settings,
            rt.audio,
            staged,
        ),
        WolSlide::OptionsOpenSound => shell_wol::options::commit_open_sound(
            owners.wol.as_mut(),
            owners.wol_art,
            rt.dialogs,
            rt.shell_layout,
            rt.process_assets,
            rt.strings,
            rt.renderer,
            rt.settings,
            rt.audio,
        ),
        WolSlide::SoundBack => shell_wol::options::commit_sound_back(
            owners.wol.as_mut(),
            owners.wol_art,
            rt.dialogs,
            rt.strings,
            &rt.renderer.gpu,
            rt.settings,
            rt.audio,
        ),
        WolSlide::AutoLogin(answer) => {
            shell_wol::persona::commit_auto_login(owners, rt, effects, answer);
        }
        WolSlide::AddBuddy { yes, ask_again } => {
            shell_wol::persona::commit_add_buddy(owners, rt, effects, yes, ask_again);
        }
        WolSlide::Locale(locale) => shell_wol::persona::commit_locale(owners, rt, effects, locale),
        WolSlide::BuddyClose(control) => shell_wol::buddy::commit_close(owners, rt, effects, control),
        WolSlide::LobbyBack => shell_wol::lobby::commit_back(owners, rt, effects),
        WolSlide::LobbyOptions => shell_wol::options::commit_open(
            owners.wol.as_mut(),
            owners.wol_art,
            owners.wol_preferences,
            rt.dialogs,
            rt.shell_layout,
            rt.process_assets,
            rt.strings,
            rt.renderer,
            rt.settings,
            rt.audio,
        ),
        WolSlide::LobbyRunnerSwitch(mode) => {
            shell_wol::lobby::commit_runner_switch(owners, rt, effects, mode);
        }
        WolSlide::LobbyHide => shell_wol::lobby::commit_hide(owners, rt, effects),
        WolSlide::LobbyCreate { observe } => {
            shell_wol::lobby::commit_create(owners, rt, effects, observe);
        }
    }
}

pub(crate) fn poll_ui(state: &mut AppState) -> Option<Instant> {
    route(state, WolCall::Poll).deadline
}

pub(crate) fn service_event(state: &mut AppState, event: WolServiceEvent) {
    route(state, WolCall::Service(event));
}

pub(crate) fn start_aborted(state: &mut AppState) {
    route(state, WolCall::StartAborted);
}

pub(crate) fn quick_match_start_aborted(state: &mut AppState) {
    route(state, WolCall::QuickMatchStartAborted);
}

#[cfg(not(target_os = "android"))]
pub(crate) fn lobby_key_press(state: &mut AppState, code: Option<KeyCode>, text: Option<&str>) {
    route(state, WolCall::LobbyKey(code, text));
}

pub(crate) fn online_request_failed(state: &mut AppState, id: u64, code: u32) {
    route(state, WolCall::RequestFailed { id, code });
}

impl App {
    pub(crate) fn open_wol_welcome_page(
        state: &mut AppState,
        capture_provider: Option<WolProvider>,
    ) {
        route(state, WolCall::OpenWelcome(capture_provider));
    }

    pub(crate) fn return_from_wol(state: &mut AppState) {
        crate::util::android_credentials::cancel();
        crate::util::android_credentials::clear_loaded();
        crate::util::android_autofill::cancel();
        crate::app::shell_wol_driver::leave_visit(
            &mut state.frontend,
            &state.platform.window,
            &mut state.match_state,
        );
        state
            .frontend
            .multiplayer_shell_runtime
            .release_online_handle();
        if let Some(visit) = state.frontend.wol.take() {
            state.audio.leave_wol_lobby_music(visit.saved_shuffle());
        }
        shell_wol::page::close_stale(state.frontend.wol.as_ref(), &mut state.dialogs);
        state.frontend.wol_art.clear();
        state.frontend.chrome.set_shell_route(ShellRoute::MainMenu);
        crate::app::shell_movies_credits::destroy_current_shell_dialog(
            &mut state.frontend.chrome,
            &mut state.frontend.main_menu,
            &mut state.dialogs,
        );
        state
            .dialogs
            .reset_to(crate::ui::shell::descriptor::DialogResourceId(0x00E2));
    }

    pub(crate) fn handle_wol_mouse_move(state: &mut AppState) {
        route(state, WolCall::Pointer(Pointer::Move));
    }

    pub(crate) fn handle_wol_mouse_down(state: &mut AppState) {
        route(state, WolCall::Pointer(Pointer::Down));
    }

    pub(crate) fn handle_wol_mouse_up(state: &mut AppState) {
        route(state, WolCall::Pointer(Pointer::Up));
    }

    pub(crate) fn handle_wol_key(
        state: &mut AppState,
        code: Option<KeyCode>,
        pressed: bool,
        text: Option<&str>,
    ) {
        route(state, WolCall::Key { code, pressed, text });
    }

    #[cfg(target_os = "android")]
    pub(crate) fn back_pressed(state: &mut AppState) -> bool {
        route(state, WolCall::Back).taken
    }
}
