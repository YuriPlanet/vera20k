// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Entry-layer driver for network setup lifecycle, input, polling, service
//! outcomes, and match start handoff (`Layer::Entry`).

use super::wol::WolCall;
use crate::app::frontend::shell_transition::{self, ShellSlideKind};
use crate::app::input::multiplayer_setup::{
    self, Countdown, RoomEffect, RoomSurface, SetupInput, StartPress,
};
use crate::app::shell_driver::ShellExitThen;
use crate::app::shell_network_setup::{
    self, NetworkSetupEvent, SetupActionOutcome, SetupServiceOutcome,
};
use crate::app::ui_sound::{UiSounds, play_ui_sounds};
use crate::app::{App, AppState};
use crate::skirmish_launch::SkirmishHumanSlot;
use crate::ui::multiplayer_setup::{SetupAction, SetupDialog, SetupFlavor};
use crate::util::time::Instant;
use winit::keyboard::KeyCode;

fn flush_sounds(state: &mut AppState, sounds: UiSounds) {
    play_ui_sounds(
        crate::app::shell_rules::active_rules(
            state.frontend.chrome.rules_source(),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        ),
        state.process_assets.audio_catalog(),
        &mut state.audio.sfx_player,
        sounds,
    );
}

/// Setup Back/failure returns to the service lobby that created it: a fresh
/// LAN BB, or the WOL lobby 0x113 with its channel list re-requested.
pub(crate) fn open_service_lobby(state: &mut AppState, dialog: SetupDialog) {
    if dialog.wol() {
        super::wol::route(state, WolCall::OpenLobby { postmatch: false });
    } else {
        super::lan::open_lan_lobby(state);
    }
}

/// Open a LAN or WOL host setup room (`0xBC` / `0xC2`), abandoning back to the
/// service lobby if setup restoration or admission fails.
pub(crate) fn open_host_setup(state: &mut AppState, observe: bool) -> bool {
    let session_mode = state.match_state.session_mode();
    match shell_network_setup::open_host_setup(
        &state.platform,
        &state.config,
        &mut state.shell_art,
        &mut state.frontend.chrome,
        &mut state.frontend.skirmish_shell_state,
        &mut state.frontend.skirmish_aux,
        &mut state.frontend.multiplayer_shell_runtime,
        &state.frontend.room_prefs,
        &mut state.frontend.lan,
        &mut state.frontend.multiplayer_setup,
        &mut state.frontend.network_setup_protocol,
        state.frontend.wol.as_ref(),
        &mut state.dialogs,
        &state.shell_layout,
        &state.maps,
        &mut state.match_state.session,
        session_mode,
        &state.match_state.sim_runtime,
        &state.process_assets,
        &mut state.random,
        observe,
    ) {
        Ok(()) => true,
        Err(dialog) => {
            if dialog.wol() {
                crate::app::shell_wol::lobby::host_setup_left(state.frontend.wol.as_mut());
            }
            open_service_lobby(state, dialog);
            false
        }
    }
}

/// Open a LAN or WOL guest setup room (`0xBD` / `0xC9`), reopening the service
/// lobby if admission fails.
pub(crate) fn open_joined_setup(
    state: &mut AppState,
    local: SkirmishHumanSlot,
    observer_row: Option<u8>,
    flavor: SetupFlavor,
) -> bool {
    match shell_network_setup::open_joined_setup(
        &state.platform,
        &state.config,
        &mut state.shell_art,
        &mut state.frontend.chrome,
        &mut state.frontend.skirmish_shell_state,
        &mut state.frontend.multiplayer_shell_runtime,
        &state.frontend.room_prefs,
        &mut state.frontend.lan,
        &mut state.frontend.multiplayer_setup,
        &mut state.frontend.network_setup_protocol,
        state.frontend.wol.as_ref(),
        &mut state.dialogs,
        &state.shell_layout,
        &state.maps,
        &mut state.match_state.session,
        &state.process_assets,
        local,
        observer_row,
        flavor,
    ) {
        Ok(()) => true,
        Err(Some(dialog)) => {
            open_service_lobby(state, dialog);
            false
        }
        Err(None) => false,
    }
}

/// Setup Back returns to a newly constructed BB (LAN) or the WOL lobby 0x113.
pub(crate) fn commit_back(state: &mut AppState) {
    let session_mode = state.match_state.session_mode();
    let dialog = shell_network_setup::leave_setup(
        &mut state.shell_art,
        state.frontend.wol.as_ref(),
        &mut state.frontend.multiplayer_shell_runtime,
        &mut state.frontend.multiplayer_setup,
        &mut state.frontend.network_setup_protocol,
        &mut state.frontend.skirmish_shell_state,
        &state.shell_layout,
        &state.maps,
        &mut state.match_state.lan_service,
        &mut state.match_state.session,
        session_mode,
    );
    if dialog.wol() && dialog.host {
        crate::app::shell_wol::lobby::host_setup_left(state.frontend.wol.as_mut());
    }
    open_service_lobby(state, dialog);
}

/// PrepareSession after a network match. LAN builds a new BB; WOL enters
/// `WOL_Main` again, whose lobby runner runs with postmatch set and rejoins the
/// previous chat lobby.
pub(crate) fn return_after_match(state: &mut AppState) {
    let session_mode = state.match_state.session_mode();
    let dialog = shell_network_setup::leave_setup(
        &mut state.shell_art,
        state.frontend.wol.as_ref(),
        &mut state.frontend.multiplayer_shell_runtime,
        &mut state.frontend.multiplayer_setup,
        &mut state.frontend.network_setup_protocol,
        &mut state.frontend.skirmish_shell_state,
        &state.shell_layout,
        &state.maps,
        &mut state.match_state.lan_service,
        &mut state.match_state.session,
        session_mode,
    );
    if dialog.wol() {
        super::wol::route(state, WolCall::ReenterAfterMatch);
    } else {
        if let Some(report) = crate::app::lan_service::restart_lobby_visit(
            &state.match_state.sim_runtime,
            &mut state.match_state.live_network,
            &mut state.match_state.network_quality,
            &mut state.match_state.session,
            &mut state.match_state.lan_service,
        ) {
            crate::app::shell_wol::keep_network_report(state.frontend.wol.as_mut(), &report);
        }
        super::lan::reopen_lan_room(state);
    }
}

/// Apply one setup control action and execute any Entry transition it requests.
/// A Start press goes through the room's countdown first
/// ([`multiplayer_setup::start_press`]).
pub(crate) fn apply_action(state: &mut AppState, action: SetupAction) {
    let session_mode = state.match_state.session_mode();
    let (action, counting_started) = match action {
        SetupAction::Start => match multiplayer_setup::start_press(
            state.frontend.wol.as_ref(),
            &mut state.frontend.multiplayer_setup,
            &mut state.frontend.network_setup_protocol,
            &state.shell_layout,
            &state.match_state.session,
            session_mode,
        ) {
            StartPress::Done => return,
            StartPress::TooFewArmies => {
                return shell_network_setup::room_notice(
                    &state.renderer,
                    state.frontend.chrome.shell_route(),
                    &mut state.frontend.multiplayer_setup,
                    &mut state.frontend.wol,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &state.match_state.session,
                    session_mode,
                    &crate::i18n::tr("VERA:StartNeedsTwoArmies"),
                );
            }
            StartPress::Go {
                action,
                counting_started,
            } => (action, counting_started),
        },
        action => (action, false),
    };
    let route = state.frontend.chrome.shell_route();
    let outcome = shell_network_setup::apply_action(
        state.config.game_config(),
        &state.renderer,
        &mut state.shell_art,
        route,
        state.frontend.chrome.rules_source(),
        &mut state.frontend.skirmish_shell_state,
        &state.frontend.skirmish_aux,
        &mut state.frontend.multiplayer_shell_runtime,
        &mut state.frontend.room_prefs,
        &mut state.frontend.multiplayer_setup,
        &mut state.frontend.network_setup_protocol,
        &mut state.frontend.wol,
        &state.frontend.wol_lobby_globals,
        &mut state.dialogs,
        &state.shell_layout,
        &state.maps,
        &mut state.match_state.lan_service,
        &mut state.match_state.session,
        session_mode,
        &mut state.shell_rules,
        state.match_state.sim_runtime.rules(),
        &mut state.process_assets,
        &state.strings,
        &mut state.platform.clipboard,
        action,
    );
    match outcome {
        SetupActionOutcome::None => {}
        SetupActionOutcome::LeaveBack(dialog) => leave(state, dialog, SetupLeave::Back),
        SetupActionOutcome::ChooseMap(dialog) => leave(state, dialog, SetupLeave::ChooseMap),
        SetupActionOutcome::OpenPageDialog => {
            crate::app::shell_wol::page::open_page_dialog(
                state.frontend.wol.as_mut(),
                &state.frontend.wol_account,
                &mut state.frontend.wol_lobby_globals,
                &mut state.dialogs,
                &state.platform.window,
                &state.match_state.session,
                &state.match_state.sim_runtime,
                &state.strings,
                &state.renderer,
                None,
            );
        }
    }
    if counting_started
        && !shell_network_setup::start_phase(state.frontend.network_setup_protocol.as_ref())
            .in_progress()
    {
        // Start was refused (its reason is in the room): no countdown.
        multiplayer_setup::end_countdown(
            &mut state.frontend.multiplayer_setup,
            &mut state.frontend.network_setup_protocol,
        );
    }
}

/// What follows the room's slide-out.
pub(crate) enum SetupLeave {
    /// Back to the service lobby the room came from.
    Back,
    /// The room's Choose Map.
    ChooseMap,
    /// Back to the service lobby because the host left; with `notice`, the
    /// lobby says so.
    HostLeft { notice: bool },
}

/// Slide the room out, then go where `then` says.
fn leave(state: &mut AppState, dialog: SetupDialog, then: SetupLeave) {
    App::leave_shell_dialog_then(
        state,
        ShellSlideKind::NetworkSetup(dialog),
        ShellExitThen::Setup(then),
    );
}

pub(crate) fn after_leave(state: &mut AppState, then: SetupLeave) {
    match then {
        SetupLeave::Back | SetupLeave::HostLeft { notice: false } => commit_back(state),
        SetupLeave::ChooseMap => {
            let session_mode = state.match_state.session_mode();
            shell_network_setup::open_choose_map(
                &state.config,
                &state.renderer,
                &state.frontend.chrome,
                &mut state.frontend.skirmish_shell_state,
                &mut state.frontend.multiplayer_shell_runtime,
                state.frontend.network_setup_protocol.as_ref(),
                &mut state.dialogs,
                &mut state.maps,
                &state.match_state.session,
                session_mode,
                &mut state.process_assets,
                &state.strings,
            );
        }
        SetupLeave::HostLeft { notice: true } => {
            commit_back(state);
            // VERA's notice belongs to the lobby opened after setup is retired.
            let mut sounds = UiSounds::default();
            let session_mode = state.match_state.session_mode();
            let mut targets = state.frontend.chat_targets();
            crate::app::shell_lan::report_error(
                &state.renderer,
                &mut targets,
                &mut state.dialogs,
                &state.shell_layout,
                &state.match_state.session,
                session_mode,
                &state.strings,
                &mut sounds,
                shell_network_setup::HOST_LEFT_LABEL,
            );
            flush_sounds(state, sounds);
        }
    }
}

/// Commit a frozen network match start, falling back on error according to
/// whether this is an external launch, Quick Match, or interactive room.
pub(crate) fn commit_start(state: &mut AppState, agreed_seed: u32) {
    if let Err(error) = try_commit_start(state, agreed_seed) {
        log::error!(
            target: "vera20k::app::shell_network_setup::actions",
            "Could not start the network match: {error:#}"
        );
        crate::app::loading::pump::give_up_start(
            state.renderer.gpu.device_lost().is_some(),
            state.match_state.lan_service.as_mut(),
            &state.match_state.session,
            state.frontend.wol.as_mut(),
            &error,
        );
        if state.external_launch.is_external() {
            App::fail_external_launch(state, &crate::i18n::tr("VERA:StartRefusedSetup"));
            return;
        }
        // The lobby has this player in the match until its `finish`, which
        // also says why: send it now, not when the player leaves online play.
        crate::app::shell_wol::match_returned(
            state.frontend.wol.as_mut(),
            &state.external_launch,
            &state.match_state.session,
        );
        if shell_network_setup::quick_match(state.frontend.network_setup_protocol.as_ref()) {
            super::wol::route(state, WolCall::StartAborted);
        } else {
            commit_back(state);
        }
    }
}

/// Freeze the admitted network match and hand it to `loading::pump::begin_loading`.
pub(crate) fn try_commit_start(state: &mut AppState, agreed_seed: u32) -> anyhow::Result<()> {
    let session_mode = state.match_state.session_mode();
    let prepared = shell_network_setup::prepare_commit_start(
        state.config.game_config(),
        &mut state.shell_art,
        &mut state.frontend.skirmish_shell_state,
        &mut state.frontend.skirmish_aux,
        &mut state.frontend.multiplayer_shell_runtime,
        &mut state.frontend.multiplayer_setup,
        &mut state.frontend.network_setup_protocol,
        &mut state.frontend.wol,
        &mut state.frontend.wol_art,
        &state.shell_layout,
        state.match_state.lan_service.as_ref(),
        &mut state.match_state.session,
        session_mode,
        &mut state.shell_rules,
        &mut state.process_assets,
        agreed_seed,
    )?;
    crate::app::loading::pump::begin_loading(
        state,
        crate::app::loading::pump::LoadingRequest::network(prepared.startup)
            .with_accepted_random_map(prepared.accepted_random_map)
            .with_start_staging(prepared.guest_staging),
    );
    Ok(())
}

/// Dispatch one decoded LAN/WOL setup service event, flushing UI sounds before
/// any returned Entry transition.
pub(crate) fn service_event(state: &mut AppState, event: NetworkSetupEvent) -> anyhow::Result<()> {
    let session_mode = state.match_state.session_mode();
    let route = state.frontend.chrome.shell_route();
    let rules = crate::app::shell_rules::active_rules(
        crate::app::shell_rules::RulesSource::of(route, state.frontend.chrome.screen()),
        &state.shell_rules,
        state.match_state.sim_runtime.rules(),
    );
    let mut sounds = UiSounds::default();
    let result = shell_network_setup::service_event(
        &mut state.platform,
        state.config.game_config(),
        &state.renderer,
        &mut state.shell_art,
        route,
        &mut state.frontend.skirmish_shell_state,
        &mut state.frontend.skirmish_aux,
        &mut state.frontend.multiplayer_shell_runtime,
        &mut state.frontend.multiplayer_setup,
        &mut state.frontend.network_setup_protocol,
        &mut state.frontend.wol,
        &mut state.frontend.wol_art,
        &mut state.dialogs,
        &state.shell_layout,
        &state.maps,
        state.match_state.lan_service.as_ref(),
        &mut state.match_state.session,
        session_mode,
        rules,
        &state.process_assets,
        &state.strings,
        &mut sounds,
        event,
    );
    flush_sounds(state, sounds);
    apply_service_outcome(state, result?)
}

fn apply_service_outcome(state: &mut AppState, outcome: SetupServiceOutcome) -> anyhow::Result<()> {
    match outcome {
        SetupServiceOutcome::None => Ok(()),
        SetupServiceOutcome::FailExternalLaunch(message) => {
            App::fail_external_launch(state, message);
            Ok(())
        }
        SetupServiceOutcome::FailExternalLaunchAndErr { message, error } => {
            App::fail_external_launch(state, message);
            Err(error)
        }
        SetupServiceOutcome::FinishGo {
            seed,
            dialog,
            external,
        } => {
            if external {
                // A direct spawn has no dialog to slide out.
                commit_start(state, seed);
            } else {
                App::leave_shell_dialog_for_network_start(state, dialog, seed);
            }
            Ok(())
        }
        SetupServiceOutcome::LeaveAfterHostLeft { dialog, notice } => {
            leave(state, dialog, SetupLeave::HostLeft { notice });
            Ok(())
        }
        SetupServiceOutcome::LeaveAfterKicked { dialog } => {
            leave(state, dialog, SetupLeave::Back);
            Ok(())
        }
        SetupServiceOutcome::WolNegotiatedStart {
            seed,
            dialog,
            external,
            quick_match,
        } => {
            if external {
                // A watch stays in the lobby. Its service owns the grant and
                // must receive a refused start so it can release the place.
                if !state.external_launch.is_external() {
                    return try_commit_start(state, seed);
                }
                commit_start(state, seed);
            } else if quick_match {
                commit_start(state, seed);
            } else {
                App::leave_shell_dialog_for_network_start(state, dialog, seed);
            }
            Ok(())
        }
        SetupServiceOutcome::WolStartAborted => {
            super::wol::route(state, WolCall::StartAborted);
            Ok(())
        }
    }
}

/// Verify the guest's local map before LAN transport queues Type 13.
pub(crate) fn prepare_lan_guest_handoff(state: &mut AppState) -> anyhow::Result<()> {
    match shell_network_setup::prepare_lan_guest_handoff(
        state.config.game_config(),
        &state.frontend.multiplayer_shell_runtime,
        &mut state.frontend.multiplayer_setup,
        &mut state.frontend.network_setup_protocol,
        &mut state.dialogs,
        &state.maps,
        &mut state.match_state.session,
        &state.process_assets,
        &state.strings,
    ) {
        Ok(()) => Ok(()),
        Err((error, external)) => {
            if external {
                App::fail_external_launch(state, "the direct start handshake failed");
            }
            Err(error)
        }
    }
}

/// GO's handoff failed: open its notice, or end an external launch.
pub(crate) fn fail_go(state: &mut AppState, failure: shell_network_setup::GoFailure) {
    let (label, fallback) = failure.notice();
    let external = shell_network_setup::fail_go_handoff_with_notice(
        &mut state.frontend.multiplayer_setup,
        &mut state.frontend.network_setup_protocol,
        &mut state.dialogs,
        &state.strings,
        label,
        fallback,
    );
    if external {
        App::fail_external_launch(state, "the direct start handshake failed");
    }
}

/// Apply one WOL room member event, then play its cues.
pub(crate) fn wol_room_event(
    state: &mut AppState,
    event: shell_network_setup::RoomMemberEvent<'_>,
) -> anyhow::Result<()> {
    let session_mode = state.match_state.session_mode();
    let rules = crate::app::shell_rules::active_rules(
        state.frontend.chrome.rules_source(),
        &state.shell_rules,
        state.match_state.sim_runtime.rules(),
    );
    let mut sounds = UiSounds::default();
    let result = shell_network_setup::room_member_event(
        &mut state.platform,
        state.config.game_config(),
        &state.renderer,
        &mut state.shell_art,
        state.frontend.chrome.shell_route(),
        &mut state.frontend.skirmish_shell_state,
        &mut state.frontend.skirmish_aux,
        &mut state.frontend.multiplayer_shell_runtime,
        &mut state.frontend.multiplayer_setup,
        &mut state.frontend.network_setup_protocol,
        &mut state.frontend.wol,
        &mut state.frontend.wol_art,
        &mut state.dialogs,
        &state.shell_layout,
        &state.maps,
        state.match_state.lan_service.as_ref(),
        &mut state.match_state.session,
        session_mode,
        rules,
        &state.process_assets,
        &state.strings,
        &mut sounds,
        event,
    );
    flush_sounds(state, sounds);
    result
}

/// What [`route`] answers: for the clock, the earliest deadline for the
/// host's shell timers; for the wheel, whether the room took it.
#[derive(Default)]
pub(crate) struct SetupReply {
    pub(crate) deadline: Option<Instant>,
    pub(crate) taken: bool,
}

/// Route one input to the network setup room and do what it asks, in order:
/// the WOL verify box `0x130` and the page dialog `0xCF` over C2/C9 take it
/// first; otherwise the room, synced to the session, does.
pub(crate) fn route(state: &mut AppState, input: SetupInput<'_>) -> SetupReply {
    let mut reply = SetupReply::default();
    let blocked =
        shell_transition::blocks_shell_input(&state.frontend.slide_context(), &state.exit);
    let Some(input) = input.offered(blocked) else {
        return reply;
    };
    let frontend = &mut state.frontend;
    let over = multiplayer_setup::over_room_input(
        &state.platform,
        &state.renderer,
        &state.shell_layout,
        &state.match_state.session,
        state.match_state.session_mode(),
        &state.match_state.sim_runtime,
        &state.strings,
        &mut frontend.wol,
        &frontend.wol_account,
        &mut frontend.wol_lobby_globals,
        &mut frontend.network_setup_protocol,
        frontend.multiplayer_setup.as_ref(),
        &mut state.dialogs,
        state.match_state.input.cursor_px(),
        &input,
    );
    if let Some(over) = over {
        flush_sounds(state, over.sounds);
        if over.abort_start {
            super::wol::route(state, WolCall::StartAborted);
        }
        reply.deadline = over.deadline;
        return reply;
    }
    let frontend = &mut state.frontend;
    let session_mode = state.match_state.session_mode();
    let rules = crate::app::shell_rules::active_rules(
        frontend.chrome.rules_source(),
        &state.shell_rules,
        state.match_state.sim_runtime.rules(),
    );
    let Some((view, layout)) = multiplayer_setup::synced(
        &state.renderer,
        &state.shell_art,
        &frontend.setup_view_ctx(&state.match_state.session, session_mode),
        &mut state.dialogs,
        &state.shell_layout,
        &state.maps,
        rules,
        &state.process_assets,
        &state.strings,
        !matches!(input, SetupInput::Poll),
    ) else {
        return reply;
    };
    let output = multiplayer_setup::room_input(
        &state.shell_art,
        &mut frontend.skirmish_aux,
        &frontend.wol_lobby_globals,
        &mut frontend.multiplayer_setup,
        &mut state.dialogs,
        &state.match_state.session,
        &state.match_state.input,
        &state.strings,
        RoomSurface {
            view,
            layout,
            touch_send: state.platform.touch_send(),
        },
        input,
    );
    for effect in output.effects {
        match effect {
            RoomEffect::Play(sounds) => flush_sounds(state, sounds),
            RoomEffect::AcknowledgeNotice => {
                let leave_room = shell_network_setup::acknowledge_notice(
                    &state.platform.window,
                    state.frontend.wol.as_ref(),
                    &mut state.frontend.multiplayer_setup,
                    state.frontend.network_setup_protocol.as_ref(),
                    &mut state.dialogs,
                    &state.shell_layout,
                    &state.match_state.session,
                    state.match_state.session_mode(),
                );
                if let Some(dialog) = leave_room {
                    leave(state, dialog, SetupLeave::Back);
                }
            }
            RoomEffect::Action(action) => apply_action(state, action),
            RoomEffect::SubmitChat => {
                route(state, SetupInput::Press(Some(KeyCode::Enter), None));
            }
            RoomEffect::Redraw => state.platform.window.request_redraw(),
        }
    }
    reply.taken = output.taken;
    let Some(repeat) = output.repeat else {
        return reply;
    };
    match multiplayer_setup::countdown(
        &mut state.frontend.multiplayer_setup,
        &mut state.frontend.network_setup_protocol,
    ) {
        Countdown::Lost => reply.deadline = repeat,
        Countdown::Running {
            line,
            start_due,
            deadlines,
        } => {
            if let Some(line) = line {
                apply_action(state, line);
            }
            if start_due {
                // The start was prepared while it counted; let the lobby's `start` go.
                if let Some(protocol) = state.frontend.network_setup_protocol.as_mut() {
                    protocol.hold_start(false);
                }
            }
            reply.deadline = [repeat, deadlines[0], deadlines[1]]
                .into_iter()
                .flatten()
                .min();
        }
    }
    reply
}

/// The clock's turn: the lists' scrollbar repeats, the chat drawer and the
/// start countdown.
pub(crate) fn poll(state: &mut AppState) -> Option<Instant> {
    route(state, SetupInput::Poll).deadline
}
