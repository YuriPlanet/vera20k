//! Lobby events: what each pushed event does to the visit, the room and the
//! match session ([`decide`]), and the steps that read what the client's
//! reducers changed first ([`route`]) (`Layer::Entry`).

use super::match_start::{self, begin_start, prepare_watch};
use super::responses::Chat;
use super::{Effect, cancel_pending, end_room, lobby_says_outdated, maps, run};
use crate::app::AppState;
use crate::app::frontend::state::FrontendState;
use crate::app::match_protocol::maps::GeneratedMapManifest;
use crate::app::match_runtime::session::MatchSession;
use crate::app::match_runtime::state::MatchState;
use crate::app::process_assets::ProcessAssets;
use crate::app::shell_network_setup::{NetworkSetupProtocol, start_keeps_room};
use crate::app::shell_wol::live_service::match_start::StartDataMismatch;
use crate::app::shell_wol::live_service::requests::{
    canonical_options, local_agreement, local_map_status,
};
use crate::app::shell_wol::live_service::responses::{
    decode, decode_relay_grant, decode_watch_grant, relay_uuid,
};
use crate::app::shell_wol::live_service::{
    LiveService, WATCH_CHAT_MAX_CHARS, WATCH_CHAT_MAX_NAME_CHARS, lobby_names,
    sanitize_watch_chat_text, wire,
};
use crate::app::shell_wol::{WolServiceEvent, WolVisit, lobby, quick_match};
use crate::app::state::PlatformWindow;
use crate::i18n::tr;
use crate::rules::room_inis::OfficialRuleset;
use crate::util::config::GameConfig;
use crate::util::time::Instant;
use anyhow::{Context, Result, anyhow};
use serde::Deserialize;
use serde_json::Value;

/// The steps of a lobby event that need more of the client than [`decide`]
/// reads, or that read what the effects before them changed.
pub(super) enum Step {
    /// The lobby's `watch_started` for the watch this game asked for, or not.
    WatchStarted {
        id: String,
        awaited: bool,
        payload: Value,
    },
    /// A line about the match's watchers in the game's chat, and a redraw.
    WatcherLine {
        from: Option<String>,
        text: Option<String>,
    },
    /// The room this game was in is gone ([`channel_left`]).
    ChannelLeft,
    /// The host's options, after any start they ended ([`update_options`]).
    Options(Box<OptionsUpdate>),
    /// The host's options are set up ([`options_agreed`]).
    OptionsAgreed {
        generated: Option<GeneratedMapManifest>,
        official: OfficialRuleset,
    },
    /// This game proves its map and rules to the lobby ([`publish_agreement`]).
    PublishAgreement,
    /// The lobby's answer to the host's `/balance`.
    Balance(Vec<(String, u8)>),
    /// The room's map is on the lobby.
    MapAvailable { digest: String, total: usize },
    /// A chat line in this game's room or lobby.
    Chat {
        chat: Box<Chat>,
        local: String,
        text: Vec<u16>,
        localized: bool,
    },
    /// The lobby started the room's match.
    GameStarted(Value),
}

/// The host's options as the lobby published them.
pub(super) struct OptionsUpdate {
    event: wire::OptionsEvent,
    canonical: Value,
    changed: bool,
    local: String,
}

/// The route: an event's steps, applied with the owners they read.
pub(super) fn route(
    state: &mut AppState,
    service: &mut LiveService,
    step: Step,
) -> Result<Vec<Effect>> {
    Ok(match step {
        Step::WatchStarted {
            id,
            awaited,
            payload,
        } => {
            let started = service.receive_watch_start(&id, awaited, || {
                let start = prepare_watch(
                    &mut state.frontend,
                    &mut state.dialogs,
                    &state.shell_layout,
                    state.config.game_config(),
                    &mut state.match_state,
                    &state.process_assets,
                    &state.strings,
                    &state.renderer,
                    decode(payload)?,
                )?;
                if let Some(lobby_state) = state
                    .frontend
                    .wol
                    .as_mut()
                    .and_then(|visit| visit.lobby_mut())
                {
                    lobby_state.watch_granted(&id);
                }
                Ok(start)
            });
            match started {
                Ok(()) => Vec::new(),
                Err(error) => {
                    log::warn!("Could not watch the match: {error:#}");
                    vec![Effect::FailWatch("VERA:WatchCouldNotStart")]
                }
            }
        }
        Step::WatcherLine { from, text } => {
            if let Some(text) = text {
                post_in_game_watcher_message(
                    &state.platform,
                    &state.renderer,
                    &state.diag,
                    &state.frontend,
                    &mut state.match_state,
                    &state.shell_rules,
                    &state.process_assets,
                    &mut state.audio,
                    &state.settings,
                    from.as_deref(),
                    &text,
                );
            }
            state.platform.window.request_redraw();
            Vec::new()
        }
        Step::ChannelLeft => channel_left(
            &mut state.frontend,
            &state.platform.window,
            &mut state.match_state,
            service,
        ),
        Step::Options(update) => update_options(
            &mut state.frontend,
            &mut state.match_state.session,
            service,
            *update,
        )?,
        Step::OptionsAgreed {
            generated,
            official,
        } => options_agreed(
            &mut state.frontend,
            &mut state.match_state.session,
            service,
            generated,
            official,
        )?,
        Step::PublishAgreement => {
            publish_agreement(
                &state.frontend,
                state.config.game_config(),
                &state.match_state.session,
                &mut state.process_assets,
                service,
            )?;
            Vec::new()
        }
        Step::Balance(teams) => {
            let session_mode = state.match_state.session_mode();
            let route = state.frontend.chrome.shell_route();
            let rules = crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(route, state.frontend.chrome.screen()),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            );
            let mut sounds = crate::app::ui_sound::UiSounds::default();
            let balanced = crate::app::shell_network_setup::balance_teams(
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
                &teams,
            );
            crate::app::ui_sound::play_ui_sounds(
                rules,
                state.process_assets.audio_catalog(),
                &mut state.audio.sfx_player,
                sounds,
            );
            if let Err(error) = balanced {
                log::warn!("lobby balance: {error:#}");
            }
            Vec::new()
        }
        Step::MapAvailable { digest, total } => {
            maps::available(
                &mut state.frontend,
                &mut state.dialogs,
                &state.shell_layout,
                &state.maps,
                &state.platform.window,
                &mut state.match_state,
                &state.strings,
                &state.renderer,
                service,
                &digest,
                total,
            );
            Vec::new()
        }
        Step::Chat {
            chat,
            local,
            text,
            localized,
        } => {
            let options = chat.hosted_pairing(&local).and_then(|pairing| {
                let rules = crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
                    ),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                );
                quick_match::online_start_options(
                    &mut state.frontend.wol,
                    &state.frontend.skirmish_shell_state,
                    &state.maps,
                    state.config.game_config(),
                    rules,
                    &state.process_assets,
                    pairing,
                )
            });
            if chat.announces_release() {
                lobby_says_outdated(&mut state.frontend, state.external_launch.is_external());
            }
            vec![Effect::Wol(chat_message(
                *chat, &local, text, localized, options,
            ))]
        }
        Step::GameStarted(payload) => {
            let admitted = service.receive_lobby_start(payload, |service, start| {
                // The lobby ended a visit to the public lobby for the match.
                let session_mode = state.match_state.session_mode();
                lobby::visit_ends(
                    &mut state.shell_art,
                    &mut state.frontend.chrome,
                    &mut state.frontend.skirmish_shell_state,
                    &state.frontend.multiplayer_shell_runtime,
                    state.frontend.wol.as_mut(),
                    &state.frontend.wol_lobby_globals,
                    state.frontend.network_setup_protocol.as_ref(),
                    &mut state.frontend.multiplayer_setup,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &state.maps,
                    &state.platform.window,
                    &state.match_state.session,
                    session_mode,
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                    &state.process_assets,
                    &state.strings,
                    &state.renderer,
                );
                let effects = begin_start(
                    &state.frontend,
                    state.config.game_config(),
                    &mut state.match_state,
                    &mut state.process_assets,
                    service,
                    start,
                )?;
                run(state, service, effects)
            });
            match admitted {
                Ok(()) => Vec::new(),
                Err(error) => refused_start(&state.frontend, service, error)?,
            }
        }
    })
}

/// A lobby event, decoded and decided with the owners it reads; what it
/// leaves for the client comes back as effects.
pub(super) fn decide(
    frontend: &mut FrontendState,
    match_state: &mut MatchState,
    window: &PlatformWindow,
    service: &mut LiveService,
    kind: &str,
    payload: Value,
) -> Result<Vec<Effect>> {
    let mut effects = Vec::new();
    // A launcher's watcher hears only its renewals, host removals, and live spectator chat (docs/en/spawn.md "Watching").
    if (service.spawned_watch().is_some() || service.was_spawned_watch())
        && !matches!(kind, "watch_renewed" | "watch_kicked" | "watcher_chat")
    {
        return Ok(effects);
    }
    let local = frontend.wol_account.nickname().to_owned();
    match kind {
        "relay_renewed" => {
            #[derive(Deserialize)]
            struct Renewed {
                match_id: String,
                relay: wire::RelayGrant,
            }
            let renewed: Renewed = decode(payload)?;
            // A late reply from the previous match cannot replace a rematch.
            if service.match_id() != Some(renewed.match_id.as_str()) {
                return Ok(effects);
            }
            let grant = decode_relay_grant(&renewed.relay, &renewed.match_id, service.player_id())?;
            crate::app::lan_service::renew_online_relay(
                match_state.lan_service.as_mut(),
                match_state.live_network.as_mut(),
                renewed.relay.address,
                &grant.ticket,
                grant.key,
                grant.payload_key,
            )?;
            service.relay_granted(crate::app::match_runtime::frame_pacer::wall_clock_ms() as u32);
        }
        "watch_started" => {
            let id = payload["match_id"]
                .as_str()
                .context("missing watch match")?
                .to_owned();
            relay_uuid(&id)?;
            let awaited = lobby::awaits_watch(frontend.wol.as_ref(), &id);
            effects.push(Effect::Events(Step::WatchStarted {
                id,
                awaited,
                payload,
            }));
        }
        "watch_renewed" => {
            #[derive(Deserialize)]
            struct Renewed {
                match_id: String,
                relay: wire::WatchGrant,
            }
            let renewed: Renewed = decode(payload)?;
            let watched = service
                .watching()
                .map(|watching| watching.match_id.as_str())
                .or_else(|| service.spawned_watch());
            if watched != Some(renewed.match_id.as_str()) {
                return Ok(effects);
            }
            let grant = decode_watch_grant(&renewed.relay, &renewed.match_id)?;
            crate::app::lan_service::renew_online_relay(
                match_state.lan_service.as_mut(),
                match_state.live_network.as_mut(),
                renewed.relay.address,
                &grant.ticket,
                grant.key,
                grant.payload_key,
            )?;
            service.relay_granted(crate::app::match_runtime::frame_pacer::wall_clock_ms() as u32);
        }
        "watcher_joined" => {
            #[derive(Deserialize)]
            struct WatcherJoined {
                match_id: String,
                name: String,
            }
            let joined: WatcherJoined = decode(payload)?;
            if service.match_id() != Some(joined.match_id.as_str()) {
                return Ok(effects);
            }
            let name = sanitize_watch_chat_text(&joined.name, WATCH_CHAT_MAX_NAME_CHARS);
            let text = (!name.is_empty())
                .then(|| crate::i18n::tr_fill("VERA:WatcherJoinedLine", &[("name", &name)]));
            effects.push(Effect::Events(Step::WatcherLine { from: None, text }));
        }
        "watcher_left" => {
            #[derive(Deserialize)]
            struct WatcherLeft {
                match_id: String,
                name: String,
                #[serde(default)]
                kicked: bool,
            }
            let left: WatcherLeft = decode(payload)?;
            if service.match_id() != Some(left.match_id.as_str()) {
                return Ok(effects);
            }
            let name = sanitize_watch_chat_text(&left.name, WATCH_CHAT_MAX_NAME_CHARS);
            let text = (!left.kicked && !name.is_empty())
                .then(|| crate::i18n::tr_fill("VERA:WatcherLeftLine", &[("name", &name)]));
            effects.push(Effect::Events(Step::WatcherLine { from: None, text }));
        }
        "watcher_chat" => {
            #[derive(Deserialize)]
            struct WatcherChat {
                match_id: String,
                from: String,
                text: String,
            }
            let chat: WatcherChat = decode(payload)?;
            let active_match = service
                .match_id()
                .or_else(|| {
                    service
                        .watching()
                        .map(|watching| watching.match_id.as_str())
                })
                .or_else(|| service.spawned_watch());
            if active_match != Some(chat.match_id.as_str()) {
                return Ok(effects);
            }
            if let Some((from, text)) = sanitize_incoming_watcher_chat(&chat.from, &chat.text) {
                effects.push(Effect::Events(Step::WatcherLine {
                    from: Some(from),
                    text: Some(text),
                }));
            }
        }
        "watch_kicked" => {
            #[derive(Deserialize)]
            struct WatchKicked {
                match_id: String,
                #[serde(default)]
                banned: bool,
                #[serde(default)]
                by: String,
            }
            let kicked: WatchKicked = decode(payload)?;
            let watched = service
                .watching()
                .map(|watching| watching.match_id.as_str())
                .or_else(|| service.spawned_watch());
            if watched != Some(kicked.match_id.as_str()) {
                return Ok(effects);
            }
            let key = if kicked.banned {
                "VERA:WatchBannedRefused"
            } else {
                "VERA:WatchKickedRefused"
            };
            let host = sanitize_watch_chat_text(&kicked.by, WATCH_CHAT_MAX_NAME_CHARS);
            let line = if host.is_empty() {
                tr(key)
            } else if kicked.banned {
                crate::i18n::tr_fill("VERA:WatchBannedNotice", &[("host", &host)])
            } else {
                crate::i18n::tr_fill("VERA:WatchKickedNotice", &[("host", &host)])
            };
            service.clear_watching();
            if lobby::awaits_watch(frontend.wol.as_ref(), &kicked.match_id) {
                crate::app::shell_wol::hold_problem_line(frontend.wol.as_mut(), line);
                effects.push(Effect::FailWatch(key));
            } else {
                service.set_watch_kicked_notice(key, line);
            }
        }
        // The public lobby this player visits from a game room, whose state
        // stays as it is (docs/en/lobby-protocol.md "Visiting the lobby").
        "joined" if payload["visit"].as_bool() == Some(true) => {
            let joined: wire::Joined = decode(payload)?;
            let members = joined
                .members
                .into_iter()
                .map(|member| member.into_member(&local))
                .collect();
            effects.push(Effect::Wol(WolServiceEvent::VisitJoined(
                lobby::WolJoined {
                    channel: joined.channel.into(),
                    members,
                },
            )));
        }
        "joined" | "created" | "room_reopened" => {
            let joined: wire::Joined = decode(payload)?;
            if kind == "room_reopened" {
                service.room_came_back();
            }
            service.set_revision(0);
            service.reset_room();
            service.set_start_preparation(None);
            service.set_left_for_match(false);
            service.set_member_ids(
                joined
                    .members
                    .iter()
                    .map(|m| (m.name.to_ascii_lowercase(), m.player_id.clone()))
                    .collect(),
            );
            let members = joined
                .members
                .into_iter()
                .map(|member| member.into_member(&local))
                .collect();
            let joined = lobby::WolJoined {
                channel: joined.channel.into(),
                members,
            };
            let event = match kind {
                "created" => WolServiceEvent::Created(Ok(joined.members)),
                "room_reopened" => WolServiceEvent::RoomReopened(joined),
                _ => WolServiceEvent::Joined(Ok(joined)),
            };
            effects.push(Effect::Wol(event));
        }
        "channel_left" => {
            if service.room_closed() {
                effects.push(Effect::CancelLoading(tr(
                    "VERA:OnlineRoomClosedWhileLoading",
                )));
            }
            effects.push(Effect::Events(Step::ChannelLeft));
        }
        "member_joined" => {
            #[derive(Deserialize)]
            struct Payload {
                member: wire::Member,
                #[serde(default)]
                visit: bool,
            }
            let p: Payload = decode(payload)?;
            if p.visit {
                effects.push(Effect::Wol(WolServiceEvent::VisitUserJoined(
                    p.member.into_member(&local),
                )));
                return Ok(effects);
            }
            service.insert_member_id(
                p.member.name.to_ascii_lowercase(),
                p.member.player_id.clone(),
            );
            effects.push(Effect::Wol(WolServiceEvent::UserJoined(
                p.member.into_member(&local),
            )));
        }
        // The room's host left and the lobby made another player its host
        // (docs/en/lobby-protocol.md "Host handover"): what this game agreed
        // with the old host is gone, and the room opens again.
        "host_changed" => {
            #[derive(Deserialize)]
            struct Payload {
                member: wire::Member,
                channel: Option<wire::Channel>,
            }
            let p: Payload = decode(payload)?;
            service.reset_room();
            service.set_start_preparation(None);
            maps::cancel(frontend, window, &match_state.session, service);
            effects.push(Effect::Wol(WolServiceEvent::HostChanged {
                name: p.member.name,
                channel: p.channel.map(Into::into),
            }));
        }
        "member_left" => {
            let name = payload["name"]
                .as_str()
                .ok_or_else(|| anyhow!("missing member"))?
                .to_owned();
            if payload["visit"].as_bool() == Some(true) {
                effects.push(Effect::Wol(WolServiceEvent::VisitUserLeft(name)));
                return Ok(effects);
            }
            service.remove_member_id(&name.to_ascii_lowercase());
            let required = match_state.session.network_setup().is_some_and(|launch| {
                launch.humans.iter().enumerate().any(|(source, human)| {
                    human.name.eq_ignore_ascii_case(&name)
                        && match_state
                            .session
                            .network_connected_source_indices()
                            .contains(&source)
                })
            });
            if required {
                effects.push(Effect::CancelLoading(tr(
                    "VERA:OnlinePlayerLeftWhileLoading",
                )));
            }
            effects.push(Effect::Wol(WolServiceEvent::UserLeft(name)));
        }
        "options" => {
            let p: wire::OptionsEvent = decode(payload).inspect_err(|_| {
                log::warn!("Online host options could not be decoded");
            })?;
            if p.revision < service.revision() {
                return Ok(effects);
            }
            p.official_ruleset
                .validate(&p.options.launch.mode.override_file)?;
            let changed =
                p.revision != service.revision() || service.room().accepted_event.is_none();
            let canonical = canonical_options(&p.options)?;
            if let Some(start) = service.start_preparation_mut()
                && !start.accept_options(p.revision, &canonical)
                && start.revision.is_some()
            {
                service.set_start_preparation(None);
                effects.push(Effect::FailStart(tr("VERA:SettingsChangedWhileStarting")));
            }
            effects.push(Effect::Events(Step::Options(Box::new(OptionsUpdate {
                event: p,
                canonical,
                changed,
                local,
            }))));
        }
        "choices" => {
            #[derive(Deserialize)]
            struct Payload {
                from: String,
                slot: crate::skirmish_launch::SkirmishLocalSlot,
                observer: bool,
            }
            let p: Payload = decode(payload)?;
            effects.push(Effect::Wol(WolServiceEvent::PlayerChoices {
                from: p.from,
                slot: p.slot,
                observer: p.observer,
            }));
        }
        // The lobby's answer to the host's `/balance` (docs/en/lobby-protocol.md).
        "balance" => {
            #[derive(Deserialize)]
            struct Team {
                name: String,
                team: u8,
            }
            #[derive(Deserialize)]
            struct Payload {
                teams: Vec<Team>,
            }
            let p: Payload = decode(payload)?;
            let teams: Vec<_> = p
                .teams
                .into_iter()
                .map(|team| (team.name, team.team))
                .collect();
            effects.push(Effect::Events(Step::Balance(teams)));
        }
        "ready" => {
            if payload["revision"].as_u64() != Some(service.revision()) {
                return Ok(effects);
            }
            let name = payload["from"]
                .as_str()
                .ok_or_else(|| anyhow!("missing player"))?
                .to_owned();
            let ready = payload["ready"]
                .as_bool()
                .ok_or_else(|| anyhow!("missing ready state"))?;
            effects.push(Effect::Wol(WolServiceEvent::PlayerReady {
                from: name,
                value: i32::from(ready),
            }));
        }
        "map_status" => {
            if payload["revision"].as_u64() != Some(service.revision()) {
                return Ok(effects);
            }
            let name = payload["from"]
                .as_str()
                .ok_or_else(|| anyhow!("missing player"))?
                .to_owned();
            let status = payload["status"]
                .as_u64()
                .filter(|value| *value <= 2)
                .ok_or_else(|| anyhow!("invalid map status"))? as u8;
            effects.push(Effect::Wol(WolServiceEvent::MapStatus {
                from: name,
                status,
            }));
        }
        "map_available" => {
            let digest = payload["digest"]
                .as_str()
                .ok_or_else(|| anyhow!("missing map digest"))?;
            let total = payload["byte_length"]
                .as_u64()
                .ok_or_else(|| anyhow!("missing map length"))?;
            effects.push(Effect::Events(Step::MapAvailable {
                digest: digest.to_owned(),
                total: usize::try_from(total)?,
            }));
        }
        "chat" => {
            let p: Chat = decode(payload)?;
            let (text, localized) = p.shown_text();
            if p.visit {
                effects.push(Effect::Wol(WolServiceEvent::VisitMessage {
                    text,
                    localized,
                    from: p.from.into_member(&local),
                    private: p.private,
                    action: p.action,
                    sent_at: p.sent_at,
                }));
                return Ok(effects);
            }
            effects.push(Effect::Events(Step::Chat {
                chat: Box::new(p),
                local,
                text,
                localized,
            }));
        }
        "locales" => {
            #[derive(Deserialize)]
            struct Locale {
                name: String,
                locale: i32,
            }
            #[derive(Deserialize)]
            struct Payload {
                locales: Vec<Locale>,
            }
            let p: Payload = decode(payload)?;
            effects.push(Effect::Wol(WolServiceEvent::UserLocales(Ok(p
                .locales
                .into_iter()
                .map(|entry| (entry.name, entry.locale))
                .collect()))));
        }
        "buddies" => {
            #[derive(Deserialize)]
            struct Payload {
                names: Vec<String>,
            }
            let p: Payload = decode(payload)?;
            effects.push(Effect::Wol(WolServiceEvent::Buddies(Ok(p.names))));
        }
        "located" => {
            #[derive(Deserialize)]
            struct Payload {
                channel: Option<wire::Channel>,
            }
            let p: Payload = decode(payload)?;
            effects.push(Effect::Wol(WolServiceEvent::Located(
                p.channel.map(Into::into).ok_or(0x8000_4005),
            )));
        }
        "ladder" => {
            let ladder = decode::<wire::Ladder>(payload)?;
            let (records, high_scores) = ladder.tables();
            effects.push(Effect::Wol(WolServiceEvent::LadderSeason(ladder.season)));
            effects.push(Effect::Wol(WolServiceEvent::Ladder(records)));
            effects.push(Effect::Wol(WolServiceEvent::HighScores(Ok(high_scores))));
        }
        "kicked" => {
            #[derive(Deserialize)]
            struct Payload {
                channel: wire::Channel,
                user: wire::Member,
                by: wire::Member,
            }
            let p: Payload = decode(payload)?;
            effects.push(Effect::Wol(WolServiceEvent::Kicked {
                channel: p.channel.into(),
                user: p.user.into_member(&local),
                by: p.by.into_member(&local),
            }));
        }
        "game_started" => effects.push(Effect::Events(Step::GameStarted(payload))),
        "start_confirmed" => {
            let id = payload["match_id"]
                .as_str()
                .ok_or_else(|| anyhow!("missing match"))?;
            if start_needs_probes(service, id)? {
                crate::app::lan_service::begin_online_latency_probe(
                    match_state.lan_service.as_mut(),
                    &match_state.session,
                )?;
                service.mark_pending_probes_started(Instant::now());
            }
        }
        "timing_confirmed" => {
            let timing: TimingConfirmed = decode(payload)?;
            if service.given_up_start() == Some(timing.match_id.as_str()) {
                let protocol = frontend.network_setup_protocol.as_ref();
                effects.extend(began_after_giving_up(protocol, service));
                return Ok(effects);
            }
            service.validate_timing_confirmed(&timing.match_id)?;
            let grant = decode_relay_grant(&timing.relay, &timing.match_id, service.player_id())?;
            crate::app::lan_service::renew_online_relay(
                match_state.lan_service.as_mut(),
                match_state.live_network.as_mut(),
                timing.relay.address,
                &grant.ticket,
                grant.key,
                grant.payload_key,
            )?;
            if timing.ranked {
                log::info!("Online match {} is ranked", timing.match_id);
            }
            if timing.replay {
                service.want_replay(&timing.match_id);
            }
            effects.push(Effect::Start(match_start::Step::Timed {
                match_id: timing.match_id,
                pings: timing.pings,
            }));
        }
        // VERA: the host's Start while this player has not accepted
        // (docs/en/lobby-protocol.md "Start prompt"), as gamemd's LAN start
        // prompt: a line asks for Accept and a player in another window is
        // called. Only a room's setup can hear it.
        "start_prompt" => {
            if frontend.network_setup_protocol.is_some() {
                effects.push(Effect::Setup(
                    crate::app::shell_network_setup::NetworkSetupEvent::StartPrompt,
                ));
            }
        }
        "start_rejected" => {
            let ended = start_rejected(
                &mut frontend.wol,
                frontend.network_setup_protocol.as_ref(),
                service,
                &payload,
            );
            if matches!(ended, Some(Effect::FailStart(_))) {
                cancel_pending(frontend, match_state, service);
            }
            effects.extend(ended);
        }
        "error" => effects.push(Effect::Notice(tr("VERA:OnlineServiceRefused"))),
        _ => {}
    }
    Ok(effects)
}

/// `timing_confirmed`: every player reached the relay, and the match begins.
#[derive(Deserialize)]
struct TimingConfirmed {
    match_id: String,
    pings: Vec<i32>,
    relay: wire::RelayGrant,
    #[serde(default)]
    ranked: bool,
    /// The lobby takes this match's replay.
    #[serde(default)]
    replay: bool,
}

/// Every player reached the relay: whether this game has yet to check its
/// connections to them. Not for a start it gave up, whose `finish` is on its
/// way.
fn start_needs_probes(service: &LiveService, id: &str) -> Result<bool> {
    if service.given_up_start() == Some(id) {
        return Ok(false);
    }
    service.start_confirmed_needs_probes(id)
}

/// The match of a start this game gave up began before its `finish` arrived.
/// The room is closed until that match ends, so this game leaves it, unless
/// its player already has.
fn began_after_giving_up(
    protocol: Option<&NetworkSetupProtocol>,
    service: &LiveService,
) -> Option<Effect> {
    let in_room = start_keeps_room(protocol) && !service.leaving();
    in_room.then(|| Effect::LeaveStart(tr("VERA:StartLatencyCheckFailed")))
}

/// The lobby ended a start, which fails here with its reason and the names of
/// the players it waited on. A start this game failed first has its reason
/// shown already, and only those names are new: they go to the room's chat, or
/// join the line that waits for the next chat once the room was left.
fn start_rejected(
    wol: &mut Option<WolVisit>,
    protocol: Option<&NetworkSetupProtocol>,
    service: &mut LiveService,
    payload: &Value,
) -> Option<Effect> {
    let reason = payload["message"].as_str().unwrap_or_default();
    let names = lobby_names(payload);
    log::warn!(
        "The lobby refused the online start: {reason} {}",
        names.as_deref().unwrap_or_default()
    );
    let room_open = protocol.is_some();
    if service.given_up_start_ended() || !room_open && service.pending().is_none() {
        let names = names?;
        if room_open {
            return Some(Effect::Notice(names));
        }
        crate::app::shell_wol::add_problem_line(wol.as_mut(), names);
        return None;
    }
    let line = tr(service.start_rejected_line(reason));
    let text = names.map_or_else(|| line.clone(), |names| format!("{line} {names}"));
    Some(Effect::FailStart(text))
}

/// The room this game was in is gone: its map transfer and any start stop,
/// and a room kept through the match has nothing to return to.
fn channel_left(
    frontend: &mut FrontendState,
    window: &PlatformWindow,
    match_state: &mut MatchState,
    service: &mut LiveService,
) -> Vec<Effect> {
    end_room(frontend, window, match_state, service);
    service.reset_room();
    if crate::app::shell_wol::in_match(frontend.wol.as_ref()) {
        // The kept room closed during the match: nothing to return to.
        match_state.session.take_network_room_return();
    }
    vec![Effect::Wol(WolServiceEvent::ChannelLeft)]
}

/// The host's options become the room's accepted ones; a guest sets them up.
fn update_options(
    frontend: &mut FrontendState,
    session: &mut MatchSession,
    service: &mut LiveService,
    update: OptionsUpdate,
) -> Result<Vec<Effect>> {
    let OptionsUpdate {
        event: mut p,
        canonical,
        changed,
        local,
    } = update;
    service.set_revision(p.revision);
    if service
        .room()
        .pending_choices
        .as_ref()
        .is_some_and(|choices| choices.answered_by(&canonical))
    {
        service.room_mut().pending_choices = None;
    }
    service.room_mut().accepted_event = Some(serde_json::json!({
        "options": canonical,
        "revision": p.revision,
        "official_ruleset": p.official_ruleset,
    }));
    if changed {
        service.room_mut().last_ready_request = None;
        crate::app::shell_network_setup::invalidate_network_agreement(
            &mut frontend.network_setup_protocol,
            session,
        )?;
    }
    let generated = p.options.random_map.clone();
    let official = p.official_ruleset;
    let mut effects = Vec::new();
    if session.host() {
        if !p.options.matches_host_selection(session) {
            // A previous mode's acknowledgement arrived while the host is changing modes.
            return Ok(effects);
        }
        session.apply_published_mode(&p.options.launch.mode)?;
    } else {
        // VERA: Quick Match plays the original game, whatever rules
        // its host sends.
        if lobby::quick_match_runner(frontend.wol.as_ref()) {
            p.options.launch.options.host_rules = Default::default();
        }
        let names = p
            .options
            .launch
            .humans
            .iter()
            .map(|human| human.name.clone())
            .collect::<Vec<_>>();
        session
            .canonicalize_online_roster(&names)
            .inspect_err(|_| {
                log::warn!("Online host options roster was not admitted");
            })?;
        // The host's Auto-ready first, so these options' own Accept
        // follows it (missing is on).
        if let Some(protocol) = frontend.network_setup_protocol.as_mut() {
            protocol.set_auto_ready(p.options.auto_ready.unwrap_or(true));
        }
        let events = p.options.into_setup_events(&local).inspect_err(|_| {
            log::warn!("Online host options had no admitted local player");
        })?;
        effects.extend(
            events
                .into_iter()
                .map(|event| Effect::SetupWarned(event, "Online host setup was not admitted")),
        );
    }
    effects.push(Effect::Events(Step::OptionsAgreed {
        generated,
        official,
    }));
    Ok(effects)
}

/// The host's options are set up: the official rules and generated map they
/// name, and a guest's check of the map before it reports on it.
fn options_agreed(
    frontend: &mut FrontendState,
    session: &mut MatchSession,
    service: &mut LiveService,
    generated: Option<GeneratedMapManifest>,
    official: OfficialRuleset,
) -> Result<Vec<Effect>> {
    service
        .maps_mut()
        .select_official_ruleset(session, official)?;
    crate::app::shell_wol::live_service::maps::received_options(
        &mut frontend.multiplayer_shell_runtime,
        session,
        service,
        generated,
    )?;
    // VERA: a guest checks the map these options name before
    // reporting on it, or one that has it reports 0 first and the
    // host's room says it lacks the map. The host's own upload
    // still waits for the poll, after the lobby's `map_available`.
    let mut effects = Vec::new();
    if !session.host() {
        effects.push(Effect::PollMaps);
    }
    effects.push(Effect::Events(Step::PublishAgreement));
    Ok(effects)
}

/// The owner is ready without a guest Accept button, but still proves its
/// own local map and rules to the same server admission gate.
fn publish_agreement(
    frontend: &FrontendState,
    game_config: Option<&GameConfig>,
    session: &MatchSession,
    process_assets: &mut ProcessAssets,
    service: &mut LiveService,
) -> Result<()> {
    let agreement = local_agreement(
        &frontend.multiplayer_shell_runtime,
        game_config,
        session,
        process_assets,
        service.build_version(),
        service.revision(),
    )?;
    let current_room = lobby::current_channel(frontend.wol.as_ref()).map(|channel| channel.name);
    let status = local_map_status(session, current_room.as_deref(), service);
    service.publish_options_agreement(agreement, status, session.host());
    Ok(())
}

/// A lobby start this game refused for itself (the service has already
/// finished it for everyone): the start fails, or a setup left meanwhile
/// hears why. Any other refusal is the event's own error.
fn refused_start(
    frontend: &FrontendState,
    service: &LiveService,
    error: anyhow::Error,
) -> Result<Vec<Effect>> {
    if service.given_up_start().is_none() {
        return Err(error);
    }
    log::warn!("Online match start refused locally: {error:#}");
    let line = if error.is::<StartDataMismatch>() {
        "VERA:MatchStartMismatch"
    } else if error.is::<std::io::Error>() {
        "VERA:RelayConnectionFailed"
    } else {
        "VERA:StartRefusedSetup"
    };
    Ok(vec![if frontend.network_setup_protocol.is_some() {
        Effect::FailStart(tr(line))
    } else {
        // A delayed callback after leaving its setup may finish
        // only its match. Never leave the player's current room.
        Effect::Notice(tr(line))
    }])
}

/// A room or lobby chat line for the WOL pages, with the Quick Match start
/// options a matchbot's `Start` carries for this game.
fn chat_message(
    p: Chat,
    local: &str,
    text: Vec<u16>,
    localized: bool,
    options: Option<Box<crate::app::shell_network_setup::HostOptions>>,
) -> WolServiceEvent {
    let warning = p.warns_of_other_game();
    WolServiceEvent::Message {
        from: p.from.into_member(local),
        text,
        localized,
        warning,
        private: p.private,
        action: p.action,
        ansi: p.ansi,
        options,
        sent_at: p.sent_at,
    }
}

fn sanitize_incoming_watcher_chat(from: &str, text: &str) -> Option<(String, String)> {
    let from = sanitize_watch_chat_text(from, WATCH_CHAT_MAX_NAME_CHARS);
    let text = sanitize_watch_chat_text(text, WATCH_CHAT_MAX_CHARS);
    (!from.is_empty() && !text.is_empty()).then_some((from, text))
}

fn post_watcher_line_to_ctx(
    ctx: &mut crate::app::input::messages::MessageCtx<'_>,
    sounds: &mut crate::app::ui_sound::UiSounds,
    from: Option<&str>,
    text: &str,
) {
    if let Some(sender) = from {
        if ctx.messages.chat().watchers_muted() {
            return;
        }
        let rgb = crate::app::input::messages::observer_chat_rgb(ctx.rules);
        crate::app::input::messages::post_chat_line(ctx, sounds, sender, text, rgb);
    } else {
        crate::app::input::messages::post_relay_notice(ctx, sounds, text);
    }
}

fn post_in_game_watcher_message(
    platform: &crate::app::PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    diag: &crate::app::diagnostics::state::DiagnosticsState,
    frontend: &crate::app::frontend::state::FrontendState,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &crate::app::process_assets::ProcessAssets,
    audio: &mut crate::app::audio_runtime::AppAudioRuntime,
    settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    from: Option<&str>,
    text: &str,
) {
    if *frontend.chrome.screen() != crate::ui::game_screen::GameScreen::InGame {
        return;
    }
    let rules_source = crate::app::shell_rules::RulesSource::of(
        frontend.chrome.shell_route(),
        frontend.chrome.screen(),
    );
    let mut sounds = crate::app::ui_sound::UiSounds::default();
    {
        let mut ctx = match_state.message_ctx(
            platform,
            renderer,
            diag,
            frontend,
            rules_source,
            shell_rules,
            settings,
        );
        post_watcher_line_to_ctx(&mut ctx, &mut sounds, from, text);
    }
    crate::app::ui_sound::play_ui_sounds(
        crate::app::shell_rules::active_rules(
            rules_source,
            shell_rules,
            match_state.sim_runtime.rules(),
        ),
        process_assets.audio_catalog(),
        &mut audio.sfx_player,
        sounds,
    );
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::super::{abandon_admission, failed_start, setup_requests};
    use super::*;
    use crate::app::match_runtime::session::{NetworkReturnContext, SessionMode};
    use crate::app::shell_network_setup::{
        NetworkSetupEvent, NetworkSetupRequest, StartPhase, start_phase, verify,
    };
    use crate::app::shell_wol::live_service::match_start::bind_relay_roster;
    use crate::app::shell_wol::live_service::{RELAY_TIMEOUT, http};
    use crate::net::reliable::{LanConnections, RetryTiming};
    use crate::net::udp::{LanUdpTransport, UdpBindConfig};
    use serde_json::json;
    use std::net::{Ipv4Addr, SocketAddrV4};
    use std::sync::mpsc::Receiver;

    const MATCH: &str = "11111111-1111-1111-1111-111111111111";
    const NEXT: &str = "22222222-2222-2222-2222-222222222222";

    /// A hosted room right after its `game_started`: its guests' Random
    /// colours are drawn, its players' connections are being checked, and this
    /// game waits for the relay.
    struct Starting {
        protocol: Option<NetworkSetupProtocol>,
        session: MatchSession,
        service: LiveService,
        requests: Receiver<http::Request>,
        since: Instant,
    }

    impl Starting {
        fn new(quick_match: bool) -> Self {
            let names = ["Host", "Alex", "Sam"].map(str::to_owned).to_vec();
            let mut launch = crate::skirmish_launch::battle_session("WIDE.MAP", &[]);
            let player = launch.local_player().clone();
            launch.humans = (0..)
                .zip(&names)
                .map(|(row, name)| {
                    let mut human = player.clone();
                    human.name = name.clone();
                    human.raw_slot_index = Some(row);
                    human.slot.color_random = row != 0;
                    human
                })
                .collect();
            let mut session = MatchSession::default();
            session.enter_network(NetworkReturnContext::Wol);
            session
                .accept_network_setup(launch, true, Some(7), true)
                .unwrap();
            let picked = session.network_setup().unwrap().clone();
            let mut drawn = picked.clone();
            for (color, human) in (0..).zip(&mut drawn.humans) {
                human.slot.color_index = color;
                human.slot.color_random = false;
            }
            session.accept_network_assignments(drawn).unwrap();
            session.keep_start_draw(picked);
            bind_relay_roster(&mut session, &names, 9).unwrap();

            let local = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0).into();
            let transport = LanUdpTransport::bind(
                UdpBindConfig {
                    primary: local,
                    alternate: local,
                },
                LanConnections::new(Default::default(), RetryTiming::LAN_GUEST_COMPLETED_GLOBAL),
            )
            .unwrap();
            let (mut service, requests, _output) = LiveService::test_detached();
            let since = Instant::now();
            service.begin_pending_start(MATCH.into(), "Host".into(), transport, None, since);
            Self {
                protocol: Some(NetworkSetupProtocol::verifying_for_test(quick_match, names)),
                session,
                service,
                requests,
                since,
            }
        }

        /// The relay answered every game: they check their connections.
        fn connect(&mut self) {
            self.service.acknowledge_pending_relay();
            self.service.mark_pending_probes_started(self.since);
        }

        /// This game's own deadline for the start passes, as `poll` handles it.
        fn time_out(&mut self) -> Vec<Effect> {
            let now = self.since + self.service.relay_timeout().max(RELAY_TIMEOUT);
            let line = self.service.expired_admission(now).expect("timed out");
            let ended = abandon_admission(self.protocol.as_ref(), &mut self.service, line, now);
            self.end(Some(ended))
        }

        /// The lobby's `start_rejected`, as [`decide`] handles it.
        fn reject(&mut self, payload: Value) -> Vec<Effect> {
            let protocol = self.protocol.as_ref();
            let ended = start_rejected(&mut None, protocol, &mut self.service, &payload);
            self.end(ended)
        }

        fn end(&mut self, ended: Option<Effect>) -> Vec<Effect> {
            match ended {
                Some(Effect::FailStart(text)) => {
                    self.service.take_pending();
                    failed_start(&mut None, &mut self.protocol, &mut self.session, text)
                }
                ended => ended.into_iter().collect(),
            }
        }

        /// What this room's setup sends the lobby at the next poll.
        fn setup_requests(&mut self) -> Vec<NetworkSetupRequest> {
            setup_requests(self.protocol.as_mut(), SessionMode::Wol, &self.service)
        }

        /// The `finish` this game sent for the start, which ends it for all.
        fn finish_sent(&self) -> bool {
            self.requests.try_iter().any(|request| {
                matches!(request, http::Request::Command { operation: "finish", payload, .. }
                    if payload == json!({"match_id": MATCH}))
            })
        }

        /// The room takes input again with its guests' colours back on Random,
        /// which it hears once, and its next start gets under way.
        fn assert_starts_again(&mut self, names: &[&str]) {
            let protocol = self.protocol.as_ref();
            assert!(protocol.is_some_and(NetworkSetupProtocol::editable));
            assert_eq!(start_phase(protocol), StartPhase::Idle);
            assert!(verify(protocol).is_none());
            let launch = self.session.network_setup().unwrap();
            let random = launch.humans.iter().map(|human| human.slot.color_random);
            assert!(random.eq((0..names.len()).map(|row| row != 0)));
            let requests = self.setup_requests();
            assert_eq!(requests, [NetworkSetupRequest::PublishOptions]);
            assert!(self.setup_requests().is_empty());

            // The next start is taken up, here to refuse its empty terms.
            let start = json!({"match_id": NEXT});
            let admitted = self.service.receive_lobby_start(start, |_, _| Ok(()));
            assert!(admitted.is_err());
            assert_eq!(self.service.given_up_start(), Some(NEXT));
            let names: Vec<_> = names.iter().map(|name| (*name).to_owned()).collect();
            bind_relay_roster(&mut self.session, &names, 10).unwrap();
        }
    }

    fn says(effects: &[Effect], line: &str) -> bool {
        matches!(effects, [Effect::Notice(text)] if text == line)
    }

    fn relay_rejection() -> Value {
        json!({
            "message": "A player could not connect to the gameplay relay.",
            "phrases": [{"key": "StartNotConnected",
                "values": {"names": {"and": ["Alex", "Sam"]}, "count": 2}}],
        })
    }

    const NOT_CONNECTED: &str =
        "Alex and Sam did not connect to the game server in time, so the game did not start.";

    /// A start that times out here, on the relay or on the connection check,
    /// used to leave the room and sign the player out.
    #[test]
    fn a_start_that_times_out_ends_in_its_room_for_everyone() {
        for (connected, line) in [
            (false, "VERA:StartRelayNotReached"),
            (true, "VERA:StartLatencyCheckFailed"),
        ] {
            let mut room = Starting::new(false);
            if connected {
                room.connect();
            }
            assert!(says(&room.time_out(), &tr(line)), "{line}");
            assert!(room.finish_sent(), "{line}");
            // The lobby takes nothing for the room until it has ended the
            // start. Its echo adds only whom it waited on, and settles that
            // `finish` before its reply.
            assert!(room.setup_requests().is_empty(), "{line}");
            assert!(room.service.admission_blocked());
            assert!(says(&room.reject(relay_rejection()), NOT_CONNECTED));
            assert!(!room.service.admission_blocked());
            assert_eq!(room.service.match_id(), None);
            room.assert_starts_again(&["Host", "Alex", "Sam"]);
        }
    }

    #[test]
    fn a_start_the_lobby_refuses_says_why_once_in_its_room() {
        let mut room = Starting::new(false);
        let line = format!("{} {NOT_CONNECTED}", tr("VERA:StartRelayNotReached"));
        assert!(says(&room.reject(relay_rejection()), &line));
        assert!(!room.finish_sent(), "the lobby has ended this start");
        room.assert_starts_again(&["Host", "Alex", "Sam"]);

        // Another game's refusal names nobody.
        let mut room = Starting::new(false);
        let cancelled = room.reject(json!({"message": "A player cancelled the game start."}));
        assert!(says(&cancelled, &tr("VERA:StartPlayerCancelled")));
        room.assert_starts_again(&["Host", "Alex", "Sam"]);
    }

    /// The players after the one who left move up a place in the next start,
    /// and with it to another relay address.
    #[test]
    fn a_player_leaving_a_start_keeps_the_others_in_their_room() {
        let mut room = Starting::new(false);
        room.connect();
        let left = json!({"message": "A player left before the game started."});
        assert!(says(&room.reject(left), &tr("VERA:StartPlayerLeft")));
        room.session.remove_network_participant(1).unwrap();
        room.assert_starts_again(&["Host", "Sam"]);
    }

    /// With Auto-ready off, the start's final settings had every guest's game
    /// accept by itself. The one publication after it covers that too.
    #[test]
    fn a_failed_start_has_the_guests_accept_by_hand_again() {
        let mut room = Starting::new(false);
        room.protocol.as_mut().unwrap().start_sent_as_auto_ready();
        room.reject(relay_rejection());
        room.assert_starts_again(&["Host", "Alex", "Sam"]);
        assert!(!room.protocol.as_mut().unwrap().take_ready_reask());
    }

    /// The lobby can go on with a start this game has given up before the
    /// `finish` for it arrives. A room still open is then left, and a player
    /// who has left it already stays where they are.
    #[test]
    fn late_events_of_a_given_up_start_leave_only_a_room_still_open() {
        let mut room = Starting::new(false);
        room.time_out();
        assert!(!start_needs_probes(&room.service, MATCH).unwrap());
        assert!(start_needs_probes(&room.service, NEXT).is_err());

        let began = |room: &Starting| began_after_giving_up(room.protocol.as_ref(), &room.service);
        assert!(matches!(began(&room), Some(Effect::LeaveStart(text))
            if text == tr("VERA:StartLatencyCheckFailed")));
        room.service.leave_room(room.since);
        assert!(began(&room).is_none());
        room.service.clear_cleanup();
        room.protocol = None;
        assert!(began(&room).is_none());
    }

    #[test]
    fn a_quick_match_still_leaves_a_failed_start() {
        for rejected in [false, true] {
            let mut pairing = Starting::new(true);
            let effects = if rejected {
                pairing.reject(relay_rejection())
            } else {
                pairing.time_out()
            };
            assert!(matches!(
                effects[..],
                [Effect::SetupIgnored(NetworkSetupEvent::Negotiated {
                    result: 1
                })]
            ));
            assert!(!pairing.finish_sent());
            assert!(pairing.setup_requests().is_empty());
        }
    }

    /// A match whose replay the lobby takes says so. A lobby without replays
    /// says nothing of it.
    #[test]
    fn timing_says_whether_the_lobby_takes_the_replay() {
        let mut payload = json!({"match_id": MATCH, "pings": [0, 40], "relay": {
            "address": "127.0.0.1:5000", "ticket": "t", "packet_key": "k", "payload_key": "p",
            "source_index": 0, "ordering_certificate": "c"}});
        let takes = |payload: &serde_json::Value| {
            let timing: TimingConfirmed = decode(payload.clone()).unwrap();
            timing.replay
        };
        assert!(!takes(&payload));
        payload["replay"] = json!(true);
        assert!(takes(&payload));
    }

    /// A match that began without this game cannot be taken back, and its room
    /// stays closed until it ends. This game is out of both, so it can sign
    /// out and the others get their room back.
    #[test]
    fn a_match_that_began_without_this_game_is_left() {
        let mut room = Starting::new(false);
        room.connect();
        room.service.mark_pending_latencies_reported();
        room.service.validate_timing_confirmed(MATCH).unwrap();
        let effects = room.time_out();
        assert!(matches!(effects.as_slice(), [Effect::LeaveStart(text)]
            if *text == tr("VERA:StartLatencyCheckFailed")));
        assert!(room.finish_sent());
    }

    #[test]
    fn incoming_watcher_chat_sanitizes_control_bidi_and_caps_fields() {
        let (from, text) = sanitize_incoming_watcher_chat(
            " \u{202E}Spec\x07Name_12345678901234567890 ",
            "hello\r\n\u{202E}world\u{2066}!\x00",
        )
        .expect("non-empty sanitized watcher chat");
        assert_eq!(from, "SpecName_123456789012345");
        assert_eq!(from.len(), WATCH_CHAT_MAX_NAME_CHARS);
        assert_eq!(text, "helloworld!");

        let long_text = "z".repeat(WATCH_CHAT_MAX_CHARS + 40);
        let (_, capped) = sanitize_incoming_watcher_chat("Watcher", &long_text).unwrap();
        assert_eq!(capped.len(), WATCH_CHAT_MAX_CHARS);

        // Empty sender or empty body after sanitization is dropped cleanly.
        assert_eq!(sanitize_incoming_watcher_chat("\u{202E}\x07 ", "hi"), None);
        assert_eq!(
            sanitize_incoming_watcher_chat("Watcher", "\x00\n\u{200F} "),
            None
        );
    }

    #[test]
    fn watcher_message_mute_blocks_watcher_chat_but_allows_system_notices() {
        let glyphs: Vec<(u16, u32)> = (0x20u16..=0x7Eu16).map(|cp| (cp, 5)).collect();
        let font = crate::render::bit_font::tests::make_test_font(&glyphs, 5);
        let sim_runtime = crate::app::match_runtime::sim_host::SimHost::without_drivers_for_test();
        let rules = crate::rules::ruleset::RuleSet::from_ini(
            &crate::rules::ini_parser::IniFile::from_str("[AudioVisual]\nMessageDelay=1\n"),
        )
        .unwrap();
        let house_colors = crate::map::houses::HouseColorMap::default();
        let mut messages = crate::app::input::messages::MatchMessagesState::default();
        let mut ctx = crate::app::input::messages::MessageCtx {
            messages: &mut messages,
            bit_font: &font,
            sim_runtime: &sim_runtime,
            rules: Some(&rules),
            house_colors: &house_colors,
            now_ms: 0,
            replay_playback: false,
            lane: crate::app::presentation::sidebar_surface::MessageLaneView {
                x: 0,
                y: 0,
                width: 800,
                typing: false,
            },
            detailed_eva_text: false,
            campaign_faction_colors: false,
        };
        ctx.sync_view();

        // Unmuted: watcher chat posts line and plays sound.
        let mut sounds = crate::app::ui_sound::UiSounds::default();
        post_watcher_line_to_ctx(&mut ctx, &mut sounds, Some("Spec"), "hello");
        assert_eq!(ctx.messages.messages().len(), 1);
        assert!(ctx.messages.messages()[0].text.contains("Spec"));
        assert!(ctx.messages.messages()[0].text.contains("hello"));
        assert!(!sounds.as_slice().is_empty());

        // Muted: watcher chat (`from: Some`) is suppressed with no sound.
        ctx.messages.chat_mut().set_watchers_muted(true);
        let mut muted_sounds = crate::app::ui_sound::UiSounds::default();
        post_watcher_line_to_ctx(&mut ctx, &mut muted_sounds, Some("Spec"), "muted line");
        assert_eq!(ctx.messages.messages().len(), 1);
        assert!(muted_sounds.as_slice().is_empty());

        // Muted: system notices (`from: None`) still display normally.
        let mut notice_sounds = crate::app::ui_sound::UiSounds::default();
        post_watcher_line_to_ctx(&mut ctx, &mut notice_sounds, None, "Please wait.");
        assert_eq!(ctx.messages.messages().len(), 2);
        assert_eq!(ctx.messages.messages()[1].text, "Please wait.");
    }
}
