// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Entry-layer driver for Westwood Online / VERA20K Online pages, service
//! events, input routing, and shell-dialog slides (`Layer::Entry`).

use crate::app::frontend::shell_transition::{self, ShellSlideKind};
use crate::app::input::state::MatchInputState;
use crate::app::input::precedence::{self, ScreenPage};
use crate::app::shell_route::ShellRoute;
use crate::app::shell_wol::{
    self, WolEffects, WolProvider, WolRuntime, WolServiceEvent, WolShellOwners, WolSlide,
};
use crate::app::ui_sound::play_ui_sounds;
use crate::app::{App, AppState};
use crate::util::time::Instant;

fn wol_page_takes_input(state: &AppState) -> bool {
    precedence::route_page(&state.frontend, &state.saved_games, &state.movies) == ScreenPage::Wol
        && !shell_transition::blocks_shell_input(&state.frontend.slide_context(), &state.exit)
}

fn wol_input_blocked(state: &AppState) -> bool {
    shell_transition::blocks_shell_input(&state.frontend.slide_context(), &state.exit)
}

fn with_wol_ctx_full<R>(
    state: &mut AppState,
    f: impl FnOnce(
        &mut WolShellOwners<'_>,
        &mut WolRuntime<'_>,
        &mut WolEffects,
        &MatchInputState,
        &crate::app::external_launch::ExternalLaunch,
    ) -> R,
) -> R {
    let session_mode = state.match_state.session_mode();
    let cursor_px = state.match_state.input.cursor_px();
    let mut effects = WolEffects::default();
    let result = {
        let mut owners = WolShellOwners {
            chrome: &mut state.frontend.chrome,
            main_menu: &mut state.frontend.main_menu,
            skirmish_shell_state: &mut state.frontend.skirmish_shell_state,
            skirmish_aux: &mut state.frontend.skirmish_aux,
            multiplayer_shell_runtime: &mut state.frontend.multiplayer_shell_runtime,
            wol: &mut state.frontend.wol,
            launcher_sign_in: &state.frontend.launcher_sign_in,
            wol_account: &mut state.frontend.wol_account,
            lan: &mut state.frontend.lan,
            network_setup_protocol: &mut state.frontend.network_setup_protocol,
            multiplayer_setup: &mut state.frontend.multiplayer_setup,
            room_prefs: &mut state.frontend.room_prefs,
            wol_art: &mut state.frontend.wol_art,
            wol_buddies: &mut state.frontend.wol_buddies,
            wol_lobby_globals: &mut state.frontend.wol_lobby_globals,
            wol_preferences: &mut state.frontend.wol_preferences,
            login_info: &mut state.frontend.login_info,
            mods: &state.frontend.mods,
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
        f(
            &mut owners,
            &mut rt,
            &mut effects,
            &state.match_state.input,
            &state.external_launch,
        )
    };
    finish_effects(state, effects);
    result
}

fn with_wol_ctx<R>(
    state: &mut AppState,
    f: impl FnOnce(&mut WolShellOwners<'_>, &mut WolRuntime<'_>, &mut WolEffects) -> R,
) -> R {
    with_wol_ctx_full(state, |owners, rt, effects, _, _| f(owners, rt, effects))
}

fn finish_effects(state: &mut AppState, mut effects: WolEffects) {
    if !effects.in_match_rows.is_empty()
        || !effects.in_match_pages.is_empty()
        || effects.in_match_connection_lost
    {
        let rules_source = crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        );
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
        for (pager, text) in &effects.in_match_pages {
            crate::app::input::messages::post_wol_page(&mut ctx, &mut effects.sounds, pager, text);
        }
        if effects.in_match_connection_lost {
            crate::app::input::messages::post_wol_connection_lost(
                &mut ctx,
                &state.strings,
                &mut effects.sounds,
            );
        }
    }
    let rules = crate::app::shell_rules::active_rules(
        crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        ),
        &state.shell_rules,
        state.match_state.sim_runtime.rules(),
    );
    let slide = effects.take_slide();
    play_ui_sounds(
        rules,
        state.process_assets.audio_catalog(),
        &mut state.audio.sfx_player,
        effects.sounds,
    );
    if effects.return_from_wol {
        App::return_from_wol(state);
        return;
    }
    if let Some(dialog) = effects.leave_setup {
        App::leave_network_setup_dialog(state, dialog);
    }
    if let Some(slide) = slide {
        apply_slide(state, slide);
    }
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

fn apply_slide(state: &mut AppState, slide: WolSlide) {
    let kind = slide_kind(&slide);
    App::leave_shell_dialog(
        state,
        kind,
        Box::new(move |state: &mut AppState| commit_slide(state, slide)),
    );
}

fn commit_slide(state: &mut AppState, slide: WolSlide) {
    match slide {
        WolSlide::WelcomeToMainMenu => App::return_from_wol(state),
        WolSlide::WelcomeMode(mode) => with_wol_ctx(state, |owners, rt, effects| {
            shell_wol::commit_wol_action(owners, rt, effects, mode);
        }),
        WolSlide::LoginClose(result) => with_wol_ctx(state, |owners, rt, effects| {
            shell_wol::commit_wol_login_close(owners, rt, effects, result);
        }),
        WolSlide::MyInfoClose(control) => with_wol_ctx(state, |owners, rt, effects| {
            shell_wol::my_info::commit_close(owners, rt, effects, control);
        }),
        WolSlide::OptionsClose(staged) => shell_wol::options::commit_close(
            state.frontend.wol.as_mut(),
            &mut state.frontend.wol_art,
            &mut state.frontend.wol_preferences,
            &mut state.frontend.multiplayer_shell_runtime,
            &mut state.dialogs,
            state.config.game_config(),
            &mut state.settings,
            &mut state.audio,
            staged,
        ),
        WolSlide::OptionsOpenSound => shell_wol::options::commit_open_sound(
            state.frontend.wol.as_mut(),
            &mut state.frontend.wol_art,
            &mut state.dialogs,
            &state.shell_layout,
            &state.process_assets,
            &state.strings,
            &state.renderer,
            &state.settings,
            &state.audio,
        ),
        WolSlide::SoundBack => shell_wol::options::commit_sound_back(
            state.frontend.wol.as_mut(),
            &mut state.frontend.wol_art,
            &mut state.dialogs,
            &state.strings,
            &state.renderer.gpu,
            &state.settings,
            &state.audio,
        ),
        WolSlide::AutoLogin(answer) => with_wol_ctx(state, |owners, rt, effects| {
            shell_wol::persona::commit_auto_login(owners, rt, effects, answer);
        }),
        WolSlide::AddBuddy { yes, ask_again } => with_wol_ctx(state, |owners, rt, effects| {
            shell_wol::persona::commit_add_buddy(owners, rt, effects, yes, ask_again);
        }),
        WolSlide::Locale(locale) => with_wol_ctx(state, |owners, rt, effects| {
            shell_wol::persona::commit_locale(owners, rt, effects, locale);
        }),
        WolSlide::BuddyClose(control) => with_wol_ctx(state, |owners, rt, effects| {
            shell_wol::buddy::commit_close(owners, rt, effects, control);
        }),
        WolSlide::LobbyBack => with_wol_ctx(state, |owners, rt, effects| {
            shell_wol::lobby::commit_back(owners, rt, effects);
        }),
        WolSlide::LobbyOptions => shell_wol::options::commit_open(
            state.frontend.wol.as_mut(),
            &mut state.frontend.wol_art,
            &state.frontend.wol_preferences,
            &mut state.dialogs,
            &state.shell_layout,
            &state.process_assets,
            &state.strings,
            &state.renderer,
            &state.settings,
            &state.audio,
        ),
        WolSlide::LobbyRunnerSwitch(mode) => with_wol_ctx(state, |owners, rt, effects| {
            shell_wol::lobby::commit_runner_switch(owners, rt, effects, mode);
        }),
        WolSlide::LobbyHide => with_wol_ctx(state, |owners, rt, effects| {
            shell_wol::lobby::commit_hide(owners, rt, effects);
        }),
        WolSlide::LobbyCreate { observe } => with_wol_ctx(state, |owners, rt, effects| {
            shell_wol::lobby::commit_create(owners, rt, effects, observe);
        }),
    }
}

pub(crate) fn poll_ui(state: &mut AppState) -> Option<Instant> {
    let takes_input = wol_page_takes_input(state);
    with_wol_ctx(state, |owners, rt, effects| {
        shell_wol::poll_ui(owners, rt, effects, takes_input)
    })
}

pub(crate) fn service_event(state: &mut AppState, event: WolServiceEvent) {
    let takes_input = wol_page_takes_input(state);
    with_wol_ctx(state, |owners, rt, effects| {
        shell_wol::service::service_event(owners, rt, effects, takes_input, event);
    });
}

pub(crate) fn open_lobby(state: &mut AppState, postmatch: bool) {
    with_wol_ctx(state, |owners, rt, effects| {
        shell_wol::open_lobby(owners, rt, effects, postmatch);
    });
}

pub(crate) fn reenter_after_match(state: &mut AppState) {
    with_wol_ctx_full(state, |owners, rt, effects, _, external_launch| {
        shell_wol::reenter_after_match(owners, rt, effects, external_launch);
    });
}

pub(crate) fn start_aborted(state: &mut AppState) {
    with_wol_ctx(state, |owners, rt, effects| {
        shell_wol::start_aborted(owners, rt, effects);
    });
}

pub(crate) fn quick_match_start_aborted(state: &mut AppState) {
    with_wol_ctx(state, |owners, rt, effects| {
        shell_wol::quick_match::start_aborted(owners, rt, effects);
    });
}

#[cfg(not(target_os = "android"))]
pub(crate) fn lobby_key_press(
    state: &mut AppState,
    code: Option<winit::keyboard::KeyCode>,
    text: Option<&str>,
) {
    if wol_input_blocked(state) {
        return;
    }
    with_wol_ctx(state, |owners, rt, effects| {
        shell_wol::lobby::key_press(owners, rt, effects, code, text);
    });
}

pub(crate) fn online_request_failed(state: &mut AppState, id: u64, code: u32) {
    let session_mode = state.match_state.session_mode();
    let event = {
        let mut targets = state.frontend.chat_targets();
        shell_wol::lobby::online_request_failed(
            &mut targets,
            &mut state.dialogs,
            &state.shell_layout,
            &state.match_state.session,
            session_mode,
            &state.renderer,
            id,
            code,
        )
    };
    if let Some(event) = event {
        service_event(state, event);
    }
}

impl App {
    pub(crate) fn open_wol_welcome_page(
        state: &mut AppState,
        capture_provider: Option<WolProvider>,
    ) {
        with_wol_ctx(state, |owners, rt, effects| {
            shell_wol::open_wol_welcome_page(owners, rt, effects, capture_provider);
        });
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
        let blocked = wol_input_blocked(state);
        with_wol_ctx_full(state, |owners, rt, effects, input, _| {
            shell_wol::wol_pointer(owners, rt, effects, input, blocked, shell_wol::leaf::Pointer::Move);
        });
    }

    pub(crate) fn handle_wol_mouse_down(state: &mut AppState) {
        let blocked = wol_input_blocked(state);
        with_wol_ctx_full(state, |owners, rt, effects, input, _| {
            shell_wol::wol_pointer(owners, rt, effects, input, blocked, shell_wol::leaf::Pointer::Down);
        });
    }

    pub(crate) fn handle_wol_mouse_up(state: &mut AppState) {
        let blocked = wol_input_blocked(state);
        with_wol_ctx_full(state, |owners, rt, effects, input, _| {
            shell_wol::wol_pointer(owners, rt, effects, input, blocked, shell_wol::leaf::Pointer::Up);
        });
    }

    pub(crate) fn handle_wol_key(
        state: &mut AppState,
        code: Option<winit::keyboard::KeyCode>,
        pressed: bool,
        text: Option<&str>,
    ) {
        let blocked = wol_input_blocked(state);
        with_wol_ctx(state, |owners, rt, effects| {
            shell_wol::wol_key(owners, rt, effects, blocked, code, pressed, text);
        });
    }

    #[cfg(target_os = "android")]
    pub(crate) fn back_pressed(state: &mut AppState) -> bool {
        with_wol_ctx(state, |owners, rt, effects| {
            shell_wol::back_pressed(owners, rt, effects)
        })
    }
}
