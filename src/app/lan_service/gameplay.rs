//! The gameplay transport boundary (native 697B70): moving the setup socket into
//! the live command owner, returning it afterwards, and sending raw bytes to sources.

use crate::app::match_runtime::network_quality::{NetworkQualityReport, NetworkQualityStats};
use crate::app::match_runtime::session::{MatchSession, SessionMode, WayBack};
use crate::app::match_runtime::sim_host::{SimHost, SimWrite};
use crate::app::process_assets::ProcessAssets;
use crate::net::global::GlobalDestination;
use crate::net::live_commands::{LiveCommandMode, LiveCommandSession};
use crate::net::reliable::RetryTiming;
use crate::util::config::GameConfig;

use super::{LanService, direct, gameplay_connections};

/// Whether a game that has loaded can enter its online match: the relay has
/// answered lately, or keeps this game's place, and the match waits for the
/// connection at its first frame. A LAN start has no relay.
pub fn relay_holds_place(service: Option<&LanService>) -> bool {
    service
        .and_then(|service| service.transport.as_ref())
        .is_some_and(|transport| transport.relay_ready() || transport.relay_keeps_place())
}

/// Session697B70 binds source nodes to the actual constructed House table.
/// The same physical transport used for discovery/loading enters the command
/// owner; no private peer is inferred from a colour or UI row.
#[allow(clippy::too_many_arguments)]
pub fn install_gameplay(
    capture_running: bool,
    game_config: Option<&GameConfig>,
    lan_service: &mut Option<LanService>,
    live_network: &mut Option<LiveCommandSession>,
    session: &MatchSession,
    sim_runtime: &mut SimHost,
    network_quality: &mut NetworkQualityStats,
    process_assets: &mut ProcessAssets,
) -> anyhow::Result<()> {
    let session_mode = session.active_mode(sim_runtime.runtime().map(|rt| rt.simulation.session()));
    if !matches!(session_mode, SessionMode::Lan | SessionMode::Wol)
        || (capture_running && lan_service.is_none())
    {
        return Ok(());
    }
    if session_mode == SessionMode::Wol {
        anyhow::ensure!(
            relay_holds_place(lan_service.as_ref()),
            "online startup requires a connected relay"
        );
    }
    let build_version = lan_service
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("LAN transport was not opened"))?
        .build_version()
        .to_owned();
    // VERA: the rules digest leaves the original game's terrain files out. A
    // match whose map names a tile the original game lacks read this game
    // folder's, so its start names them (`ProcessAssets::match_terrain_digest`).
    // Asked before the agreement, which loads a theater for a seed's map.
    let terrain = process_assets
        .match_terrain_digest()
        .map_err(anyhow::Error::msg)?;
    // VERA: the start every player's game certifies names its build and
    // rules too, so a launcher's relay match, which no lobby compared,
    // refuses games that would desync.
    let mut multiplayer = crate::app::shell_network_setup::agreement::local(
        &build_version,
        game_config,
        session,
        process_assets,
    )?;
    // VERA: and whether Ares plays in the match as it loaded, which the
    // room's digest leaves to the start (`agreement::start_rules`).
    let rules = &sim_runtime
        .runtime()
        .ok_or_else(|| anyhow::anyhow!("LAN startup has no constructed world"))?
        .resources
        .rules;
    multiplayer.rules_digest = crate::app::shell_network_setup::agreement::start_rules(
        multiplayer.rules_digest,
        terrain.as_deref(),
        rules,
    );
    // VERA: and what the simulation took from this game's picture and model
    // files, which no room compares (`RuleSet::file_inputs_hash`): a
    // building's unfolding or an animation's length that differs between two
    // games would take their battles apart in mid-match.
    let file_inputs = rules.file_inputs_hash();
    // The refusal's box names three files; the log names them all.
    let picture_files = crate::app::shell_network_setup::agreement::match_picture_files(
        sim_runtime,
        process_assets,
    );
    if !picture_files.is_empty() {
        log::info!(
            "Game files that change what this start certifies of pictures and models: {}",
            picture_files.join(", ")
        );
    }
    crate::app::shell_network_setup::agreement::log_rules_parts(session, process_assets);
    let sim = &sim_runtime
        .runtime()
        .ok_or_else(|| anyhow::anyhow!("LAN startup has no constructed world"))?
        .simulation;
    let startup_transport = lan_service
        .as_ref()
        .and_then(|service| service.transport.as_ref())
        .ok_or_else(|| anyhow::anyhow!("LAN startup transport is already owned by a match"))?;
    let (local_house, seed, connections) =
        gameplay_connections(session, sim, startup_transport.retry_timing())?;
    let host_house = if session.host() {
        local_house
    } else {
        let host_name = lan_service
            .as_ref()
            .and_then(|service| service.admitted_host.as_ref().map(|host| host.0.as_str()))
            .ok_or_else(|| anyhow::anyhow!("gameplay has no admitted host identity"))?;
        let source = session
            .network_setup()
            .and_then(|launch| {
                launch
                    .humans
                    .iter()
                    .position(|human| human.name.eq_ignore_ascii_case(host_name))
            })
            .ok_or_else(|| anyhow::anyhow!("host is absent from the admitted roster"))?;
        i8::try_from(
            crate::app::match_runtime::network_match::source_house(session, sim, source)
                .ok_or_else(|| anyhow::anyhow!("host has no constructed House"))?,
        )
        .map_err(|_| anyhow::anyhow!("host House index cannot be encoded by the command channel"))?
    };
    // The loading wait may already have retired a source684596. Initialize
    // timing from MatchSession's accepted connected roster before the first
    // shared frame; `gameplay_connections` built the private connections from
    // the same roster.
    let source_houses = session
        .network_connected_source_indices()
        .iter()
        .map(|&source| {
            let house =
                crate::app::match_runtime::network_match::source_house(session, sim, source)
                    .ok_or_else(|| anyhow::anyhow!("connected source has no constructed House"))?;
            i8::try_from(house)
                .map_err(|_| anyhow::anyhow!("connected House index cannot be encoded"))
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    let full_houses = session
        .network_setup()
        .ok_or_else(|| anyhow::anyhow!("gameplay has no frozen original admission"))?
        .humans
        .iter()
        .enumerate()
        .map(|(source, human)| {
            let row = if session.campaign_room().is_some() {
                session
                    .network_source_sender(source)
                    .and_then(|sender| u8::try_from(sender).ok())
            } else {
                human.raw_slot_index
            }
            .ok_or_else(|| anyhow::anyhow!("admitted human has no shared setup row"))?;
            let house =
                crate::app::match_runtime::network_match::source_house(session, sim, source)
                    .ok_or_else(|| anyhow::anyhow!("admitted source has no constructed House"))?;
            Ok((
                row,
                i8::try_from(house)
                    .map_err(|_| anyhow::anyhow!("original House cannot be encoded"))?,
            ))
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    let active_rows = session
        .network_connected_source_indices()
        .iter()
        .map(|&source| {
            let row = if session.campaign_room().is_some() {
                session
                    .network_source_sender(source)
                    .and_then(|sender| u8::try_from(sender).ok())
            } else {
                session
                    .network_setup()
                    .and_then(|launch| launch.humans.get(source))
                    .and_then(|human| human.raw_slot_index)
            };
            row.ok_or_else(|| anyhow::anyhow!("active human has no shared setup row"))
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    let mode = if session_mode == SessionMode::Wol {
        LiveCommandMode::Wol
    } else {
        LiveCommandMode::Lan
    };
    let online_timing = if mode == LiveCommandMode::Wol {
        Some(
            lan_service
                .as_ref()
                .and_then(|service| service.online_timing)
                .ok_or_else(|| anyhow::anyhow!("online startup has no agreed measured timing"))?,
        )
    } else {
        None
    };
    // Freeze shared setup-row/House bindings and loading-survivor set exactly
    // once. The existing canonical world hash includes the installed shared
    // timing rows; no first probe, vote or local clock can replace this value.
    let ordering_clock =
        crate::net::live_commands::relay_clock(mode, startup_transport, full_houses.len())?;
    let frame_send_rate = ordering_clock.map_or_else(
        || {
            online_timing.map_or(const { std::num::NonZeroU8::new(5).unwrap() }, |timing| {
                timing.frame_send_rate
            })
        },
        |_| std::num::NonZeroU8::MIN,
    );
    let rate = std::num::NonZeroU32::from(frame_send_rate);
    let sim = &mut sim_runtime
        .write_sim(SimWrite::Network)
        .expect("constructed world")
        .simulation;
    sim.network_command_queues()
        .install_timing(host_house, frame_send_rate, source_houses);
    if let Some(clock) = ordering_clock {
        sim.network_command_queues()
            .configure_sequenced_clock(clock.tick_hz);
    }
    let publisher = sim.network_timing_host_house();
    let (automation_policy,selected_automation_guest)=if session_mode==SessionMode::Lan {
        lan_service.as_mut().ok_or_else(super::closed_visit)?.take_automation_launch(session,&full_houses)?
    } else { (None,None) };
    let mut agreement = crate::net::live_commands::StartupAgreement::new(
        full_houses,
        active_rows,
        seed,
        sim.session()
            .network_max_ahead_frames()
            .expect("installed network MaxAhead"),
        sim.session()
            .network_command_timing()
            .expect("installed timing")
            .frames_per_second(),
        rate,
        sim.state_hash(),
        file_inputs,
        &multiplayer.version,
        &multiplayer.rules_digest,
    )?;
    if let Some(policy)=automation_policy {
        if policy.sender==local_house {
            let bytes=selected_automation_guest.as_ref().ok_or_else(||anyhow::anyhow!("Authority Guest was not selected in the Lobby"))?;
            anyhow::ensure!(crate::util::sha256::sha256_bytes(bytes)==policy.guest_sha256,"Selected Guest digest changed");
        }
        agreement=agreement.with_automation(policy)?;
        log::info!(target:"copilot","local explicit LAN consent consumed: revision={} row={} sender={} Move only",
            policy.room_revision,policy.authority_row,policy.sender);
    }
    // The lobby keeps a report of at most 64 start parts (`start_hash` in
    // docs/en/lobby-protocol.md) and drops a longer one whole.
    const _: () = {
        const fn parts<T, const N: usize>(_: fn(&T) -> [(&'static str, u64); N]) -> usize {
            N
        }
        assert!(
            parts(crate::net::live_commands::StartupAgreement::report_parts)
                + parts(crate::sim::world::Simulation::state_hash_owners)
                <= 64
        );
    };
    // The parts a launcher's start probe reports (`app::start_probe`), as a
    // refused start's report gives them, so a log shows what this start
    // certified beside another player's.
    let certified = agreement.report_parts();
    log::info!(
        "Match start parts: {}",
        certified
            .iter()
            .filter(|(part, _)| matches!(*part, "build" | "rules" | "asset_files"))
            .map(|&(part, digest)| format!("{part}={}", crate::net::live_commands::part_hex(digest)))
            .collect::<Vec<_>>()
            .join(" ")
    );
    if ordering_clock.is_some() {
        let parts = certified
            .into_iter()
            .chain(sim.state_hash_owners())
            .collect();
        network_quality.record_start_parts(parts);
    }
    if session_mode == SessionMode::Lan {
        let service = lan_service.as_mut().ok_or_else(super::closed_visit)?;
        let scope = service
            .setup_scope()
            .ok_or_else(|| anyhow::anyhow!("LAN gameplay has no final accepted scope"))?;
        service
            .transport
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("LAN gameplay lost its transport"))?
            .set_lan_scope(scope)?;
    }
    let owner = &mut lan_service
        .as_mut()
        .ok_or_else(super::closed_visit)?
        .transport;
    let taken = || anyhow::anyhow!("LAN startup transport is already owned by a match");
    let transport = owner.as_mut().ok_or_else(taken)?;
    *transport.connections_mut() = connections;
    // MainPrepareSession52EA18/52EA4F selects these after CreateConnections.
    // Keep validation above transactional: a failed binding retains the socket.
    if online_timing.is_none() {
        let (private, global) =
            RetryTiming::lan_gameplay(|| transport.global().mean_response_time());
        transport.set_retry_timing(private, true);
        transport.global_mut().set_timing(global);
    } else if session.network_authored_start().is_some() {
        // VERA: nothing but a campaign's holds and votes waits for receipts.
        let timing = transport.retry_timing().for_receipts();
        transport.global_mut().set_timing(timing);
    }
    // LAN5DD2DF/5DD49F is independent of game speed. WOL794F6F uses
    // the same agreed timing owner; the manifest binds that initial cadence.
    let begin = LiveCommandSession::prepare(
        agreement,
        transport,
        local_house,
        seed,
        rate,
        mode,
        ordering_clock,
    )?;
    let mut live = owner.take().map(begin).ok_or_else(taken)?;
    if let Some(bytes)=selected_automation_guest {
        live.install_local_automation_guest(bytes).map_err(|e|anyhow::anyhow!("Local automation guest: {e:?}"))?;
    }
    if lan_service
        .as_ref()
        .is_some_and(|service| service.online_restore)
    {
        live.begin_match_restore();
    }
    if publisher == Some(local_house)
        && let Some(timing) = online_timing
    {
        live.configure_precalculated_timing(timing.precalc_max_ahead, timing.precalc_frame_rate);
    }
    *live_network = Some(live);
    Ok(())
}

/// End private channels on leaving gameplay, retaining the LAN visit's same
/// socket pair for BB. It is dropped only when that visit itself ends.
///
/// Returns the closed network quality report (if any) so the caller can hand
/// it to the online visit (`shell_wol::keep_network_report`).
#[must_use]
pub fn return_transport(
    sim_runtime: &SimHost,
    live_network: &mut Option<LiveCommandSession>,
    network_quality: &mut NetworkQualityStats,
    session: &mut MatchSession,
    lan_service: &mut Option<LanService>,
) -> Option<NetworkQualityReport> {
    crate::app::match_runtime::network_quality::capture_pending_desync(
        sim_runtime,
        live_network.as_ref(),
        network_quality,
    );
    let report = crate::app::match_runtime::network_quality::close(network_quality);
    let online = session.active_mode(sim_runtime.runtime().map(|rt| rt.simulation.session()))
        == SessionMode::Wol;
    // A player on the way back to a match has begun it before, even if this
    // game never got as far.
    let returning = super::online_restore(lan_service.as_ref());
    if returning
        || live_network
            .as_ref()
            .is_some_and(|live| !live.startup_pending())
    {
        session.note_match_begun();
    }
    let Some(live) = live_network.take() else {
        return report;
    };
    if live.watching()
        && let Ok(endpoint) = live.primary_addr()
    {
        session.disconnect_network_watcher(endpoint);
    }
    if let Some(service) = lan_service.as_mut() {
        let mut transport = if session.way_back() == WayBack::Kept {
            live.into_transport_keeping_place()
        } else {
            live.into_transport()
        };
        transport.connections_mut().reset();
        if online {
            transport.retire_relay();
        } else {
            transport.clear_lan_scope();
        }
        service.transport = Some(transport);
        service.clear_setup();
    }
    report
}

pub fn send_bytes(
    lan_service: Option<&mut LanService>,
    live_network: Option<&mut LiveCommandSession>,
    bytes: &[u8],
    destination: GlobalDestination,
    reliable: bool,
) -> bool {
    if let Some(live) = live_network {
        live.send_global(bytes, reliable, destination)
    } else {
        lan_service.is_some_and(|service| service.send(bytes, destination, reliable))
    }
}

pub fn send_sources(
    mut lan_service: Option<&mut LanService>,
    mut live_network: Option<&mut LiveCommandSession>,
    session: &MatchSession,
    bytes: &[u8],
    sources: impl IntoIterator<Item = usize>,
) {
    for source in sources {
        if let Some(endpoint) = session.network_endpoint(source) {
            send_bytes(
                lan_service.as_deref_mut(),
                live_network.as_deref_mut(),
                bytes,
                direct(endpoint),
                true,
            );
        }
    }
}

#[cfg(all(test, tests_app_services))]
mod tests {
    use super::*;
    use crate::app::match_bootstrap::PreparedCampaignStart;
    use crate::app::match_protocol::campaign_room::CampaignRoom;
    use crate::app::match_runtime::session::{
        CampaignResume, NetworkReturnContext, NetworkRoomReturn,
    };
    use crate::map::campaign_manifest::CampaignManifest;
    use crate::map::source::LoadedMapSource;
    use crate::net::live_commands::StartupAgreement;
    use crate::net::udp::test_support::{SecretKey, derive_packet_key};
    use crate::net::udp::{OrderingCertificate, RelayTicket};
    use crate::sim::scenario_bootstrap::AuthoredCampaignStart;
    use crate::sim::world::{NetworkQueueContext, NetworkQueuePass, Simulation};
    use std::net::{Ipv4Addr, SocketAddr};
    use std::num::NonZeroU32;

    /// Two players start together, so one whose connection is gone when the
    /// match has loaded cannot begin it. In a match of three the relay keeps
    /// the place, and the game waits at its first frame.
    #[test]
    fn a_lost_connection_ends_only_a_start_that_waits_for_everyone() {
        assert!(!relay_holds_place(None));
        for (players, holds) in [(2, false), (3, true)] {
            let (mut service, ..) = super::super::loading_test_pair();
            assert!(!relay_holds_place(Some(&service)), "a LAN start");
            let key = SecretKey::new([42; 32]); //Local fixture key, never a deployment credential.
            let room = [11; 16];
            let ticket = RelayTicket {
                room,
                player: [1; 16],
                source: 0,
                generation: 1,
                expires: u64::MAX,
                nonce: [1; 16],
            }
            .sign(&key)
            .unwrap();
            let certificate = OrderingCertificate {
                room,
                sources_mask: (1 << players) - 1,
                tick_hz: 30,
                expires: u64::MAX,
                pacing: Default::default(),
                ordered_alone: false,
            }
            .sign(&key)
            .unwrap();
            let transport = service.transport.as_mut().unwrap();
            transport.clear_lan_scope();
            transport
                .enable_relay(
                    SocketAddr::from((Ipv4Addr::LOCALHOST, 9)),
                    &ticket,
                    *derive_packet_key(&key, &ticket).expose_for_https(),
                    [55; 32],
                )
                .unwrap();
            transport
                .set_ordering_certificate(certificate.to_vec())
                .unwrap();
            assert!(!transport.relay_ready());
            assert_eq!(relay_holds_place(Some(&service)), holds, "{players} players");
        }
    }

    /// The host of an online campaign room while its game loads the mission.
    fn loading_campaign() -> (MatchSession, CampaignRoom) {
        let manifest =
            CampaignManifest::read("campaign.ini", &b"[Stage First]\nMap=first.map\n"[..]).unwrap();
        let stage = &manifest.stages[0];
        let mut session = MatchSession::default();
        session.enter_network(NetworkReturnContext::Wol);
        session
            .accept_network_setup(super::super::tests::launch(), true, None, false)
            .unwrap();
        let room = CampaignRoom::new(
            "series".into(),
            "First".into(),
            manifest.digest.clone(),
            "a".repeat(64),
            "b".repeat(64),
            1,
            2,
            1,
            Vec::new(),
            Default::default(),
        )
        .with_roster(session.campaign_launch_humans(), stage);
        session.accept_campaign_room(Some(room.clone()), 3).unwrap();
        session.prepare_wol_timing([0; 2], false).unwrap();
        let start = PreparedCampaignStart {
            authored: AuthoredCampaignStart::from_stage(stage, 0, 1, Default::default()).unwrap(),
            primary_houses: vec!["Alpha".into(); 2],
            map_source: LoadedMapSource::LegacyFallback {
                label: stage.map.clone(),
            },
            map_name: stage.map.clone(),
            map_effective_digest: room.effective_map_digest().to_owned(),
            local_source: room.source("Host"),
            game_speed: 3,
        };
        session.freeze_network_start(19, Some(start)).unwrap();
        session.set_network_room_return(room_return(None));
        (session, room)
    }

    fn room_return(campaign: Option<CampaignResume>) -> NetworkRoomReturn {
        NetworkRoomReturn::Wol {
            dropships: false,
            cooperative: None,
            campaign: campaign.map(Box::new),
        }
    }

    /// The match's own connection tells whether it began, and so whether the
    /// room comes back on its mission. A player on the way back to a match has
    /// begun it before, even if this game never got as far.
    #[test]
    fn only_a_mission_that_nobody_began_stays_in_the_room() {
        // A one-player match begins with the first frame it exchanges.
        let live = |plays: bool| {
            let transport = super::super::tests::service().transport.take().unwrap();
            let rate = NonZeroU32::new(5).unwrap();
            let agreement =
                StartupAgreement::new([(0, 0)], [0], 1, 10, 30, rate, 0, 0, "", "").unwrap();
            let mode = LiveCommandMode::Lan;
            let mut live =
                LiveCommandSession::new(agreement, transport, 0, 1, rate, mode, None).unwrap();
            if plays {
                let frame = NetworkQueueContext {
                    frame: 0,
                    checksum: 0,
                };
                let mut sim = Simulation::new();
                let pass = live
                    .poll(&mut sim.network_command_queues(), frame, 10, 100, 1600, 0)
                    .unwrap();
                assert_eq!(pass, NetworkQueuePass::SkipDispatch);
            }
            assert_eq!(live.startup_pending(), !plays);
            live
        };
        for (case, mut live, returning, stays) in [
            ("a load that failed", None, false, true),
            ("a start nobody released", Some(live(false)), false, true),
            ("a mission under way", Some(live(true)), false, false),
            ("a way back that failed", None, true, false),
        ] {
            let (mut session, room) = loading_campaign();
            let mut service = Some(super::super::tests::service());
            if returning {
                super::super::mark_online_restore(service.as_mut()).unwrap();
            }
            let _ = return_transport(
                &SimHost::without_drivers_for_test(),
                &mut live,
                &mut NetworkQualityStats::default(),
                &mut session,
                &mut service,
            );
            session.return_to_network_lobby().unwrap();
            let campaign = stays.then_some(CampaignResume { room, voted: false });
            assert_eq!(
                session.take_network_room_return(),
                room_return(campaign),
                "{case}"
            );
        }
    }
}
