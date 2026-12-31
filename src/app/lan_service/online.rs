//! Admission without discovery: the online control plane's transport handoff,
//! direct spawn launches and their derived admissions, and the online relay,
//! latency, restore and start-timing queries on the same service.

use crate::app::match_runtime::session::{MatchSession, NetworkReturnContext, WayBack};
use crate::net::lan_messages::{LanMessage, LanNamedMessage, SessionScope};
use crate::net::live_commands::LiveCommandSession;
use crate::net::reliable::{LanConnectionConfig, LanConnections, RetryTiming};
use crate::net::udp::{LanUdpTransport, UdpBindConfig};
use std::net::{Ipv4Addr, SocketAddr};

use super::{
    LOBBY_RETRY_TIMING, LanService, PeerAdmission, PeerAdmissionRecord, local_name_or,
    online_retirement_pending,
};

/// The online control plane admits identity and the immutable roster. Once
/// its UDP probe has completed, transfer that same socket/session owner to
/// the shared loading/gameplay service. No synthetic connection succeeds here.
pub fn install_online_transport(
    lan_service: &mut Option<LanService>,
    live_network: Option<&LiveCommandSession>,
    session: &mut MatchSession,
    transport: LanUdpTransport,
    host_name: &str,
    build_version: String,
) -> anyhow::Result<()> {
    anyhow::ensure!(
        !online_retirement_pending(lan_service.as_ref()),
        "Waiting to confirm departure from the previous online match."
    );
    anyhow::ensure!(
        live_network.is_none(),
        "a match already owns its transport"
    );
    anyhow::ensure!(
        session.network_return_context() == Some(NetworkReturnContext::Wol),
        "online transport requires an online visit"
    );
    let launch = session
        .network_setup()
        .ok_or_else(|| anyhow::anyhow!("online transport requires an admitted roster"))?;
    anyhow::ensure!(
        transport.relay_ready(),
        "relay has not completed its UDP probe"
    );
    // A watcher has no source of its own: it stands in the seat of the
    // player it follows (relay README "Watchers").
    let watching = transport.relay_watch_delay().is_some();
    anyhow::ensure!(
        watching || transport.relay_source().map(usize::from) == Some(launch.local_player_index),
        "relay identity differs from the admitted local participant"
    );
    for source in 0..launch.humans.len() {
        let endpoint = crate::net::udp::relay_peer_endpoint(u8::try_from(source)?)?;
        anyhow::ensure!(
            session.network_endpoint(source) == Some(endpoint),
            "online participant {source} has no matching relay identity"
        );
    }
    let host_source = launch
        .humans
        .iter()
        .position(|human| human.name == host_name)
        .ok_or_else(|| anyhow::anyhow!("online host is outside the admitted roster"))?;
    let host_endpoint = session
        .network_endpoint(host_source)
        .ok_or_else(|| anyhow::anyhow!("online host has no admitted endpoint"))?;
    if watching {
        session.admit_local_network_watcher(transport.primary_addr()?)?;
    }
    let mut service = LanService::with_transport(transport, build_version);
    // The setup dialog is discarded before loading. Retain the same admitted
    // host binding as LAN so timing authority survives that handoff.
    service.admitted_host = Some((host_name.to_owned(), host_endpoint));
    *lan_service = Some(service);
    Ok(())
}

/// The admission every participant of a direct spawn derives from the same
/// launch (docs/en/spawn.md), in place of discovery and join/confirm: a shared
/// setup scope, one join/admission nonce pair per source, and the bound
/// remote sources. Only the local index differs between participants.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectAdmission {
    pub(super) scope: SessionScope,
    /// The local source's pair, as carried by its control proofs.
    pub(super) local: PeerAdmission,
    /// Source 0's name and endpoint; `None` at the host itself.
    pub(super) host: Option<(String, SocketAddr)>,
    /// Every remote source: endpoint, name and that source's nonce pair.
    pub(super) peers: Vec<(SocketAddr, String, PeerAdmission)>,
}

impl DirectAdmission {
    /// `map` is the launcher's map file: participants keep it in their own
    /// directories, so its bytes, not its resolved path, are shared.
    pub fn derive(
        launch: &crate::skirmish_launch::SkirmishLaunchSession,
        seed: u32,
        peers: &[Option<SocketAddr>],
        map: &[u8],
    ) -> anyhow::Result<Self> {
        anyhow::ensure!(
            peers.len() == launch.humans.len()
                && launch.humans.len() >= 2
                && peers
                    .iter()
                    .enumerate()
                    .all(|(source, peer)| peer.is_none() == (source == launch.local_player_index)),
            "direct endpoints do not match the launch roster"
        );
        // Hash the launch every participant shares, so a different map,
        // option or roster can never enter another participant's scope. It
        // also holds each player's own Terrain Deformation and Superweapon
        // Limit (`start_spawn_session`, which leaves the Building Production
        // Queue off), so players whose Options rules differ never share one
        // either.
        let mut shared = launch.clone();
        shared.local_player_index = 0;
        shared.selected_map_file = None;
        let mut digest = crate::util::sha256::Sha256::new();
        digest.update(b"VERA20k direct spawn\0");
        digest.update(&seed.to_le_bytes());
        let mut map_digest = crate::util::sha256::Sha256::new();
        map_digest.update(map);
        digest.update(&map_digest.finalize());
        digest.update(&serde_json::to_vec(&shared)?);
        let root = digest.finalize();
        let nonce = |label: &[u8], source: usize| {
            let mut digest = crate::util::sha256::Sha256::new();
            digest.update(&root);
            digest.update(label);
            digest.update(&(source as u32).to_le_bytes());
            let mut nonce = [0; 16];
            nonce.copy_from_slice(&digest.finalize()[..16]);
            // A zero nonce means "none" to the join owners.
            nonce[0] |= 1;
            nonce
        };
        let identity = |source| PeerAdmission {
            join_nonce: nonce(b"join", source),
            admission_nonce: nonce(b"admission", source),
        };
        let mut epoch = [0; 16];
        epoch.copy_from_slice(&root[..16]);
        epoch[0] |= 1;
        let remote = peers
            .iter()
            .enumerate()
            .filter_map(|(source, peer)| {
                Some((
                    *peer.as_ref()?,
                    launch.humans[source].name.clone(),
                    identity(source),
                ))
            })
            .collect();
        Ok(Self {
            // The first published revision; maps::poll never serves a
            // preadmitted service's scope.
            scope: SessionScope { epoch, revision: 1 },
            local: identity(launch.local_player_index),
            host: (launch.local_player_index != 0)
                .then(|| peers[0].map(|endpoint| (launch.humans[0].name.clone(), endpoint)))
                .flatten(),
            peers: remote,
        })
    }
}

impl LanService {
    /// A direct spawn's service: the LAN socket on the launcher's port with
    /// every participant already admitted. The alternate receive socket
    /// (retail 1236) carries no VERA traffic, so it takes an ephemeral port
    /// and never collides with another local participant.
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub fn open_direct(
        local_port: u16,
        admission: &DirectAdmission,
        build_version: String,
    ) -> std::io::Result<Self> {
        let transport = LanUdpTransport::bind(
            UdpBindConfig {
                primary: SocketAddr::from((Ipv4Addr::UNSPECIFIED, local_port)),
                alternate: SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)),
            },
            LanConnections::new(LanConnectionConfig::default(), LOBBY_RETRY_TIMING),
        )?;
        let mut service = Self::with_transport(transport, build_version);
        service.adopt_direct_admission(admission);
        Ok(service)
    }

    /// The setup state a completed discovery/join/confirm would have left.
    pub fn adopt_direct_admission(&mut self, admission: &DirectAdmission) {
        self.preadmitted = true;
        self.force_presence = true;
        self.setup_scope = Some(admission.scope);
        self.join_nonce = Some(admission.local.join_nonce);
        self.admission_nonce = Some(admission.local.admission_nonce);
        self.admitted_host = admission.host.clone();
        self.peer_admissions = admission
            .peers
            .iter()
            .map(|(endpoint, name, identity)| {
                (
                    *endpoint,
                    PeerAdmissionRecord::project(None, name.clone(), *identity),
                )
            })
            .collect();
    }

    /// The host may send GO once every guest's keepalive has arrived: each
    /// one is running and has admitted this host.
    pub fn direct_peers_heard(&self) -> bool {
        self.preadmitted
            && self
                .peer_admissions
                .values()
                .all(|record| record.heartbeat_sequence.is_some())
    }
}

pub fn begin_online_latency_probe(
    lan_service: Option<&mut LanService>,
    session: &MatchSession,
) -> anyhow::Result<()> {
    let launch = session
        .network_setup()
        .ok_or_else(|| anyhow::anyhow!("latency probe requires an admitted roster"))?;
    let sources = (0..launch.humans.len())
        .filter(|source| *source != launch.local_player_index)
        .map(u8::try_from)
        .collect::<Result<Vec<_>, _>>()?;
    lan_service
        .and_then(|service| service.transport.as_mut())
        .ok_or_else(|| anyhow::anyhow!("latency probe has no transport"))?
        .begin_relay_peer_probes(&sources)?;
    Ok(())
}

pub fn online_peer_round_trips(lan_service: Option<&LanService>) -> Option<Vec<(u8, u32)>> {
    lan_service?
        .transport
        .as_ref()?
        .relay_peer_round_trips()
}

pub fn has_online_relay_route(
    lan_service: Option<&LanService>,
    live_network: Option<&LiveCommandSession>,
) -> bool {
    if let Some(live) = live_network {
        return live.relay_expires().is_some();
    }
    lan_service
        .and_then(|service| service.transport.as_ref())
        .is_some_and(|transport| transport.relay_expires().is_some())
}

/// This game holds an online match that has not begun on it: it loads the
/// match, waits for the others, or is still leaving.
pub fn online_start_pending(
    lan_service: Option<&LanService>,
    live_network: Option<&LiveCommandSession>,
) -> bool {
    match live_network {
        Some(live) => live.uses_sequenced_lockstep() && live.startup_pending(),
        None => has_online_relay_route(lan_service, None),
    }
}

pub fn renew_online_relay(
    lan_service: Option<&mut LanService>,
    live_network: Option<&mut LiveCommandSession>,
    address: SocketAddr,
    ticket: &[u8],
    key: [u8; 32],
    payload_key: [u8; 32],
) -> anyhow::Result<()> {
    if let Some(live) = live_network {
        return Ok(live.renew_relay(address, ticket, key, payload_key)?);
    }
    let transport = lan_service
        .and_then(|service| service.transport.as_mut())
        .ok_or_else(|| anyhow::anyhow!("online renewal has no admitted route"))?;
    Ok(transport.renew_relay(address, ticket, key, payload_key)?)
}

/// The installed online transport returns to a match under way.
pub fn mark_online_restore(lan_service: Option<&mut LanService>) -> anyhow::Result<()> {
    lan_service
        .ok_or_else(|| anyhow::anyhow!("online restore has no transport"))?
        .online_restore = true;
    Ok(())
}

/// Whether this process is returning to a match the others are already playing.
pub fn online_restore(lan_service: Option<&LanService>) -> bool {
    lan_service.is_some_and(|service| service.online_restore)
}

/// The admitted match cannot begin on this game. The other players hear it
/// now, and the relay that this player left: together they end the start for
/// everybody within seconds, rather than once the relay's or a loading
/// screen's patience ends. A player on the way back to a match keeps the
/// seat, and nobody waits for a watcher. A LAN room has no relay to leave.
pub fn leave_failed_start(lan_service: Option<&mut LanService>, session: &MatchSession) {
    if online_restore(lan_service.as_deref()) {
        return;
    }
    if let (Some(transport), Some(farewell)) = (player_route(lan_service), farewell(session)) {
        transport.abandon_start(farewell.as_bytes());
    }
}

/// The game closes and has not begun its online match. To the others that is a
/// failed start ([`leave_failed_start`]), and if they have begun already, the
/// relay ends only this player's part in it.
///
/// A player on the way back to a match gives up the seat as well: the lobby
/// lets nobody return after this game's `finish`, so the seat would only stand
/// idle. The others hear of it from the relay alone, as a farewell would also
/// end the load of a slow player whom a running match still waits for. Where
/// the computer plays on for a player who leaves, the lobby does let them
/// return, and they keep the seat ([`WayBack::Kept`]).
///
/// A game that lost its graphics device (`gpu_lost`) says nothing, as later in
/// a match: its player can come back.
pub fn leave_closed_start(
    gpu_lost: bool,
    lan_service: Option<&mut LanService>,
    live_network: Option<&mut LiveCommandSession>,
    session: &MatchSession,
) {
    if gpu_lost {
        return;
    }
    if session.way_back() == WayBack::Kept {
        if let Some(transport) = player_route(lan_service) {
            transport.drop_relay();
        }
        return;
    }
    if let Some(live) = live_network {
        if let Some(farewell) = farewell(session) {
            live.abandon_start(farewell.as_bytes());
        }
    } else if !online_restore(lan_service.as_deref()) {
        leave_failed_start(lan_service, session);
    } else if let Some(transport) = player_route(lan_service) {
        transport.leave_relay();
    }
}

/// What tells the other players that this one leaves the start.
fn farewell(session: &MatchSession) -> Option<LanMessage> {
    LanMessage::named(LanNamedMessage::Departure, &local_name_or(session, ""))
        .inspect_err(|error| log::error!("Could not tell the others of a failed start: {error}"))
        .ok()
}

/// This player's relay route while no live match holds it. A watcher and a LAN
/// room have none.
fn player_route(lan_service: Option<&mut LanService>) -> Option<&mut LanUdpTransport> {
    lan_service?.transport.as_mut().filter(|transport| {
        transport.relay_source().is_some() && transport.relay_watch_delay().is_none()
    })
}

/// Apply the same agreed timing vector on every client before freezing the
/// start. Native794F6F's outputs stay with their existing session/transport
/// owners; construction of private channels later inherits this retry policy.
pub fn apply_online_timing(
    lan_service: Option<&mut LanService>,
    session: &mut MatchSession,
    pings: &[i32],
) -> anyhow::Result<()> {
    let count = session
        .network_setup()
        .ok_or_else(|| anyhow::anyhow!("online timing has no roster"))?
        .humans
        .len();
    anyhow::ensure!(
        pings.len() == count && pings.iter().all(|ping| (0..=30000).contains(ping)),
        "online timing vector does not match the admitted roster"
    );
    let host = session.host();
    let timing = session.prepare_wol_timing(pings.iter().copied(), host)?;
    let service = lan_service.ok_or_else(|| anyhow::anyhow!("online timing has no transport"))?;
    let transport = service
        .transport
        .as_mut()
        .ok_or_else(|| anyhow::anyhow!("online transport already moved to gameplay"))?;
    if let Some(retry) = timing.set_timing {
        // IPXManager::SetTiming540C60 stores the defaults, updates every
        // private channel, and (true at795114) its primary global channel.
        transport.set_retry_timing(
            RetryTiming {
                retry_delta: retry.retry_delta as u32,
                max_retries: retry.max_retries as u32,
                timeout: retry.timeout as u32,
            },
            retry.apply_to_connections,
        );
    }
    service.online_timing = Some(timing);
    Ok(())
}

#[cfg(all(test, tests_app_services))]
mod tests {
    use super::super::{poll_online_retirement, tests::launch};
    use super::*;
    use crate::net::udp::{relay_peer_endpoint, test_support::ServedRelay};

    const NAMES: [&str; 3] = ["Host", "Guest", "Third"];

    /// The players of an online match that a relay has let in and that their
    /// games now load.
    struct LoadingMatch {
        relay: ServedRelay,
        players: Vec<(Option<LanService>, MatchSession)>,
        tick: u32,
    }

    impl LoadingMatch {
        fn of(count: usize) -> Self {
            let mut relay = ServedRelay::new();
            let bind = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
            let mut transports: Vec<_> = (0..count)
                .map(|_| {
                    let connections =
                        LanConnections::new(LanConnectionConfig::default(), LOBBY_RETRY_TIMING);
                    let config = UdpBindConfig {
                        primary: bind,
                        alternate: bind,
                    };
                    LanUdpTransport::bind(config, connections).unwrap()
                })
                .collect();
            for (source, transport) in (0..).zip(&mut transports) {
                relay.invite(transport, source);
            }
            let mut tick = 0;
            while !transports.iter().all(LanUdpTransport::relay_ready) {
                assert!(tick < 100, "the relay did not let the players in");
                for transport in &mut transports {
                    transport.service(tick);
                }
                relay.serve();
                tick += 1;
            }
            let players = transports
                .into_iter()
                .enumerate()
                .map(|(local, transport)| {
                    let mut session = Self::session(count, local);
                    let mut service = None;
                    install_online_transport(
                        &mut service,
                        None,
                        &mut session,
                        transport,
                        NAMES[0],
                        "test".into(),
                    )
                    .unwrap();
                    session.prepare_wol_timing(vec![0; count], false).unwrap();
                    session.freeze_network_start(77, None).unwrap();
                    (service, session)
                })
                .collect();
            Self {
                relay,
                players,
                tick,
            }
        }

        /// Player `local`'s side of a match of `count`.
        fn session(count: usize, local: usize) -> MatchSession {
            let mut launch = launch();
            if count == 3 {
                let mut third = launch.humans[1].clone();
                third.name = NAMES[2].into();
                third.raw_slot_index = Some(2);
                third.slot.color_index = 3;
                third.slot.start_position =
                    crate::skirmish_launch::LaunchStartPosition::Position(3);
                launch.humans.push(third);
            }
            launch.local_player_index = local;
            let mut session = MatchSession::default();
            session.enter_network(NetworkReturnContext::Wol);
            session
                .accept_network_setup(launch, local == 0, None, false)
                .unwrap();
            for (source, name) in (0..).zip(&NAMES[..count]) {
                session
                    .bind_network_endpoint(name, relay_peer_endpoint(source).unwrap())
                    .unwrap();
            }
            session
        }

        fn step(&mut self) {
            // A game that has nothing left to say closed its visit at once.
            for service in self.players.iter_mut().flat_map(|(service, _)| service) {
                service.transport.as_mut().unwrap().service(self.tick);
            }
            self.relay.serve();
            self.tick += 1;
        }

        /// Player 1 closes the game. One that a launcher started leaves with
        /// this step alone. One from the game's own menus then closes its
        /// online visit too, which must not take back what the first step says.
        fn close(&mut self, own_menus: bool) {
            let (service, session) = &mut self.players[1];
            leave_closed_start(false, service.as_mut(), None, session);
            if own_menus {
                super::super::close(service, None, session, NAMES[1]);
            }
        }

        /// Whose departure ends `player`'s load within half a second.
        fn departed(&mut self, player: usize) -> Option<usize> {
            (0..32).find_map(|_| {
                self.step();
                let (service, session) = &mut self.players[player];
                let service = service.as_mut().unwrap();
                let incoming = service.pop_online_received(true)?;
                let message = LanMessage::decode(&incoming.payload).unwrap();
                service
                    .loading_departure_source(session, incoming.source, &message)
                    .unwrap()
            })
        }

        /// The hidden game of player 1 waits until the relay has heard the
        /// Leave and let the player go.
        fn relay_lets_go(&mut self) {
            let leaves = |game: &Self| {
                let transport = game.players[1].0.as_ref().unwrap().transport.as_ref();
                transport.unwrap().relay_retirement_pending()
            };
            assert!(online_retirement_pending(self.players[1].0.as_ref()));
            while leaves(self) {
                assert!(self.tick < 200, "the relay did not let the player go");
                self.step();
            }
            poll_online_retirement(&mut self.players[1].0);
            assert!(!online_retirement_pending(self.players[1].0.as_ref()));
        }
    }

    /// Closing the game while it loads ends the others' load at once.
    #[test]
    fn a_game_closed_while_it_loads_ends_the_others_load() {
        for (count, own_menus) in [(2, false), (2, true), (3, false), (3, true)] {
            let case = format!("{count} players, own menus {own_menus}");
            let mut game = LoadingMatch::of(count);
            let pending = online_start_pending(game.players[1].0.as_ref(), None);
            assert!(pending, "{case}");
            game.close(own_menus);
            for other in (0..count).filter(|&player| player != 1) {
                assert_eq!(game.departed(other), Some(1), "{case}");
            }
            game.relay_lets_go();
        }
    }

    /// A player who came back after a crash and closes the second load leaves
    /// the relay, but ends nobody else's load: a slow player may still load a
    /// match that the others play. A second load that fails keeps the seat for
    /// as long as its game stays open.
    #[test]
    fn a_returning_player_who_closes_the_game_leaves_the_others_load_alone() {
        for own_menus in [false, true] {
            let mut game = LoadingMatch::of(3);
            let (service, session) = &mut game.players[1];
            mark_online_restore(service.as_mut()).unwrap();
            leave_failed_start(service.as_mut(), session);
            assert!(!online_retirement_pending(service.as_ref()));

            game.close(own_menus);
            assert!(online_retirement_pending(game.players[1].0.as_ref()));
            assert_eq!([0, 2].map(|other| game.departed(other)), [None, None]);
            poll_online_retirement(&mut game.players[1].0);
            assert!(!online_retirement_pending(game.players[1].0.as_ref()));
        }
    }

    /// Where the computer plays on for a player who leaves, one who closes
    /// the game on the way back keeps the seat too, whatever ends the game's
    /// online visit after that.
    #[test]
    fn a_player_who_can_return_again_keeps_the_seat() {
        for own_menus in [false, true] {
            let mut game = LoadingMatch::of(3);
            let (service, session) = &mut game.players[1];
            mark_online_restore(service.as_mut()).unwrap();
            session.set_way_back(WayBack::Kept);
            game.close(own_menus);
            assert!(!online_retirement_pending(game.players[1].0.as_ref()));
            assert_eq!([0, 2].map(|other| game.departed(other)), [None, None]);
        }
    }

    /// A lost graphics device closes the game too, but its player can come
    /// back, so nobody hears a word.
    #[test]
    fn a_lost_graphics_device_keeps_the_seat_of_a_loading_player() {
        let mut game = LoadingMatch::of(3);
        let (service, session) = &mut game.players[1];
        leave_closed_start(true, service.as_mut(), None, session);
        assert!(!online_retirement_pending(service.as_ref()));
        assert_eq!([0, 2].map(|other| game.departed(other)), [None, None]);
    }
}
