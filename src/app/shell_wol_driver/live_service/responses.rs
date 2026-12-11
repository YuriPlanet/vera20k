//! Lobby HTTP responses entering the WOL reducers (`Layer::Entry`).

use super::events::apply_event;
use super::requests::{options, restore_accepted_options};
use super::{
    cancel_pending, end_room, fail_start, forget_deleted_account, lobby_says_outdated, maps, notice,
};
use crate::app::services_protocol::Awaiting;
use crate::app::shell_network_setup::NetworkSetupEvent;
use crate::app::shell_wol::live_service::launcher_sign_in;
use crate::app::shell_wol::live_service::sign_in::{
    forget_sign_in, remember_online_name, remember_sign_in, settings_dir,
};
use crate::app::shell_wol::live_service::{
    CANT_CONNECT_TEXT, LOBBY_LOST_TEXT, LiveService, http, update_required_text, wire,
};
use crate::app::shell_wol::{
    NET_STATUS_LOST, WolLoginAccepted, WolServiceEvent, in_match, lobby, lobby_phrases,
    quick_match, service as wol_service, service_event, translation,
};
use crate::app::ui_sound::{UiSounds, play_ui_sounds};
use crate::app::{App, AppState};
use crate::i18n::tr;
use crate::ui::wol_account::AccountSuccess;
use crate::util::time::Instant;
use serde::Deserialize;
use serde_json::{Value, json};

pub(super) fn apply_response(
    state: &mut AppState,
    service: &mut LiveService,
    response: http::Response,
) {
    let mut lobby_event = None;
    match response {
        response @ (http::Response::MapChunk { .. }
        | http::Response::OfficialRulesPack { .. }
        | http::Response::MapUploadPrepared { .. }
        | http::Response::MapUploaded { .. }
        | http::Response::CachedMap { .. }
        | http::Response::MapInstalled { .. }
        | http::Response::MapFailure { .. }
        | http::Response::MapPending { .. }) => {
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            );
            maps::response(
                &mut state.shell_art,
                &mut state.frontend,
                &mut state.dialogs,
                &state.shell_layout,
                &mut state.maps,
                &state.platform,
                &state.config,
                &mut state.match_state,
                rules_source,
                &state.shell_rules,
                &state.process_assets,
                &state.strings,
                &state.renderer,
                service,
                response,
            );
        }
        http::Response::StartRejected { id, retryable } => {
            if !service
                .start_preparation()
                .is_some_and(|start| start.submitted_request == Some(id))
            {
                return;
            }
            cancel_pending(&mut state.frontend, &mut state.match_state, service);
            let mut text = tr(if retryable {
                "VERA:StartLobbyBusy"
            } else {
                "VERA:StartRefusedSetup"
            });
            // VERA: the lobby does not say which player differs; this game
            // can say what it changes.
            if let Some(own) = (!retryable)
                .then(|| {
                    crate::app::shell_network_setup::agreement::own_changes_text(
                        &state.frontend.mods,
                        &state.process_assets,
                    )
                })
                .flatten()
            {
                text.push(' ');
                text.push_str(&own);
            }
            fail_start(state, &text);
        }
        http::Response::Authenticated {
            attempt,
            generated_guest,
            player_id,
            nickname,
            motd,
            sign_in_token,
            lobby_visits,
            campaign_rooms,
            official_rulesets,
        } if attempt == service.auth_attempt()
            && state
                .frontend
                .wol
                .as_ref()
                .is_some_and(|visit| matches!(visit.awaiting(), Awaiting::Connect { .. })) =>
        {
            // The wait may have ended before its queued CancelWait reaches the worker.
            // Only a still-awaited session can set the current name or saved credentials.
            service.set_signing_in_launcher(false);
            let password = std::mem::take(&mut state.frontend.wol_account.password);
            if !generated_guest {
                if !password.is_empty() {
                    crate::util::android_credentials::save(&nickname, &password);
                }
                if let Some(token) = sign_in_token {
                    state.frontend.launcher_sign_in.forget_for(service.lobby());
                    remember_sign_in(
                        settings_dir(state.config.game_config()),
                        service,
                        &nickname,
                        token,
                    );
                }
                remember_online_name(state.config.game_config(), &mut state.settings, &nickname);
            }
            service.set_player_id(player_id);
            state.frontend.wol_account.nickname = nickname;
            // The operator's welcome is the only one: the game has none of its own.
            let motd = motd
                .filter(|motd| !motd.trim().is_empty())
                .unwrap_or_default();
            service_event(
                state,
                WolServiceEvent::Login(Ok(WolLoginAccepted {
                    motd,
                    lobby_visits,
                    campaign_rooms,
                    official_rulesets,
                })),
            );
        }
        http::Response::LoginFailed { attempt, code } if attempt == service.auth_attempt() => {
            state.frontend.wol_account.password.clear();
            // No answer to the launcher's sign-in; the form offers it again.
            let launcher = service.take_signing_in_launcher();
            if launcher {
                state.frontend.launcher_sign_in.signed_out();
            }
            service_event(state, WolServiceEvent::Login(Err(code)));
            // Code 0 is no answer or an unexpected one: TXT_CANT_CONNECT.
            if code == 0 {
                wol_service::replace_open_box_body(
                    state.frontend.wol.as_mut(),
                    &state.platform.window,
                    &launcher_sign_in::note(launcher, &tr(CANT_CONNECT_TEXT)),
                );
            }
        }
        http::Response::SignInRefused {
            attempt,
            message,
            bad_credential,
        } if attempt == service.auth_attempt() => {
            if bad_credential && service.signing_in_remembered() {
                forget_sign_in(settings_dir(state.config.game_config()), service);
            }
            // The lobby refused the launcher's sign-in: gone for this run.
            let launcher = service.take_signing_in_launcher();
            if launcher {
                state.frontend.launcher_sign_in.forget();
            }
            let message = launcher_sign_in::note(launcher, &message);
            state.frontend.wol_account.password.clear();
            service_event(state, WolServiceEvent::Login(Err(0)));
            if !wol_service::replace_open_box_body(
                state.frontend.wol.as_mut(),
                &state.platform.window,
                &message,
            ) {
                let rules = crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
                    ),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                );
                notice(
                    &mut state.frontend,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &state.maps,
                    &state.platform.window,
                    &state.match_state,
                    rules,
                    &state.process_assets,
                    &state.strings,
                    &state.renderer,
                    &message,
                );
            }
        }
        http::Response::UpgradeRequired { attempt, message }
            if attempt == service.auth_attempt() =>
        {
            service.set_signing_in_launcher(false);
            state.frontend.wol_account.password.clear();
            service_event(state, WolServiceEvent::Login(Err(0x8000_4005)));
            // The login has no lobby yet, so a chat line would be lost: the
            // failure's own box says why.
            let text = update_required_text(message.as_deref());
            if !wol_service::replace_open_box_body(
                state.frontend.wol.as_mut(),
                &state.platform.window,
                &text,
            ) {
                let rules = crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
                    ),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                );
                notice(
                    &mut state.frontend,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &state.maps,
                    &state.platform.window,
                    &state.match_state,
                    rules,
                    &state.process_assets,
                    &state.strings,
                    &state.renderer,
                    &text,
                );
            }
            lobby_says_outdated(&mut state.frontend, state.external_launch.is_external());
        }
        http::Response::Outdated { message } => {
            if let Some(text) = service.outdated_notice(message.as_deref()) {
                let rules = crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
                    ),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                );
                notice(
                    &mut state.frontend,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &state.maps,
                    &state.platform.window,
                    &state.match_state,
                    rules,
                    &state.process_assets,
                    &state.strings,
                    &state.renderer,
                    &text,
                );
                lobby_says_outdated(&mut state.frontend, state.external_launch.is_external());
            }
        }
        http::Response::Channels(list) => service_event(
            state,
            WolServiceEvent::Channels {
                kind: list.kind,
                channels: list.channels.into_iter().map(Into::into).collect(),
            },
        ),
        http::Response::WatchListFailed => {
            let rules = crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                ),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            );
            lobby::watch_list_refresh(
                &mut state.frontend,
                &mut state.dialogs,
                &state.shell_layout,
                &state.maps,
                &state.match_state,
                rules,
                &state.process_assets,
                &state.strings,
                &state.renderer,
                lobby::WatchListRefresh::Failed,
            );
        }
        http::Response::Matches {
            list: matches,
            refused_options,
        } => {
            if refused_options.is_some_and(|id| !service.is_room_publication(id)) {
                return;
            }
            let watches = matches.is_some();
            // Compare before replacing the capability: it affects the Watching
            // field in the options we originally sent.
            let legacy_refusal = refused_options.is_some_and(|id| {
                service.take_legacy_refusal(id, watches, || {
                    options(
                        &state.frontend,
                        state.config.game_config(),
                        &state.match_state,
                        &state.process_assets,
                        &state.random,
                    )
                    .ok()
                    .map(|room| json!(room))
                })
            });
            let before = state
                .frontend
                .wol
                .as_mut()
                .and_then(|visit| visit.replace_lobby_watches(watches));
            // A lobby that lists no matches is from before watching, or went
            // back to it: a room whose options carried its Watching goes on
            // without it.
            if !watches
                && state.match_state.session.host()
                && (legacy_refusal || refused_options.is_none() && before != Some(false))
            {
                if state
                    .frontend
                    .network_setup_protocol
                    .as_mut()
                    .is_some_and(|room| room.stop_legacy_watching())
                {
                    let rules = crate::app::shell_rules::active_rules(
                        crate::app::shell_rules::RulesSource::of(
                            state.frontend.chrome.shell_route(),
                            state.frontend.chrome.screen(),
                        ),
                        &state.shell_rules,
                        state.match_state.sim_runtime.rules(),
                    );
                    notice(
                        &mut state.frontend,
                        &mut state.dialogs,
                        &state.shell_layout,
                        &state.maps,
                        &state.platform.window,
                        &state.match_state,
                        rules,
                        &state.process_assets,
                        &state.strings,
                        &state.renderer,
                        &tr("VERA:WatchingNotTaken"),
                    );
                } else if legacy_refusal
                    && let Some(key) = crate::app::shell_network_setup::lobby_refused_option(
                        &mut state.frontend,
                        &mut state.match_state.session,
                    )
                {
                    let rules = crate::app::shell_rules::active_rules(
                        crate::app::shell_rules::RulesSource::of(
                            state.frontend.chrome.shell_route(),
                            state.frontend.chrome.screen(),
                        ),
                        &state.shell_rules,
                        state.match_state.sim_runtime.rules(),
                    );
                    notice(
                        &mut state.frontend,
                        &mut state.dialogs,
                        &state.shell_layout,
                        &state.maps,
                        &state.platform.window,
                        &state.match_state,
                        rules,
                        &state.process_assets,
                        &state.strings,
                        &state.renderer,
                        &tr(key),
                    );
                }
            }
            // A match to watch comes before one that only runs.
            let (watchable, running) = matches
                .map(|list| (list.matches, list.running))
                .unwrap_or_default();
            service_event(
                state,
                WolServiceEvent::Matches(
                    (watchable.into_iter().map(Into::into))
                        .chain(running.into_iter().map(Into::into))
                        .collect(),
                ),
            );
            // Only the public list's own refresh establishes freshness. A
            // room's option probe may belong to an older publication.
            if refused_options.is_none() {
                let refresh = if watches {
                    lobby::WatchListRefresh::Listed
                } else {
                    lobby::WatchListRefresh::Unsupported
                };
                let rules = crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
                    ),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                );
                lobby::watch_list_refresh(
                    &mut state.frontend,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &state.maps,
                    &state.match_state,
                    rules,
                    &state.process_assets,
                    &state.strings,
                    &state.renderer,
                    refresh,
                );
            }
        }
        http::Response::Event(event) => {
            lobby_event = Some((event.kind, event.payload));
        }
        http::Response::CommandCompleted { id, operation } => match operation {
            "options" => {
                if let Some(payload) =
                    service.complete_room_publication(id, &state.match_state.session)
                {
                    lobby_event = Some(("options".to_owned(), payload));
                }
            }
            "finish" => service.finish_completed(id),
            "leave" => service.leave_completed(id),
            "logout" => service.logout_completed(id),
            "relay_ready" | "latency_ready" => service.report_completed(id),
            _ => {}
        },
        http::Response::CommandFailed {
            id,
            operation,
            failure,
        } => match operation {
            "join" | "create" => {
                if lobby::online_request_pending(state.frontend.wol.as_ref(), id) {
                    if let Some(switch) = service.switching_room_mut()
                        && switch.request_id == id
                        && failure == http::CommandFailure::Retryable
                    {
                        switch.failed(Instant::now());
                        return;
                    }
                    if failure == http::CommandFailure::Retryable {
                        // Both responses can be lost after a server-side commit.
                        // Acknowledge cleanup before binding another attempt.
                        service.begin_leave(Instant::now());
                    }
                    let rules = crate::app::shell_rules::active_rules(
                        crate::app::shell_rules::RulesSource::of(
                            state.frontend.chrome.shell_route(),
                            state.frontend.chrome.screen(),
                        ),
                        &state.shell_rules,
                        state.match_state.sim_runtime.rules(),
                    );
                    let step = lobby::online_request_failed(
                        &mut state.frontend,
                        &mut state.dialogs,
                        &state.shell_layout,
                        &state.maps,
                        &state.match_state,
                        rules,
                        &state.process_assets,
                        &state.strings,
                        &state.renderer,
                        id,
                        failure.wol_code(),
                    );
                    if let Some(step) = step {
                        App::apply_step(state, step);
                    }
                }
            }
            // VERA: a refused visit leaves the player in their room
            // (docs/en/lobby-protocol.md "Visiting the lobby").
            "visit_lobby" => {
                let rules = crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
                    ),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                );
                let step = lobby::online_request_failed(
                    &mut state.frontend,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &state.maps,
                    &state.match_state,
                    rules,
                    &state.process_assets,
                    &state.strings,
                    &state.renderer,
                    id,
                    failure.wol_code(),
                );
                if let Some(step) = step {
                    App::apply_step(state, step);
                }
            }
            // A watch joins no room, so nothing needs leaving; a place it
            // took anyway frees itself once its grant runs out.
            "watch" => {
                let rules = crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
                    ),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                );
                let step = lobby::online_request_failed(
                    &mut state.frontend,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &state.maps,
                    &state.match_state,
                    rules,
                    &state.process_assets,
                    &state.strings,
                    &state.renderer,
                    id,
                    failure.wol_code(),
                );
                if let Some(step) = step {
                    App::apply_step(state, step);
                }
            }
            "leave" => service.leave_failed(id, Instant::now()),
            "logout" => service.logout_failed(id, Instant::now()),
            "options"
                if service
                    .start_preparation()
                    .is_some_and(|start| start.publication_request == Some(id)) =>
            {
                service.set_start_preparation(None);
                fail_start(state, &tr("VERA:SettingsNotPublished"));
            }
            "options" if service.note_room_options_failure(id, failure, Instant::now()) => {}
            "options"
                if failure == http::CommandFailure::InvalidOptions
                    && service.is_room_publication(id)
                    && state.match_state.session.campaign_room().is_some() =>
            {
                if let Some(visit) = state.frontend.wol.as_mut() {
                    visit.set_lobby_campaign_rooms(false);
                }
                let rules = crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
                    ),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                );
                notice(
                    &mut state.frontend,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &state.maps,
                    &state.platform.window,
                    &state.match_state,
                    rules,
                    &state.process_assets,
                    &state.strings,
                    &state.renderer,
                    &tr("VERA:CampaignRoomOnlineUnsupported"),
                );
            }
            "options" if failure == http::CommandFailure::InvalidOptions => {
                if service.is_room_publication(id)
                    && let Some(key) = crate::app::shell_network_setup::lobby_refused_newest_option(
                        &mut state.frontend.network_setup_protocol,
                        &mut state.match_state.session,
                    )
                {
                    // The newest room options first: a lobby from before them
                    // lists matches, so the capability check below cannot tell.
                    let rules = crate::app::shell_rules::active_rules(
                        crate::app::shell_rules::RulesSource::of(
                            state.frontend.chrome.shell_route(),
                            state.frontend.chrome.screen(),
                        ),
                        &state.shell_rules,
                        state.match_state.sim_runtime.rules(),
                    );
                    notice(
                        &mut state.frontend,
                        &mut state.dialogs,
                        &state.shell_layout,
                        &state.maps,
                        &state.platform.window,
                        &state.match_state,
                        rules,
                        &state.process_assets,
                        &state.strings,
                        &state.renderer,
                        &tr(key),
                    );
                } else if service.is_room_publication(id) {
                    let rules = crate::app::shell_rules::active_rules(
                        crate::app::shell_rules::RulesSource::of(
                            state.frontend.chrome.shell_route(),
                            state.frontend.chrome.screen(),
                        ),
                        &state.shell_rules,
                        state.match_state.sim_runtime.rules(),
                    );
                    notice(
                        &mut state.frontend,
                        &mut state.dialogs,
                        &state.shell_layout,
                        &state.maps,
                        &state.platform.window,
                        &state.match_state,
                        rules,
                        &state.process_assets,
                        &state.strings,
                        &state.renderer,
                        &tr("VERA:OnlineRequestRefused"),
                    );
                    // Only a fresh 404 for this publication can confirm rollback.
                    let _ = service.send_request(http::Request::Matches {
                        refused_options: Some(id),
                    });
                }
            }
            "choices"
                if service
                    .room()
                    .pending_choices
                    .as_ref()
                    .is_some_and(|choices| choices.request_id == id) =>
            {
                service.room_mut().pending_choices = None;
                restore_accepted_options(state, service);
                let rules = crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
                    ),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                );
                notice(
                    &mut state.frontend,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &state.maps,
                    &state.platform.window,
                    &state.match_state,
                    rules,
                    &state.process_assets,
                    &state.strings,
                    &state.renderer,
                    &tr("VERA:ChoicesRefused"),
                );
            }
            "ready" if service.room().last_ready_request == Some((id, service.revision())) => {
                if failure != http::CommandFailure::Retryable {
                    // The lobby refused these settings, usually because the
                    // room has already moved on: the guest's automatic
                    // Accept waits for the next ones.
                    let _ = crate::app::shell_network_setup::refuse_local_acceptance(
                        &mut state.frontend.network_setup_protocol,
                        &mut state.match_state.session,
                    );
                } else if let Some(index) = state
                    .match_state
                    .session
                    .network_setup()
                    .map(|launch| launch.local_player_index)
                {
                    // A lost request: the automatic Accept sends it again.
                    let _ = crate::app::shell_network_setup::service_event(
                        state,
                        NetworkSetupEvent::PlayerReady {
                            index,
                            accepted: false,
                        },
                    );
                }
            }
            // The room moved on before these reached the lobby: the host
            // changed its settings again, as a dragged slider does at each
            // step, or a player came or went. Its next options send the map
            // status again, with the host's ready; a guest's ready follows
            // its Accept, the automatic one in VERA's room.
            "map_status" | "ready" if failure == http::CommandFailure::StaleRevision => {}
            "finish" => {
                let first_failure = service
                    .finishing()
                    .is_some_and(|finish| finish.request_id == id && finish.failures == 0);
                if service.finish_failed(id, failure, Instant::now()) {
                    // No room comes back: the waiting runner goes to the lobby.
                    let rules_source = crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
                    );
                    lobby::room_refused(
                        &mut state.frontend,
                        &mut state.dialogs,
                        &state.shell_layout,
                        &state.maps,
                        &mut state.match_state,
                        rules_source,
                        &state.shell_rules,
                        &state.process_assets,
                        &state.strings,
                        &state.renderer,
                    );
                } else if first_failure && failure != http::CommandFailure::AlreadyFinished {
                    let rules = crate::app::shell_rules::active_rules(
                        crate::app::shell_rules::RulesSource::of(
                            state.frontend.chrome.shell_route(),
                            state.frontend.chrome.screen(),
                        ),
                        &state.shell_rules,
                        state.match_state.sim_runtime.rules(),
                    );
                    notice(
                        &mut state.frontend,
                        &mut state.dialogs,
                        &state.shell_layout,
                        &state.maps,
                        &state.platform.window,
                        &state.match_state,
                        rules,
                        &state.process_assets,
                        &state.strings,
                        &state.renderer,
                        &tr("VERA:FinishingPreviousMatch"),
                    );
                }
            }
            // A refused ladder lookup leaves the tables as they were; the
            // high-score sink only logs a failure (`0x007A3B30`).
            "ladder" => {}
            // The match ended for its players: the watcher plays on to the
            // end of the stream with the grant it holds, which outlasts the
            // delay (docs/en/lobby-protocol.md "Watching").
            "renew_watch" if failure != http::CommandFailure::Retryable => {
                service.set_relay_renewal_due(None);
            }
            "renew_watch" | "unwatch" => {}
            "relay_ready" | "latency_ready" => {
                if !service.report_failed(id, failure, Instant::now()) {
                    let rules = crate::app::shell_rules::active_rules(
                        crate::app::shell_rules::RulesSource::of(
                            state.frontend.chrome.shell_route(),
                            state.frontend.chrome.screen(),
                        ),
                        &state.shell_rules,
                        state.match_state.sim_runtime.rules(),
                    );
                    notice(
                        &mut state.frontend,
                        &mut state.dialogs,
                        &state.shell_layout,
                        &state.maps,
                        &state.platform.window,
                        &state.match_state,
                        rules,
                        &state.process_assets,
                        &state.strings,
                        &state.renderer,
                        &tr("VERA:OnlineRequestRefused"),
                    );
                }
            }
            _ => {
                let rules = crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
                    ),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                );
                notice(
                    &mut state.frontend,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &state.maps,
                    &state.platform.window,
                    &state.match_state,
                    rules,
                    &state.process_assets,
                    &state.strings,
                    &state.renderer,
                    &tr("VERA:OnlineRequestRefused"),
                )
            }
        },
        http::Response::Translated { id, outcome } => {
            if let Some((line, target, reply)) =
                service.translation_reply(id, outcome, Instant::now())
            {
                let mut sounds = UiSounds::default();
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                );
                translation::show(
                    &mut state.frontend,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &state.maps,
                    &state.platform,
                    &mut state.match_state,
                    rules_source,
                    &state.shell_rules,
                    &state.process_assets,
                    &state.strings,
                    &state.renderer,
                    &state.diag,
                    &mut sounds,
                    &state.settings,
                    line,
                    target,
                    &reply,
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
        }
        http::Response::AccountAnswered { attempt, answer } => {
            if let Ok(AccountSuccess::Deleted(name)) = &answer {
                forget_deleted_account(
                    &mut state.frontend,
                    &mut state.dialogs,
                    state.config.game_config(),
                    &mut state.settings,
                    service.lobby(),
                    name,
                );
            }
            if state
                .frontend
                .wol
                .as_ref()
                .is_some_and(|visit| visit.account_attempt() == attempt)
            {
                service_event(state, WolServiceEvent::Account(answer));
            }
        }
        http::Response::Failure(label) => {
            let rules = crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                ),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            );
            notice(
                &mut state.frontend,
                &mut state.dialogs,
                &state.shell_layout,
                &state.maps,
                &state.platform.window,
                &state.match_state,
                rules,
                &state.process_assets,
                &state.strings,
                &state.renderer,
                &tr(label),
            )
        }
        http::Response::LobbyUnreachable => {
            let rules = crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                ),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            );
            notice(
                &mut state.frontend,
                &mut state.dialogs,
                &state.shell_layout,
                &state.maps,
                &state.platform.window,
                &state.match_state,
                rules,
                &state.process_assets,
                &state.strings,
                &state.renderer,
                &tr("VERA:OnlineNotResponding"),
            )
        }
        http::Response::LobbyReachable => {
            let rules = crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                ),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            );
            notice(
                &mut state.frontend,
                &mut state.dialogs,
                &state.shell_layout,
                &state.maps,
                &state.platform.window,
                &state.match_state,
                rules,
                &state.process_assets,
                &state.strings,
                &state.renderer,
                &tr("VERA:OnlineRespondingAgain"),
            )
        }
        http::Response::LobbyLost => {
            // A match keeps its relay through a lobby outage; this asks
            // again after it.
            if in_match(state.frontend.wol.as_ref())
                || crate::app::loading::pump::network_loading_active(
                    state.frontend.chrome.screen(),
                    &state.loading,
                )
            {
                return;
            }
            // The worker keeps the bearer and logs it out at the next
            // sign-in, so the name is free again.
            let _ = service.send_request(http::Request::Abandon);
            if !state
                .frontend
                .wol
                .as_ref()
                .is_some_and(|visit| visit.connected())
            {
                return;
            }
            end_room(
                &mut state.frontend,
                &state.platform.window,
                &mut state.match_state,
                service,
            );
            // The native disconnect: a box over the lobby, or none where the
            // runner has no lobby (Quick Match), which then gets one at the
            // welcome.
            service_event(state, WolServiceEvent::NetStatus(NET_STATUS_LOST));
            let text = tr(LOBBY_LOST_TEXT);
            if !lobby::replace_box_body(state.frontend.wol.as_mut(), &text)
                && !wol_service::show_text_box(
                    &mut state.frontend,
                    &mut state.dialogs,
                    &state.platform.window,
                    &state.strings,
                    &text,
                )
            {
                let rules = crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
                    ),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                );
                notice(
                    &mut state.frontend,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &state.maps,
                    &state.platform.window,
                    &state.match_state,
                    rules,
                    &state.process_assets,
                    &state.strings,
                    &state.renderer,
                    &text,
                );
            }
        }
        http::Response::Offline => {
            crate::app::loading::pump::cancel_network_loading(
                state,
                &tr("VERA:OnlineSessionEndedWhileLoading"),
            );
            end_room(
                &mut state.frontend,
                &state.platform.window,
                &mut state.match_state,
                service,
            );
            // The bearer session is definitively gone; a new login has no
            // authority to retry cleanup for the old server session.
            service.clear_cleanup();
            if let Some(spawned) = state
                .frontend
                .wol
                .as_mut()
                .and_then(|visit| visit.spawned_mut())
            {
                // Nothing is left to finish or leave with this bearer. A
                // running match continues on its relay; an admission ends.
                spawned.mark_cleanup_begun();
                if !in_match(state.frontend.wol.as_ref()) {
                    crate::app::App::fail_external_launch(
                        state,
                        "the match service ended this session",
                    );
                }
                return;
            }
            service_event(state, WolServiceEvent::NetStatus(NET_STATUS_LOST))
        }
        http::Response::Authenticated { .. }
        | http::Response::LoginFailed { .. }
        | http::Response::UpgradeRequired { .. }
        | http::Response::SignInRefused { .. } => {}
    }
    if let Some((kind, payload)) = lobby_event {
        // The reason goes in the log: a guest who sees too little of the
        // host's room can only tell from it which check refused it.
        if let Err(error) = apply_event(state, service, &kind, payload) {
            log::warn!("Online lobby update rejected: kind={kind}: {error:#}");
            let rules = crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                ),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            );
            notice(
                &mut state.frontend,
                &mut state.dialogs,
                &state.shell_layout,
                &state.maps,
                &state.platform.window,
                &state.match_state,
                rules,
                &state.process_assets,
                &state.strings,
                &state.renderer,
                &tr("VERA:InvalidLobbyUpdate"),
            );
        }
    }
}

/// A `chat` event's payload.
#[derive(Deserialize)]
pub(super) struct Chat {
    pub(super) from: wire::Member,
    pub(super) text: String,
    #[serde(default)]
    pub(super) private: bool,
    #[serde(default)]
    pub(super) action: bool,
    // The matchbot's replies; its `Start` carries the pairing.
    #[serde(default)]
    pub(super) ansi: bool,
    #[serde(default)]
    pub(super) quick_match: Option<quick_match::MatchStart>,
    #[serde(default)]
    pub(super) sent_at: Option<u64>,
    /// VERA: said in the public lobby this player visits from their room.
    #[serde(default)]
    pub(super) visit: bool,
    /// The lobby's own lines as phrases (`lobby_phrases`), read
    /// only once the event decodes, so that a shape this game does not know
    /// leaves the line in `text`.
    #[serde(default)]
    pub(super) phrases: Value,
}

impl Chat {
    /// The line in the language in use when the lobby said it as phrases
    /// that VERA's language files hold, else the lobby's `text`, and whether
    /// it is the former. A matchbot reply's phrases say what follows its
    /// first word, the reply's kind, which its Quick Match runner reads
    /// (`Info`).
    pub(super) fn shown_text(&self) -> (Vec<u16>, bool) {
        let Some(said) =
            serde_json::from_value::<Vec<lobby_phrases::Phrase>>(self.phrases.clone())
                .ok()
                .and_then(|phrases| lobby_phrases::localized(&phrases))
        else {
            return (self.text.encode_utf16().collect(), false);
        };
        let said = match self.text.split_once(' ') {
            Some((kind, _)) if self.ansi => format!("{kind} {said}"),
            _ => said,
        };
        (said.encode_utf16().collect(), true)
    }

    /// Whether the line is the lobby's own and says one of `keys`. Only the
    /// lobby's own lines carry `phrases`. Only their keys are read, so values
    /// a newer lobby adds that this game cannot show still count.
    fn says_any(&self, keys: &[&str]) -> bool {
        #[derive(Deserialize)]
        struct Said {
            key: String,
        }
        Vec::<Said>::deserialize(&self.phrases).is_ok_and(|phrases| {
            phrases
                .iter()
                .any(|phrase| keys.contains(&phrase.key.as_str()))
        })
    }

    /// The lobby's line that a newer release is out (`NewRelease`), which a
    /// game older than the newest release hears once per release.
    pub(super) fn announces_release(&self) -> bool {
        self.says_any(&["NewRelease"])
    }

    /// VERA: the lobby's line that a player's game differs from the host's,
    /// which no match between them can start with: another version, build or
    /// rules (docs/en/lobby-protocol.md). The room shows it red
    /// (`wol_chat::WARNING_COLOR`).
    pub(super) fn warns_of_other_game(&self) -> bool {
        self.says_any(&[
            "VersionMismatch",
            "ReleaseMismatch",
            "HostReleaseMismatch",
            "BuildMismatch",
            "RulesMismatch",
            "HostRulesMismatch",
            "RulesDifferFromHost",
            "HostRulesDifferFromOthers",
        ])
    }

    /// The pairing of the matchbot's `Start` that `local` hosts; only its
    /// ANSI text carries one.
    pub(super) fn hosted_pairing(&self, local: &str) -> Option<quick_match::MatchStart> {
        let pairing = self.quick_match.clone().filter(|_| self.ansi)?;
        quick_match::hosted_pairing(local, &self.text, self.private, pairing)
    }
}
