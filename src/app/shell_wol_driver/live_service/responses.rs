//! Lobby HTTP responses entering the WOL reducers (`Layer::Entry`).

use super::requests::{options, restore_accepted_options};
use super::{Effect, cancel_pending, end_room, forget_deleted_account, lobby_says_outdated, maps};
use crate::app::AppState;
use crate::app::frontend::state::FrontendState;
use crate::app::loading::pump::LoadingScreen;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::process_assets::ProcessAssets;
use crate::app::process_random::ProcessRandom;
use crate::app::services_protocol::Awaiting;
use crate::app::shell_network_setup::{NetworkSetupEvent, NetworkSetupProtocol, start_keeps_room};
use crate::app::shell_wol::live_service::launcher_sign_in;
use crate::app::shell_wol::live_service::sign_in::{
    forget_sign_in, remember_online_name, remember_sign_in, settings_dir,
};
use crate::app::shell_wol::live_service::{
    CANT_CONNECT_TEXT, LOBBY_LOST_TEXT, LiveService, http, update_required_text, wire,
};
use crate::app::shell_wol::{
    NET_STATUS_LOST, WolLoginAccepted, WolServiceEvent, in_match, lobby, lobby_phrases,
    quick_match, service as wol_service, translation,
};
use crate::app::state::PlatformWindow;
use crate::app::ui_sound::{UiSounds, play_ui_sounds};
use crate::i18n::tr;
use crate::ui::shell::controller::DialogController;
use crate::ui::wol_account::AccountSuccess;
use crate::util::config::GameConfig;
use crate::util::time::Instant;
use serde::Deserialize;
use serde_json::{Value, json};

/// A lobby response, and the steps of one that need more of the client than
/// its owner step reads or that read what the reducers changed first.
pub(super) enum Step {
    /// A response from the lobby worker.
    Received(http::Response),
    /// The sign-in's open box says why; else the chat does, if `or_notice`.
    Box { text: String, or_notice: bool },
    /// The lobby says this version is behind.
    Outdated,
    /// The public lobby's watch list was refreshed.
    WatchList(lobby::WatchListRefresh),
    /// Only a fresh 404 for this publication can confirm rollback.
    RefusedOptionsProbe(u64),
    /// No room comes back: the waiting runner goes to the lobby.
    RoomRefused,
    /// The lobby was lost: a box says so, or the chat.
    LostBox(String),
    /// The sign-in session is gone ([`offline`]).
    Offline,
}

/// The route: a lobby response, decided by its owner step, and the steps
/// that follow it, applied with the owners they read.
pub(super) fn route(state: &mut AppState, service: &mut LiveService, step: Step) -> Vec<Effect> {
    match step {
        Step::Received(
            response @ (http::Response::MapChunk { .. }
            | http::Response::OfficialRulesPack { .. }
            | http::Response::MapUploadPrepared { .. }
            | http::Response::MapUploaded { .. }
            | http::Response::CachedMap { .. }
            | http::Response::MapInstalled { .. }
            | http::Response::MapFailure { .. }
            | http::Response::MapPending { .. }),
        ) => {
            maps::response(
                &mut state.shell_art,
                &mut state.frontend,
                &mut state.dialogs,
                &state.shell_layout,
                &mut state.maps,
                &state.platform,
                &state.config,
                &mut state.match_state,
                &state.process_assets,
                &state.strings,
                &state.renderer,
                service,
                response,
            );
            Vec::new()
        }
        Step::Received(
            response @ (http::Response::Authenticated { .. }
            | http::Response::LoginFailed { .. }
            | http::Response::SignInRefused { .. }
            | http::Response::UpgradeRequired { .. }
            | http::Response::AccountAnswered { .. }),
        ) => sign_in(
            &mut state.frontend,
            &mut state.dialogs,
            state.config.game_config(),
            &mut state.settings,
            service,
            response,
        ),
        Step::Received(http::Response::Translated { id, outcome }) => {
            let Some((line, target, reply)) =
                service.translation_reply(id, outcome, Instant::now())
            else {
                return Vec::new();
            };
            let mut sounds = UiSounds::default();
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            );
            let session_mode = state.match_state.session_mode();
            let in_match_line = {
                let mut targets = state.frontend.chat_targets();
                translation::show(
                    &state.renderer,
                    &mut targets,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &state.platform.window,
                    &state.match_state.session,
                    session_mode,
                    &state.settings,
                    line,
                    target,
                    &reply,
                )
            };
            if let Some(in_match) = in_match_line {
                let rgb = crate::app::input::messages::packet_player_line_rgb(
                    crate::app::shell_rules::active_rules(
                        rules_source,
                        &state.shell_rules,
                        state.match_state.sim_runtime.rules(),
                    ),
                    in_match.color,
                );
                let mut ctx = state.match_state.message_ctx(
                    &state.platform,
                    &state.renderer,
                    &state.diag,
                    &mut state.frontend,
                    rules_source,
                    &state.shell_rules,
                    &state.settings,
                );
                crate::app::input::messages::post_chat_line_kind(
                    &mut ctx,
                    &mut sounds,
                    &in_match.name,
                    &in_match.text,
                    rgb,
                    crate::app::input::chat::translated_kind(in_match.scope),
                );
            }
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
            Vec::new()
        }
        Step::Received(response) => room(
            &mut state.frontend,
            &mut state.match_state,
            state.config.game_config(),
            &state.process_assets,
            &state.random,
            &state.loading,
            &state.platform.window,
            service,
            response,
        ),
        Step::Box { text, or_notice } => {
            let replaced = wol_service::replace_open_box_body(
                state.frontend.wol.as_mut(),
                &state.platform.window,
                &text,
            );
            if replaced || !or_notice {
                Vec::new()
            } else {
                vec![Effect::Notice(text)]
            }
        }
        Step::Outdated => {
            lobby_says_outdated(&mut state.frontend, state.external_launch.is_external());
            Vec::new()
        }
        Step::WatchList(refresh) => {
            lobby::watch_list_refresh(&state.renderer, &mut state.frontend.wol, refresh);
            Vec::new()
        }
        Step::RefusedOptionsProbe(id) => {
            let _ = service.send_request(http::Request::Matches {
                refused_options: Some(id),
            });
            Vec::new()
        }
        Step::RoomRefused => {
            let session_mode = state.match_state.session_mode();
            let mut targets = state.frontend.chat_targets();
            lobby::room_refused(
                &mut targets,
                &mut state.dialogs,
                &state.shell_layout,
                &mut state.match_state.session,
                session_mode,
                &state.strings,
                &state.renderer,
            );
            Vec::new()
        }
        // The native disconnect: a box over the lobby, or none where the
        // runner has no lobby (Quick Match), which then gets one at the
        // welcome.
        Step::LostBox(text) => {
            let shown = lobby::replace_box_body(state.frontend.wol.as_mut(), &text)
                || wol_service::show_text_box(
                    state.frontend.chrome.shell_route(),
                    state.frontend.wol.as_mut(),
                    &mut state.dialogs,
                    &state.platform.window,
                    &state.strings,
                    &text,
                );
            if shown {
                Vec::new()
            } else {
                vec![Effect::Notice(text)]
            }
        }
        Step::Offline => offline(
            &mut state.frontend,
            &state.platform.window,
            &mut state.match_state,
            service,
        ),
    }
}

/// The sign-in's and the account's answers, for the attempt still awaited.
fn sign_in(
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    game_config: Option<&GameConfig>,
    settings: &mut RetailOptionsProfile,
    service: &mut LiveService,
    response: http::Response,
) -> Vec<Effect> {
    match response {
        http::Response::Authenticated {
            attempt,
            generated_guest,
            player_id,
            session_id,
            nickname,
            motd,
            sign_in_token,
            lobby_visits,
            campaign_rooms,
            official_rulesets,
            auto_ready_option,
            computer_takeover,
            chat_box,
            start_prompt,
            match_exit,
        } if attempt == service.auth_attempt()
            && frontend
                .wol
                .as_ref()
                .is_some_and(|visit| matches!(visit.awaiting(), Awaiting::Connect { .. })) =>
        {
            // The wait may have ended before its queued CancelWait reaches the worker.
            // Only a still-awaited session can set the current name or saved credentials.
            service.set_signing_in_launcher(false);
            let password = frontend.wol_account.take_password();
            if !generated_guest {
                if !password.is_empty() {
                    crate::util::android_credentials::save(&nickname, &password);
                }
                if let Some(token) = sign_in_token {
                    frontend.launcher_sign_in.forget_for(service.lobby());
                    remember_sign_in(settings_dir(game_config), service, &nickname, token);
                }
                remember_online_name(game_config, settings, &nickname);
            }
            service.set_player_id(player_id);
            service.set_session_id(session_id);
            if match_exit {
                service.tell_exits(crate::util::match_exit::left_behind(service.lobby()));
            }
            frontend.wol_account.set_nickname(nickname);
            // The operator's welcome is the only one: the game has none of its own.
            let motd = motd
                .filter(|motd| !motd.trim().is_empty())
                .unwrap_or_default();
            vec![Effect::Wol(WolServiceEvent::Login(Ok(WolLoginAccepted {
                motd,
                lobby_visits,
                campaign_rooms,
                official_rulesets,
                auto_ready_option,
                computer_takeover,
                chat_box,
                start_prompt,
            })))]
        }
        http::Response::LoginFailed { attempt, code } if attempt == service.auth_attempt() => {
            frontend.wol_account.clear_password();
            // No answer to the launcher's sign-in; the form offers it again.
            let launcher = service.take_signing_in_launcher();
            if launcher {
                frontend.launcher_sign_in.signed_out();
            }
            let mut effects = vec![Effect::Wol(WolServiceEvent::Login(Err(code)))];
            // Code 0 is no answer or an unexpected one: TXT_CANT_CONNECT.
            if code == 0 {
                effects.push(Effect::Responses(Step::Box {
                    text: launcher_sign_in::note(launcher, &tr(CANT_CONNECT_TEXT)),
                    or_notice: false,
                }));
            }
            effects
        }
        http::Response::SignInRefused {
            attempt,
            message,
            bad_credential,
        } if attempt == service.auth_attempt() => {
            if bad_credential && service.signing_in_remembered() {
                forget_sign_in(settings_dir(game_config), service);
            }
            // The lobby refused the launcher's sign-in: gone for this run.
            let launcher = service.take_signing_in_launcher();
            if launcher {
                frontend.launcher_sign_in.forget();
            }
            let message = launcher_sign_in::note(launcher, &message);
            frontend.wol_account.clear_password();
            vec![
                Effect::Wol(WolServiceEvent::Login(Err(0))),
                Effect::Responses(Step::Box {
                    text: message,
                    or_notice: true,
                }),
            ]
        }
        http::Response::UpgradeRequired { attempt, message }
            if attempt == service.auth_attempt() =>
        {
            service.set_signing_in_launcher(false);
            frontend.wol_account.clear_password();
            // The login has no lobby yet, so a chat line would be lost: the
            // failure's own box says why.
            vec![
                Effect::Wol(WolServiceEvent::Login(Err(0x8000_4005))),
                Effect::Responses(Step::Box {
                    text: update_required_text(message.as_deref()),
                    or_notice: true,
                }),
                Effect::Responses(Step::Outdated),
            ]
        }
        http::Response::AccountAnswered { attempt, answer } => {
            if let Ok(AccountSuccess::Deleted(name)) = &answer {
                forget_deleted_account(
                    frontend,
                    dialogs,
                    game_config,
                    settings,
                    service.lobby(),
                    name,
                );
            }
            if frontend
                .wol
                .as_ref()
                .is_some_and(|visit| visit.account_attempt() == attempt)
            {
                vec![Effect::Wol(WolServiceEvent::Account(answer))]
            } else {
                Vec::new()
            }
        }
        _ => Vec::new(),
    }
}

/// The sign-in session is definitively gone: a launcher's admission ends,
/// and the WOL pages hear the lobby is lost.
fn offline(
    frontend: &mut FrontendState,
    window: &PlatformWindow,
    match_state: &mut MatchState,
    service: &mut LiveService,
) -> Vec<Effect> {
    end_room(frontend, window, match_state, service);
    // The sign-in session is definitively gone; a new login has no
    // authority to retry cleanup for the old server session.
    service.clear_cleanup();
    if let Some(spawned) = frontend.wol.as_mut().and_then(|visit| visit.spawned_mut()) {
        // Nothing is left to finish or leave with this session. A
        // running match continues on its relay; an admission ends.
        spawned.mark_cleanup_begun();
        if !in_match(frontend.wol.as_ref()) {
            return vec![Effect::FailExternalLaunch(
                "the match service ended this session".to_owned(),
            )];
        }
        return Vec::new();
    }
    vec![Effect::Wol(WolServiceEvent::NetStatus(NET_STATUS_LOST))]
}

fn refused_locale(response: &http::Response) -> Option<u64> {
    match response {
        http::Response::CommandFailed { operation: "locales", id, .. } => Some(*id),
        _ => None,
    }
}

/// The room's, the lobby's and the start's answers.
fn room(
    frontend: &mut FrontendState,
    match_state: &mut MatchState,
    game_config: Option<&GameConfig>,
    process_assets: &ProcessAssets,
    random: &ProcessRandom,
    loading: &LoadingScreen,
    window: &PlatformWindow,
    service: &mut LiveService,
    response: http::Response,
) -> Vec<Effect> {
    if let Some(id) = refused_locale(&response) {
        if let Some(visit) = frontend.wol.as_mut() {
            visit.refuse_locale_request(id);
        }
        return Vec::new();
    }
    match response {
        http::Response::StartRejected { id, retryable } => {
            if !service
                .start_preparation()
                .is_some_and(|start| start.submitted_request == Some(id))
            {
                return Vec::new();
            }
            cancel_pending(frontend, match_state, service);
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
                        &frontend.mods,
                        process_assets,
                    )
                })
                .flatten()
            {
                text.push(' ');
                text.push_str(&own);
            }
            vec![Effect::FailStart(text)]
        }
        http::Response::Outdated { message } => match service.outdated_notice(message.as_deref()) {
            Some(text) => vec![Effect::Notice(text), Effect::Responses(Step::Outdated)],
            None => Vec::new(),
        },
        http::Response::Channels(list) => vec![Effect::Wol(WolServiceEvent::Channels {
            kind: list.kind,
            channels: list.channels.into_iter().map(Into::into).collect(),
        })],
        http::Response::WatchListFailed => vec![Effect::Responses(Step::WatchList(
            lobby::WatchListRefresh::Failed,
        ))],
        http::Response::Matches {
            list: matches,
            refused_options,
        } => {
            if refused_options.is_some_and(|id| !service.is_room_publication(id)) {
                return Vec::new();
            }
            let mut effects = Vec::new();
            let watches = matches.is_some();
            // Compare before replacing the capability: it affects the Watching
            // field in the options we originally sent.
            let legacy_refusal = refused_options.is_some_and(|id| {
                service.take_legacy_refusal(id, watches, || {
                    options(frontend, game_config, match_state, process_assets, random)
                        .ok()
                        .map(|room| json!(room))
                })
            });
            let before = frontend
                .wol
                .as_mut()
                .and_then(|visit| visit.replace_lobby_watches(watches));
            // A lobby that lists no matches is from before watching, or went
            // back to it: a room whose options carried its Watching goes on
            // without it.
            if !watches
                && match_state.session.host()
                && (legacy_refusal || refused_options.is_none() && before != Some(false))
            {
                if frontend
                    .network_setup_protocol
                    .as_mut()
                    .is_some_and(|room| room.stop_legacy_watching())
                {
                    effects.push(Effect::Notice(tr("VERA:WatchingNotTaken")));
                } else if legacy_refusal
                    && let Some(key) = crate::app::shell_network_setup::lobby_refused_option(
                        frontend.wol.as_ref(),
                        &frontend.multiplayer_shell_runtime,
                        &mut frontend.network_setup_protocol,
                        &mut match_state.session,
                    )
                {
                    effects.push(Effect::Notice(tr(key)));
                }
            }
            // A match to watch comes before one that only runs.
            let (watchable, running) = matches
                .map(|list| (list.matches, list.running))
                .unwrap_or_default();
            effects.push(Effect::Wol(WolServiceEvent::Matches(
                (watchable.into_iter().map(Into::into))
                    .chain(running.into_iter().map(Into::into))
                    .collect(),
            )));
            // Only the public list's own refresh establishes freshness. A
            // room's option probe may belong to an older publication.
            if refused_options.is_none() {
                let refresh = if watches {
                    lobby::WatchListRefresh::Listed
                } else {
                    lobby::WatchListRefresh::Unsupported
                };
                effects.push(Effect::Responses(Step::WatchList(refresh)));
            }
            effects
        }
        http::Response::Event(event) => vec![Effect::Event {
            kind: event.kind,
            payload: event.payload,
        }],
        http::Response::CommandCompleted { id, operation } => {
            match operation {
                "options" => {
                    if let Some(payload) =
                        service.complete_room_publication(id, &match_state.session)
                    {
                        return vec![Effect::Event {
                            kind: "options".to_owned(),
                            payload,
                        }];
                    }
                }
                "finish" => service.finish_completed(id),
                "leave" => service.leave_completed(id),
                "logout" => service.logout_completed(id),
                "relay_ready" | "latency_ready" => service.report_completed(id),
                "match_exit" => {
                    if let Some(match_id) = service.exit_told(id) {
                        crate::util::match_exit::told(&match_id);
                    }
                }
                _ => {}
            }
            Vec::new()
        }
        http::Response::CommandFailed {
            id,
            operation,
            failure,
        } => match operation {
            "join" | "create" => {
                if !lobby::online_request_pending(frontend.wol.as_ref(), id) {
                    return Vec::new();
                }
                if let Some(switch) = service.switching_room_mut()
                    && switch.request_id == id
                    && failure == http::CommandFailure::Retryable
                {
                    switch.failed(Instant::now());
                    return Vec::new();
                }
                if failure == http::CommandFailure::Retryable {
                    // Both responses can be lost after a server-side commit.
                    // Acknowledge cleanup before binding another attempt.
                    service.begin_leave(Instant::now());
                }
                vec![Effect::RequestFailed {
                    id,
                    code: failure.wol_code(),
                }]
            }
            // VERA: a refused visit leaves the player in their room
            // (docs/en/lobby-protocol.md "Visiting the lobby").
            // A watch joins no room, so nothing needs leaving; a place it
            // took anyway frees itself once its grant runs out.
            "visit_lobby" | "watch" => vec![Effect::RequestFailed {
                id,
                code: failure.wol_code(),
            }],
            "leave" => {
                service.leave_failed(id, Instant::now());
                Vec::new()
            }
            "logout" => {
                service.logout_failed(id, Instant::now());
                Vec::new()
            }
            // The note stays: a later session tells it again.
            "match_exit" => {
                service.exit_refused(id);
                Vec::new()
            }
            // VERA: asked from the match's chat box. A guest cannot be added.
            "add_buddy" if frontend.wol_buddies.adding() => {
                let refused = frontend.wol_buddies.take_refused();
                // The match it was asked in is over: say it as any refusal.
                if *frontend.chrome.screen() != crate::ui::game_screen::GameScreen::InGame {
                    return vec![Effect::Notice(tr("VERA:OnlineRequestRefused"))];
                }
                let line = |name: String| {
                    let text = tr("VERA:ChatBoxFriendRefused").replace("{name}", &name);
                    Effect::Events(super::events::Step::WatcherLine {
                        from: None,
                        text: Some(text),
                    })
                };
                refused.map(line).into_iter().collect()
            }
            "options" => {
                if service
                    .start_preparation()
                    .is_some_and(|start| start.publication_request == Some(id))
                {
                    service.set_start_preparation(None);
                    return vec![Effect::FailStart(match failure {
                        http::CommandFailure::RoomRestriction(reason) => reason.to_owned(),
                        _ => tr("VERA:SettingsNotPublished"),
                    })];
                }
                if service.note_room_options_failure(id, failure, Instant::now()) {
                    return Vec::new();
                }
                if failure == http::CommandFailure::InvalidOptions
                    && service.is_room_publication(id)
                    && match_state.session.campaign_room().is_some()
                {
                    if let Some(visit) = frontend.wol.as_mut() {
                        visit.set_lobby_campaign_rooms(false);
                    }
                    return vec![Effect::Notice(tr("VERA:CampaignRoomOnlineUnsupported"))];
                }
                refused_publication(
                    service,
                    id,
                    failure,
                    crate::app::shell_wol::lobby_auto_ready_option(frontend.wol.as_ref()),
                    &mut frontend.network_setup_protocol,
                    &mut match_state.session,
                )
            }
            "choices"
                if service
                    .room()
                    .pending_choices
                    .as_ref()
                    .is_some_and(|choices| choices.request_id == id) =>
            {
                service.room_mut().pending_choices = None;
                let mut effects = restore_accepted_options(frontend, &match_state.session, service);
                effects.push(Effect::Notice(tr("VERA:ChoicesRefused")));
                effects
            }
            "ready" if service.room().last_ready_request == Some((id, service.revision())) => {
                if failure != http::CommandFailure::Retryable {
                    // The lobby refused these settings, usually because the
                    // room has already moved on: the guest's automatic
                    // Accept waits for the next ones.
                    let _ = crate::app::shell_network_setup::refuse_local_acceptance(
                        &mut frontend.network_setup_protocol,
                        &mut match_state.session,
                    );
                } else if let Some(index) = match_state
                    .session
                    .network_setup()
                    .map(|launch| launch.local_player_index)
                {
                    // A lost request: the automatic Accept sends it again.
                    return vec![Effect::SetupIgnored(NetworkSetupEvent::PlayerReady {
                        index,
                        accepted: false,
                    })];
                }
                Vec::new()
            }
            // The room moved on before these reached the lobby: the host
            // changed its settings again, as a dragged slider does at each
            // step, or a player came or went. Its next options send the map
            // status again, with the host's ready; a guest's ready follows
            // its Accept, the automatic one in VERA's room.
            "map_status" | "ready" if failure == http::CommandFailure::StaleRevision => Vec::new(),
            "finish" => refused_finish(
                frontend.network_setup_protocol.as_ref(),
                service,
                id,
                failure,
                Instant::now(),
            ),
            // A refused ladder lookup leaves the tables as they were; the
            // high-score sink only logs a failure (`0x007A3B30`).
            "ladder" => Vec::new(),
            // The match ended for its players: the watcher plays on to the
            // end of the stream with the grant it holds, which outlasts the
            // delay (docs/en/lobby-protocol.md "Watching").
            "renew_watch" if failure != http::CommandFailure::Retryable => {
                service.set_relay_renewal_due(None);
                Vec::new()
            }
            "renew_watch" | "unwatch" | "kick_watcher" | "unban_watcher" => Vec::new(),
            "watch_chat" => watch_chat_failure_notice(failure)
                .map(|key| {
                    vec![Effect::Events(super::events::Step::WatcherLine {
                        from: None,
                        text: Some(tr(key)),
                    })]
                })
                .unwrap_or_default(),
            "relay_ready" | "latency_ready" => refused_report(
                frontend.network_setup_protocol.as_ref(),
                service,
                id,
                failure,
                Instant::now(),
            ),
            _ => vec![Effect::Notice(tr("VERA:OnlineRequestRefused"))],
        },
        http::Response::Failure(label) => vec![Effect::Notice(tr(label))],
        http::Response::LobbyUnreachable => vec![Effect::Notice(tr("VERA:OnlineNotResponding"))],
        http::Response::LobbyReachable => vec![Effect::Notice(tr("VERA:OnlineRespondingAgain"))],
        http::Response::LobbyLost => {
            // A match keeps its relay through a lobby outage; this asks
            // again after it.
            if in_match(frontend.wol.as_ref())
                || crate::app::loading::pump::network_loading_active(
                    frontend.chrome.screen(),
                    loading,
                )
            {
                return Vec::new();
            }
            // The worker keeps the session and logs it out at the next
            // sign-in, so the name is free again.
            let _ = service.send_request(http::Request::Abandon);
            if !frontend.wol.as_ref().is_some_and(|visit| visit.connected()) {
                return Vec::new();
            }
            end_room(frontend, window, match_state, service);
            vec![
                Effect::Wol(WolServiceEvent::NetStatus(NET_STATUS_LOST)),
                Effect::Responses(Step::LostBox(tr(LOBBY_LOST_TEXT))),
            ]
        }
        http::Response::Offline => vec![
            Effect::CancelLoading(tr("VERA:OnlineSessionEndedWhileLoading")),
            Effect::Responses(Step::Offline),
        ],
        _ => Vec::new(),
    }
}

/// A `finish` the lobby did not take goes again until it does, and the player
/// hears of it once. Not in the room of a start that failed: no match was
/// played, and the room knows why.
fn refused_finish(
    protocol: Option<&NetworkSetupProtocol>,
    service: &mut LiveService,
    id: u64,
    failure: http::CommandFailure,
    now: Instant,
) -> Vec<Effect> {
    let first_failure = service
        .finishing()
        .is_some_and(|finish| finish.request_id == id && finish.failures == 0);
    let start_failed = start_keeps_room(protocol) && service.given_up_start().is_some();
    if service.finish_failed(id, failure, now) {
        // No room comes back: the waiting runner goes to the lobby.
        vec![Effect::Responses(Step::RoomRefused)]
    } else if first_failure && !start_failed && failure != http::CommandFailure::AlreadyFinished {
        vec![Effect::Notice(tr("VERA:FinishingPreviousMatch"))]
    } else {
        Vec::new()
    }
}

/// A start's report the lobby did not take goes again, or the player hears of
/// it. Not once that start is over in its room, which knows why.
fn refused_report(
    protocol: Option<&NetworkSetupProtocol>,
    service: &mut LiveService,
    id: u64,
    failure: http::CommandFailure,
    now: Instant,
) -> Vec<Effect> {
    let over = start_keeps_room(protocol) && service.pending().is_none();
    if over || service.report_failed(id, failure, now) {
        Vec::new()
    } else {
        vec![Effect::Notice(tr("VERA:OnlineRequestRefused"))]
    }
}

/// A policy refusal cannot be fixed by discarding the host's rules. A
/// lobby advertising Auto-ready already accepts all six older host switches.
/// Per-seat credits, Dropships and economy settings came later and still
/// need their compatibility retry.
fn refused_publication(
    service: &mut LiveService,
    id: u64,
    failure: http::CommandFailure,
    supports_auto_ready: bool,
    protocol: &mut Option<NetworkSetupProtocol>,
    session: &mut crate::app::match_runtime::session::MatchSession,
) -> Vec<Effect> {
    let Some(sent) = service
        .room_mut()
        .published_options
        .take_if(|sent| sent.request_id == id)
    else {
        return Vec::new();
    };
    if let http::CommandFailure::RoomRestriction(reason) = failure {
        return vec![Effect::Notice(reason.to_owned())];
    }
    let mut notice = vec![Effect::Notice(tr("VERA:OnlineRequestRefused"))];
    if failure != http::CommandFailure::InvalidOptions {
        return notice;
    }
    let Some(setup) = session.network_setup() else {
        return notice;
    };
    if supports_auto_ready
        && setup.options.seat_credits.is_empty()
        && !setup.options.host_rules.dropship_loadout
        && !setup.options.host_rules.has_economy_overrides()
    {
        return notice;
    }
    // An edit can reach the session before the next publication is queued.
    if json!(setup.options) != sent.payload["options"]["launch"]["options"] {
        return Vec::new();
    }
    if let Some(key) =
        crate::app::shell_network_setup::lobby_refused_newest_option(protocol, session)
    {
        return vec![Effect::Notice(tr(key))];
    }
    // The watch-list probe needs the original snapshot to check its reply.
    service.room_mut().published_options = Some(sent);
    notice.push(Effect::Responses(Step::RefusedOptionsProbe(id)));
    notice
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
        let Some(said) = serde_json::from_value::<Vec<lobby_phrases::Phrase>>(self.phrases.clone())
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

/// Maps non-transient `watch_chat` send failures (429/403/400/409) to a
/// localized in-game notice key; transient failures stay quiet.
fn watch_chat_failure_notice(failure: http::CommandFailure) -> Option<&'static str> {
    match failure {
        http::CommandFailure::Retryable => None,
        http::CommandFailure::RateLimited => Some("VERA:LobbyPleaseWait"),
        http::CommandFailure::Rejected(code) => Some(match code {
            crate::app::services_protocol::WATCH_KICKED => "VERA:WatchKickedRefused",
            crate::app::services_protocol::WATCH_BANNED => "VERA:WatchBannedRefused",
            crate::app::services_protocol::WATCH_UNKNOWN_MATCH => "VERA:WatchUnknownMatch",
            _ => "VERA:OnlineRequestRefused",
        }),
        http::CommandFailure::AlreadyFinished
        | http::CommandFailure::InvalidOptions
        | http::CommandFailure::RoomRestriction(_)
        | http::CommandFailure::StaleRevision => Some("VERA:OnlineRequestRefused"),
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    #[test]
    fn locale_refusals_preserve_the_failed_command_id() {
        let failure = |operation| http::Response::CommandFailed {
            operation,
            id: 42,
            failure: http::CommandFailure::Retryable,
        };
        assert_eq!(refused_locale(&failure("locales")), Some(42));
        assert_eq!(refused_locale(&failure("set_locale")), None);
    }

    /// A room knows why its start failed: the commands of that start which the
    /// lobby did not take add no line. A Quick Match keeps its lines.
    #[test]
    fn a_failed_start_adds_no_line_for_its_lost_commands() {
        use http::CommandFailure::{Rejected, Retryable};
        let now = Instant::now();
        for quick_match in [false, true] {
            let protocol = NetworkSetupProtocol::verifying_for_test(quick_match, Vec::new());
            let (mut service, _input, _output) = LiveService::test_detached();
            service.give_up_start("m".into(), now);
            let id = service.finishing().unwrap().request_id;
            let protocol = Some(&protocol);
            let finish = refused_finish(protocol, &mut service, id, Retryable, now);
            let report = refused_report(protocol, &mut service, id + 1, Rejected(1), now);
            let lines = if quick_match { 1 } else { 0 };
            assert_eq!((finish.len(), report.len()), (lines, lines));
            assert!(service.finishing().is_some(), "it goes again");
        }
    }

    #[test]
    fn room_publication_refusals_keep_supported_rules_and_ignore_outdated_replies() {
        use crate::app::match_runtime::session::{MatchSession, NetworkReturnContext};
        use http::CommandFailure::{InvalidOptions, RoomRestriction};

        let (mut service, input, _output) = LiveService::test_detached();
        let cases = crate::test_fixture::json("tests/fixtures/lobby/options.json");
        let mut options: wire::Options =
            serde_json::from_value(cases["rooms"]["generated_map_for_thirty"].clone()).unwrap();
        options.launch.options.host_rules.automation_allowed = true;
        options.launch.options.host_rules.unit_rebalance = true;
        let mut session = MatchSession::default();
        session.enter_network(NetworkReturnContext::Wol);
        session
            .accept_network_setup(options.launch.clone(), true, None, true)
            .unwrap();
        let publish = |service: &mut LiveService| {
            service.publish_room_options(options.clone());
            let http::Request::Command { id, .. } = input.try_recv().unwrap() else {
                panic!("missing publication");
            };
            id
        };
        let refuse =
            |service: &mut LiveService, id, failure, modern, session: &mut MatchSession| {
                refused_publication(service, id, failure, modern, &mut None, session)
            };
        let old = publish(&mut service);
        let latest = publish(&mut service);
        let reason = "This game mode has no published online rules.";
        let refusal = RoomRestriction(reason);
        assert!(refuse(&mut service, old, refusal, false, &mut session).is_empty());
        assert!(service.is_room_publication(latest));
        let result = refuse(&mut service, latest, refusal, false, &mut session);
        assert!(matches!(result.as_slice(), [Effect::Notice(text)] if text == reason));
        assert!(!service.is_room_publication(latest));
        let current = publish(&mut service);
        let result = refuse(&mut service, current, InvalidOptions, true, &mut session);
        assert!(matches!(result.as_slice(), [Effect::Notice(_)]));
        assert_eq!(
            session.network_setup().unwrap().options,
            options.launch.options
        );
        assert!(input.try_recv().is_err());

        // A lobby can know Auto-ready but reject even a single economy key.
        // Only the matching publication can revert it, and only for invalid options.
        let mut economy = options.clone();
        economy.launch.options.host_rules.tiberium_growth_percent = Some(0);
        session.set_network_options(economy.launch.options.clone()).unwrap();
        for failure in [refusal, InvalidOptions] {
            service.publish_room_options(economy.clone());
            let http::Request::Command { id, .. } = input.try_recv().unwrap() else {
                panic!("missing publication");
            };
            let result = refuse(&mut service, id, failure, true, &mut session);
            if failure == refusal {
                assert_eq!(session.network_setup().unwrap().options, economy.launch.options);
            } else {
                assert!(
                    matches!(result.as_slice(), [Effect::Notice(text)] if *text == tr("VERA:EconomyNotTaken"))
                );
                assert_eq!(session.network_setup().unwrap().options, options.launch.options);
            }
        }

        // Dropships came after Auto-ready, so a lobby with it may refuse
        // them; the switches it knows stay.
        let mut with_dropships = options.clone();
        let rules = &mut with_dropships.launch.options.host_rules;
        rules.dropship_loadout = true;
        session
            .set_network_options(with_dropships.launch.options.clone())
            .unwrap();
        service.publish_room_options(with_dropships);
        let http::Request::Command { id: newest, .. } = input.try_recv().unwrap() else {
            panic!("missing publication");
        };
        let result = refuse(&mut service, newest, InvalidOptions, true, &mut session);
        assert!(
            matches!(result.as_slice(), [Effect::Notice(text)] if *text == tr("VERA:DropshipLoadoutNotTaken"))
        );
        assert_eq!(
            session.network_setup().unwrap().options,
            options.launch.options
        );

        // A lobby without Auto-ready may still predate these switches.
        let legacy = publish(&mut service);
        refuse(&mut service, legacy, InvalidOptions, false, &mut session);
        let rules = &session.network_setup().unwrap().options.host_rules;
        assert!(!rules.automation_allowed);
        assert!(rules.unit_rebalance);
    }

    #[test]
    fn watch_chat_failure_notice_surfaces_non_transient_errors_only() {
        assert_eq!(
            watch_chat_failure_notice(http::CommandFailure::Retryable),
            None
        );
        assert_eq!(
            watch_chat_failure_notice(http::CommandFailure::RateLimited),
            Some("VERA:LobbyPleaseWait")
        );
        assert_eq!(
            watch_chat_failure_notice(http::CommandFailure::Rejected(
                crate::app::services_protocol::WATCH_KICKED
            )),
            Some("VERA:WatchKickedRefused")
        );
        assert_eq!(
            watch_chat_failure_notice(http::CommandFailure::Rejected(
                crate::app::services_protocol::WATCH_BANNED
            )),
            Some("VERA:WatchBannedRefused")
        );
        assert_eq!(
            watch_chat_failure_notice(http::CommandFailure::Rejected(
                crate::app::services_protocol::WATCH_UNKNOWN_MATCH
            )),
            Some("VERA:WatchUnknownMatch")
        );
        assert_eq!(
            watch_chat_failure_notice(http::CommandFailure::Rejected(0x8000_4005)),
            Some("VERA:OnlineRequestRefused")
        );
    }
}
