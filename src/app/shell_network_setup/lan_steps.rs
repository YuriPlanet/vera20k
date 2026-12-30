//! The LAN service's setup steps: each reads the service and the few owners
//! it needs and returns what the client does next as data.

use std::net::SocketAddr;

use anyhow::{Result, anyhow, ensure};

use super::campaign_room;
use super::observe_lan_go_transport;
use super::{LanGoReceiveMode, NetworkSetupProtocol, agreement, lan_go_receive_mode};
use crate::app::frontend::skirmish_session::MultiplayerShellRuntime;
use crate::app::lan_service::options::publish_roster;
use crate::app::lan_service::options::{
    ExtendedOptions, TaggedOptionsBody, build_extended_admissions, projected_room, queue_payload,
};
use crate::app::lan_service::{
    LanService, active_game_name, chat_packet, closed_visit, direct, local_name_or, remote_sources,
    short_options,
};
use crate::app::match_protocol::campaign_room::local_map_verified;
use crate::app::match_protocol::network_setup::NetworkSetupRequest;
use crate::app::match_runtime::session::MatchSession;
use crate::app::mods::Mods;
use crate::app::process_assets::ProcessAssets;
use crate::net::lan_messages::{LanMessage, SessionScope};
use crate::sim::world::Simulation;
use crate::ui::shell::in_game_options_state::InGameOptionsState;
use crate::util::config::GameConfig;

/// Typed error carrying the user-facing refusal text from [`recheck_lan`] so
/// map-transfer error handlers surface the compatibility reason instead of a
/// generic scenario-not-found handoff error.
#[derive(Debug)]
pub struct LanAgreementMismatchNotice(pub String);

impl std::fmt::Display for LanAgreementMismatchNotice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for LanAgreementMismatchNotice {}

/// Compare the host's Multi-Mod load order against the local Multi-Mod stack
/// and return a clear room-chat system notice when they differ (called only
/// after `MultiplayerAgreement` itself has already failed).
pub fn mod_order_mismatch_message(
    host_order: Option<&[String]>,
    local_order: &[String],
) -> Option<String> {
    let fmt_list = |list: &[String]| -> String {
        if list.is_empty() {
            "none".to_owned()
        } else {
            list.join(" -> ")
        }
    };
    let Some(host) = host_order else {
        if local_order.is_empty() {
            return None;
        }
        return Some(format!(
            "Your mods differ from the host's. Yours: {}.",
            fmt_list(local_order),
        ));
    };
    if host.len() == local_order.len()
        && host
            .iter()
            .zip(local_order.iter())
            .all(|(a, b)| a.eq_ignore_ascii_case(b))
    {
        return None;
    }
    let mut host_sorted: Vec<String> = host.iter().map(|s| s.to_ascii_lowercase()).collect();
    let mut local_sorted: Vec<String> = local_order.iter().map(|s| s.to_ascii_lowercase()).collect();
    host_sorted.sort();
    local_sorted.sort();
    if host_sorted == local_sorted {
        Some(format!(
            "Mod load order differs from host. Host: {}. Yours: {}. Match the order in Mods and restart.",
            fmt_list(host),
            fmt_list(local_order),
        ))
    } else {
        Some(format!(
            "Enabled mods differ from host. Host: {}. Yours: {}.",
            fmt_list(host),
            fmt_list(local_order),
        ))
    }
}

/// Why a LAN guest's agreement recheck failed.
pub enum LanRecheckError {
    /// The host's agreement is not admitted.
    NotAdmitted,
    /// The room refuses the game: the line its chat shows, and the error.
    Refused {
        message: String,
        error: anyhow::Error,
    },
}

/// Recheck after a received map/seed closure is installed, before status1,
/// Ready or GO. The selected host mode is already admitted by HostSetup.
pub fn recheck_lan(
    lan_service: Option<&LanService>,
    game_config: Option<&GameConfig>,
    session: &MatchSession,
    process_assets: &mut ProcessAssets,
    mods: &Mods,
) -> std::result::Result<(), LanRecheckError> {
    let service = lan_service.ok_or(LanRecheckError::NotAdmitted)?;
    let expected = service
        .setup_agreement()
        .cloned()
        .ok_or(LanRecheckError::NotAdmitted)?;
    let actual = agreement::local(
        service.build_version(),
        game_config,
        session,
        process_assets,
    )
    .map_err(|error| LanRecheckError::Refused {
        message: crate::i18n::tr("VERA:LanRulesUnavailable"),
        error,
    })?;
    if expected != actual {
        log::warn!(
            "LAN selected-mode agreement mismatch: expected={} (version={}), actual={} (version={})",
            expected.rules_digest,
            expected.version,
            actual.rules_digest,
            actual.version,
        );
        agreement::log_rules_parts(session, process_assets);
        let host_mod_order = service
            .received_options_for_current_scope()
            .and_then(|o| o.host_mod_order.as_deref());
        // The host names its mods only when it plays a mix. One mod against
        // another is told by what their rules change.
        let mine = if host_mod_order.is_some() { mods.order() } else { mods.mix() };
        let message = mod_order_mismatch_message(host_mod_order, mine)
            .unwrap_or_else(|| agreement::rules_differ_text(mods, process_assets));
        // VERA: say what this game changes. The build is the same: the join
        // refuses another, and so does `options::admit_host_room`.
        return Err(LanRecheckError::Refused {
            message: message.clone(),
            error: LanAgreementMismatchNotice(message).into(),
        });
    }
    Ok(())
}

/// What one pass over the LAN GO transport leads to.
pub enum LanGoStep {
    /// Nothing yet.
    Wait,
    /// A retired failed send is not proof that its final fragment or GO
    /// arrived: the handoff fails through the setup owner instead of loading.
    DeliveryFailed,
    /// The GO drain is complete and the service has its start timing: a
    /// guest records `guest_timing` as its response time, then GO completes.
    Completed { guest_timing: Option<u32> },
}

/// One pass over the LAN GO transport: the service observes its queue, and
/// the setup owner decides whether the handoff fails, waits or completes.
pub fn lan_go_step(
    lan_service: &mut Option<LanService>,
    protocol: &mut Option<NetworkSetupProtocol>,
    session: &MatchSession,
    now: u32,
    service_ok: bool,
) -> LanGoStep {
    // The driver calls this between incoming packets. A withdrawal cancels
    // even if a later packet in the same poll makes the player ready again.
    if let Some(setup) = protocol.as_mut().filter(|p| p.reviewed_go_pending())
        && !lan_service.as_ref().is_some_and(|service| service.validate_automation_start(session).is_ok())
    {
        setup.cancel_reviewed_go();
        return LanGoStep::Wait;
    }
    let Some(observation) = lan_service
        .as_ref()
        .and_then(|service| service.go_transport_observation(service_ok))
    else {
        return LanGoStep::Wait;
    };
    if !observation.service_ok && lan_go_receive_mode(protocol.as_ref()) != LanGoReceiveMode::Normal
    {
        return LanGoStep::DeliveryFailed;
    }
    // VERA's larger setup can remain outside the native160-slot owner. Do
    // not enter or complete the native GO drain until both are empty.
    let queued = observation.queued;
    if queued != 0 || !observe_lan_go_transport(protocol, now, queued, observation.service_ok) {
        return LanGoStep::Wait;
    }
    let Some(service) = lan_service.as_mut() else {
        return LanGoStep::Wait;
    };
    let host = session.host();
    service.apply_start_timing(host, true);
    LanGoStep::Completed {
        guest_timing: (!host).then_some(observation.response_time),
    }
}

/// The host's LAN options as the transport admitted them: the scope they
/// went out in, their body and the room's game speed.
pub struct LanOptionsPublished {
    pub scope: SessionScope,
    pub body: TaggedOptionsBody,
    pub game_speed: i32,
}

/// Build the host's full LAN options and queue them. `None` while earlier
/// setup traffic still waits or when the transport did not admit them; once
/// admitted, the room's agreement restarts and the service keeps the new one.
pub fn publish_lan_options(
    game_config: Option<&GameConfig>,
    process_assets: &mut ProcessAssets,
    lan_service: &mut Option<LanService>,
    session: &mut MatchSession,
    in_game_options: &mut InGameOptionsState,
    world: Option<&Simulation>,
    multiplayer_shell_runtime: &MultiplayerShellRuntime,
    protocol: &mut Option<NetworkSetupProtocol>,
) -> Result<Option<LanOptionsPublished>> {
    // Generated dependency preparation can exceed a discovery-query interval.
    // A backpressured retry must yield before that work, allowing the existing
    // transport owner to drain. queue_payload retains its final ACK recheck.
    let build_version = {
        let service = lan_service
            .as_ref()
            .ok_or_else(|| anyhow!("no LAN service"))?;
        if service.queued_setup_count() != 0 {
            return Ok(None);
        }
        service.build_version().to_owned()
    };
    let campaign = campaign_room::publication(game_config, process_assets, session)?;
    if let Some(room) = &campaign {
        campaign_room::verify_current(game_config, process_assets, room)?;
    }
    let pack = if campaign.is_none() {
        Some(process_assets.local_room_pack(session.room_ini_inputs())?)
    } else {
        None
    };
    let host_inis = pack.as_ref().map(|p| p.manifest.clone());
    session.select_lan_inis(host_inis.clone())?;
    if let Some(pack) = pack {
        session.accept_room_inis(pack)?;
    }
    let agreement = agreement::local(&build_version, game_config, session, process_assets)?;
    // The room carries the applied speed, the world's while one is installed:
    // another player's speed event in the last match changed only the world.
    crate::app::input::in_game_options::mirror_world_speed(in_game_options, world);
    ensure!(session.host(), "only the host publishes full LAN options");
    let current_speed = in_game_options.game_speed;
    let game_speed = session
        .network_setup()
        .ok_or_else(|| anyhow!("no setup"))?
        .options
        .game_speed;
    let body = match &campaign {
        Some(room) => TaggedOptionsBody::Campaign {
            room: room.clone(),
            seed: session
                .network_start_seed()
                .ok_or_else(|| anyhow!("host seed is not initialized"))?,
        },
        None => TaggedOptionsBody::Stock {
            random_map: super::maps::host_generated_manifest(
                game_config,
                multiplayer_shell_runtime,
                session,
            )?,
            room: projected_room(session, multiplayer_shell_runtime.cooperative_difficulty())?,
        },
    };
    let service = lan_service.as_ref().expect("LAN visit");
    let admissions = build_extended_admissions(service, session);
    let host_mod_order = {
        let order = service.local_mod_order();
        (!order.is_empty()).then(|| order.to_vec())
    };
    let payload = serde_json::to_vec(&ExtendedOptions {
        host_inis,
        agreement: agreement.clone(),
        current_speed,
        game_speed,
        admissions,
        body: body.clone(),
        auto_ready: protocol
            .as_ref()
            .filter(|protocol| !protocol.auto_ready())
            .map(|_| false),
        host_mod_order,
    })?;
    let admitted = queue_payload(
        lan_service.as_mut(),
        session,
        crate::net::lan_messages::extended_setup::SetupKind::Options,
        payload,
    )?;
    if admitted {
        super::invalidate_network_agreement(protocol, session)?;
        let service = lan_service.as_mut().ok_or_else(closed_visit)?;
        service.retain_deferred_setup(|request| {
            !matches!(
                request,
                NetworkSetupRequest::Ready(_) | NetworkSetupRequest::MapStatus(_)
            )
        });
        service.set_setup_agreement(Some(agreement));
        let scope = service.setup_scope().expect("admitted options scope");
        return Ok(Some(LanOptionsPublished {
            scope,
            body,
            game_speed,
        }));
    }
    Ok(None)
}

/// What a LAN setup request asks of the client after its decode-and-decide
/// step.
#[must_use = "a setup request goes out only when the client applies its step"]
pub enum SetupRequestStep {
    /// Handled: `false` keeps the request for a later pass.
    Done(bool),
    /// The host publishes its full options.
    PublishOptions,
    /// The agreement with the host is rechecked first; then
    /// [`send_agreed_request`] sends what waits.
    Agreed(AgreedRequest),
}

/// A LAN setup request that waits on the agreement recheck.
pub enum AgreedRequest {
    /// The host's GO to every guest.
    Go {
        agreed_seed: u32,
        max_ahead_frames: i32,
    },
    /// A guest's ready-to-go to the host, once its map is prepared for the
    /// handoff.
    GuestHandoff { endpoint: SocketAddr },
    /// A readiness line to every other participant, with the agreed proof.
    Line(LanMessage),
}

impl AgreedRequest {
    /// Whether the guest's map is prepared for the handoff before it goes.
    pub fn hands_off(&self) -> bool {
        matches!(self, Self::GuestHandoff { .. })
    }
}

/// Decode one of the room's setup requests for the LAN service and decide
/// it: send what needs only the service and the session, and say what the
/// client must do for the rest.
pub fn lan_setup_request(
    lan_service: &mut Option<LanService>,
    session: &MatchSession,
    protocol: Option<&NetworkSetupProtocol>,
    runtime: &MultiplayerShellRuntime,
    request: &NetworkSetupRequest,
    now: u32,
) -> Result<SetupRequestStep> {
    use SetupRequestStep::{Agreed, Done};
    let fallback_name = runtime.local_participant().name;
    let message = match request {
        NetworkSetupRequest::Kick { name, keep_out } => {
            let service = lan_service.as_mut().ok_or_else(closed_visit)?;
            return Ok(Done(service.kick_peer(session, name, *keep_out, now)?));
        }
        NetworkSetupRequest::PublishOptions => return Ok(SetupRequestStep::PublishOptions),
        NetworkSetupRequest::PublishRoster => {
            return Ok(Done(publish_roster(lan_service.as_mut(), session)?));
        }
        NetworkSetupRequest::Go {
            agreed_seed,
            max_ahead_frames,
        } => {
            if !protocol.is_some_and(|protocol| protocol.lan_go_send_pending()) {
                return Ok(Done(true));
            }
            let recipients = remote_sources(session).len();
            if !lan_service.as_ref().is_some_and(|service| {
                service.setup_agreement().is_some()
                    && service.setup_maps_verified(local_map_verified(session))
                    && service.setup_roster_complete(session)
                    && service.can_queue_go(recipients)
            }) {
                return Ok(Done(false));
            }
            return Ok(Agreed(AgreedRequest::Go {
                agreed_seed: *agreed_seed,
                max_ahead_frames: *max_ahead_frames,
            }));
        }
        NetworkSetupRequest::RequestAcceptance => {
            LanMessage::start_prompt(&local_name_or(session, &fallback_name))?
        }
        NetworkSetupRequest::Chat(text) => chat_packet(
            &local_name_or(session, &fallback_name),
            &active_game_name(lan_service.as_ref(), session).unwrap_or_default(),
            text,
        )?,
        NetworkSetupRequest::PlayerChoices { slot, observer, .. } => {
            let message = LanMessage::player_choices(
                &local_name_or(session, &fallback_name),
                format!(
                    "R{},{},{},{}",
                    slot.country_shell_value(*observer),
                    slot.color_shell_value(),
                    slot.start_position.shell_value(),
                    slot.team.shell_value()
                )
                .as_bytes(),
            )?
            .with_session_proof(
                &lan_service
                    .as_ref()
                    .ok_or_else(closed_visit)?
                    .control_proof()?,
            )?;
            let endpoint = admitted_host(lan_service.as_ref())
                .ok_or_else(|| anyhow!("player choices have no admitted host"))?;
            let service = lan_service.as_mut().ok_or_else(closed_visit)?;
            return Ok(Done(service.queue_setup(std::iter::once((
                message.as_bytes().to_vec(),
                direct(endpoint),
            )))?));
        }
        NetworkSetupRequest::Ready(ready) => {
            let accepted = session
                .network_setup()
                .is_some_and(|launch| session.network_player_ready(launch.local_player_index));
            if *ready && !accepted {
                // A late peer's retained full-options application can retract
                // local acceptance while an older A1 waits in this FIFO.
                return Ok(Done(true));
            }
            let text = if *ready { "A1" } else { "A0" };
            short_options(lan_service.as_ref(), session, &fallback_name, text)?
        }
        NetworkSetupRequest::MapStatus(status) => short_options(
            lan_service.as_ref(),
            session,
            &fallback_name,
            &format!("K{status}"),
        )?,
        // The cooperative campaign's C0 to every guest.
        NetworkSetupRequest::PublishCooperativeCampaign(text) => {
            if remote_sources(session).is_empty() {
                return Ok(Done(true));
            }
            short_options(lan_service.as_ref(), session, &fallback_name, text)?
        }
        NetworkSetupRequest::PrepareMapForHandoff { .. } => {
            if !protocol.is_some_and(|protocol| protocol.lan_go_send_pending()) {
                return Ok(Done(true));
            }
            if !lan_service.as_ref().is_some_and(|service| {
                service.setup_maps_verified(local_map_verified(session))
                    && service.setup_roster_complete(session)
                    && service.can_queue_go(1)
            }) {
                return Ok(Done(false));
            }
            let endpoint = admitted_host(lan_service.as_ref())
                .ok_or_else(|| anyhow!("map preparation has no admitted host"))?;
            lan_service
                .as_mut()
                .ok_or_else(closed_visit)?
                .apply_start_timing(false, false);
            return Ok(Agreed(AgreedRequest::GuestHandoff { endpoint }));
        }
        // None of these reaches a LAN service. The rest are WOL's requests, and
        // LAN Back departs through `lan_service::begin_setup_back`.
        NetworkSetupRequest::Leave
        | NetworkSetupRequest::WolChat(_)
        | NetworkSetupRequest::WolEmote(_)
        | NetworkSetupRequest::StartGame { .. }
        | NetworkSetupRequest::CancelStart
        | NetworkSetupRequest::Advertise
        | NetworkSetupRequest::Balance
        | NetworkSetupRequest::ObserverSlot { .. } => return Ok(Done(false)),
    };
    let require_rules = matches!(
        request,
        NetworkSetupRequest::Ready(true) | NetworkSetupRequest::MapStatus(1)
    );
    if require_rules {
        if lan_service.as_ref().is_none_or(|service| {
            service.setup_agreement().is_none()
                || !service.setup_maps_verified(local_map_verified(session))
                || !service.setup_roster_complete(session)
        }) {
            return Ok(Done(false));
        }
        return Ok(Agreed(AgreedRequest::Line(message)));
    }
    let proof = lan_service
        .as_ref()
        .ok_or_else(closed_visit)?
        .control_proof()?;
    let message = if matches!(request, NetworkSetupRequest::Chat(_)) {
        message
    } else {
        message.with_session_proof(&proof)?
    };
    Ok(Done(broadcast(lan_service, session, &message)?))
}

/// Send a LAN setup request whose agreement recheck has passed.
pub fn send_agreed_request(
    lan_service: &mut Option<LanService>,
    session: &MatchSession,
    protocol: &mut Option<NetworkSetupProtocol>,
    request: AgreedRequest,
) -> Result<bool> {
    match request {
        AgreedRequest::Go {
            agreed_seed,
            max_ahead_frames,
        } => {
            ensure!(
                session.network_start_seed() == Some(agreed_seed),
                "GO seed differs from admitted options"
            );
            let destinations = remote_sources(session)
                .into_iter()
                .map(|source| {
                    session
                        .network_endpoint(source)
                        .map(direct)
                        .ok_or_else(|| anyhow!("GO recipient has no admitted endpoint"))
                })
                .collect::<Result<Vec<_>>>()?;
            let service = lan_service.as_mut().ok_or_else(closed_visit)?;
            if protocol.as_ref().is_some_and(|p| p.reviewed_go_pending()) || service.automation_offered() {
                if service.queued_setup_count() != 0 {
                    return Ok(false);
                }
                if let Err(error) = service.confirm_automation_review(session) {
                    // A vote may have changed while GO waited for transport.
                    // Nothing was sent. Consume this request and let the host
                    // try again, rather than starting on a future Ready vote.
                    log::warn!(target: "copilot", "LAN start canceled: {error}");
                    if let Some(setup) = protocol.as_mut() {
                        setup.cancel_reviewed_go();
                    }
                    return Ok(true);
                }
            }
            if !service.queue_go(&LanMessage::go(max_ahead_frames), &destinations)? {
                return Ok(false);
            }
            go_queued(protocol)?;
        }
        AgreedRequest::GuestHandoff { endpoint } => {
            let service = lan_service.as_mut().ok_or_else(closed_visit)?;
            let admitted = service.queue_go(&LanMessage::ready_to_go(), &[direct(endpoint)])?;
            assert!(admitted, "guest GO preflight must retain its reserved slot");
            go_queued(protocol)?;
        }
        AgreedRequest::Line(message) => {
            let proof = lan_service
                .as_ref()
                .ok_or_else(closed_visit)?
                .agreed_proof()?;
            return broadcast(lan_service, session, &message.with_session_proof(&proof)?);
        }
    }
    Ok(true)
}

/// The host's endpoint, once the guest is admitted.
fn admitted_host(lan_service: Option<&LanService>) -> Option<SocketAddr> {
    lan_service
        .and_then(LanService::admitted_host)
        .map(|(_, endpoint)| endpoint)
}

/// `message` to every other participant's admitted endpoint.
fn broadcast(
    lan_service: &mut Option<LanService>,
    session: &MatchSession,
    message: &LanMessage,
) -> Result<bool> {
    let destinations = remote_sources(session)
        .into_iter()
        .filter_map(|source| session.network_endpoint(source))
        .map(direct)
        .collect::<Vec<_>>();
    lan_service.as_mut().ok_or_else(closed_visit)?.queue_setup(
        destinations
            .into_iter()
            .map(|destination| (message.as_bytes().to_vec(), destination)),
    )
}

/// The GO packets are queued: the setup owner's GO wait starts now.
fn go_queued(protocol: &mut Option<NetworkSetupProtocol>) -> Result<()> {
    let now = crate::app::match_runtime::frame_pacer::frame_bucket(
        crate::app::match_runtime::frame_pacer::wall_clock_ms(),
    );
    super::mark_lan_go_packets_queued(protocol, now)
}

#[cfg(all(test, tests_app_online))]
mod mod_order_notice_tests {
    use super::mod_order_mismatch_message;

    #[test]
    fn matching_order_is_case_insensitive_and_silent() {
        let host = vec!["mod-a".into(), "OverlayNet".into()];
        let local = vec!["Mod-A".into(), "overlaynet".into()];
        assert_eq!(mod_order_mismatch_message(Some(&host), &local), None);
        assert_eq!(mod_order_mismatch_message(None, &[]), None);
    }

    #[test]
    fn swapped_order_reports_load_order_mismatch() {
        let host = vec!["mod-a".into(), "mod-b".into(), "overlay".into()];
        let local = vec!["mod-b".into(), "mod-a".into(), "overlay".into()];
        let msg = mod_order_mismatch_message(Some(&host), &local).unwrap();
        assert!(msg.contains("Mod load order differs from host"));
        assert!(msg.contains("Host: mod-a -> mod-b -> overlay"));
        assert!(msg.contains("Yours: mod-b -> mod-a -> overlay"));
    }

    #[test]
    fn different_mod_set_reports_enabled_mods_differ() {
        let host = vec!["mod-a".into(), "overlay".into()];
        let local = vec!["overlay".into()];
        let msg = mod_order_mismatch_message(Some(&host), &local).unwrap();
        assert!(msg.contains("Enabled mods differ from host"));
        assert!(msg.contains("Host: mod-a -> overlay"));
        assert!(msg.contains("Yours: overlay"));
    }

    #[test]
    fn single_mod_host_vs_multimod_guest_does_not_claim_host_none() {
        let local = vec!["mod-a".into(), "overlay".into()];
        let msg = mod_order_mismatch_message(None, &local).unwrap();
        assert!(msg.contains("Your mods differ from the host's. Yours: mod-a -> overlay."));
        assert!(!msg.contains("Host: none"));
    }
}
