//! Background relay latency probe worker for desktop lobby sessions.
//!
//! Fetches short-lived probe tickets from `/v1/relay/probes`, runs the UDP
//! `HELLO -> CHALLENGE` probe in `crate::net::relay_probes`, and hands the
//! summary back to the serial control worker to submit via `relay_probes`.

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use std::collections::HashSet;
use std::net::SocketAddrV4;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, TryRecvError},
};

use base64::Engine;
use serde::Deserialize;

use super::Client;
use crate::net::relay_probes::{PROBE_TICKET_LEN, ProbeResult, ProbeTarget, probe_relays};

/// Maximum relays accepted from `/v1/relay/probes`.
const MAX_PROBED_RELAYS: usize = 16;

#[derive(Deserialize)]
struct ProbeList {
    relays: Vec<RawProbeGrant>,
}

#[derive(Deserialize)]
struct RawProbeGrant {
    address: String,
    ticket: String,
    packet_key: String,
}

fn decode_target(raw: RawProbeGrant) -> Option<ProbeTarget> {
    let address: SocketAddrV4 = raw.address.parse().ok()?;
    let ticket_bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(raw.ticket)
        .ok()?;
    let ticket: [u8; PROBE_TICKET_LEN] = ticket_bytes.try_into().ok()?;
    let key_bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(raw.packet_key)
        .ok()?;
    let key: [u8; 32] = key_bytes.try_into().ok()?;
    Some(ProbeTarget::new(address, ticket, key))
}

pub(super) enum PollOutcome {
    Pending,
    Finished(Vec<ProbeResult>),
    Done,
}

/// One in-flight relay probe pass bound to a single sign-in bearer.
pub(super) struct Prober {
    token: String,
    stop: Arc<AtomicBool>,
    results: Receiver<Vec<ProbeResult>>,
}

impl Drop for Prober {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

impl Prober {
    pub(super) fn start(control: &Client) -> Option<Self> {
        let token = control.token.as_ref()?;
        let mut sibling = control.sibling();
        sibling.token = Some(token.clone());
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = Arc::clone(&stop);
        let stopping = Arc::clone(&control.stopping);
        let (sender, results) = mpsc::channel();
        std::thread::Builder::new()
            .name("vera-relay-probe".into())
            .spawn(move || {
                let cancelled =
                    || worker_stop.load(Ordering::Acquire) || stopping.load(Ordering::Acquire);
                if cancelled() {
                    return;
                }
                let Ok(value) = sibling.request("/v1/relay/probes", None) else {
                    log::debug!("Relay probe list request did not succeed");
                    return;
                };
                if cancelled() {
                    return;
                }
                let Ok(list) = serde_json::from_value::<ProbeList>(value) else {
                    log::debug!("Relay probe list was malformed");
                    return;
                };
                let mut seen = HashSet::new();
                let targets: Vec<ProbeTarget> = list
                    .relays
                    .into_iter()
                    .filter(|raw| seen.insert(raw.address.clone()))
                    .take(MAX_PROBED_RELAYS)
                    .filter_map(decode_target)
                    .collect();
                if targets.is_empty() {
                    return;
                }
                let measured = probe_relays(&targets, &cancelled);
                if !cancelled() && !measured.is_empty() {
                    let _ = sender.send(measured);
                }
            })
            .ok()?;
        Some(Self {
            token: token.clone(),
            stop,
            results,
        })
    }

    pub(super) fn belongs_to(&self, client: &Client) -> bool {
        !client.abandoned && !client.watching && client.token.as_ref() == Some(&self.token)
    }

    pub(super) fn poll(&self) -> PollOutcome {
        match self.results.try_recv() {
            Ok(results) => PollOutcome::Finished(results),
            Err(TryRecvError::Empty) => PollOutcome::Pending,
            Err(TryRecvError::Disconnected) => PollOutcome::Done,
        }
    }
}
