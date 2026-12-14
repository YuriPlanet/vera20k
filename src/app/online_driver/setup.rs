// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Entry-layer driver for network setup lifecycle, input, polling, service
//! outcomes, and match start handoff (`Layer::Entry`).

use crate::app::frontend::shell_transition::{self, ShellSlideKind};
use crate::app::input::multiplayer_setup::{self, SetupMouseOutcome, SetupUiEvent};
use crate::app::shell_network_setup::{
    self, NetworkSetupEvent, SetupActionOutcome, SetupServiceOutcome,
};
use crate::app::ui_sound::{UiSound, UiSounds, play_ui_sounds};
use crate::app::{App, AppState};
use crate::skirmish_launch::SkirmishHumanSlot;
use crate::ui::multiplayer_setup::{SetupAction, SetupDialog, SetupFlavor, SetupView};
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

/// Setup Back/failure returns to the service lobby that created it: a fresh
/// LAN BB, or the WOL lobby 0x113 with its channel list re-requested.
pub(crate) fn open_service_lobby(state: &mut AppState, dialog: SetupDialog) {
    if dialog.wol() {
        super::wol::open_lobby(state, false);
    } else {
        super::lan::open_lan_lobby(state);
    }
}

pub(crate) fn abandon_host_setup(state: &mut AppState, dialog: SetupDialog) {
    if dialog.wol() {
        crate::app::shell_wol::lobby::host_setup_left(state.frontend.wol.as_mut());
    }
    open_service_lobby(state, dialog);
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
            abandon_host_setup(state, dialog);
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
        super::wol::reenter_after_match(state);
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

/// The shared CE owner admitted its OK/default key.
pub(crate) fn acknowledge_notice(state: &mut AppState) {
    let session_mode = state.match_state.session_mode();
    let leave = shell_network_setup::acknowledge_notice(
        &state.platform.window,
        state.frontend.wol.as_ref(),
        &mut state.frontend.multiplayer_setup,
        state.frontend.network_setup_protocol.as_ref(),
        &mut state.dialogs,
        &state.shell_layout,
        &state.match_state.session,
        session_mode,
    );
    if let Some(dialog) = leave {
        App::leave_shell_dialog(state, ShellSlideKind::NetworkSetup(dialog), commit_back);
    }
}

/// Apply one setup control action and execute any Entry transition it requests.
/// VERA's room host's Start runs its countdown first: the press prepares the
/// start and holds the lobby's `start`, a second press aborts it, and [`poll`]
/// lets it go when the count runs out.
pub(crate) fn apply_action(state: &mut AppState, mut action: SetupAction) {
    let mut counting_started = false;
    let mut too_few_armies = false;
    // The lobby refuses a match of fewer than two armies (humans and computers).
    // A campaign room's map brings its own, so its host may start alone.
    let campaign = state.match_state.session.campaign_room().is_some();
    let armies = state
        .match_state
        .session
        .network_setup()
        .map_or(0, |launch| launch.humans.len() + launch.opponents.len());
    if matches!(action, SetupAction::Start) {
        let dialog = shell_network_setup::dialog(
            state.frontend.wol.as_ref(),
            &state.shell_layout,
            &state.match_state.session,
            state.match_state.session_mode(),
        );
        let in_progress =
            shell_network_setup::start_phase(state.frontend.network_setup_protocol.as_ref())
                .in_progress();
        if let Some(ui) = state
            .frontend
            .multiplayer_setup
            .as_mut()
            .filter(|_| dialog.modern && dialog.host)
        {
            let counting = ui.start_counting();
            // After the countdown the start is under way; another press does nothing.
            if !counting && in_progress {
                return;
            }
            if !counting && !campaign && armies < 2 {
                // Say so now, not after the countdown.
                too_few_armies = true;
            } else {
                ui.toggle_start_countdown(Instant::now());
                if let Some(protocol) = state.frontend.network_setup_protocol.as_mut() {
                    if counting {
                        protocol.abort_start();
                    } else {
                        // The settings are confirmed and the guests accept while it
                        // counts; the lobby's `start` waits for its end.
                        protocol.hold_start(true);
                    }
                }
                if counting {
                    let line = crate::i18n::tr("VERA:StartCancelled");
                    action = SetupAction::Chat(line.encode_utf16().collect());
                } else {
                    counting_started = true;
                }
            }
        }
        if too_few_armies {
            shell_network_setup::room_notice(
                &state.renderer,
                state.frontend.chrome.shell_route(),
                &mut state.frontend.multiplayer_setup,
                &mut state.frontend.wol,
                &mut state.dialogs,
                &state.shell_layout,
                &state.match_state.session,
                state.match_state.session_mode(),
                &crate::i18n::tr("VERA:StartNeedsTwoArmies"),
            );
            return;
        }
    }
    let session_mode = state.match_state.session_mode();
    let route = state.frontend.chrome.shell_route();
    let rules_source =
        crate::app::shell_rules::RulesSource::of(route, state.frontend.chrome.screen());
    let outcome = shell_network_setup::apply_action(
        state.config.game_config(),
        &state.renderer,
        &mut state.shell_art,
        route,
        rules_source,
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
        action,
    );
    match outcome {
        SetupActionOutcome::None => {}
        SetupActionOutcome::LeaveBack(dialog) => {
            App::leave_shell_dialog(state, ShellSlideKind::NetworkSetup(dialog), commit_back);
        }
        SetupActionOutcome::ChooseMap(dialog) => {
            App::leave_shell_dialog(
                state,
                ShellSlideKind::NetworkSetup(dialog),
                |state| {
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
                },
            );
        }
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
        end_countdown(
            &mut state.frontend.multiplayer_setup,
            &mut state.frontend.network_setup_protocol,
        );
    }
}

/// The host's countdown ends without a start: its label is back to Start and
/// the lobby's `start` is no longer held.
fn end_countdown(
    ui: &mut crate::app::frontend::online_owners::MultiplayerSetupOwner,
    protocol: &mut Option<shell_network_setup::NetworkSetupProtocol>,
) {
    if let Some(ui) = ui.as_mut() {
        ui.toggle_start_countdown(Instant::now());
    }
    if let Some(protocol) = protocol.as_mut() {
        protocol.hold_start(false);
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
        if state.external_launch.is_external() {
            App::fail_external_launch(state, &crate::i18n::tr("VERA:StartRefusedSetup"));
        } else if shell_network_setup::quick_match(state.frontend.network_setup_protocol.as_ref()) {
            super::wol::start_aborted(state);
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
pub(crate) fn service_event(
    state: &mut AppState,
    event: NetworkSetupEvent,
) -> anyhow::Result<()> {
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

fn apply_service_outcome(
    state: &mut AppState,
    outcome: SetupServiceOutcome,
) -> anyhow::Result<()> {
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
            App::leave_shell_dialog(
                state,
                ShellSlideKind::NetworkSetup(dialog),
                move |state| {
                    commit_back(state);
                    // VERA's notice belongs to the lobby opened after setup is retired.
                    if notice {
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
                },
            );
            Ok(())
        }
        SetupServiceOutcome::LeaveAfterKicked { dialog } => {
            App::leave_shell_dialog(state, ShellSlideKind::NetworkSetup(dialog), commit_back);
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
            super::wol::start_aborted(state);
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

pub(crate) fn fail_go_handoff(state: &mut AppState) {
    fail_go_handoff_with_notice(state, "TXT_UNABLE_PLAY_WAAUGH", "TXT_UNABLE_PLAY_WAAUGH");
}

/// GO's delivery failed: fail the handoff with the not-responding notice.
pub(crate) fn fail_go_delivery(state: &mut AppState) {
    fail_go_handoff_with_notice(
        state,
        "TXT_SYSTEM_NOT_RESPONDING",
        "The other system is not responding.",
    );
}

pub(crate) fn fail_go_handoff_with_notice(state: &mut AppState, label: &str, fallback: &str) {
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

/// Route pointer input while the WOL `0x130` connection verify box is open.
pub(crate) fn verify_pointer(state: &mut AppState, down: Option<bool>) {
    let mut sounds = UiSounds::default();
    let session_mode = state.match_state.session_mode();
    let abort = shell_network_setup::verify_pointer(
        &state.renderer.gpu,
        state.frontend.wol.as_ref(),
        &mut state.frontend.network_setup_protocol,
        &state.shell_layout,
        &state.match_state.session,
        session_mode,
        state.match_state.input.cursor_px(),
        &mut sounds,
        down,
    );
    flush_sounds(state, sounds);
    if abort {
        super::wol::start_aborted(state);
    }
}

/// Apply one WOL room join event from Entry drivers and diagnostic captures.
pub(crate) fn wol_user_joined(state: &mut AppState, name: String) -> anyhow::Result<()> {
    let route = state.frontend.chrome.shell_route();
    let session_mode = state.match_state.session_mode();
    let rules = crate::app::shell_rules::active_rules(
        crate::app::shell_rules::RulesSource::of(route, state.frontend.chrome.screen()),
        &state.shell_rules,
        state.match_state.sim_runtime.rules(),
    );
    let mut sounds = UiSounds::default();
    let result = shell_network_setup::user_joined(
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
        name,
    );
    flush_sounds(state, sounds);
    result
}

/// Apply one WOL room leave event from Entry drivers and diagnostic captures.
pub(crate) fn wol_user_left(
    state: &mut AppState,
    name: &str,
    operator: bool,
) -> anyhow::Result<()> {
    let route = state.frontend.chrome.shell_route();
    let session_mode = state.match_state.session_mode();
    let rules = crate::app::shell_rules::active_rules(
        crate::app::shell_rules::RulesSource::of(route, state.frontend.chrome.screen()),
        &state.shell_rules,
        state.match_state.sim_runtime.rules(),
    );
    let mut sounds = UiSounds::default();
    let result = shell_network_setup::user_left(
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
        name,
        operator,
    );
    flush_sounds(state, sounds);
    result
}

/// Apply one WOL room readiness event from Entry drivers and diagnostic captures.
pub(crate) fn wol_player_ready(
    state: &mut AppState,
    name: &str,
    value: i32,
) -> anyhow::Result<()> {
    let route = state.frontend.chrome.shell_route();
    let session_mode = state.match_state.session_mode();
    let rules = crate::app::shell_rules::active_rules(
        crate::app::shell_rules::RulesSource::of(route, state.frontend.chrome.screen()),
        &state.shell_rules,
        state.match_state.sim_runtime.rules(),
    );
    let mut sounds = UiSounds::default();
    let result = shell_network_setup::player_ready(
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
        name,
        value,
    );
    flush_sounds(state, sounds);
    result
}

/// Apply one WOL room map-status event from Entry drivers and diagnostic captures.
pub(crate) fn wol_map_status(
    state: &mut AppState,
    name: &str,
    status: u8,
) -> anyhow::Result<()> {
    let route = state.frontend.chrome.shell_route();
    let session_mode = state.match_state.session_mode();
    let rules = crate::app::shell_rules::active_rules(
        crate::app::shell_rules::RulesSource::of(route, state.frontend.chrome.screen()),
        &state.shell_rules,
        state.match_state.sim_runtime.rules(),
    );
    let mut sounds = UiSounds::default();
    let result = shell_network_setup::map_status(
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
        name,
        status,
    );
    flush_sounds(state, sounds);
    result
}

fn synced_room(
    state: &mut AppState,
    activate: bool,
) -> Option<(SetupView, crate::ui::multiplayer_setup::MultiplayerSetupLayout)> {
    let session_mode = state.match_state.session_mode();
    let rules = crate::app::shell_rules::active_rules(
        crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        ),
        &state.shell_rules,
        state.match_state.sim_runtime.rules(),
    );
    let ctx = state
        .frontend
        .setup_view_ctx(&state.match_state.session, session_mode);
    multiplayer_setup::synced(
        &state.renderer,
        &state.shell_art,
        &ctx,
        &mut state.dialogs,
        &state.shell_layout,
        &state.maps,
        rules,
        &state.process_assets,
        &state.strings,
        activate,
    )
}

pub(crate) fn key(state: &mut AppState, event: &KeyEvent) {
    if !event.state.is_pressed()
        || shell_transition::blocks_shell_input(&state.frontend.slide_context(), &state.exit)
    {
        return;
    }
    let code = if let PhysicalKey::Code(code) = event.physical_key {
        Some(code)
    } else {
        None
    };
    key_press(state, code, event.text.as_deref());
}

pub(crate) fn key_press(state: &mut AppState, code: Option<KeyCode>, text: Option<&str>) {
    // WOL Start Game Now's 0x130 has no key handling; the locked C2/C9
    // under it takes none either.
    if shell_network_setup::verify(state.frontend.network_setup_protocol.as_ref()).is_some() {
        return;
    }
    // The page dialog 0xCF runs its own modal loop over C2/C9.
    if crate::app::shell_wol::page::open(state.frontend.wol.as_ref()) {
        crate::app::shell_wol::page::key_press(
            state.frontend.wol.as_mut(),
            &state.frontend.wol_account,
            &mut state.frontend.wol_lobby_globals,
            &mut state.dialogs,
            &state.platform,
            &state.match_state.session,
            &state.match_state.sim_runtime,
            &state.strings,
            &state.renderer,
            code,
            text,
        );
        return;
    }
    // The native 5D3490 message box owns all input while its CE runs, and
    // VERA's boxes (Game Options, the map offer) take the keys before the
    // chat: their Default/Cancel buttons answer Enter and Escape.
    if multiplayer_setup::boxed_active(state.frontend.multiplayer_setup.as_ref()) {
        let key = code.and_then(|code| crate::ui::shell::controller::gui_key(code, false));
        if let Some(key) = key
            && let Some((view, _)) = synced_room(state, true)
        {
            state.dialogs.on_input(vera20k_gui::InputEvent::Key(key));
            handle_events(state, &view);
        }
        return;
    }
    let Some((view, _)) = synced_room(state, true) else {
        return;
    };
    // VERA's room: Enter opens the chat drawer, as a press on it does.
    if view.dialog.modern
        && code == Some(KeyCode::Enter)
        && let Some(ui) = state.frontend.multiplayer_setup.as_mut()
        && !ui.chat_log_expanded
    {
        ui.set_chat_log_expanded(true, crate::util::time::Instant::now());
    }
    // NewEdit consumes all keyboard input while chat has focus. Escape is
    // inert there; a free Escape opens VERA's Esc menu before it gets here.
    // Enter appends CRLF before shared 5EDD00/5DE360 submission.
    let chat = crate::ui::lan_shell::chat_key(&mut state.dialogs, view.page().dialog, code, text);
    if let Some(action) = chat.map(SetupAction::Chat) {
        apply_action(state, action);
    }
}

pub(crate) fn cursor_moved(state: &mut AppState) {
    if shell_network_setup::verify(state.frontend.network_setup_protocol.as_ref()).is_some() {
        verify_pointer(state, None);
        return;
    }
    if crate::app::shell_wol::page::open(state.frontend.wol.as_ref()) {
        let mut sounds = UiSounds::default();
        crate::app::shell_wol::page::cursor_moved(
            state.frontend.wol.as_mut(),
            &mut state.dialogs,
            &state.platform.window,
            state.match_state.input.cursor_px(),
            &state.renderer,
            &mut sounds,
        );
        flush_sounds(state, sounds);
        return;
    }
    let Some((view, layout)) = synced_room(state, true) else {
        return;
    };
    if !multiplayer_setup::cursor_moved_room(
        &state.shell_art,
        &state.frontend.wol_lobby_globals,
        &mut state.frontend.multiplayer_setup,
        &mut state.dialogs,
        &state.match_state.session,
        &state.match_state.input,
        &state.strings,
        state.platform.touch_send(),
        &view,
        layout,
    ) {
        return;
    }
    handle_events(state, &view);
}

pub(crate) fn mouse(state: &mut AppState, button: MouseButton, pressed: bool) {
    if button != MouseButton::Left
        || shell_transition::blocks_shell_input(&state.frontend.slide_context(), &state.exit)
    {
        return;
    }
    if shell_network_setup::verify(state.frontend.network_setup_protocol.as_ref()).is_some() {
        verify_pointer(state, Some(pressed));
        return;
    }
    if crate::app::shell_wol::page::open(state.frontend.wol.as_ref()) {
        let mut sounds = UiSounds::default();
        crate::app::shell_wol::page::mouse(
            state.frontend.wol.as_mut(),
            &state.frontend.wol_account,
            &mut state.frontend.wol_lobby_globals,
            &mut state.dialogs,
            &state.platform.window,
            state.match_state.input.cursor_px(),
            &state.match_state.session,
            &state.match_state.sim_runtime,
            &state.strings,
            &state.renderer,
            &mut sounds,
            pressed,
        );
        flush_sounds(state, sounds);
        return;
    }
    let Some((view, layout)) = synced_room(state, true) else {
        return;
    };
    match multiplayer_setup::mouse_room(
        &state.shell_art,
        &mut state.frontend.skirmish_aux,
        &mut state.frontend.multiplayer_setup,
        &mut state.dialogs,
        &state.match_state.input,
        state.platform.touch_send(),
        &view,
        layout,
        pressed,
    ) {
        SetupMouseOutcome::None => {}
        SetupMouseOutcome::SubmitChat => {
            key_press(state, Some(KeyCode::Enter), None);
        }
        SetupMouseOutcome::DispatchEvents => handle_events(state, &view),
    }
}

/// Original scrollbar timers: one callback, no catch-up burst; no wheel or
/// arrow-key path exists in the native ComboDropWin/list subclasses.
pub(crate) fn poll(state: &mut AppState) -> Option<Instant> {
    if shell_network_setup::verify(state.frontend.network_setup_protocol.as_ref()).is_some() {
        return shell_network_setup::verify_poll_scroll(&mut state.frontend.network_setup_protocol);
    }
    if multiplayer_setup::notice_active(state.frontend.multiplayer_setup.as_ref()) {
        return None;
    }
    let (view, _) = synced_room(state, false)?;
    let deadline = multiplayer_setup::poll_room(&mut state.dialogs, &view)?;
    handle_events(state, &view);
    let animation_deadline = state
        .frontend
        .multiplayer_setup
        .as_mut()
        .and_then(|ui| ui.poll_chat_log_expansion(Instant::now()));
    // The host's start countdown: the next second's label, or the start.
    let (start_due, countdown_deadline) = state
        .frontend
        .multiplayer_setup
        .as_mut()
        .map_or((false, None), |ui| ui.poll_start_countdown(Instant::now()));
    // The start fell through while it counted (a guest left, the settings
    // were not agreed): the countdown ends with it.
    let lost = state
        .frontend
        .multiplayer_setup
        .as_ref()
        .is_some_and(|ui| ui.start_counting())
        && !shell_network_setup::start_phase(state.frontend.network_setup_protocol.as_ref())
            .in_progress();
    if lost {
        end_countdown(
            &mut state.frontend.multiplayer_setup,
            &mut state.frontend.network_setup_protocol,
        );
        return deadline;
    }
    let tick = state
        .frontend
        .multiplayer_setup
        .as_mut()
        .and_then(|ui| ui.countdown_tick(Instant::now()));
    if let Some(left) = tick {
        // One second of the countdown as a chat line the whole room reads.
        let line = crate::i18n::tr_fill("VERA:StartCountdown", &[("seconds", &left)]);
        apply_action(state, SetupAction::Chat(line.encode_utf16().collect()));
    }
    if start_due {
        // The start was prepared while it counted; let the lobby's `start` go.
        if let Some(protocol) = state.frontend.network_setup_protocol.as_mut() {
            protocol.hold_start(false);
        }
    }
    [deadline, animation_deadline, countdown_deadline]
        .into_iter()
        .flatten()
        .min()
}

/// Route wheel input to VERA's room when it owns the pointer.
pub(crate) fn wheel(state: &mut AppState, lines: f32) -> bool {
    if lines == 0.0
        || multiplayer_setup::notice_active(state.frontend.multiplayer_setup.as_ref())
        || shell_network_setup::verify(state.frontend.network_setup_protocol.as_ref()).is_some()
        || crate::app::shell_wol::page::open(state.frontend.wol.as_ref())
    {
        return false;
    }
    let Some((view, layout)) = synced_room(state, true) else {
        return false;
    };
    let Some(taken) = multiplayer_setup::wheel_room(
        &mut state.frontend.multiplayer_setup,
        &mut state.dialogs,
        &state.match_state.input,
        &view,
        &layout,
        lines,
    ) else {
        return false;
    };
    handle_events(state, &view);
    taken
}

/// The widgets' cues, then the session actions they asked for, in order
/// (the roster's scrollbar and the chat log keep their own tops; the chat
/// log's rows take no selection).
fn handle_events(state: &mut AppState, view: &SetupView) {
    if state.frontend.multiplayer_setup.is_none() {
        return;
    }
    let mut sounds = UiSounds::default();
    let events =
        crate::app::shell_main_menu::shell_page_events(&mut state.dialogs, &mut sounds, false);
    flush_sounds(state, sounds);
    for event in events {
        if let Some(step) = multiplayer_setup::handle_page_event(
            &mut state.frontend.multiplayer_setup,
            &mut state.dialogs,
            view,
            event,
        ) {
            match step {
                SetupUiEvent::AcknowledgeNotice => acknowledge_notice(state),
                SetupUiEvent::DropRow { row, group } => {
                    flush_sounds(state, UiSound::GuiMainButton.into());
                    apply_action(state, SetupAction::DropRow { row, group });
                }
                SetupUiEvent::Action(action) => apply_action(state, action),
            }
        }
    }
    state.platform.window.request_redraw();
}
