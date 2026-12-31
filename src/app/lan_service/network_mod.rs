//! A network mod is available for the visit, active for a single room.
//! Only a host requesting an invite or a confirmed Direct Connect starts it.

use super::{GlobalDestination, LanService, WasmNetTransportBridge, endpoint_id};
use crate::assets::mod_definition::NetTransportDecl;
use crate::net::udp::{DEFAULT_ALTERNATE_PORT, is_virtual_net_addr};
use crate::util::{content_crypt, file_system};
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::{Arc, mpsc::Receiver};
use std::time::{Duration, Instant};
use vera20k_wasm_net::{NetTransportHandle, NetTransportStatus, policy};

// Separate from the worker's linear memory limit. Allow large Go modules
// while bounding both the input and a read that races a growing file.
const MAX_MODULE_BYTES: u64 = 64 * 1024 * 1024;
// Match the cold-start allowance in the live two-peer test.
const HOST_START_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Notice {
    Offer,
    Preparing,
    Ready,
    Failed,
    InUse,
}

enum Worker {
    Host(NetTransportHandle, Instant),
    Guest(NetTransportHandle),
}

pub(super) struct NetworkMod {
    decl: NetTransportDecl,
    directory: PathBuf,
    worker: Option<Worker>,
    announced: Option<Notice>,
}

fn valid_address(address: &str) -> bool {
    !address.is_empty()
        && address.len() <= policy::MAX_SHARE_ADDRESS_BYTES
        && address.trim() == address
        && !address.chars().any(char::is_control)
}

impl NetworkMod {
    fn open(&self) -> Option<NetTransportHandle> {
        self.decl.validate().ok()?;
        let mut path = None;
        for entry in file_system::read_dir(&self.directory).ok()? {
            let entry = entry.ok()?;
            if entry
                .file_name()
                .eq_ignore_ascii_case(std::ffi::OsStr::new(&self.decl.module))
            {
                if path.is_some() {
                    return None;
                }
                path = Some(entry.path());
            }
        }
        let file = file_system::regular_file(&path?).ok()?;
        let bytes = content_crypt::read_file_bounded(file, MAX_MODULE_BYTES).ok()?;
        NetTransportHandle::spawn(bytes, policy::NetPolicy::default()).ok()
    }

    // An error reported by a mod can contain an invite, address or local path.
    // Only our own status text goes in room messages.
    fn text(&self, notice: Notice) -> String {
        let key = match notice {
            Notice::Offer => "VERA:LanModOffer",
            Notice::Preparing => "VERA:LanModPreparing",
            Notice::Ready => "VERA:LanModReady",
            Notice::Failed => "VERA:LanModFailed",
            Notice::InUse => "VERA:LanModInUse",
        };
        crate::i18n::tr_fill(key, &[("name", &self.decl.name)])
    }

    // Do not keep a second copy of an invitation. A new room, failure or
    // worker exit invalidates a previously published address immediately.
    pub(super) fn share_address(&self, room: &LanService) -> Option<String> {
        self.invitation(room).ok()
    }

    fn invitation(&self, room: &LanService) -> Result<String, Notice> {
        // A physical guest can join after a host has prepared an invite.
        // The room cannot seat a virtual guest alongside a physical one.
        if matches!(self.worker, Some(Worker::Host(..)))
            && room
                .peer_admissions
                .keys()
                .copied()
                .chain(room.pending_admissions.iter().map(|entry| entry.endpoint))
                .any(|endpoint| !is_virtual_net_addr(endpoint))
        {
            return Err(Notice::InUse);
        }
        match &self.worker {
            Some(Worker::Host(handle, deadline)) => match handle.status() {
                NetTransportStatus::Ready { share_address } if valid_address(&share_address) => {
                    Ok(share_address)
                }
                NetTransportStatus::Bootstrapping if Instant::now() < *deadline => {
                    Err(Notice::Preparing)
                }
                _ => Err(Notice::Failed),
            },
            Some(Worker::Guest(_)) => Err(Notice::InUse),
            None => Err(Notice::Offer),
        }
    }
}

impl LanService {
    /// Keep metadata for Direct Connect and later retries. No file is opened
    /// and the physical LAN route is unchanged.
    pub fn register_network_mod(&mut self, module: Option<(NetTransportDecl, PathBuf)>) {
        self.stop_network_mod();
        self.network_mod = module.map(|(decl, directory)| NetworkMod {
            decl,
            directory,
            worker: None,
            announced: None,
        });
    }

    fn forget_changed_route(&mut self) {
        if self.games.iter().any(|game| {
            is_virtual_net_addr(game.endpoint)
                && self.selected_game == Some(endpoint_id(game.endpoint))
        }) {
            self.selected_game = None;
        }
        let previous = (self.games.len(), self.observed_participants.len());
        self.games
            .retain(|game| !is_virtual_net_addr(game.endpoint));
        self.observed_participants
            .retain(|row| !is_virtual_net_addr(row.endpoint));
        self.refresh_discovery_rows |=
            previous != (self.games.len(), self.observed_participants.len());
        self.pending_setup.retain(|(_, destination)| {
            !matches!(destination, GlobalDestination::Direct { endpoint, .. } if is_virtual_net_addr(*endpoint))
        });
    }

    pub fn stop_network_mod(&mut self) {
        let Some(module) = self.network_mod.as_mut() else {
            return;
        };
        module.announced = None;
        if module.worker.is_some()
            && let Some(udp) = self.transport.as_mut()
        {
            udp.detach_virtual_bridge();
            module.worker = None;
            self.forget_changed_route();
        }
    }

    fn attach_worker(&mut self, worker: Worker) -> Option<()> {
        let handle = match &worker {
            Worker::Host(handle, _) | Worker::Guest(handle) => handle,
        };
        let bridge = Arc::new(WasmNetTransportBridge(handle.io()));
        self.transport.as_mut()?.attach_virtual_bridge(bridge);
        self.network_mod.as_mut()?.worker = Some(worker);
        self.forget_changed_route();
        Some(())
    }

    fn route_in_use(&self) -> bool {
        self.preadmitted
            || self.transport.is_none()
            || self.departure.is_some()
            || self.pending_host.is_some()
            || self.admitted_host.is_some()
            || !self.peer_admissions.is_empty()
            || !self.pending_admissions.is_empty()
    }

    pub fn connect_transport(
        &mut self,
        address: String,
    ) -> Option<Receiver<Result<Ipv4Addr, String>>> {
        if !valid_address(&address) || self.route_in_use() {
            return None;
        }
        self.stop_network_mod();
        let handle = self.network_mod.as_ref()?.open()?;
        let reply = handle.connect(address).ok()?;
        self.attach_worker(Worker::Guest(handle))?;
        Some(reply)
    }

    pub(super) fn start_host_mod(&mut self, port: u16) -> Option<()> {
        if self.route_in_use() {
            return None;
        }
        self.stop_network_mod();
        let handle = self.network_mod.as_ref()?.open()?;
        handle.start_host(port, DEFAULT_ALTERNATE_PORT).ok()?;
        self.attach_worker(Worker::Host(handle, Instant::now() + HOST_START_TIMEOUT))
    }

    pub fn take_transport_notice(&mut self) -> Option<String> {
        let module = self.network_mod.as_ref()?;
        let notice = match module.invitation(self) {
            Ok(_) => Notice::Ready,
            Err(Notice::InUse) if matches!(module.worker, Some(Worker::Guest(_))) => return None,
            Err(Notice::Offer) if module.announced.is_some() => return None,
            Err(notice) => notice,
        };
        // An unused, failed bridge must no longer intercept LAN traffic.
        // Never change the route underneath an admitted or joining player.
        if notice == Notice::Failed && !self.route_in_use() {
            self.stop_network_mod();
        }
        let module = self.network_mod.as_mut()?;
        if module.announced.replace(notice) == Some(notice) {
            return None;
        }
        Some(module.text(notice))
    }

    /// The host explicitly pressed Copy Address. The first request prepares
    /// the invite. Only another button press may write to the clipboard.
    pub fn address_for_clipboard(&mut self) -> Result<String, String> {
        let Some(module) = self.network_mod.as_ref() else {
            return self
                .lan_share_address()
                .ok_or_else(|| crate::i18n::tr("VERA:ClipboardUnavailable"));
        };
        let status = match module.invitation(self) {
            Ok(address) => return Ok(address),
            Err(Notice::Offer) if module.announced.is_none() => Notice::Offer,
            Err(Notice::Offer | Notice::Failed) if self.route_in_use() => Notice::InUse,
            Err(Notice::Offer | Notice::Failed) => {
                let port = self.transport.as_ref().and_then(|t| t.primary_port());
                if port.and_then(|port| self.start_host_mod(port)).is_some() {
                    Notice::Preparing
                } else {
                    Notice::Failed
                }
            }
            Err(other) => other,
        };
        let Some(module) = self.network_mod.as_mut() else {
            return Err(crate::i18n::tr("VERA:ClipboardUnavailable"));
        };
        module.announced = Some(status);
        Err(module.text(status))
    }
}

#[cfg(all(
    test,
    tests_app_services,
    not(any(target_os = "wasi", target_os = "horizon"))
))]
mod tests {
    use super::*;
    use crate::app::lan_service::tests::service;
    use std::net::SocketAddr;

    fn register(lan: &mut LanService, dir: &std::path::Path) {
        let decl = NetTransportDecl {
            name: "Overlay".into(),
            module: "net.wasm".into(),
            address_prefix: Some("ov".into()),
        };
        lan.register_network_mod(Some((decl, dir.to_path_buf())));
    }

    // This fixture has no socket imports. A second command makes it withdraw
    // the invitation with a diagnostic that must stay out of the room.
    fn module() -> Vec<u8> {
        wat::parse_str(r#"(module
            (import "vera:net@1.0" "net_set_share_address" (func $share (param i32 i32) (result i32)))
            (import "vera:net@1.0" "net_report_status" (func $report (param i32 i32 i32) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 0) "ovINVITE")
            (func (export "vera_net_host_start") (param i32 i32) (result i32)
                (call $share (i32.const 0) (i32.const 8)))
            (func (export "vera_net_alloc") (param i32) (result i32) (i32.const 64))
            (func (export "vera_net_connect") (param i32 i32) (result i32)
                (drop (call $report (i32.const -1) (i32.const 0) (i32.const 8)))
                (i32.const 0x0ac80001))
        )"#).unwrap()
    }

    #[test]
    fn opening_lan_is_inert_and_a_new_room_needs_a_new_invitation() {
        let dir = tempfile::tempdir().unwrap();
        let mut lan = service();
        register(&mut lan, dir.path());
        assert!(!lan.has_virtual_bridge());
        assert!(lan.lan_share_address().is_none());
        // A request made before the first room notice can only show the offer.
        let offer = lan.address_for_clipboard().unwrap_err();
        assert!(offer.contains("Overlay"));
        assert!(!lan.has_virtual_bridge());
        // Only now install the module. Registration alone cannot have loaded it.
        std::fs::write(dir.path().join("Net.WASM"), module()).unwrap();
        assert!(lan.address_for_clipboard().is_err());
        assert!(lan.has_virtual_bridge());
        let deadline = Instant::now() + Duration::from_secs(10);
        while lan.lan_share_address().is_none() {
            assert!(
                Instant::now() < deadline,
                "the module did not publish an invite"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(lan.address_for_clipboard().unwrap(), "ovINVITE");
        assert!(!lan.take_transport_notice().unwrap().contains("ovINVITE"));
        assert!(lan.take_transport_notice().is_none());
        let Some(Worker::Host(worker, _)) = &lan.network_mod.as_ref().unwrap().worker else {
            panic!("expected a host");
        };
        worker
            .connect("ovTEST".into())
            .unwrap()
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .unwrap();
        assert!(lan.lan_share_address().is_none());
        let error = lan.take_transport_notice().unwrap();
        assert!(error.contains("Overlay") && !error.contains("ovINVITE"));
        assert!(!lan.has_virtual_bridge());
        assert!(lan.take_transport_notice().is_none());
        lan.clear_setup();
        assert!(!lan.has_virtual_bridge());
        assert!(lan.lan_share_address().is_none());
        assert_eq!(lan.take_transport_notice(), Some(offer));
        assert!(!lan.has_virtual_bridge());
    }

    #[test]
    fn invites_follow_the_admitted_route_and_expire_unanswered_offers() {
        use crate::net::lan_messages::{
            LanCompatibility, LanJoinRequest, LanMessage, LanVersionInterval,
        };

        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("net.wasm"), module()).unwrap();
        let mut lan = service();
        register(&mut lan, dir.path());
        assert!(lan.take_transport_notice().is_some());
        assert!(lan.address_for_clipboard().is_err());
        let deadline = Instant::now() + Duration::from_secs(10);
        while lan.lan_share_address().is_none() {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        let ready = lan.take_transport_notice().unwrap();
        let physical = SocketAddr::from(([192, 168, 1, 2], 1234));
        let proof = lan.control_proof().unwrap();
        let request = LanMessage::join_request(
            "Guest",
            &[],
            LanJoinRequest {
                country: 0,
                color: 1,
                version: LanVersionInterval::RETAIL,
                observer_request: 0,
                compatibility: LanCompatibility {
                    field_0x43: 1,
                    field_0x47: 2,
                    field_0x4b: 3,
                    field_0x4f: 4,
                },
            },
        )
        .unwrap()
        .with_session_proof(&proof)
        .unwrap();
        lan.join_offer(physical, &request, 10).unwrap();
        assert!(lan.address_for_clipboard().is_err());
        lan.expire_discovery(609);
        assert!(lan.lan_share_address().is_none());
        lan.expire_discovery(610);
        assert_eq!(lan.take_transport_notice(), Some(ready.clone()));
        for peer in [physical, "[::1]:1234".parse().unwrap()] {
            lan.commit_peer_admission(peer, "Guest", &proof);
            assert_ne!(lan.take_transport_notice(), Some(ready.clone()));
            assert!(lan.lan_share_address().is_none());
            assert!(lan.address_for_clipboard().is_err());
            lan.remove_peer_admission(peer);
            assert_eq!(lan.take_transport_notice(), Some(ready.clone()));
        }
        let guest = SocketAddr::from(([10, 200, 0, 2], 1234));
        lan.commit_peer_admission(guest, "Guest", &proof);
        assert_eq!(lan.address_for_clipboard().unwrap(), "ovINVITE");
    }

    #[test]
    fn a_stalled_host_releases_its_route_and_can_retry() {
        let dir = tempfile::tempdir().unwrap();
        let mut lan = service();
        register(&mut lan, dir.path());
        std::fs::write(
            dir.path().join("net.wasm"),
            wat::parse_str("(module)").unwrap(),
        )
        .unwrap();
        assert!(lan.take_transport_notice().is_some());
        assert!(lan.address_for_clipboard().is_err());
        let Some(Worker::Host(_, deadline)) = &mut lan.network_mod.as_mut().unwrap().worker else {
            panic!("expected a host");
        };
        *deadline = Instant::now();
        assert!(lan.take_transport_notice().is_some());
        assert!(!lan.has_virtual_bridge());
        assert!(lan.address_for_clipboard().is_err());
        assert!(lan.has_virtual_bridge());
        lan.clear_setup();
        assert!(!lan.has_virtual_bridge());
    }

    #[test]
    fn guest_cancel_and_refusal_retire_only_the_remapped_subnet() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("net.wasm"), module()).unwrap();
        let mut lan = service();
        register(&mut lan, dir.path());
        for invalid in [
            "",
            " ",
            "a\nb",
            "a\0b",
            &"a".repeat(policy::MAX_SHARE_ADDRESS_BYTES + 1),
        ] {
            assert!(lan.connect_transport(invalid.into()).is_none());
            assert!(!lan.has_virtual_bridge());
        }
        let plain = SocketAddr::from(([192, 168, 1, 2], 1234));
        let virtual_peer = SocketAddr::from(([10, 200, 0, 1], 1234));
        lan.record_advertised_game(plain, "plain".into(), true, 0);
        lan.record_advertised_game(virtual_peer, "physical".into(), true, 0);
        lan.selected_game = Some(endpoint_id(virtual_peer));
        assert_eq!(lan.expire_discovery(0), (false, false));
        let reply = lan.connect_transport("ovINVITE".into()).unwrap();
        assert!(lan.has_virtual_bridge());
        assert!(lan.game_endpoint(endpoint_id(virtual_peer)).is_none());
        assert_eq!(lan.expire_discovery(1), (true, true));
        assert_eq!(lan.expire_discovery(2), (false, false));
        assert!(lan.selected_game.is_none());
        let ip = reply
            .recv_timeout(Duration::from_secs(10))
            .unwrap()
            .unwrap();
        assert_eq!(SocketAddr::from((ip, 1234)), virtual_peer);
        assert!(lan.lan_share_address().is_none());
        lan.begin_join_attempt(virtual_peer, [1; 16]);
        lan.record_advertised_game(virtual_peer, "virtual".into(), true, 0);
        for endpoint in [plain, virtual_peer] {
            lan.pending_setup
                .push_back((vec![1], GlobalDestination::direct(endpoint)));
        }
        lan.clear_pending_host();
        assert_eq!(lan.expire_discovery(3), (true, true));
        assert_eq!(lan.expire_discovery(4), (false, false));
        assert!(!lan.has_virtual_bridge());
        assert!(lan.game_endpoint(endpoint_id(virtual_peer)).is_none());
        assert_eq!(lan.game_endpoint(endpoint_id(plain)), Some(plain));
        assert_eq!(lan.pending_setup.len(), 1);
        assert_eq!(lan.pending_setup[0].1, GlobalDestination::direct(plain));
        let _pending = lan.connect_transport("ovINVITE".into()).unwrap();
        lan.record_observed_participant(
            virtual_peer,
            super::super::LanMessage::presence("Seen", 0, 1).unwrap(),
            4,
        );
        lan.stop_network_mod();
        assert_eq!(lan.expire_discovery(5), (true, true));
        assert!(lan.observed_participants.is_empty());
        assert!(!lan.has_virtual_bridge());
        assert!(lan.network_mod.as_ref().unwrap().worker.is_none());
    }

    #[test]
    fn existing_guests_and_ambiguous_modules_never_change_routes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("net.wasm");
        std::fs::write(&path, module()).unwrap();
        let mut lan = service();
        register(&mut lan, dir.path());
        let peer = SocketAddr::from(([10, 200, 0, 1], 1234));
        lan.commit_peer_admission(peer, "Guest", &lan.control_proof().unwrap());
        assert!(lan.take_transport_notice().is_some());
        assert!(lan.address_for_clipboard().is_err());
        assert!(!lan.has_virtual_bridge());
        assert!(lan.peer_admissions.contains_key(&peer));
        lan.clear_setup();
        let alt = dir.path().join("Net.WASM");
        if !alt.exists() {
            std::fs::write(alt, module()).unwrap();
            assert!(lan.connect_transport("ovINVITE".into()).is_none());
        }
        let dir = tempfile::tempdir().unwrap();
        register(&mut lan, dir.path());
        let big = std::fs::File::create(dir.path().join("net.wasm")).unwrap();
        big.set_len(MAX_MODULE_BYTES + 1).unwrap();
        assert!(lan.connect_transport("ovINVITE".into()).is_none());
        assert!(!lan.has_virtual_bridge());
    }

    #[cfg(unix)]
    #[test]
    fn a_module_link_outside_the_mod_is_not_opened() {
        let outside = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = outside.path().join("network.wasm");
        std::fs::write(&path, module()).unwrap();
        std::os::unix::fs::symlink(path, dir.path().join("net.wasm")).unwrap();
        let mut lan = service();
        register(&mut lan, dir.path());
        assert!(lan.connect_transport("ovINVITE".into()).is_none());
        assert!(!lan.has_virtual_bridge());
    }
}
