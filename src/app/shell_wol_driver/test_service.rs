//! VERA's offline WOL test service: a stand-in behind the live service's
//! request/event boundary, which only shell captures select. It is not
//! gamemd behavior: it lets the Internet screens (login `0x10F`, lobby
//! `0x113`, setup C2/C9) be opened and clicked without a server.
//!
//! It answers the visit's and the WOL setup's requests once no shell
//! transition runs: like a real service, a reply arrives after the page that
//! asked has slid out. Any login is accepted. The lobbies, games and users
//! are fixed stand-ins; Boris's game is a tournament room, Vladimir's a
//! co-op room with other rules (its exInfo hash differs from the user's),
//! and the user is in a stand-in squad, so clan games can be created. Two
//! of the users say one line each when a chat lobby is joined, and a
//! locate finds them. A created game is joined by one stand-in guest, in no
//! squad, who picks, has the map and accepts; the joined game's host
//! answers the guest's first choices with its options. A start with that
//! guest gets OnGameStart and the connection verify, then the scenario
//! negotiation fails ("Scenarios don't match"): nobody can play a match
//! here. The buddy list starts with four stand-ins whose locates answer a
//! chat lobby, a game, offline and find-disabled; Add and Remove change it
//! for the process.
//! Quick Match finds a `Lob_40_0` lobby whose stand-in matchbot answers a
//! request with `Working`, the pool size and a `Start` that makes the user
//! the host and Natasha the opponent; she joins the created game, accepts,
//! and the start then fails as a custom one does. Quick Co-op's `Lob_39_0`
//! has the same matchbot, whose `Start` names Cooperative on `C2S01MD.MAP`.

use crate::app::shell_wol::lobby::WolJoined;
use crate::app::shell_wol::service::{WolHighScoreRecord, WolLadderRecord};
use crate::app::online_driver::wol::{self, WolCall};
use crate::app::shell_wol::{
    SERVER_STATUS_READY, WolApiStatus, WolLoginAccepted, WolServer, WolServerList, WolServiceEvent,
    WolProvider, WolServiceRequest, lobby, quick_match,
};
use super::WolTestHarnessOwner;
use crate::app::AppState;
use crate::app::frontend::online_owners::WolAccountOwner;
use crate::app::frontend::state::FrontendState;
use crate::app::maps::Maps;
use crate::app::match_runtime::session::{MatchSession, SessionMode};
use crate::app::match_runtime::state::MatchState;
use crate::app::process_assets::ProcessAssets;
use crate::app::scenario_catalog::ScenarioCatalog;
use crate::app::shell_network_setup::{NetworkSetupEvent, NetworkSetupRequest};
use crate::app::shell_route::ShellRoute;
use crate::app::shell_wol::WolVisit;
use crate::ui::wol_chat::WolChatLine;
use crate::ui::wol_lobby::{
    EX_INFO_VERSION, GAME_CHANNEL, MEMBER_OPERATOR, MEMBER_VOICE, WolChannel, WolMember,
};
use crate::ui::wol_login::WolCredential;
use crate::util::config::GameConfig;
use crate::util::time::Instant;
use std::collections::VecDeque;

/// Replies per poll; each may queue further requests (a list reply asks to
/// join, a join asks for both lists).
const ROUNDS: usize = 8;

/// The label of this service's message of the day.
const MOTD: &str = "VERA:TestServiceMotd";

/// What this service does for one request, in order. A step that reads what
/// the replies before it change stays in the list until they are applied.
enum Reply {
    /// A lobby event, raised as the live service raises it.
    Event(WolServiceEvent),
    /// A setup event; a refusal drops the replies after it.
    Setup {
        event: NetworkSetupEvent,
        refused: &'static str,
    },
    /// The stand-in guest accepts if the setup holds it unready.
    GuestAccepts,
    /// The matchbot's opponent joins a created Quick Match game.
    QuickMatchGuest,
    /// The matchbot answers a match request.
    Matchbot,
    /// The stand-in server keeps the host's new record.
    Republish,
}

/// Answer the queued requests of a visit that uses this service; returns
/// "now" while requests wait for a running transition.
pub(super) fn poll(state: &mut AppState) -> Option<Instant> {
    if state
        .frontend
        .wol
        .as_ref()
        .is_none_or(|visit| visit.provider() != WolProvider::TestService)
    {
        return None;
    }
    for _ in 0..ROUNDS {
        if state.frontend.shell_exit.is_some() {
            break;
        }
        let requests = state
            .frontend
            .wol
            .as_mut()
            .map(|visit| visit.take_service_requests())
            .unwrap_or_default();
        let setup = setup_requests(&mut state.frontend, &state.match_state);
        if requests.is_empty() && setup.is_empty() {
            return None;
        }
        for request in requests {
            let replies = answer(
                &mut state.frontend.wol_test,
                state.frontend.wol.as_ref(),
                &state.frontend.wol_account,
                &state.maps,
                &state.process_assets,
                request,
            );
            apply(state, replies);
        }
        for request in setup {
            let replies = answer_setup(
                &mut state.frontend.wol_test,
                state.frontend.wol.as_ref(),
                &state.frontend.wol_account,
                &state.match_state.session,
                &state.maps,
                state.config.game_config(),
                &state.process_assets,
                request,
            );
            apply(state, replies);
        }
    }
    pending(state.frontend.wol.as_ref()).then(Instant::now)
}

/// Applies one request's replies in order; a step's own replies come in its
/// place.
fn apply(state: &mut AppState, replies: Vec<Reply>) {
    let mut replies = VecDeque::from(replies);
    while let Some(reply) = replies.pop_front() {
        let next = match reply {
            Reply::Event(event) => {
                wol::route(state, WolCall::Service(event));
                Vec::new()
            }
            Reply::Setup { event, refused } => {
                if let Err(error) = crate::app::online_driver::setup::service_event(state, event) {
                    log::warn!("WOL test service: {refused}: {error:#}");
                    return;
                }
                Vec::new()
            }
            Reply::GuestAccepts => guest_accepts(&state.match_state.session),
            Reply::QuickMatchGuest if quick_match::mode_active(state.frontend.wol.as_ref()) => {
                guest_joins(&mut state.frontend.wol_test, false)
            }
            Reply::QuickMatchGuest => Vec::new(),
            Reply::Matchbot => match_requested(
                &state.frontend,
                &state.maps,
                state.config.game_config(),
                crate::app::shell_rules::active_rules(
                    state.frontend.chrome.rules_source(),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                ),
                &state.process_assets,
            ),
            Reply::Republish => {
                lobby::republish_channel(
                    state.frontend.wol.as_mut(),
                    &state.frontend.multiplayer_shell_runtime,
                    &state.maps,
                    &state.match_state.session,
                    &state.process_assets,
                );
                Vec::new()
            }
        };
        for reply in next.into_iter().rev() {
            replies.push_front(reply);
        }
    }
}

fn pending(wol: Option<&WolVisit>) -> bool {
    wol.is_some_and(|visit| visit.pending_service_request_count() > 0)
}

/// The WOL setup's own requests; this service answers a locate, the
/// guest's leave and, as the joined game's host, the guest's choices.
fn setup_requests(
    frontend: &mut FrontendState,
    match_state: &MatchState,
) -> Vec<NetworkSetupRequest> {
    if match_state.session_mode() != SessionMode::Wol
        || !(frontend.chrome.shell_route() == ShellRoute::NetworkSetup
            || lobby::visiting(frontend.wol.as_ref())
            || crate::app::shell_network_setup::quick_match(
                frontend.network_setup_protocol.as_ref(),
            ))
    {
        return Vec::new();
    }
    frontend
        .network_setup_protocol
        .as_mut()
        .map(|protocol| protocol.take_service_requests())
        .unwrap_or_default()
}

fn answer_setup(
    test: &mut WolTestHarnessOwner,
    wol: Option<&WolVisit>,
    account: &WolAccountOwner,
    session: &MatchSession,
    maps: &Maps,
    game_config: Option<&GameConfig>,
    process_assets: &ProcessAssets,
    request: NetworkSetupRequest,
) -> Vec<Reply> {
    if let NetworkSetupRequest::WolChat(WolChatLine::Locate { name }) = &request {
        let result = locate(
            &String::from_utf16_lossy(name),
            stand_in_hash(process_assets),
            &stand_in_map(maps.catalog()),
        );
        return vec![Reply::Event(WolServiceEvent::Located(result))];
    }
    if let NetworkSetupRequest::PlayerChoices { slot, observer, .. } = request {
        if session.host() {
            return Vec::new();
        }
        return match host_options(session, maps, game_config, process_assets, slot, observer) {
            Ok(event) => vec![Reply::Setup {
                event,
                refused: "host options refused",
            }],
            Err(error) => {
                log::warn!("WOL test service: host options refused: {error:#}");
                Vec::new()
            }
        };
    }
    // The stand-in lobby rates nobody, so its balance moves nobody.
    if request == NetworkSetupRequest::Balance {
        return Vec::new();
    }
    // 0x0078F000: the stand-in server keeps the host's new record.
    if request == NetworkSetupRequest::Advertise {
        return vec![Reply::Republish];
    }
    // C9 Back waits for the leave's OnPart; C2 Back closes at once.
    if request == NetworkSetupRequest::Leave && !session.host() {
        return vec![Reply::Event(WolServiceEvent::ChannelLeft)];
    }
    if session.host() {
        guest_answer(test, wol, account, &request)
    } else {
        Vec::new()
    }
}

/// The stand-in user's squad, and the sink's failure for an unknown id (the
/// code WOLAPI returns is unknown).
const SQUAD: i32 = 7;
const NO_SQUAD: u32 = 0x8000_4005;

/// The stand-in guest who joins a game this user created.
const GUEST: &str = "Natasha";

/// The stand-in guest of a created game: none, expected once C2 publishes
/// its first options, joined, or kicked.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum WolTestGuest {
    #[default]
    None,
    Expected,
    Joined,
    Kicked,
}

/// The stand-in guest joins after C2's first options ([`guest_joins`]).
/// Each later options parse sends `K1` again, and accepts again when the
/// change cleared its acceptance. A host's kick reaches it as the server's
/// kick echo.
fn guest_answer(
    test: &mut WolTestHarnessOwner,
    wol: Option<&WolVisit>,
    account: &WolAccountOwner,
    request: &NetworkSetupRequest,
) -> Vec<Reply> {
    let local = nickname(account);
    match (test.guest(), request) {
        (WolTestGuest::Expected, NetworkSetupRequest::PublishOptions) => guest_joins(test, true),
        (WolTestGuest::Joined, NetworkSetupRequest::PublishOptions) => {
            vec![guest_map_status(), Reply::GuestAccepts]
        }
        (WolTestGuest::Joined, NetworkSetupRequest::RequestAcceptance) => vec![Reply::GuestAccepts],
        (WolTestGuest::Joined, NetworkSetupRequest::StartGame { users }) => {
            // OnGameStart for the requested users, then Start Game Now: the
            // guest answers the verify, but nobody can play here, so the
            // negotiation fails as for a map the guest lacks.
            let users = users
                .iter()
                .map(|name| crate::app::shell_network_setup::WolStartUser {
                    name: name.clone(),
                    flags: u32::from(*name == local),
                })
                .collect();
            let mut pings = [-1; 8];
            pings[1] = 60;
            [
                NetworkSetupEvent::GameStarted {
                    users,
                    pings: pings.to_vec(),
                },
                NetworkSetupEvent::VerifyStarted { pairs: true },
                NetworkSetupEvent::PeerConnected { node: 1 },
                NetworkSetupEvent::Negotiated { result: 2 },
            ]
            .into_iter()
            .map(|event| Reply::Setup {
                event,
                refused: "game start refused",
            })
            .collect()
        }
        (WolTestGuest::Joined, NetworkSetupRequest::Kick { name, .. }) if name == GUEST => {
            test.set_guest(WolTestGuest::Kicked);
            let Some(channel) = lobby::current_channel(wol) else {
                return Vec::new();
            };
            vec![Reply::Event(WolServiceEvent::Kicked {
                channel,
                user: member(GUEST, 0),
                by: member(&local, MEMBER_OPERATOR),
            })]
        }
        _ => Vec::new(),
    }
}

/// The stand-in guest joins the created game with its first `R` (Korea,
/// colour 3) and `K1`; after C2's first options it also accepts, while a
/// Quick Match guest accepts on the host's options that its join brings.
fn guest_joins(test: &mut WolTestHarnessOwner, accept: bool) -> Vec<Reply> {
    test.set_guest(WolTestGuest::Joined);
    let slot = crate::skirmish_launch::SkirmishLocalSlot {
        country: crate::skirmish_launch::LaunchCountry::Korea,
        country_random: false,
        color_index: 3,
        color_random: false,
        start_position: crate::skirmish_launch::LaunchStartPosition::Auto,
        team: crate::skirmish_launch::LaunchTeam::None,
    };
    let mut replies = vec![
        Reply::Event(WolServiceEvent::UserJoined(member(GUEST, 0))),
        Reply::Event(WolServiceEvent::PlayerChoices {
            from: GUEST.into(),
            slot,
            observer: false,
        }),
        guest_map_status(),
    ];
    if accept {
        replies.push(Reply::GuestAccepts);
    }
    replies
}

/// The guest's options parse finds the map and sends `K1`.
fn guest_map_status() -> Reply {
    Reply::Event(WolServiceEvent::MapStatus {
        from: GUEST.into(),
        status: 1,
    })
}

fn guest_accepts(session: &MatchSession) -> Vec<Reply> {
    let ready = session.network_setup().and_then(|launch| {
        let index = launch.humans.iter().position(|human| human.name == GUEST)?;
        Some(session.network_player_ready(index))
    });
    if ready == Some(false) {
        vec![Reply::Event(WolServiceEvent::PlayerReady {
            from: GUEST.into(),
            value: 1,
        })]
    } else {
        Vec::new()
    }
}

/// The stand-in host's seed in its full options.
const HOST_SEED: u32 = 0x5EED_0001;

/// The joined game's stand-in host answers the guest's `R` with its full
/// options: the first map for four the mode admits, the host on row 0 with a fixed
/// pick, the guest on row 1 with its choices (start and team as sent).
fn host_options(
    session: &MatchSession,
    maps: &Maps,
    game_config: Option<&GameConfig>,
    process_assets: &ProcessAssets,
    slot: crate::skirmish_launch::SkirmishLocalSlot,
    observer: bool,
) -> anyhow::Result<NetworkSetupEvent> {
    let mut launch = session
        .network_setup()
        .ok_or_else(|| anyhow::anyhow!("no joined setup"))?
        .clone();
    let mode = maps
        .modes()
        .iter()
        .find(|mode| mode.id == launch.mode.id)
        .ok_or_else(|| anyhow::anyhow!("no setup mode"))?;
    let file = maps
        .catalog()
        .records()
        .iter()
        .find(|record| {
            crate::map::skirmish_scenarios::record_matches_mode(record, mode)
                && record.player_capacity >= 4
        })
        .map(|record| record.file_name.clone())
        .ok_or_else(|| anyhow::anyhow!("no map for the stand-in host"))?;
    let local = launch.local_player_index;
    let mut next_row = 2;
    for (index, human) in launch.humans.iter_mut().enumerate() {
        if index == local {
            human.raw_slot_index = Some(1);
            human.slot = slot.clone();
            human.set_observer(observer);
        } else if index == 1 {
            human.raw_slot_index = Some(0);
            human.slot = crate::skirmish_launch::SkirmishLocalSlot {
                country: crate::skirmish_launch::LaunchCountry::from_country_index(5),
                country_random: false,
                color_index: 2,
                color_random: false,
                start_position: crate::skirmish_launch::LaunchStartPosition::Auto,
                team: crate::skirmish_launch::LaunchTeam::None,
            };
        } else {
            human.raw_slot_index = Some(next_row);
            next_row += 1;
        }
    }
    launch.selected_map_file = Some(file.clone());
    let map_metadata = crate::app::shell_network_setup::local_map_metadata(
        game_config,
        maps.catalog(),
        process_assets,
        &file,
    )?;
    Ok(NetworkSetupEvent::HostSetup(
        crate::app::shell_network_setup::HostOptions {
            launch,
            map_metadata,
            vacancies: [crate::app::match_runtime::session::NetworkVacancy::Open;
                crate::skirmish_launch::NETWORK_PLAYER_SLOT_COUNT],
            observer_row: None,
            cooperative_difficulty: 0,
            seed: Some(HOST_SEED),
        },
    ))
}

fn answer(
    test: &mut WolTestHarnessOwner,
    wol: Option<&WolVisit>,
    account: &WolAccountOwner,
    maps: &Maps,
    process_assets: &ProcessAssets,
    request: WolServiceRequest,
) -> Vec<Reply> {
    let event = match request {
        WolServiceRequest::EnsureApi => WolServiceEvent::Api(WolApiStatus::Available),
        WolServiceRequest::ListCredentials => {
            WolServiceEvent::Credentials(test.credentials().to_vec())
        }
        WolServiceRequest::StoreCredential {
            nickname, password, ..
        } => {
            test.store_credential(nickname, password);
            return Vec::new();
        }
        WolServiceRequest::ForgetSignIn => return Vec::new(),
        WolServiceRequest::ForgetCredential { slot } => {
            test.forget_credential(slot);
            return Vec::new();
        }
        WolServiceRequest::FetchServers { .. } => {
            return vec![
                Reply::Event(WolServiceEvent::NetStatus(SERVER_STATUS_READY)),
                Reply::Event(WolServiceEvent::ServerList(Ok(servers()))),
            ];
        }
        WolServiceRequest::Connect { .. } => WolServiceEvent::Login(Ok(WolLoginAccepted {
            motd: crate::i18n::tr(MOTD),
            lobby_visits: true,
            campaign_rooms: false,
            official_rulesets: false,
            auto_ready_option: false,
            computer_takeover: false,
            chat_box: false,
            start_prompt: false,
        })),
        WolServiceRequest::ListChannels { kind, .. } => WolServiceEvent::Channels {
            kind,
            channels: if kind == GAME_CHANNEL {
                games(stand_in_hash(process_assets), &stand_in_map(maps.catalog()))
            } else {
                lobbies()
            },
        },
        // VERA: the stand-in public lobby, visited from a game room.
        WolServiceRequest::VisitLobby => {
            let mut members = lobby_members();
            members.push(WolMember {
                squad: SQUAD,
                ..member(&nickname(account), 0)
            });
            let Some(mut channel) = lobbies()
                .into_iter()
                .find(|lobby| lobby.name == lobby::PUBLIC_LOBBY_NAME)
            else {
                return Vec::new();
            };
            channel.users = members.len() as i32;
            WolServiceEvent::VisitJoined(WolJoined { channel, members })
        }
        WolServiceRequest::JoinChannel { mut channel, .. } => {
            let local = nickname(account);
            let lobby = channel.kind != GAME_CHANNEL;
            let quick_match = [QUICK_MATCH_LOBBY, QUICK_COOP_LOBBY].contains(&channel.name.as_str());
            let mut members = if quick_match {
                quick_match_members()
            } else if lobby {
                lobby_members()
            } else {
                vec![member(host_of(&channel.name), MEMBER_OPERATOR)]
            };
            members.push(WolMember {
                squad: SQUAD,
                ..member(&local, 0)
            });
            channel.users = members.len() as i32;
            let mut replies = vec![Reply::Event(WolServiceEvent::Joined(Ok(WolJoined {
                channel,
                members,
            })))];
            if lobby && !quick_match {
                replies.extend(lobby_greeting());
            }
            return replies;
        }
        // API+0x30's text; this service has no transport, so ADR, NAT, PRT
        // and RAT are 0.
        WolServiceRequest::RequestMatch { matchbot, request } => {
            let text = request.text(quick_match::MatchTransport::default());
            log::info!("WOL test service: to {matchbot}: {text}");
            return vec![Reply::Matchbot];
        }
        WolServiceRequest::Chat {
            line: WolChatLine::Locate { name },
            ..
        } => WolServiceEvent::Located(locate(
            &String::from_utf16_lossy(&name),
            stand_in_hash(process_assets),
            &stand_in_map(maps.catalog()),
        )),
        WolServiceRequest::Locate(name) => WolServiceEvent::Located(locate(
            &name,
            stand_in_hash(process_assets),
            &stand_in_map(maps.catalog()),
        )),
        // The user is in the stand-in squad; the stand-in users are in none.
        WolServiceRequest::SquadInfo { id: 0 | SQUAD } => WolServiceEvent::Squad {
            id: SQUAD,
            squad: Ok(crate::ui::wol_lobby::WolSquad {
                name: crate::i18n::tr("VERA:TestServiceClan"),
                tag: "VERA".into(),
            }),
        },
        WolServiceRequest::SquadInfo { id } => WolServiceEvent::Squad {
            id,
            squad: Err(NO_SQUAD),
        },
        WolServiceRequest::ListBuddies => WolServiceEvent::Buddies(Ok(test.buddies().to_vec())),
        // The add/delete result sinks (+0x98/+0x9C) ignore the answer.
        WolServiceRequest::AddBuddy(name) => {
            test.add_buddy(name);
            return Vec::new();
        }
        WolServiceRequest::RemoveBuddy(name) => {
            test.remove_buddy(&name);
            return Vec::new();
        }
        WolServiceRequest::LadderRecords(names) => WolServiceEvent::Ladder(
            names
                .iter()
                .filter_map(|name| ladder_record(name))
                .collect(),
        ),
        WolServiceRequest::HighScores(names) => WolServiceEvent::HighScores(Ok(names
            .iter()
            .filter_map(|name| high_score(name))
            .collect())),
        WolServiceRequest::Chat {
            line: WolChatLine::Page { name, .. },
            ..
        } => return page(&String::from_utf16_lossy(&name)),
        WolServiceRequest::Chat {
            line: WolChatLine::Reply { .. },
            ..
        } => {
            return page(crate::app::shell_wol::last_pager(wol).unwrap_or_default());
        }
        // OnPart arrives only for a channel this user is in.
        WolServiceRequest::LeaveChannel if lobby::in_channel(wol) => WolServiceEvent::ChannelLeft,
        WolServiceRequest::CreateChannel { .. } => {
            test.set_guest(WolTestGuest::Expected);
            let local = nickname(account);
            // The matchbot's opponent joins a Quick Match game at once.
            return vec![
                Reply::Event(WolServiceEvent::Created(Ok(vec![WolMember {
                    squad: SQUAD,
                    ..member(&local, MEMBER_OPERATOR)
                }]))),
                Reply::QuickMatchGuest,
            ];
        }
        // The locale it holds for each name: the stand-ins' own, and for
        // anyone else what the table last received (0 at first, so a new
        // persona is asked with 0xFE).
        WolServiceRequest::RequestLocales { names } => {
            let locales = names
                .into_iter()
                .map(|name| {
                    let locale = stand_in_locale(&name)
                        .or_else(|| {
                            wol.and_then(|visit| visit.locales().get(&name.to_ascii_lowercase()))
                                .copied()
                        })
                        .unwrap_or(0);
                    (name, locale)
                })
                .collect();
            WolServiceEvent::UserLocales(Ok(locales))
        }
        WolServiceRequest::LocaleCount => {
            WolServiceEvent::LocaleCount(crate::ui::wol_persona::LOCALE_COUNT)
        }
        // This stand-in has no registered email index.
        WolServiceRequest::Account { request, .. } => {
            use crate::ui::wol_account::{AccountRequest, AccountSuccess, valid_name};
            let answer = match request {
                AccountRequest::Delete { identifier, .. } if valid_name(&identifier) => {
                    Ok(AccountSuccess::Deleted(identifier))
                }
                AccountRequest::Delete { .. } => Err(crate::i18n::tr("VERA:DeleteUseUsername")),
                _ => Ok(AccountSuccess::Accepted),
            };
            WolServiceEvent::Account(answer)
        }
        // Nobody plays, so no match can be watched.
        WolServiceRequest::ListMatches => WolServiceEvent::Matches(Vec::new()),
        WolServiceRequest::Watch { .. } => {
            WolServiceEvent::WatchRefused(lobby::WATCH_UNKNOWN_MATCH)
        }
        // Nothing to cancel or deliver: nobody is online.
        WolServiceRequest::SetLocale(_)
        | WolServiceRequest::LeaveChannel
        | WolServiceRequest::MatchReturned
        | WolServiceRequest::Logout
        | WolServiceRequest::CancelWait
        | WolServiceRequest::Chat { .. }
        | WolServiceRequest::Emote { .. }
        | WolServiceRequest::EndVisit
        | WolServiceRequest::VisitChat { .. }
        | WolServiceRequest::VisitEmote { .. }
        // Server-side page/find/language enforcement is not simulated.
        | WolServiceRequest::SetLangFilter(_)
        | WolServiceRequest::SetFindPage { .. }
        // Translation is online-only; the stand-in service never queues it.
        | WolServiceRequest::Translate { .. } => return Vec::new(),
    };
    vec![Reply::Event(event)]
}

/// What the stand-ins say in a chat lobby, and what the user tooltip shows
/// for Tanya.
fn lobby_greeting() -> Vec<Reply> {
    let line = |from, text: &str| WolServiceEvent::Message {
        from,
        text: text.encode_utf16().collect(),
        localized: false,
        warning: false,
        private: false,
        action: false,
        ansi: false,
        options: None,
        sent_at: None,
    };
    [
        WolServiceEvent::Ladder(vec![tanya_ladder()]),
        WolServiceEvent::UserLocales(Ok(vec![("Tanya".into(), 2)])),
        line(
            member("Tanya", MEMBER_OPERATOR),
            &crate::i18n::tr("VERA:TestLobbyWelcome"),
        ),
        line(
            member("Boris", MEMBER_VOICE),
            &crate::i18n::tr("VERA:TestLobbyInvite"),
        ),
    ]
    .into_iter()
    .map(Reply::Event)
    .collect()
}

/// Tanya's ladder record: OS 48.51, the lobby's points being it rounded.
fn tanya_ladder() -> WolLadderRecord {
    WolLadderRecord {
        name: "Tanya".into(),
        wins: 12,
        losses: 3,
        points: 49,
        os_hundredths: 4851,
        rank: 1,
        disconnects: 0,
    }
}

/// The ladder holds Tanya (rank 1) and Boris (rank 17); Natasha is
/// unranked.
fn ladder_record(name: &str) -> Option<WolLadderRecord> {
    if name.eq_ignore_ascii_case("Tanya") {
        Some(tanya_ladder())
    } else if name.eq_ignore_ascii_case("Boris") {
        Some(WolLadderRecord {
            name: "Boris".into(),
            wins: 4,
            losses: 6,
            points: 27,
            os_hundredths: 2730,
            rank: 17,
            disconnects: 1,
        })
    } else {
        None
    }
}

/// The high scores, as the lobby gives them from the ladder: Tanya, the
/// season's number 1 at OS 48.51, has commander in chief's 2001 points;
/// Boris, 17th at OS 27.30, a lieutenant's 81, with every co-op campaign
/// finished.
fn high_score(name: &str) -> Option<WolHighScoreRecord> {
    let (name, points, rank, coop) = if name.eq_ignore_ascii_case("Tanya") {
        ("Tanya", 2001, 1, 0)
    } else if name.eq_ignore_ascii_case("Boris") {
        ("Boris", 81, 17, 0xF)
    } else {
        return None;
    };
    Some(WolHighScoreRecord {
        name: name.into(),
        points,
        rank,
        coop,
    })
}

/// The buddy list a fresh process starts with: Tanya (in a chat lobby),
/// Boris (in his game), Ghost (offline) and Ivan (find disabled).
pub(crate) fn default_buddies() -> Vec<String> {
    ["Tanya", "Boris", "Ghost", "Ivan"]
        .into_iter()
        .map(str::to_owned)
        .collect()
}

/// Tanya's locale (United States); the other stand-ins have none.
fn stand_in_locale(name: &str) -> Option<i32> {
    name.eq_ignore_ascii_case("Tanya").then_some(2)
}

/// A page reaches a stand-in, who pages back from a current client (the
/// UTF-16 sink); anyone else is gone (`0x40133`).
fn page(name: &str) -> Vec<Reply> {
    let Some(stand_in) = lobby_members()
        .into_iter()
        .find(|member| member.name.eq_ignore_ascii_case(name))
    else {
        return vec![Reply::Event(WolServiceEvent::PageResult(Err(0x0004_0133)))];
    };
    vec![
        Reply::Event(WolServiceEvent::PageResult(Ok(()))),
        Reply::Event(WolServiceEvent::Page {
            from: stand_in,
            text: crate::i18n::tr("VERA:TestPageReply")
                .encode_utf16()
                .collect(),
            ansi: false,
        }),
    ]
}

/// A locate finds Boris in his game, Ivan with find disabled (`0x40132`)
/// and the other lobby stand-ins in the first chat lobby; anyone else is
/// not logged in (`0x40130`).
fn locate(name: &str, hash: i32, map: &str) -> Result<WolChannel, u32> {
    if name.eq_ignore_ascii_case("Boris") {
        return Ok(games(hash, map).remove(1));
    }
    if name.eq_ignore_ascii_case("Ivan") {
        return Err(0x0004_0132);
    }
    if lobby_members()
        .iter()
        .any(|member| member.name.eq_ignore_ascii_case(name))
    {
        Ok(lobbies().remove(0))
    } else {
        Err(0x0004_0130)
    }
}

fn nickname(account: &crate::app::frontend::online_owners::WolAccountOwner) -> String {
    account.nickname().to_owned()
}

fn member(name: &str, flags: u32) -> WolMember {
    WolMember {
        flags,
        squad: 0,
        name: name.into(),
        clan_name: String::new(),
        clan_tag: String::new(),
    }
}

/// Record 0 is never connected to (`0x0078753D`) or shown; record 1 is
/// selected.
fn servers() -> WolServerList {
    let test_server = crate::i18n::tr("VERA:TestServer");
    WolServerList {
        servers: ["Ladder", test_server.as_str()]
            .into_iter()
            .map(|name| WolServer {
                name: format!("vera20k.test:{name}"),
            })
            .collect(),
        selected: 1,
    }
}

fn lobbies() -> Vec<WolChannel> {
    let lobby = |name: String, users| WolChannel {
        kind: 0,
        max_users: 100,
        users,
        ping: -1,
        name,
        ..Default::default()
    };
    [(0, 4), (1, 0), (2, 0)]
        .into_iter()
        .map(|(number, users)| lobby(format!("Lob_41_{number}"), users))
        .chain([
            lobby(QUICK_MATCH_LOBBY.into(), 2),
            lobby(QUICK_COOP_LOBBY.into(), 2),
        ])
        .collect()
}

/// The Quick Match and Quick Co-op lobbies, their matchbot and the opponent
/// it names.
const QUICK_MATCH_LOBBY: &str = "Lob_40_0";
const QUICK_COOP_LOBBY: &str = "Lob_39_0";
/// The map the stand-in matchbot names for Quick Co-op: the Soviet
/// campaign's first (`coopcampmd.ini` `[Soviet]` `Map1`).
pub(crate) const QUICK_COOP_MAP: &str = "C2S01MD.MAP";
const MATCHBOT: &str = "matchbot";

fn quick_match_members() -> Vec<WolMember> {
    vec![member(GUEST, 0), member(MATCHBOT, MEMBER_OPERATOR)]
}

/// The matchbot answers a request: `Working` privately, the pool size in
/// the lobby, then a private `Start` that makes the user the host and
/// Natasha the guest. Its options: the first two-player map the first mode
/// admits, the host country 5 (Libya) in colour 1 and the guest country 4
/// (Great Britain) in colour 3, both on automatic starts.
fn match_requested(
    frontend: &FrontendState,
    maps: &Maps,
    game_config: Option<&GameConfig>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
) -> Vec<Reply> {
    let local = nickname(&frontend.wol_account);
    let options = match matchbot_options(
        frontend,
        maps,
        game_config,
        rules,
        process_assets,
        &local,
        GUEST,
    ) {
        Ok(options) => Some(Box::new(options)),
        Err(error) => {
            log::warn!("WOL test service: no matchbot options: {error:#}");
            None
        }
    };
    let line = |text: String, private: bool, options| WolServiceEvent::Message {
        from: member(MATCHBOT, MEMBER_OPERATOR),
        text: text.encode_utf16().collect(),
        localized: false,
        warning: false,
        private,
        action: false,
        ansi: true,
        options,
        sent_at: None,
    };
    let players = format!("{local},0,0,0,0,0,0,0,{GUEST},1,0,0,0,0,0,0");
    [
        line("Working".into(), true, None),
        line("Pool 2".into(), false, None),
        line(format!("Start {HOST_SEED}:{players}"), true, options),
    ]
    .into_iter()
    .map(Reply::Event)
    .collect()
}

/// The options a stand-in matchbot's `Start` carries for `host` and
/// `guest`, as the host receives them (`local_player_index` 0): its fixed
/// picks through the Quick Match owner's builder.
pub(crate) fn matchbot_options(
    frontend: &FrontendState,
    maps: &Maps,
    game_config: Option<&GameConfig>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    host: &str,
    guest: &str,
) -> anyhow::Result<crate::app::shell_network_setup::HostOptions> {
    use quick_match::{MatchMap, MatchPlayer, MatchStart};
    // In Quick Co-op the host's +0x20 replaces the map with the first
    // Allied one, whose stage admits only Americans (index 0); a peer
    // country outside it turns Random, which the shell never resolves.
    let ((host_country, guest_country), map) =
        if quick_match::quick_coop(frontend.wol.as_ref()) {
            ((0, 0), MatchMap::Named(QUICK_COOP_MAP))
        } else {
            ((5, 4), MatchMap::First)
        };
    let player = |name: &str, country, color| MatchPlayer {
        name: name.into(),
        country,
        color,
    };
    let pairing = MatchStart {
        seed: HOST_SEED,
        host: player(host, host_country, 1),
        guest: player(guest, guest_country, 3),
    };
    quick_match::host_options(
        frontend.wol.as_ref(),
        &frontend.skirmish_shell_state,
        maps,
        game_config,
        rules,
        process_assets,
        &pairing,
        map,
    )
}

fn lobby_members() -> Vec<WolMember> {
    vec![
        member("Tanya", MEMBER_OPERATOR),
        member("Boris", MEMBER_VOICE),
        member("Natasha", 0),
    ]
}

/// The hash the stand-in hosts publish: the user's own, so their games
/// pass admission (0 without the process sources, when it is skipped).
fn stand_in_hash(process_assets: &ProcessAssets) -> i32 {
    lobby::local_ini_hash(process_assets).unwrap_or(0)
}

/// The first scenario record, which Tanya's game names.
fn stand_in_map(scenario_catalog: &ScenarioCatalog) -> String {
    scenario_catalog
        .records()
        .first()
        .map(|record| record.file_name.clone())
        .unwrap_or_default()
}

/// Open games of other stand-in hosts, one that is full and one whose
/// rules differ (`hash + 1`). Each keeps an observer slot, which the shown
/// capacity leaves out. Their scenarios name `map`, the random map, a
/// name the 40-byte exInfo cuts and Quick Co-op's campaign map, so the
/// modern list tags the room with other rules as a co-op room.
fn games(hash: i32, map: &str) -> Vec<WolChannel> {
    let game = |host: &str, users, max_users, ping, hash: i32, scenario: &str| WolChannel {
        kind: GAME_CHANNEL,
        max_users,
        users,
        ping,
        name: format!("{host}'s_game"),
        ex_info: crate::ui::wol_lobby::ExInfo {
            version: EX_INFO_VERSION,
            hash,
            observer_open: 1,
            scenario: scenario.into(),
            ..Default::default()
        }
        .write(),
        ..Default::default()
    };
    vec![
        game("Tanya", 1, 7, 40, hash, map),
        // A tournament room (+0x14): two rows.
        WolChannel {
            tournament: 1,
            ..game("Boris", 2, 7, 180, hash, "RandMap.Sed")
        },
        game(
            "Natasha",
            6,
            7,
            350,
            hash,
            "Transylvania_but_much_longer_still.yro",
        ),
        // A co-op room with one of its two seats taken.
        game("Vladimir", 1, 3, 90, hash.wrapping_add(1), QUICK_COOP_MAP),
    ]
}

/// `<host>'s_game` names its host; any other name gets a generic one.
fn host_of(channel: &str) -> &str {
    channel.strip_suffix("'s_game").unwrap_or("Host")
}

/// Remember after a login: the same nickname keeps its slot with the new
/// password, a new one takes the first free slot of 1..32; with none free
/// it is dropped. The stores' real slot policy is WOLAPI's and unknown.
pub(super) fn store_credential(
    stored: &mut Vec<WolCredential>,
    nickname: String,
    password: String,
) {
    if let Some(existing) = stored
        .iter_mut()
        .find(|stored| stored.nickname.eq_ignore_ascii_case(&nickname))
    {
        existing.password = password;
        return;
    }
    let Some(slot) = (1..=32).find(|slot| stored.iter().all(|stored| stored.slot != *slot)) else {
        return;
    };
    stored.push(WolCredential {
        slot,
        nickname,
        password,
    });
    stored.sort_by_key(|stored| stored.slot);
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    #[test]
    fn remembered_accounts_keep_their_slot_and_fill_the_first_free_one() {
        let mut stored = Vec::new();
        store_credential(&mut stored, "Tester".into(), "aaaaaaaa".into());
        store_credential(&mut stored, "Alpha".into(), "bbbbbbbb".into());
        stored.retain(|stored| stored.slot != 1);
        store_credential(&mut stored, "Omega".into(), "cccccccc".into());
        store_credential(&mut stored, "alpha".into(), "dddddddd".into());
        let slots: Vec<(u32, &str, &str)> = stored
            .iter()
            .map(|s| (s.slot, s.nickname.as_str(), s.password.as_str()))
            .collect();
        assert_eq!(slots, [(1, "Omega", "cccccccc"), (2, "Alpha", "dddddddd")]);
    }

    #[test]
    fn stand_in_games_admit_a_join_and_name_their_hosts() {
        use crate::ui::wol_lobby::{AdmissionContext, admit};
        let context = AdmissionContext {
            quick_match: false,
            clan_id: 0,
            local_hash: Some(7),
            vera_rooms: false,
        };
        let games = games(7, "Transylv.yro");
        assert_eq!(admit(&games[0], false, context), Ok(()));
        assert_eq!(admit(&games[2], false, context), Err(Some("WOL:GameFull")));
        assert_eq!(admit(&games[3], false, context), Err(Some("TXT_MISMATCH")));
        assert_eq!(games[0].ex_info, "25,7,0,0,1,Transylv.yro");
        assert_eq!(
            games[2].ex_info().scenario,
            "Transylvania_but_much_longer_",
            "the 40-byte cut"
        );
        assert_eq!(host_of(&games[1].name), "Boris");
        assert!(lobbies()[0].lobby_number() == Some(0));
        let list = servers();
        assert_eq!(list.selected, 1);
    }
}
