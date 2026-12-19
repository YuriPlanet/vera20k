// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Entry-layer driver for online pages, LAN lobby, network setup, cooperative
//! continuation, and authored campaign stage handoff (`Layer::Entry`).

pub(crate) mod lan;
pub(crate) mod setup;
pub(crate) mod wol;

use crate::app::cooperative_round::{self, CoopRoundOutcome};
use crate::app::frontend::shell_transition;
use crate::app::frontend::state::FrontendState;
use crate::app::input::coop_score::{self, CoopScoreInput};
use crate::app::loading::pump::{LoadingRequest, begin_loading};
use crate::app::match_runtime::session::{CooperativeRoundStep, StageHandoff};
use crate::app::match_runtime::stage_result::{self, StageEvent, StageStep};
use crate::app::match_runtime::state::MatchState;
use crate::app::shell_rules::active_rules;
use crate::app::ui_sound::{UiSounds, play_ui_sounds};
use crate::app::{App, AppState, GameScreen};
use crate::ui::campaign_score_shell::CampaignEndModel;

/// Route one event of an authored campaign's stage result and do what it
/// asks.
pub(crate) fn stage_result_event(state: &mut AppState, event: StageEvent) {
    let question = match stage_result::advance(
        state.config.game_config(),
        &state.process_assets,
        state.match_state.lan_service.as_mut(),
        &mut state.match_state.live_network,
        &mut state.match_state.session,
        &state.match_state.sim_runtime,
        event,
    ) {
        StageStep::Stay => return,
        StageStep::WatchReturn => return App::return_to_main_menu(state),
        StageStep::Open(question) => {
            let _ = crate::app::match_runtime::sim_tick_driver::flush_replay_log(state);
            crate::app::shell_movies_credits::destroy_current_shell_dialog(
                &mut state.frontend.chrome,
                &mut state.frontend.main_menu,
                &mut state.dialogs,
            );
            state.frontend.chrome.set_screen(GameScreen::MainMenu);
            state
                .frontend
                .chrome
                .set_shell_route(crate::app::shell_route::ShellRoute::MainMenu);
            question
        }
        StageStep::Ask(question) => Some(question),
        StageStep::Leave { notice } => {
            crate::app::shell_main_menu::close_shell_message_box_from_controller(
                &mut state.frontend.main_menu,
                &mut state.dialogs,
            );
            App::return_to_main_menu(state);
            if let Some(notice) = notice {
                crate::app::shell_main_menu::open_shell_notice(
                    &state.platform.window,
                    &state.renderer,
                    &mut state.shell_art,
                    &mut state.frontend.main_menu,
                    &mut state.dialogs,
                    &state.process_assets,
                    &state.strings,
                    &state.settings,
                    crate::i18n::tr(notice),
                );
            }
            return;
        }
        StageStep::Next(handoff) => {
            crate::app::shell_main_menu::close_shell_message_box_from_controller(
                &mut state.frontend.main_menu,
                &mut state.dialogs,
            );
            App::retire_finished_scenario(state);
            return match handoff {
                StageHandoff::Lan(startup) => {
                    begin_loading(state, LoadingRequest::network(startup));
                }
                StageHandoff::Wol => App::resume_shell_after_match(state),
            };
        }
    };
    if let Some(question) = question {
        crate::app::shell_main_menu::open_shell_message_box(
            &state.platform.window,
            &state.renderer,
            &mut state.shell_art,
            &mut state.frontend.main_menu,
            &mut state.dialogs,
            &state.process_assets,
            &state.settings,
            question.shell_box,
            question.purpose,
        );
    }
}

/// Open the cooperative mission result dialog after a finished cooperative match.
pub(crate) fn coop_open_result(state: &mut AppState, victory: bool) {
    if state
        .frontend
        .multiplayer_shell_runtime
        .cooperative_can_continue()
        .is_none()
    {
        App::leave_mission_result_screen(state);
        return;
    }
    let elapsed = state
        .match_state
        .scenario_elapsed_clock
        .stop_buckets(crate::app::match_runtime::frame_pacer::wall_clock_ms());
    let Some(prepared) = cooperative_round::prepare_result(
        &state.frontend.multiplayer_shell_runtime,
        &state.maps,
        &state.match_state.session,
        &state.match_state.sim_runtime,
        state.match_state.match_presentation.house_color_map(),
        active_rules(
            state.frontend.chrome.rules_source(),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        ),
        &state.strings,
        victory,
        elapsed,
    ) else {
        App::leave_mission_result_screen(state);
        return;
    };
    let mode = state.match_state.session_mode();
    crate::app::lan_service::hold_transport_for_continuation(
        state.match_state.lan_service.as_mut(),
        &mut state.match_state.live_network,
        mode,
    );
    App::retire_finished_scenario(state);
    if let Err(error) = cooperative_round::finish_open_result(
        &state.renderer,
        &mut state.frontend.chrome,
        &mut state.frontend.scores,
        &state.frontend.multiplayer_shell_runtime,
        &mut state.dialogs,
        &state.shell_layout,
        &mut state.match_state.session,
        &state.process_assets,
        prepared,
        victory,
    ) {
        log::error!(
            target: "vera20k::app::cooperative_round",
            "Could not open the co-op result dialog: {error:#}"
        );
        coop_leave(state, None);
    }
}

/// Route one input to the cooperative result dialog and do what it asks.
pub(crate) fn coop_score_input(state: &mut AppState, input: CoopScoreInput<'_>) {
    if shell_transition::blocks_shell_input(&state.frontend.slide_context(), &state.exit) {
        return;
    }
    let rules = active_rules(
        state.frontend.chrome.rules_source(),
        &state.shell_rules,
        state.match_state.sim_runtime.rules(),
    );
    let view = cooperative_round::view(
        &state.frontend.multiplayer_shell_runtime,
        &state.match_state.session,
        &state.match_state.sim_runtime,
        rules,
        &state.strings,
    );
    let mut sounds = UiSounds::default();
    let action = coop_score::input(
        &state.renderer,
        &state.shell_layout,
        state.frontend.scores.coop_score_page(),
        view.as_ref(),
        &mut state.dialogs,
        state.match_state.input.cursor_px(),
        &mut sounds,
        input,
    );
    play_ui_sounds(
        rules,
        state.process_assets.audio_catalog(),
        &mut state.audio.sfx_player,
        sounds,
    );
    if let Some(action) = action {
        let step = cooperative_round::command(&mut state.match_state.session, action);
        coop_round_step(state, step);
        state.platform.window.request_redraw();
    }
}

/// Run one step of the cooperative round and do what it asks, whoever took
/// it: the result dialog, a peer's packet or the start deadline.
pub(crate) fn coop_round_step(state: &mut AppState, step: CooperativeRoundStep) {
    match cooperative_round::advance(
        &mut state.frontend.multiplayer_shell_runtime,
        &state.maps,
        &mut state.match_state.session,
        active_rules(
            state.frontend.chrome.rules_source(),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        ),
        &state.strings,
        step,
    ) {
        CoopRoundOutcome::None => {}
        CoopRoundOutcome::Post { text, color } => {
            cooperative_round::append_line(
                &state.renderer,
                &mut state.frontend.scores,
                &mut state.dialogs,
                &state.shell_layout,
                text,
                color,
            );
        }
        CoopRoundOutcome::BeginNextMission => {
            match cooperative_round::prepare_next_mission(
                &mut state.frontend.scores,
                &mut state.match_state.session,
            ) {
                Ok(startup) => begin_loading(state, LoadingRequest::network(startup)),
                Err(error) => {
                    log::error!(
                        target: "vera20k::app::cooperative_round",
                        "Could not continue the co-op campaign: {error:#}"
                    );
                    coop_leave(state, None);
                }
            }
        }
        CoopRoundOutcome::Finish { timeout_notice } => {
            let campaign_end = state
                .frontend
                .scores
                .take_coop_score_page()
                .and_then(|page| page.campaign_end);
            coop_leave(state, campaign_end);
            if timeout_notice {
                let text = state.strings.text("TXT_SYSTEM_NOT_RESPONDING");
                let session_mode = state.match_state.session_mode();
                let mut targets = state.frontend.chat_targets();
                crate::app::shell_lan::append_chat(
                    &state.renderer,
                    &mut targets,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &state.match_state.session,
                    session_mode,
                    crate::ui::lan_shell::LanChatLine {
                        text: text.encode_utf16().collect(),
                        color: u32::MAX,
                    },
                );
            }
        }
    }
}

/// The round is over: let its transport go, then show the campaign's end, or
/// go back to the shell without one.
fn coop_leave(state: &mut AppState, campaign_end: Option<CampaignEndModel>) {
    let fallback_name = state
        .frontend
        .multiplayer_shell_runtime
        .local_participant()
        .name;
    crate::app::lan_service::cooperative::release_transport(
        state.platform.focus.window_hidden(),
        state.match_state.lan_service.as_mut(),
        state.match_state.live_network.as_mut(),
        &mut state.match_state.session,
        &mut state.match_state.sim_runtime,
        &fallback_name,
    );
    match campaign_end {
        Some(model) => crate::app::shell_main_menu::open_campaign_end_page(
            &state.renderer,
            &mut state.frontend.chrome,
            &mut state.frontend.scores,
            &mut state.dialogs,
            &state.shell_layout,
            &state.process_assets,
            &state.strings,
            model,
        ),
        None => {
            close_coop_result(&mut state.frontend, &state.match_state);
            App::resume_shell_after_match(state);
        }
    }
}

/// Continue from the campaign's end page back to the shell the match started
/// from.
pub(crate) fn coop_return_to_shell(state: &mut AppState) {
    state.frontend.scores.set_campaign_score_page(None);
    close_coop_result(&mut state.frontend, &state.match_state);
    App::resume_shell_after_match(state);
}

/// Close the cooperative result page and put the shell's own screen back.
fn close_coop_result(frontend: &mut FrontendState, match_state: &MatchState) {
    frontend.scores.set_coop_score_page(None);
    frontend.scores.set_campaign_score_art(None);
    App::persist_returned_session_toggles(frontend, match_state);
    frontend.chrome.set_screen(GameScreen::MainMenu);
}
