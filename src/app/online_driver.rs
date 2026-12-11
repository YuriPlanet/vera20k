// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Entry-layer driver for online pages, cooperative continuation, and authored
//! campaign stage handoff (`Layer::Entry`).

use crate::app::cooperative_round::{self, CoopRoundOutcome};
use crate::app::frontend::shell_transition;
use crate::app::input::coop_score;
use crate::app::match_runtime::session::{CooperativeRoundEvent, StageHandoff};
use crate::app::match_runtime::stage_result::{
    self, StageAnswerAction, StageCommitOutcome, StageOpenOutcome, StagePollAction,
};
use crate::app::ui_sound::{UiSounds, play_ui_sounds};
use crate::app::{App, AppState, GameScreen};
use crate::sim::house_state::HouseOutcomeKind;
use crate::ui::coop_score_shell::CoopScoreAction;
use winit::event::{KeyEvent, MouseButton};

/// Open the authored campaign stage result dialog after a finished stage.
pub(crate) fn stage_result_open(state: &mut AppState, outcome: HouseOutcomeKind) {
    match stage_result::prepare_open(
        state.config.game_config(),
        &mut state.match_state.session,
        &state.match_state.sim_runtime,
        outcome,
    ) {
        StageOpenOutcome::WatchReturn => App::return_to_main_menu(state),
        StageOpenOutcome::Failed { notice } => stage_result_abort(state, Some(notice)),
        StageOpenOutcome::Prepared { initial } => {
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
            stage_result::present(
                &state.platform.window,
                &state.renderer,
                &mut state.shell_art,
                &mut state.frontend.main_menu,
                &mut state.dialogs,
                &state.match_state.session,
                &state.process_assets,
                &state.settings,
                initial,
            );
        }
    }
}

/// Apply the player's response to an authored campaign stage result box.
pub(crate) fn stage_result_answer(state: &mut AppState, index: Option<usize>, response: usize) {
    match stage_result::answer(
        &state.platform.window,
        &state.renderer,
        &mut state.shell_art,
        &mut state.frontend.main_menu,
        &mut state.dialogs,
        &mut state.match_state.session,
        &state.process_assets,
        &state.settings,
        index,
        response,
    ) {
        StageAnswerAction::None => {}
        StageAnswerAction::Abort { notice } => stage_result_abort(state, notice),
    }
}

/// Advance authored campaign stage voting and stage handoff.
pub(crate) fn stage_result_poll(state: &mut AppState, now_ms: u64) {
    match stage_result::poll(
        state.config.game_config(),
        state.match_state.lan_service.as_mut(),
        state.match_state.live_network.as_mut(),
        &mut state.match_state.session,
        &state.process_assets,
        now_ms,
    ) {
        StagePollAction::None => {}
        StagePollAction::Commit => stage_result_commit(state, now_ms),
        StagePollAction::Abort { notice } => stage_result_abort(state, Some(notice)),
    }
}

fn stage_result_abort(state: &mut AppState, notice: Option<&str>) {
    stage_result::send_abort(
        state.match_state.lan_service.as_mut(),
        state.match_state.live_network.as_mut(),
        &state.match_state.session,
    );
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
}

fn stage_result_commit(state: &mut AppState, now_ms: u64) {
    match stage_result::prepare_commit(
        state.match_state.lan_service.as_mut(),
        &mut state.match_state.live_network,
        &mut state.match_state.session,
        now_ms,
    ) {
        StageCommitOutcome::Handoff(StageHandoff::Lan(startup)) => {
            crate::app::shell_main_menu::close_shell_message_box_from_controller(
                &mut state.frontend.main_menu,
                &mut state.dialogs,
            );
            App::retire_finished_scenario(state);
            crate::app::loading::pump::begin_loading(
                state,
                crate::app::loading::pump::LoadingRequest::network(startup),
            );
        }
        StageCommitOutcome::Handoff(StageHandoff::Wol) => {
            crate::app::shell_main_menu::close_shell_message_box_from_controller(
                &mut state.frontend.main_menu,
                &mut state.dialogs,
            );
            App::retire_finished_scenario(state);
            App::resume_shell_after_match(state);
        }
        StageCommitOutcome::Failed { notice } => stage_result_abort(state, Some(notice)),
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
    let rules = crate::app::shell_rules::active_rules(
        crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        ),
        &state.shell_rules,
        state.match_state.sim_runtime.rules(),
    );
    let Some(prepared) = cooperative_round::prepare_result(
        &state.frontend.multiplayer_shell_runtime,
        &state.maps,
        &state.match_state.session,
        &state.match_state.sim_runtime,
        state.match_state.match_presentation.house_color_map(),
        rules,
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
        coop_return_to_shell(state);
    }
}

/// Apply one cooperative result control action.
pub(crate) fn coop_apply_action(state: &mut AppState, action: CoopScoreAction) {
    let rules = crate::app::shell_rules::active_rules(
        crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        ),
        &state.shell_rules,
        state.match_state.sim_runtime.rules(),
    );
    let outcome = cooperative_round::apply_action(
        &state.renderer,
        &mut state.frontend.scores,
        &mut state.frontend.multiplayer_shell_runtime,
        &mut state.dialogs,
        &state.shell_layout,
        &state.maps,
        &mut state.match_state.session,
        rules,
        &state.strings,
        action,
    );
    coop_run_outcome(state, outcome);
    state.platform.window.request_redraw();
}

/// Apply one decoded cooperative result packet from a peer.
pub(crate) fn coop_service_event(
    state: &mut AppState,
    event: CooperativeRoundEvent,
) -> anyhow::Result<()> {
    let rules = crate::app::shell_rules::active_rules(
        crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        ),
        &state.shell_rules,
        state.match_state.sim_runtime.rules(),
    );
    let outcome = cooperative_round::service_event(
        &state.renderer,
        &mut state.frontend.scores,
        &mut state.frontend.multiplayer_shell_runtime,
        &mut state.dialogs,
        &state.shell_layout,
        &state.maps,
        &mut state.match_state.session,
        rules,
        &state.strings,
        event,
    )?;
    coop_run_outcome(state, outcome);
    state.platform.window.request_redraw();
    Ok(())
}

/// Poll the cooperative result start deadline.
pub(crate) fn coop_poll_start_deadline(state: &mut AppState, now: u32) {
    let rules = crate::app::shell_rules::active_rules(
        crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        ),
        &state.shell_rules,
        state.match_state.sim_runtime.rules(),
    );
    let outcome = cooperative_round::poll_start_deadline(
        &state.renderer,
        &mut state.frontend.scores,
        &mut state.frontend.multiplayer_shell_runtime,
        &mut state.dialogs,
        &state.shell_layout,
        &state.maps,
        &mut state.match_state.session,
        rules,
        &state.strings,
        now,
    );
    coop_run_outcome(state, outcome);
}

/// Continue from the cooperative campaign-end screen back to the shell.
pub(crate) fn coop_campaign_end_continue(state: &mut AppState) {
    state.frontend.scores.set_campaign_score_page(None);
    coop_leave_result(state);
}

fn coop_run_outcome(state: &mut AppState, outcome: CoopRoundOutcome) {
    match outcome {
        CoopRoundOutcome::None => {}
        CoopRoundOutcome::BeginNextMission => {
            match cooperative_round::prepare_next_mission(
                &mut state.frontend.scores,
                &mut state.match_state.session,
            ) {
                Ok(startup) => crate::app::loading::pump::begin_loading(
                    state,
                    crate::app::loading::pump::LoadingRequest::network(startup),
                ),
                Err(error) => {
                    log::error!(
                        target: "vera20k::app::cooperative_round",
                        "Could not continue the co-op campaign: {error:#}"
                    );
                    coop_return_to_shell(state);
                }
            }
        }
        CoopRoundOutcome::Finish { timeout_notice } => {
            coop_finish(state);
            if timeout_notice {
                let text = state.strings.text("TXT_SYSTEM_NOT_RESPONDING");
                let rules = crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
                    ),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                );
                crate::app::shell_lan::append_chat(
                    &state.renderer,
                    &mut state.frontend,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &state.maps,
                    &state.match_state,
                    rules,
                    &state.process_assets,
                    &state.strings,
                    crate::ui::lan_shell::LanChatLine {
                        text: text.encode_utf16().collect(),
                        color: u32::MAX,
                    },
                );
            }
        }
    }
}

fn coop_finish(state: &mut AppState) {
    let campaign_end = state
        .frontend
        .scores
        .take_coop_score_page()
        .and_then(|page| page.campaign_end);
    match campaign_end {
        Some(model) => {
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
            crate::app::shell_main_menu::open_campaign_end_page(
                &state.renderer,
                &mut state.frontend.chrome,
                &mut state.frontend.scores,
                &mut state.dialogs,
                &state.shell_layout,
                &state.process_assets,
                &state.strings,
                model,
            );
        }
        None => coop_return_to_shell(state),
    }
}

fn coop_return_to_shell(state: &mut AppState) {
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
    coop_leave_result(state);
}

fn coop_leave_result(state: &mut AppState) {
    state.frontend.scores.set_coop_score_page(None);
    state.frontend.scores.set_campaign_score_art(None);
    App::persist_returned_session_toggles(&mut state.frontend, &state.match_state);
    state.frontend.chrome.set_screen(GameScreen::MainMenu);
    App::resume_shell_after_match(state);
}

/// Deliver a keyboard event to the cooperative result screen.
pub(crate) fn coop_score_key(state: &mut AppState, event: &KeyEvent) {
    if shell_transition::blocks_shell_input(&state.frontend.slide_context(), &state.exit) {
        return;
    }
    let rules = crate::app::shell_rules::active_rules(
        crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        ),
        &state.shell_rules,
        state.match_state.sim_runtime.rules(),
    );
    if let Some(action) = coop_score::key_action(
        &state.renderer,
        &state.frontend.scores,
        &state.frontend.multiplayer_shell_runtime,
        &mut state.dialogs,
        &state.shell_layout,
        &state.match_state.session,
        &state.match_state.sim_runtime,
        rules,
        &state.strings,
        event,
    ) {
        coop_apply_action(state, action);
    }
}

/// Deliver a mouse button event to the cooperative result screen.
pub(crate) fn coop_score_mouse(state: &mut AppState, button: MouseButton, pressed: bool) {
    if shell_transition::blocks_shell_input(&state.frontend.slide_context(), &state.exit) {
        return;
    }
    let rules = crate::app::shell_rules::active_rules(
        crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        ),
        &state.shell_rules,
        state.match_state.sim_runtime.rules(),
    );
    let mut sounds = UiSounds::default();
    let action = coop_score::mouse_action(
        &state.renderer,
        &state.frontend.scores,
        &state.frontend.multiplayer_shell_runtime,
        &mut state.dialogs,
        &state.shell_layout,
        &state.match_state.session,
        &state.match_state.sim_runtime,
        &state.match_state.input,
        rules,
        &state.strings,
        &mut sounds,
        button,
        pressed,
    );
    play_ui_sounds(
        rules,
        state.process_assets.audio_catalog(),
        &mut state.audio.sfx_player,
        sounds,
    );
    if let Some(action) = action {
        coop_apply_action(state, action);
    }
}
