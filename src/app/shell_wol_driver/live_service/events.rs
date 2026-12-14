//! Lobby events (`apply_event`): what each pushed event does to the visit,
//! the room and the match session (`Layer::Entry`).

use super::match_start::{begin_start, enter_timed_start, fail_watch, prepare_watch};
use super::responses::Chat;
use super::{cancel_pending, end_room, fail_start, lobby_says_outdated, maps, notice, poll_maps};
use crate::app::AppState;
use crate::app::shell_wol::live_service::match_start::StartDataMismatch;
use crate::app::shell_wol::live_service::requests::{
    canonical_options, local_agreement, local_map_status,
};
use crate::app::shell_wol::live_service::responses::{
    decode, decode_relay_grant, decode_watch_grant, relay_uuid,
};
use crate::app::shell_wol::live_service::{LiveService, lobby_names, wire};
use crate::app::online_driver::wol::service_event;
use crate::app::shell_wol::{WolServiceEvent, lobby, quick_match};
use crate::i18n::tr;
use crate::util::time::Instant;
use anyhow::{Context, Result, anyhow};
use serde::Deserialize;
use serde_json::Value;

pub(super) fn apply_event(
    state: &mut AppState,
    service: &mut LiveService,
    kind: &str,
    payload: Value,
) -> Result<()> {
    // A launcher's watcher hears only its renewals, host removals, and live spectator chat (docs/en/spawn.md "Watching").
    if service.spawned_watch().is_some()
        && !matches!(kind, "watch_renewed" | "watch_kicked" | "watcher_chat")
    {
        return Ok(());
    }
    let local = state.frontend.wol_account.nickname().to_owned();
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
                return Ok(());
            }
            let grant =
                decode_relay_grant(&renewed.relay, &renewed.match_id, service.player_id())?;
            crate::app::lan_service::renew_online_relay(
                state.match_state.lan_service.as_mut(),
                state.match_state.live_network.as_mut(),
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
            let awaited = lobby::awaits_watch(state.frontend.wol.as_ref(), &id);
            if let Err(error) = service.receive_watch_start(&id, awaited, || {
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
            }) {
                log::warn!("Could not watch the match: {error:#}");
                fail_watch(
                    &mut state.shell_art,
                    &mut state.frontend,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &state.maps,
                    &state.platform.window,
                    &mut state.match_state,
                    &state.strings,
                    service,
                    "VERA:WatchCouldNotStart",
                );
            }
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
                return Ok(());
            }
            let grant = decode_watch_grant(&renewed.relay, &renewed.match_id)?;
            crate::app::lan_service::renew_online_relay(
                state.match_state.lan_service.as_mut(),
                state.match_state.live_network.as_mut(),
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
                return Ok(());
            }
            let now_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
            state
                .match_state
                .match_presentation
                .sidebar_mut()
                .watcher_offer_mut()
                .on_watcher_joined(&joined.match_id, joined.name.clone(), now_ms);
            let text = crate::i18n::tr_fill("VERA:WatcherJoinedLine", &[("name", &joined.name)]);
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
                None,
                &text,
            );
            state.platform.window.request_redraw();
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
                return Ok(());
            }
            state
                .match_state
                .match_presentation
                .sidebar_mut()
                .watcher_offer_mut()
                .on_watcher_left(&left.match_id, &left.name);
            if !left.kicked {
                let text = crate::i18n::tr_fill("VERA:WatcherLeftLine", &[("name", &left.name)]);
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
                    None,
                    &text,
                );
            }
            state.platform.window.request_redraw();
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
                .or_else(|| service.watching().map(|watching| watching.match_id.as_str()))
                .or_else(|| service.spawned_watch());
            if active_match != Some(chat.match_id.as_str()) {
                return Ok(());
            }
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
                Some(&chat.from),
                &chat.text,
            );
            state.platform.window.request_redraw();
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
                return Ok(());
            }
            let key = if kicked.banned {
                "VERA:WatchBannedRefused"
            } else {
                "VERA:WatchKickedRefused"
            };
            let line = if kicked.by.is_empty() {
                tr(key)
            } else if kicked.banned {
                crate::i18n::tr_fill("VERA:WatchBannedNotice", &[("host", &kicked.by)])
            } else {
                crate::i18n::tr_fill("VERA:WatchKickedNotice", &[("host", &kicked.by)])
            };
            service.clear_watching();
            if lobby::awaits_watch(state.frontend.wol.as_ref(), &kicked.match_id) {
                crate::app::shell_wol::hold_problem_line(state.frontend.wol.as_mut(), line);
                fail_watch(
                    &mut state.shell_art,
                    &mut state.frontend,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &state.maps,
                    &state.platform.window,
                    &mut state.match_state,
                    &state.strings,
                    service,
                    key,
                );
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
            service_event(
                state,
                WolServiceEvent::VisitJoined(lobby::WolJoined {
                    channel: joined.channel.into(),
                    members,
                }),
            );
        }
        "joined" | "created" | "room_reopened" => {
            let joined: wire::Joined = decode(payload)?;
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
            service_event(state, event);
        }
        "channel_left" => {
            if service.room_closed() {
                crate::app::loading::pump::cancel_network_loading(
                    state,
                    &tr("VERA:OnlineRoomClosedWhileLoading"),
                );
            }
            end_room(
                &mut state.frontend,
                &state.platform.window,
                &mut state.match_state,
                service,
            );
            service.reset_room();
            if crate::app::shell_wol::in_match(state.frontend.wol.as_ref()) {
                // The kept room closed during the match: nothing to return to.
                state.match_state.session.take_network_room_return();
            }
            service_event(state, WolServiceEvent::ChannelLeft);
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
                service_event(
                    state,
                    WolServiceEvent::VisitUserJoined(p.member.into_member(&local)),
                );
                return Ok(());
            }
            service.insert_member_id(p.member.name.to_ascii_lowercase(), p.member.player_id.clone());
            service_event(
                state,
                WolServiceEvent::UserJoined(p.member.into_member(&local)),
            );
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
            maps::cancel(
                &mut state.frontend,
                &state.platform.window,
                &state.match_state.session,
                service,
            );
            service_event(
                state,
                WolServiceEvent::HostChanged {
                    name: p.member.name,
                    channel: p.channel.map(Into::into),
                },
            );
        }
        "member_left" => {
            let name = payload["name"]
                .as_str()
                .ok_or_else(|| anyhow!("missing member"))?
                .to_owned();
            if payload["visit"].as_bool() == Some(true) {
                service_event(state, WolServiceEvent::VisitUserLeft(name));
                return Ok(());
            }
            service.remove_member_id(&name.to_ascii_lowercase());
            let required = state
                .match_state
                .session
                .network_setup()
                .is_some_and(|launch| {
                    launch.humans.iter().enumerate().any(|(source, human)| {
                        human.name.eq_ignore_ascii_case(&name)
                            && state
                                .match_state
                                .session
                                .network_connected_source_indices()
                                .contains(&source)
                    })
                });
            if required {
                crate::app::loading::pump::cancel_network_loading(
                    state,
                    &tr("VERA:OnlinePlayerLeftWhileLoading"),
                );
            }
            service_event(state, WolServiceEvent::UserLeft(name));
        }
        "options" => {
            let mut p: wire::OptionsEvent = decode(payload).inspect_err(|_| {
                log::warn!("Online host options could not be decoded");
            })?;
            if p.revision < service.revision() {
                return Ok(());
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
                fail_start(state, &tr("VERA:SettingsChangedWhileStarting"));
            }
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
                    &mut state.frontend.network_setup_protocol,
                    &mut state.match_state.session,
                )?;
            }
            let generated = p.options.random_map.clone();
            let official = p.official_ruleset;
            if state.match_state.session.host() {
                if !p.options.matches_host_selection(&state.match_state.session) {
                    // A previous mode's acknowledgement arrived while the host is changing modes.
                    return Ok(());
                }
                state
                    .match_state
                    .session
                    .apply_published_mode(&p.options.launch.mode)?;
            } else {
                // VERA: Quick Match plays the original game, whatever rules
                // its host sends.
                if lobby::quick_match_runner(state.frontend.wol.as_ref()) {
                    p.options.launch.options.host_rules = Default::default();
                }
                let names = p
                    .options
                    .launch
                    .humans
                    .iter()
                    .map(|human| human.name.clone())
                    .collect::<Vec<_>>();
                state
                    .match_state
                    .session
                    .canonicalize_online_roster(&names)
                    .inspect_err(|_| {
                        log::warn!("Online host options roster was not admitted");
                    })?;
                // The host's Auto-ready first, so these options' own Accept
                // follows it (missing is on).
                if let Some(protocol) = state.frontend.network_setup_protocol.as_mut() {
                    protocol.set_auto_ready(p.options.auto_ready.unwrap_or(true));
                }
                let events = p.options.into_setup_events(&local).inspect_err(|_| {
                    log::warn!("Online host options had no admitted local player");
                })?;
                for event in events {
                    crate::app::online_driver::setup::service_event(state, event).inspect_err(
                        |_| {
                            log::warn!("Online host setup was not admitted");
                        },
                    )?;
                }
            }
            service
                .maps_mut()
                .select_official_ruleset(&mut state.match_state.session, official)?;
            crate::app::shell_wol::live_service::maps::received_options(
                &mut state.frontend.multiplayer_shell_runtime,
                &mut state.match_state.session,
                service,
                generated,
            )?;
            // VERA: a guest checks the map these options name before
            // reporting on it, or one that has it reports 0 first and the
            // host's room says it lacks the map. The host's own upload
            // still waits for the poll, after the lobby's `map_available`.
            if !state.match_state.session.host() {
                poll_maps(
                    &mut state.frontend,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &state.maps,
                    &state.platform,
                    &state.config,
                    &mut state.match_state,
                    &mut state.process_assets,
                    &state.strings,
                    &state.renderer,
                    service,
                );
            }
            // The owner is ready without a guest Accept button, but still proves its
            // own local map and rules to the same server admission gate.
            let agreement = local_agreement(
                &state.frontend.multiplayer_shell_runtime,
                state.config.game_config(),
                &state.match_state.session,
                &mut state.process_assets,
                service.build_version(),
                service.revision(),
            )?;
            let current_room =
                lobby::current_channel(state.frontend.wol.as_ref()).map(|channel| channel.name);
            let status = local_map_status(
                &state.match_state.session,
                current_room.as_deref(),
                service,
            );
            service.publish_options_agreement(agreement, status, state.match_state.session.host());
        }
        "choices" => {
            #[derive(Deserialize)]
            struct Payload {
                from: String,
                slot: crate::skirmish_launch::SkirmishLocalSlot,
                observer: bool,
            }
            let p: Payload = decode(payload)?;
            service_event(
                state,
                WolServiceEvent::PlayerChoices {
                    from: p.from,
                    slot: p.slot,
                    observer: p.observer,
                },
            );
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
            let session_mode = state.match_state.session_mode();
            let route = state.frontend.chrome.shell_route();
            let rules = crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    route,
                    state.frontend.chrome.screen(),
                ),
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
        }
        "ready" => {
            if payload["revision"].as_u64() != Some(service.revision()) {
                return Ok(());
            }
            let name = payload["from"]
                .as_str()
                .ok_or_else(|| anyhow!("missing player"))?
                .to_owned();
            let ready = payload["ready"]
                .as_bool()
                .ok_or_else(|| anyhow!("missing ready state"))?;
            service_event(
                state,
                WolServiceEvent::PlayerReady {
                    from: name,
                    value: i32::from(ready),
                },
            );
        }
        "map_status" => {
            if payload["revision"].as_u64() != Some(service.revision()) {
                return Ok(());
            }
            let name = payload["from"]
                .as_str()
                .ok_or_else(|| anyhow!("missing player"))?
                .to_owned();
            let status = payload["status"]
                .as_u64()
                .filter(|value| *value <= 2)
                .ok_or_else(|| anyhow!("invalid map status"))? as u8;
            service_event(state, WolServiceEvent::MapStatus { from: name, status });
        }
        "map_available" => {
            let digest = payload["digest"]
                .as_str()
                .ok_or_else(|| anyhow!("missing map digest"))?;
            let total = payload["byte_length"]
                .as_u64()
                .ok_or_else(|| anyhow!("missing map length"))?;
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
                digest,
                usize::try_from(total)?,
            );
        }
        "chat" => {
            let p: Chat = decode(payload)?;
            let (text, localized) = p.shown_text();
            if p.visit {
                service_event(
                    state,
                    WolServiceEvent::VisitMessage {
                        text,
                        localized,
                        from: p.from.into_member(&local),
                        private: p.private,
                        action: p.action,
                        sent_at: p.sent_at,
                    },
                );
                return Ok(());
            }
            let options = p.hosted_pairing(&local).and_then(|pairing| {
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
            if p.announces_release() {
                lobby_says_outdated(&mut state.frontend, state.external_launch.is_external());
            }
            let warning = p.warns_of_other_game();
            service_event(
                state,
                WolServiceEvent::Message {
                    from: p.from.into_member(&local),
                    text,
                    localized,
                    warning,
                    private: p.private,
                    action: p.action,
                    ansi: p.ansi,
                    options,
                    sent_at: p.sent_at,
                },
            );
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
            service_event(
                state,
                WolServiceEvent::UserLocales(Ok(p
                    .locales
                    .into_iter()
                    .map(|entry| (entry.name, entry.locale))
                    .collect())),
            );
        }
        "buddies" => {
            #[derive(Deserialize)]
            struct Payload {
                names: Vec<String>,
            }
            let p: Payload = decode(payload)?;
            service_event(state, WolServiceEvent::Buddies(Ok(p.names)));
        }
        "located" => {
            #[derive(Deserialize)]
            struct Payload {
                channel: Option<wire::Channel>,
            }
            let p: Payload = decode(payload)?;
            service_event(
                state,
                WolServiceEvent::Located(p.channel.map(Into::into).ok_or(0x8000_4005)),
            );
        }
        "ladder" => {
            let ladder = decode::<wire::Ladder>(payload)?;
            let (records, high_scores) = ladder.tables();
            service_event(state, WolServiceEvent::LadderSeason(ladder.season));
            service_event(state, WolServiceEvent::Ladder(records));
            service_event(state, WolServiceEvent::HighScores(Ok(high_scores)));
        }
        "kicked" => {
            #[derive(Deserialize)]
            struct Payload {
                channel: wire::Channel,
                user: wire::Member,
                by: wire::Member,
            }
            let p: Payload = decode(payload)?;
            service_event(
                state,
                WolServiceEvent::Kicked {
                    channel: p.channel.into(),
                    user: p.user.into_member(&local),
                    by: p.by.into_member(&local),
                },
            );
        }
        "game_started" => {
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
                begin_start(state, service, start)
            });
            if let Err(error) = admitted {
                if !service.locally_refused_start() {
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
                if state.frontend.network_setup_protocol.is_some() {
                    fail_start(state, &tr(line));
                } else {
                    // A delayed callback after leaving its setup may finish
                    // only its match. Never leave the player's current room.
                    notice(
                        &mut state.frontend,
                        &mut state.dialogs,
                        &state.shell_layout,
                        &state.platform.window,
                        &state.match_state,
                        &state.renderer,
                        &tr(line),
                    );
                }
            }
        }
        "start_confirmed" => {
            let id = payload["match_id"]
                .as_str()
                .ok_or_else(|| anyhow!("missing match"))?;
            if service.start_confirmed_needs_probes(id)? {
                crate::app::lan_service::begin_online_latency_probe(
                    state.match_state.lan_service.as_mut(),
                    &state.match_state.session,
                )?;
                service.mark_pending_probes_started(Instant::now());
            }
        }
        "timing_confirmed" => {
            #[derive(Deserialize)]
            struct TimingConfirmed {
                match_id: String,
                pings: Vec<i32>,
                relay: wire::RelayGrant,
                #[serde(default)]
                ranked: bool,
            }
            let timing: TimingConfirmed = decode(payload)?;
            service.validate_timing_confirmed(&timing.match_id)?;
            let grant = decode_relay_grant(&timing.relay, &timing.match_id, service.player_id())?;
            crate::app::lan_service::renew_online_relay(
                state.match_state.lan_service.as_mut(),
                state.match_state.live_network.as_mut(),
                timing.relay.address,
                &grant.ticket,
                grant.key,
                grant.payload_key,
            )?;
            if timing.ranked {
                log::info!("Online match {} is ranked", timing.match_id);
            }
            enter_timed_start(state, service, timing.match_id, &timing.pings)?;
        }
        // VERA: the host's Start while this player has not accepted
        // (docs/en/lobby-protocol.md "Start prompt"), as gamemd's LAN start
        // prompt: a line asks for Accept and a player in another window is
        // called. Only a room's setup can hear it.
        "start_prompt" => {
            if state.frontend.network_setup_protocol.is_some() {
                crate::app::online_driver::setup::service_event(
                    state,
                    crate::app::shell_network_setup::NetworkSetupEvent::StartPrompt,
                )?;
            }
        }
        "start_rejected" => {
            if service.take_locally_refused_start() {
                // Our finish (or a simultaneous peer cancellation) released
                // this start. Keep the reason this game already showed.
                return Ok(());
            }
            let reason = payload["message"].as_str().unwrap_or_default();
            let names = lobby_names(&payload);
            log::warn!(
                "The lobby refused the online start: {reason} {}",
                names.as_deref().unwrap_or_default()
            );
            if service.pending().is_none()
                && crate::app::shell_network_setup::verify(
                    state.frontend.network_setup_protocol.as_ref(),
                )
                .is_none()
                && state.frontend.network_setup_protocol.is_none()
            {
                // This game already failed the start and left the room: only
                // the lobby's names are new.
                if let Some(names) = names {
                    crate::app::shell_wol::add_problem_line(state.frontend.wol.as_mut(), names);
                }
                return Ok(());
            }
            let line = tr(service.start_rejected_line(reason));
            let text = names.map_or_else(|| line.clone(), |names| format!("{line} {names}"));
            cancel_pending(&mut state.frontend, &mut state.match_state, service);
            fail_start(state, &text);
        }
        "error" => notice(
            &mut state.frontend,
            &mut state.dialogs,
            &state.shell_layout,
            &state.platform.window,
            &state.match_state,
            &state.renderer,
            &tr("VERA:OnlineServiceRefused"),
        ),
        _ => {}
    }
    Ok(())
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
        if let Some(sender) = from {
            let rgb = crate::app::input::messages::observer_chat_rgb(ctx.rules);
            crate::app::input::messages::post_chat_line(&mut ctx, &mut sounds, sender, text, rgb);
        } else {
            crate::app::input::messages::post_relay_notice(&mut ctx, &mut sounds, text);
        }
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
