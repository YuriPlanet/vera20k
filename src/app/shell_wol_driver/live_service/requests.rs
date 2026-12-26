//! Outgoing lobby requests: the WOL service requests, chat, and the room
//! choices this game proposes, agrees and checks against the accepted ones
//! (`Layer::Entry`).

use super::{Effect, end_room, local_answer, responses};
use crate::app::external_launch::ExternalLaunch;
use crate::app::frontend::state::FrontendState;
use crate::app::maps::Maps;
use crate::app::match_runtime::session::MatchSession;
use crate::app::match_runtime::state::MatchState;
use crate::app::process_assets::ProcessAssets;
use crate::app::process_random::ProcessRandom;
use crate::app::shell_network_setup::campaign_room;
use crate::app::shell_network_setup::{NetworkSetupEvent, NetworkSetupRequest};
use crate::app::shell_rules::ShellRules;
use crate::app::shell_wol::live_service::requests::{
    accepted_choices_match, canonical_options, check_map_capacity, cooperative_campaign,
    create_payload, join_payload, local_agreement, local_map_status, request_match, watch_payload,
};
use crate::app::shell_wol::live_service::responses::decode;
use crate::app::shell_wol::live_service::sign_in::{
    forget_sign_in, settings_dir, sign_in_credential,
};
use crate::app::shell_wol::live_service::{
    LiveService, PendingChoices, RELAY_TIMEOUT, StartPreparation, http, match_report, wire,
};
use crate::app::shell_wol::{WolServiceEvent, WolServiceRequest, WolVisit, lobby, quick_match};
use crate::app::state::PlatformWindow;
use crate::i18n::tr;
use crate::ui::wol_chat::WolChatLine;
use crate::util::config::GameConfig;
use crate::util::time::{Duration, Instant};
use anyhow::{Result, anyhow, ensure};
use serde_json::{Value, json};

/// Request steps that read what the effects before them changed.
pub(super) enum Step {
    /// The options a Quick Match pairing set up go to the lobby.
    Publish,
    /// The host's start, once everyone agreed ([`prepare_start`]).
    Prepare,
}

pub(super) fn step(
    frontend: &mut FrontendState,
    game_config: Option<&GameConfig>,
    match_state: &mut MatchState,
    process_assets: &mut ProcessAssets,
    random: &ProcessRandom,
    maps: &Maps,
    window: &PlatformWindow,
    service: &mut LiveService,
    step: Step,
) -> Result<Vec<Effect>> {
    match step {
        Step::Publish => request_setup(
            frontend,
            game_config,
            match_state,
            process_assets,
            random,
            maps,
            window,
            service,
            NetworkSetupRequest::PublishOptions,
        ),
        Step::Prepare => prepare_start(
            frontend,
            game_config,
            match_state,
            process_assets,
            random,
            maps,
            window,
            service,
        ),
    }
}

pub(super) fn request_service(
    frontend: &mut FrontendState,
    game_config: Option<&GameConfig>,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    window: &PlatformWindow,
    external_launch: &ExternalLaunch,
    service: &mut LiveService,
    request: WolServiceRequest,
) -> Vec<Effect> {
    match request {
        request @ (WolServiceRequest::EnsureApi | WolServiceRequest::FetchServers { .. }) => {
            let events = local_answer(&request).unwrap_or_default();
            return events.into_iter().map(Effect::Wol).collect();
        }
        // The login reducer asks only native providers for stored credentials.
        WolServiceRequest::ListCredentials => {}
        WolServiceRequest::Connect {
            nickname,
            password,
            remember,
            generated_guest,
            ..
        } => {
            let attempt = service.bump_auth_attempt();
            if !password.is_empty() {
                frontend
                    .launcher_sign_in
                    .forget_name(service.lobby(), &nickname);
            }
            // The launcher's name with no password signs in with the
            // launcher's sign-in (`launcher_sign_in`).
            let launcher = (!generated_guest && password.is_empty())
                .then(|| {
                    frontend
                        .launcher_sign_in
                        .credential(service.lobby(), &nickname)
                })
                .flatten();
            service.set_signing_in_launcher(launcher.is_some());
            let credential = if let Some(token) = launcher {
                Some(http::Credential::Remembered(token))
            } else if generated_guest {
                Some(http::Credential::GeneratedGuest)
            } else {
                sign_in_credential(
                    settings_dir(game_config),
                    service,
                    &nickname,
                    password,
                    remember,
                )
            };
            let Some(credential) = credential else {
                return vec![Effect::Responses(responses::Step::Received(
                    http::Response::SignInRefused {
                        attempt,
                        message: tr("VERA:LobbySignInWithPassword"),
                        bad_credential: false,
                    },
                ))];
            };
            let guest = if service.signing_in_launcher() {
                frontend
                    .launcher_sign_in
                    .is_guest(service.lobby(), &nickname)
            } else {
                matches!(
                    credential,
                    http::Credential::Guest | http::Credential::GeneratedGuest
                )
            };
            frontend.wol_account.set_guest(guest);
            service.set_signing_in_remembered(
                !service.signing_in_launcher()
                    && matches!(credential, http::Credential::Remembered(_)),
            );
            // What this game changes from the original game, which a room
            // names when its rules differ from the host's.
            use crate::app::shell_network_setup::agreement;
            let changes = agreement::changes_header(&agreement::online_original_game_changes(
                frontend.mods.title(),
                process_assets,
            ));
            service.sign_in(nickname, credential, changes);
        }
        WolServiceRequest::Account { attempt, request } => {
            let _ = service.send_request(http::Request::Account { attempt, request });
        }
        WolServiceRequest::ForgetSignIn => {
            if !frontend.launcher_sign_in.forget_for(service.lobby()) {
                forget_sign_in(settings_dir(game_config), service);
            }
        }
        WolServiceRequest::ListChannels { kind, .. } => {
            let _ = service.send_request(http::Request::Channels(kind));
        }
        WolServiceRequest::ListMatches => {
            let _ = service.send_request(http::Request::Matches {
                refused_options: None,
            });
        }
        WolServiceRequest::Watch { match_id, key } => {
            if lobby::bind_online_request(frontend.wol.as_mut(), service.next_request_id()) {
                service.command("watch", watch_payload(&match_id, &key));
            }
        }
        WolServiceRequest::JoinChannel { channel, key } => {
            if lobby::bind_online_request(frontend.wol.as_mut(), service.next_request_id()) {
                let payload = join_payload(&channel.name, &key);
                if lobby::switching_room(frontend.wol.as_ref()) {
                    let cmd = service.retrying_command("join", payload, Instant::now());
                    service.set_switching_room(Some(cmd));
                } else {
                    service.command("join", payload);
                }
            }
        }
        WolServiceRequest::VisitLobby => {
            if lobby::bind_online_request(frontend.wol.as_mut(), service.next_request_id()) {
                service.command("visit_lobby", json!({}));
            }
        }
        WolServiceRequest::EndVisit => service.command("end_visit", json!({})),
        WolServiceRequest::VisitChat { line, to } => {
            return chat(frontend.wol.as_ref(), service, line, to, true);
        }
        WolServiceRequest::VisitEmote { text, to } => service.command(
            "chat",
            json!({"text":String::from_utf16_lossy(&text),"to":to,"action":true,"visit":true}),
        ),
        WolServiceRequest::CreateChannel {
            channel,
            key,
            ranked,
        } => {
            if lobby::bind_online_request(frontend.wol.as_mut(), service.next_request_id()) {
                service.command("create", create_payload(channel, key, ranked));
            }
        }
        WolServiceRequest::LeaveChannel => {
            end_room(frontend, window, match_state, service);
            service.leave_room(Instant::now());
        }
        WolServiceRequest::MatchReturned => {
            service.set_back_to_room(match_state.session.awaiting_wol_room_return());
            service.match_returned(match_report(external_launch), Instant::now());
        }
        WolServiceRequest::Logout => {
            end_room(frontend, window, match_state, service);
            service.bump_auth_attempt();
            service.begin_logout(Instant::now());
            // The next visit shows the sign-in form, offering the launcher's name.
            frontend.launcher_sign_in.signed_out();
            let fallback_name = frontend.multiplayer_shell_runtime.local_participant().name;
            crate::app::lan_service::close(
                &mut match_state.lan_service,
                match_state.live_network.as_mut(),
                &match_state.session,
                &fallback_name,
            );
        }
        WolServiceRequest::Chat { line, to } => {
            return chat(frontend.wol.as_ref(), service, line, to, false);
        }
        WolServiceRequest::Emote { text, to } => service.command(
            "chat",
            json!({"text":String::from_utf16_lossy(&text),"to":to,"action":true}),
        ),
        WolServiceRequest::RequestLocales { names } => {
            let id = service.command_with_id("locales", json!({"names":names}));
            if let Some(visit) = frontend.wol.as_mut() {
                visit.bind_locale_request(&names, id);
            }
        }
        WolServiceRequest::SetLocale(locale) => {
            service.command("set_locale", json!({"locale":locale}))
        }
        WolServiceRequest::LocaleCount => {
            return vec![Effect::Wol(WolServiceEvent::LocaleCount(
                crate::ui::wol_persona::LOCALE_COUNT,
            ))];
        }
        WolServiceRequest::ListBuddies => service.command("buddies", json!({})),
        WolServiceRequest::AddBuddy(name) => service.command("add_buddy", json!({"name":name})),
        WolServiceRequest::RemoveBuddy(name) => {
            service.command("remove_buddy", json!({"name":name}))
        }
        WolServiceRequest::Locate(name) => service.command("locate", json!({"name":name})),
        WolServiceRequest::SquadInfo { id } => {
            return vec![Effect::Wol(WolServiceEvent::Squad {
                id,
                squad: Err(0x8000_4005),
            })];
        }
        WolServiceRequest::LadderRecords(names) => service.look_up_ladder(names, false),
        WolServiceRequest::HighScores(names) => service.look_up_ladder(names, true),
        WolServiceRequest::CancelWait => {
            end_room(frontend, window, match_state, service);
            service.bump_auth_attempt();
            service.set_signing_in_launcher(false);
            if let Some(visit) = frontend.wol.as_mut() {
                visit.set_authenticated(false);
                visit.set_connected(false);
                visit.requests_mut().retain(|request| {
                    !matches!(
                        request,
                        WolServiceRequest::JoinChannel { .. }
                            | WolServiceRequest::CreateChannel { .. }
                            | WolServiceRequest::Watch { .. }
                            | WolServiceRequest::VisitLobby
                    )
                });
            }
            service.begin_logout(Instant::now());
        }
        WolServiceRequest::StoreCredential { .. }
        | WolServiceRequest::ForgetCredential { .. }
        | WolServiceRequest::SetLangFilter(_)
        | WolServiceRequest::SetFindPage { .. } => {}
        WolServiceRequest::RequestMatch { matchbot, request } => {
            request_match(service, matchbot, &request)
        }
        WolServiceRequest::Translate { text, target, line } => {
            service.request_translation(&text, target, line, Instant::now());
        }
    }
    Vec::new()
}

/// [`send_chat`], answering a page's result to its sink `0x007A9800`.
fn chat(
    wol: Option<&WolVisit>,
    service: &mut LiveService,
    line: WolChatLine,
    to: Vec<String>,
    visit: bool,
) -> Vec<Effect> {
    send_chat(service, wol, line, to, visit)
        .map(|result| Effect::Wol(WolServiceEvent::PageResult(result)))
        .into_iter()
        .collect()
}

/// `visit` sends to the public lobby this player visits from their room.
/// A page (API+0xF8, or `/reply` to `[0xB77E30]`) returns its result: the
/// lobby delivers private chat only within one room and outside a match
/// (docs/en/lobby-protocol.md, `chat`), so a page goes, under the name the
/// room lists, to this player's channel or the lobby they visit, and fails
/// unsent for anyone neither lists.
/// RESIDUAL: success is answered on sending; a later refusal shows the
/// generic refused line after `TXT_PAGESENT`.
fn send_chat(
    service: &mut LiveService,
    wol: Option<&WolVisit>,
    line: WolChatLine,
    mut to: Vec<String>,
    mut visit: bool,
) -> Option<Result<(), u32>> {
    let (text, page) = match line {
        WolChatLine::Say(text) => (text, None),
        WolChatLine::Page { name, text } => (text, Some(String::from_utf16_lossy(&name))),
        WolChatLine::Reply { text } => {
            let pager = crate::app::shell_wol::last_pager(wol)
                .unwrap_or_default()
                .to_owned();
            (text, Some(pager))
        }
        WolChatLine::Locate { name } => {
            service.command("locate", json!({"name":String::from_utf16_lossy(&name)}));
            return None;
        }
        WolChatLine::Notice(_) => return None,
    };
    if let Some(name) = &page {
        let Some((name, visited)) = wol.and_then(|wol| lobby::page_target(wol, name)) else {
            return Some(Err(0x8000_4005));
        };
        to = vec![name.to_owned()];
        visit = visited;
    }
    let mut chat = json!({"text":String::from_utf16_lossy(&text),"to":to,"action":false});
    if visit {
        chat["visit"] = Value::Bool(true);
    }
    service.command("chat", chat);
    page.map(|_| Ok(()))
}

/// The host's options for the lobby. The map is the one its session
/// admitted when the host chose it, as LAN publishes it.
pub(super) fn options(
    frontend: &FrontendState,
    game_config: Option<&GameConfig>,
    match_state: &MatchState,
    process_assets: &ProcessAssets,
    random: &crate::app::process_random::ProcessRandom,
) -> Result<wire::Options> {
    let session = &match_state.session;
    let mut launch = session
        .network_setup()
        .ok_or_else(|| anyhow!("no online setup"))?
        .clone();
    let campaign = campaign_room::publication(game_config, process_assets, &match_state.session)?;
    let map_metadata = if let Some(room) = &campaign {
        let (file, metadata) =
            campaign_room::online_map_metadata(game_config, process_assets, room)?;
        launch.selected_map_file = Some(file);
        launch.mode = crate::skirmish_launch::SkirmishLaunchMode::stock(
            crate::skirmish_launch::BATTLE_MODE_ID,
        )
        .expect("stock lobby mode");
        let speed = launch.options.game_speed;
        launch.options = crate::skirmish_launch::SkirmishLaunchOptions::default();
        launch.options.game_speed = speed;
        launch.opponents.clear();
        launch.ai_player_count = 0;
        launch.use_live_house_rows();
        metadata
    } else {
        session
            .network_map_metadata()
            .cloned()
            .ok_or_else(|| anyhow!("no admitted map metadata"))?
    };
    let options = wire::Options {
        campaign: campaign.clone(),
        launch,
        map_metadata,
        random_map: if campaign.is_none() {
            crate::app::shell_network_setup::maps::host_generated_manifest(
                game_config,
                &frontend.multiplayer_shell_runtime,
                &match_state.session,
            )?
        } else {
            None
        },
        vacancies: std::array::from_fn(|row| {
            session
                .network_vacancy(row as u8)
                .unwrap_or(crate::app::match_runtime::session::NetworkVacancy::Closed)
        }),
        observer_row: session.network_observer_row(),
        cooperative_difficulty: frontend.multiplayer_shell_runtime.cooperative_difficulty(),
        cooperative_campaign: campaign
            .is_none()
            .then(|| {
                cooperative_campaign(&frontend.multiplayer_shell_runtime, &match_state.session)
            })
            .flatten(),
        seed: Some(crate::app::shell_network_setup::resident_seed(
            random.startup_seed(),
            &match_state.sim_runtime,
        )),
        // Only a host's VERA room has one; a guest publishes no options.
        watching: frontend
            .network_setup_protocol
            .as_ref()
            .and_then(|protocol| {
                protocol.published_watching(
                    frontend
                        .wol
                        .as_ref()
                        .and_then(|visit| visit.lobby_watches()),
                )
            })
            .map(str::to_owned),
        // Only a host's VERA room has one, on a lobby that takes it.
        auto_ready: crate::app::shell_network_setup::published_auto_ready(
            frontend.wol.as_ref(),
            frontend.network_setup_protocol.as_ref(),
        ),
    };
    check_map_capacity(&options)?;
    Ok(options)
}

/// The host's accepted options, set up again where this game's own choices
/// were refused or went unanswered.
pub(super) fn restore_accepted_options(
    frontend: &mut FrontendState,
    session: &MatchSession,
    service: &LiveService,
) -> Vec<Effect> {
    let Some(accepted) = service.room().accepted_options().cloned() else {
        return Vec::new();
    };
    let decoded = decode::<wire::Options>(accepted);
    // A guest's room keeps its host's Auto-ready (missing is on).
    if let Ok(options) = decoded.as_ref()
        && !session.host()
        && let Some(protocol) = frontend.network_setup_protocol.as_mut()
    {
        protocol.set_auto_ready(options.auto_ready.unwrap_or(true));
    }
    vec![match decoded
        .and_then(|options| options.into_setup_events(frontend.wol_account.nickname()))
    {
        Ok(events) => Effect::Restore(events),
        Err(_) => Effect::Notice(tr("VERA:HostSettingsUnavailable")),
    }]
}

/// A Quick Match pairing's official options, which its host sets up and
/// publishes, then the start's own preparation ([`prepare_start`]).
pub(super) fn pair_for_start(
    frontend: &mut FrontendState,
    session: &MatchSession,
    process_assets: &mut ProcessAssets,
    shell_rules: &mut ShellRules,
) -> Vec<Effect> {
    match quick_match::complete_online_pairing(
        session,
        frontend.network_setup_protocol.as_ref(),
        &mut frontend.wol,
        &mut frontend.skirmish_shell_state,
        &mut frontend.multiplayer_shell_runtime,
        process_assets,
        shell_rules,
    ) {
        Ok(Some(options)) => vec![
            Effect::Setup(NetworkSetupEvent::HostSetup(options)),
            Effect::Requests(Step::Publish),
            Effect::Requests(Step::Prepare),
        ],
        Ok(None) => vec![Effect::Requests(Step::Prepare)],
        Err(error) => vec![Effect::QuickMatchAborted, Effect::Fail(error)],
    }
}

/// The host's prepared start: once every player agreed its final settings
/// and has the map, and the countdown ran out, the lobby hears `start`.
fn prepare_start(
    frontend: &mut FrontendState,
    game_config: Option<&GameConfig>,
    match_state: &mut MatchState,
    process_assets: &mut ProcessAssets,
    random: &ProcessRandom,
    maps: &Maps,
    window: &PlatformWindow,
    service: &mut LiveService,
) -> Result<Vec<Effect>> {
    let Some(mut start) = service.take_start_preparation() else {
        // A start that sent its final settings as an Auto-ready revision
        // ended with the room still open: the guests accept by hand again.
        if frontend
            .network_setup_protocol
            .as_mut()
            .is_some_and(|protocol| protocol.take_ready_reask())
            && match_state.session.host()
        {
            match request_setup(
                frontend,
                game_config,
                match_state,
                process_assets,
                random,
                maps,
                window,
                service,
                NetworkSetupRequest::PublishOptions,
            ) {
                Ok(effects) => return Ok(effects),
                Err(error) => {
                    log::warn!("The room's Auto-ready was not published again: {error:#}")
                }
            }
        }
        return Ok(Vec::new());
    };
    if Instant::now() >= start.deadline {
        return Ok(vec![Effect::FailStart(tr("VERA:PlayersNotReadyInTime"))]);
    }
    let current_room = lobby::current_channel(frontend.wol.as_ref()).map(|channel| channel.name);
    if start.submitted_request.is_some()
        || !start.ready(&match_state.session, service.revision())
        || local_map_status(&match_state.session, current_room.as_deref(), service) != 1
    {
        service.set_start_preparation(Some(start));
        return Ok(Vec::new());
    }
    ensure!(
        canonical_options(&options(
            frontend,
            game_config,
            match_state,
            process_assets,
            random,
        )?)? == start.options,
        "prepared options changed"
    );
    // The settings are agreed and the map is ready; the host's countdown
    // still runs, so the `start` waits for it.
    if frontend
        .network_setup_protocol
        .as_ref()
        .is_some_and(|protocol| protocol.start_held())
    {
        service.set_start_preparation(Some(start));
        return Ok(Vec::new());
    }
    let mut payload = local_agreement(
        &frontend.multiplayer_shell_runtime,
        game_config,
        &match_state.session,
        process_assets,
        service.build_version(),
        service.revision(),
    )?;
    payload["users"] = json!(&start.users);
    start.submitted_request = Some(service.command_with_id("start", payload));
    start.deadline = Instant::now() + RELAY_TIMEOUT;
    if let Some(protocol) = frontend.network_setup_protocol.as_mut() {
        protocol.set_start_phase(crate::app::shell_network_setup::StartPhase::Submitted);
    }
    service.set_start_preparation(Some(start));
    Ok(Vec::new())
}

pub(super) fn request_setup(
    frontend: &mut FrontendState,
    game_config: Option<&GameConfig>,
    match_state: &mut MatchState,
    process_assets: &mut ProcessAssets,
    random: &ProcessRandom,
    maps: &Maps,
    window: &PlatformWindow,
    service: &mut LiveService,
    request: NetworkSetupRequest,
) -> Result<Vec<Effect>> {
    match request {
        // Cooperative's C0 also travels in the host's options.
        NetworkSetupRequest::Advertise
        | NetworkSetupRequest::PublishOptions
        | NetworkSetupRequest::PublishRoster
        | NetworkSetupRequest::PublishCooperativeCampaign(_) => {
            let advertise_only = matches!(request, NetworkSetupRequest::Advertise);
            let publication = if advertise_only {
                None
            } else {
                Some(options(
                    frontend,
                    game_config,
                    match_state,
                    process_assets,
                    random,
                )?)
            };
            let session = &match_state.session;
            if (advertise_only || lobby::people_limit_changed(frontend.wol.as_ref(), session))
                && let Some(channel) = lobby::republish_channel(
                    frontend.wol.as_mut(),
                    &frontend.multiplayer_shell_runtime,
                    maps,
                    session,
                    process_assets,
                )
            {
                service.command("advertise", json!({"channel":wire::Channel::from(channel)}));
            }
            if let Some(publication) = publication {
                service.publish_room_options(publication);
            }
        }
        NetworkSetupRequest::PlayerChoices {
            row,
            slot,
            observer,
        } => {
            let mut human = match_state
                .session
                .network_setup()
                .ok_or_else(|| anyhow!("no setup for player choices"))?
                .local_player()
                .clone();
            // Earlier full options can arrive before this queue drains. The
            // outgoing request, not that intervening UI echo, defines its ack.
            // A guest who starts or stops watching changed nothing here: the
            // host picks its row, or keeps it.
            let switch = human.is_observer() != observer;
            human.slot = slot.clone();
            human.set_observer(observer);
            let expected_human = serde_json::to_value(&human)?;
            human.slot.country_random = true;
            let expected_random = serde_json::to_value(human)?;
            let request_id = service.command_with_id(
                "choices",
                json!({"row":row,"slot":slot,"observer":observer}),
            );
            // A Quick Match host drops `R` (`0x007A8260`), so no options
            // answer it.
            let answered = !crate::app::shell_network_setup::quick_match(
                frontend.network_setup_protocol.as_ref(),
            );
            service.room_mut().pending_choices = (answered
                && !switch
                && !service
                    .room()
                    .accepted_options()
                    .is_some_and(|accepted| accepted_choices_match(accepted, &expected_human)))
            .then_some(PendingChoices {
                request_id,
                expected_human,
                expected_random,
                deadline: Instant::now() + RELAY_TIMEOUT,
            });
        }
        NetworkSetupRequest::Ready(requested) => {
            let current_room =
                lobby::current_channel(frontend.wol.as_ref()).map(|channel| channel.name);
            let ready = requested
                && local_map_status(&match_state.session, current_room.as_deref(), service) == 1;
            let index = match_state
                .session
                .network_setup()
                .ok_or_else(|| anyhow!("no setup"))?
                .local_player_index;
            let withdrawn = match_state.session.network_player_ready(index);
            if requested && !ready {
                // The guest's automatic Accept waits for the verified map
                // instead of repeating this request every frame.
                crate::app::shell_network_setup::refuse_local_acceptance(
                    &mut frontend.network_setup_protocol,
                    &mut match_state.session,
                )?;
                if !withdrawn {
                    // Only the Quick Match guest's accept (`0x007A7F72`)
                    // leaves its node unaccepted. It withdraws nothing, so
                    // nothing is sent: the host starts on the guest's first
                    // `ready` (`0x0077EA53`) and drops the later ones.
                    return Ok(Vec::new());
                }
            } else if !ready {
                match_state.session.set_network_player_ready(index, false)?;
            }
            let mut payload = local_agreement(
                &frontend.multiplayer_shell_runtime,
                game_config,
                &match_state.session,
                process_assets,
                service.build_version(),
                service.revision(),
            )?;
            payload["ready"] = json!(ready);
            let id = service.command_with_id("ready", payload);
            let revision = service.revision();
            service.room_mut().last_ready_request = Some((id, revision));
        }
        NetworkSetupRequest::MapStatus(status) => {
            let mut payload = local_agreement(
                &frontend.multiplayer_shell_runtime,
                game_config,
                &match_state.session,
                process_assets,
                service.build_version(),
                service.revision(),
            )?;
            let current_room =
                lobby::current_channel(frontend.wol.as_ref()).map(|channel| channel.name);
            // Native RandMap admission assumes the pending seed/image
            // receive. Online status1 requires both verified resources.
            payload["status"] = json!(status.min(local_map_status(
                &match_state.session,
                current_room.as_deref(),
                service,
            )));
            service.command("map_status", payload);
        }
        NetworkSetupRequest::StartGame { users } => {
            if service.start_preparation().is_none() {
                service.room_mut().published_options = None;
                // Start's final settings go out as an Auto-ready revision, so
                // every guest's game accepts them by itself, also in a room
                // whose guests accept by hand: the start is already under
                // way, and its options carry no `auto_ready`
                // (`published_auto_ready`).
                let snapshot = canonical_options(&options(
                    frontend,
                    game_config,
                    match_state,
                    process_assets,
                    random,
                )?)?;
                if crate::app::shell_network_setup::hand_ready_room(
                    frontend.wol.as_ref(),
                    frontend.network_setup_protocol.as_ref(),
                ) && let Some(protocol) = frontend.network_setup_protocol.as_mut()
                {
                    protocol.start_sent_as_auto_ready();
                }
                let revision = (service.room().accepted_options() == Some(&snapshot))
                    .then_some(service.revision());
                let publication_request = if revision.is_none() {
                    Some(service.command_with_id("options", json!({"options":snapshot})))
                } else {
                    None
                };
                service.set_start_preparation(Some(StartPreparation {
                    users: StartPreparation::users_in_human_order(&match_state.session, users),
                    options: snapshot,
                    revision,
                    publication_request,
                    submitted_request: None,
                    deadline: Instant::now() + Duration::from_secs(90),
                }));
                if let Some(protocol) = frontend.network_setup_protocol.as_mut() {
                    protocol
                        .set_start_phase(crate::app::shell_network_setup::StartPhase::Preparing);
                }
                return Ok(vec![Effect::Notice(tr("VERA:ConfirmingFinalSettings"))]);
            }
        }
        NetworkSetupRequest::CancelStart => {
            service.set_start_preparation(None);
            if let Some(protocol) = frontend.network_setup_protocol.as_mut() {
                protocol.on_cancel_start_processed();
            }
        }
        NetworkSetupRequest::Leave => {
            end_room(frontend, window, match_state, service);
            service.leave_room(Instant::now());
        }
        // Older lobbies take no keep_out, so only a host's own kick sends it.
        NetworkSetupRequest::Kick { name, keep_out } if keep_out => {
            service.command("kick", json!({"name":name,"keep_out":true}))
        }
        NetworkSetupRequest::Kick { name, .. } => service.command("kick", json!({"name":name})),
        // VERA's room: the host's Balance is `/balance` as typed.
        NetworkSetupRequest::Balance => {
            service.command("chat", json!({"text":"/balance","to":[],"action":false}))
        }
        NetworkSetupRequest::WolChat(line) => {
            return Ok(chat(
                frontend.wol.as_ref(),
                service,
                line,
                Vec::new(),
                false,
            ));
        }
        NetworkSetupRequest::WolEmote(text) => service.command(
            "chat",
            json!({"text":String::from_utf16_lossy(&text),"to":[],"action":true}),
        ),
        // VERA: the host's Start while someone has not accepted; a lobby
        // without `start_prompt` has no way to carry it.
        NetworkSetupRequest::RequestAcceptance => {
            if crate::app::shell_wol::lobby_start_prompt(frontend.wol.as_ref()) {
                service.command("start_prompt", json!({}));
            }
        }
        NetworkSetupRequest::ObserverSlot { .. } => {}
        _ => return Ok(vec![Effect::Notice(tr("VERA:SetupOperationUnavailable"))]),
    }
    Ok(Vec::new())
}
