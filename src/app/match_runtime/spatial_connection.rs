// SPDX-License-Identifier: GPL-3.0-only
//! Blocking loopback transport for the experimental spatial replica. Its
//! owner must run on an I/O worker, never on the GUI or simulation thread.
//! The diagnostic gateway is not an Internet-facing player protocol.

use std::io::Read;
use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde_json::json;

use super::spatial_replica::{
    assemble_view_pages, validate_roster_seat, AttachHandshake, ExpectedWorld,
    Order, OrderAdmission, OrderReply, Rect, Replica, RosterEntry, SeatCapability, ViewPage,
    MAX_REPLY_BYTES, MAX_VIEW_PAGES,
};

struct PostFailure {
    message: String,
    recoverable: bool,
}

pub struct Connection {
    base: String,
    authorization: String,
    agent: ureq::Agent,
    expected: ExpectedWorld,
    replica: Replica,
    view_current: bool,
    handshake: Option<AttachHandshake>,
    expected_session: Option<String>,
    expected_roster: Option<Vec<RosterEntry>>,
    expected_seat: Option<SeatCapability>,
    last_sequence: u64,
    last_order_tick: u64,
    last_client_order_id: u64,
    // A dropped response may hide a successfully queued command. Never
    // automatically retry or allow later orders to conceal this uncertainty.
    uncertain_order: bool,
}

impl Connection {
    pub fn new(address: SocketAddr, token: &str, expected: ExpectedWorld) -> Result<Self, String> {
        if address.ip() != std::net::IpAddr::V4(Ipv4Addr::LOCALHOST) || address.port() == 0
            || token.len() != 64 || !token.bytes().all(|b| b.is_ascii_hexdigit()) || !expected.valid()
        {
            return Err("invalid spatial loopback capability or world identity".into());
        }
        let agent = ureq::Agent::config_builder()
            .proxy(None)
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(10)))
            .build()
            .into();
        Ok(Self {
            base: format!("http://{address}"), authorization: format!("Bearer {token}"), agent,
            expected, replica: Replica::default(), view_current: false, handshake: None,
            expected_session: None, expected_roster: None, expected_seat: None,
            last_sequence: 0, last_order_tick: 0, last_client_order_id: 0,
            uncertain_order: false,
        })
    }

    /// Require the server to present this exact session identity. The product
    /// attach path supplies it from the invite/launch request; optional in the
    /// developer preview where the handshake still pins the returned session.
    pub fn require_session(&mut self, session: &str) -> Result<(), String> {
        if !AttachHandshake::valid_session_id(session) {
            return Err("invalid expected spatial session identity".into());
        }
        if self.handshake.as_ref().is_some_and(|h| h.session_id.as_str() != session) {
            return Err("expected spatial session differs from the established handshake".into());
        }
        self.expected_session = Some(session.to_owned());
        Ok(())
    }

    /// Require the server's roster and viewer seat to equal the independently
    /// derived local native match identity.
    pub fn require_local_roster(
        &mut self, roster: Vec<RosterEntry>, seat: SeatCapability,
    ) -> Result<(), String> {
        if !validate_roster_seat(&roster, &seat) {
            return Err("invalid local spatial roster or seat".into());
        }
        if self.handshake.as_ref().is_some_and(|h| h.roster != roster || h.seat != seat) {
            return Err("local roster differs from the established handshake".into());
        }
        self.expected_roster = Some(roster);
        self.expected_seat = Some(seat);
        Ok(())
    }

    fn post_raw<T: DeserializeOwned>(
        &self, path: &str, body: serde_json::Value, with_session: bool,
    ) -> Result<T, PostFailure> {
        let url = format!("{}{path}", self.base);
        let mut request = self.agent.post(&url).header("Authorization", &self.authorization);
        if with_session {
            let session = self.handshake.as_ref()
                .ok_or_else(|| PostFailure { message: "spatial handshake is not established".into(), recoverable: false })?
                .session_id.as_str();
            request = request.header("X-Spatial-Session", session);
        }
        let mut response = request.send_json(body)
            // Do not include transport diagnostics that may contain credentials.
            .map_err(|_| PostFailure { message: "spatial gateway transport failed".into(), recoverable: false })?;
        let status = response.status().as_u16();
        if status != 200 {
            // Gateway errors are small JSON objects. Keep diagnostics bounded
            // and never echo credentials or control characters into the log.
            let mut bytes = Vec::new();
            let detail = if response.body_mut().as_reader().take(4097)
                .read_to_end(&mut bytes).is_ok() && bytes.len() <= 4096
            {
                gateway_error_detail(&bytes, &self.authorization)
            } else {
                None
            };
            let message = match detail {
                Some(detail) => format!("spatial gateway {path} returned HTTP {status}: {detail}"),
                None => format!("spatial gateway {path} returned HTTP {status}"),
            };
            // Only an expired paged snapshot is recoverable within a poll; all
            // other HTTP failures remain attachment-fatal.
            return Err(PostFailure { message, recoverable: status == 409 });
        }
        let mut bytes = Vec::new();
        response.body_mut().as_reader().take((MAX_REPLY_BYTES + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|_| PostFailure { message: "spatial gateway response incomplete".into(), recoverable: false })?;
        if bytes.len() > MAX_REPLY_BYTES {
            return Err(PostFailure { message: "spatial gateway response exceeds budget".into(), recoverable: false });
        }
        serde_json::from_slice(&bytes)
            .map_err(|_| PostFailure { message: "invalid spatial gateway response".into(), recoverable: false })
    }

    pub fn replica(&self) -> &Replica { &self.replica }
    pub fn order_uncertain(&self) -> bool { self.uncertain_order }
    pub fn handshake(&self) -> Option<&AttachHandshake> { self.handshake.as_ref() }

    fn ensure_handshake(&mut self) -> Result<(), String> {
        if self.handshake.is_some() { return Ok(()); }
        let handshake: AttachHandshake = self.post_raw("/handshake", json!({}), false)
            .map_err(|failure| failure.message)?;
        handshake.validate(
            &self.expected,
            self.expected_session.as_deref(),
            self.expected_roster.as_deref(),
            self.expected_seat.as_ref(),
        ).map_err(str::to_owned)?;
        self.handshake = Some(handshake);
        Ok(())
    }

    fn fetch_patch(
        &self, rect: Rect, baseline: Option<u64>,
    ) -> Result<super::spatial_replica::Patch, PostFailure> {
        let handshake = self.handshake.as_ref().ok_or_else(|| PostFailure {
            message: "spatial handshake is not established".into(), recoverable: false,
        })?;
        let first: ViewPage = self.post_raw("/view_v2", json!({"rect": rect, "baseline": baseline}), true)?;
        let (revision, index, page_count) = first.identity();
        if index != 0 || page_count == 0 || page_count as usize > MAX_VIEW_PAGES {
            return Err(PostFailure { message: "invalid spatial view page manifest".into(), recoverable: false });
        }
        let mut pages = Vec::with_capacity(page_count as usize);
        pages.push(first);
        for page in 1..page_count {
            let next: ViewPage = self.post_raw(
                "/view_v2", json!({"revision": revision, "page": page}), true,
            )?;
            let (next_revision, next_index, next_count) = next.identity();
            if next_revision != revision || next_index != page || next_count != page_count {
                return Err(PostFailure { message: "view page identity changed".into(), recoverable: false });
            }
            pages.push(next);
        }
        assemble_view_pages(pages, &self.expected, rect, handshake)
            .map_err(|message| PostFailure { message: message.into(), recoverable: false })
    }

    /// A failed poll leaves the old picture untouched and disables orders
    /// until a successful poll. An unacknowledged server baseline is repaired
    /// by the gateway's next full response; a lost/expired paged snapshot asks
    /// once for a bounded keyframe, then fails closed without changing rows.
    pub fn poll(&mut self, rect: Rect) -> Result<&Replica, String> {
        self.view_current = false;
        if !rect.valid_viewport(self.expected.width, self.expected.height) {
            return Err("invalid spatial interest".into());
        }
        self.ensure_handshake()?;
        if self.replica.header().is_none() {
            log::info!("spatial first view request: ({}, {}) {}x{}; local map {}x{}",
                rect.x, rect.y, rect.width, rect.height, self.expected.width, self.expected.height);
        }
        let patch = match self.fetch_patch(rect, self.replica.baseline()) {
            Ok(patch) => patch,
            Err(failure) if failure.recoverable => {
                log::warn!("spatial view snapshot expired; requesting one keyframe: {}", failure.message);
                self.fetch_patch(rect, None).map_err(|failure| failure.message)?
            }
            Err(failure) => return Err(failure.message),
        };
        self.replica.apply(&self.expected, rect, patch).map_err(str::to_owned)?;
        self.view_current = true;
        Ok(&self.replica)
    }

    /// Advisory query only. A failed or stale response never changes order
    /// uncertainty, the current verified replica, or a local Factory.
    pub(super) fn query_held_placement(
        &self, request: &super::spatial_replica::HoverRequest,
    ) -> Result<Option<crate::sim::production::BuildingPlacementPreview>, String> {
        let key = &request.key;
        let header = self.replica.header().ok_or("missing spatial header")?;
        if self.uncertain_order || !self.view_current || header.revision != key.revision
            || header.tick != key.tick
            || self.handshake.as_ref().is_none_or(|h| !h.seat.can_issue_orders)
            || !header.factories.iter().any(|f|
                header.ready_building_product(&key.type_name, f.category) == Some(key.product))
        { return Ok(None); }
        let reply: serde_json::Value = self.post_raw("/request", json!({
            "cmd": "placement_held", "type_name": key.type_name,
            "product": key.product, "x": key.origin.0, "y": key.origin.1,
        }), true).map_err(|failure| failure.message)?;
        key.validate_reply(serde_json::from_value(reply)
            .map_err(|_| "invalid spatial gateway response".to_owned())?, (self.expected.width, self.expected.height))
            .map_err(str::to_owned)
    }

    fn placement_query_allows(&self, order: &Order) -> Result<bool, String> {
        let Order::PlaceHeld { type_name, product, x, y } = order else { return Ok(true); };
        let header = self.replica.header().ok_or("missing spatial header")?;
        if !header.factories.iter().any(|f|
            header.ready_building_product(type_name, f.category) == Some(*product))
        {
            return Ok(false);
        }
        let response: serde_json::Value = self.post_raw("/request", json!({
            "cmd": "placement", "type_name": type_name, "x": x, "y": y,
        }), true).map_err(|failure| failure.message)?;
        Ok(response.get("event").and_then(|v| v.as_str()) == Some("placement")
            && ["valid", "in_build_area", "foundation_visible"].iter()
                .all(|key| response.get(*key).and_then(|v| v.as_bool()) == Some(true)))
    }

    fn accept_receipt(&mut self, reply: OrderReply, view_tick: u64) -> Result<OrderReply, String> {
        match &reply {
            OrderReply::Queued { tick, sequence }
                if *tick >= view_tick && *tick >= self.last_order_tick
                    && *tick <= 9_007_199_254_740_991
                    && *sequence > self.last_sequence && *sequence <= 9_007_199_254_740_991 =>
            {
                self.last_sequence = *sequence;
                self.last_order_tick = *tick;
            }
            OrderReply::Error { fatal: false, .. } => {}
            _ => return Err("invalid or fatal spatial order receipt; outcome uncertain".into()),
        }
        self.uncertain_order = false;
        Ok(reply)
    }

    /// Legacy single-order wire retained for diagnostics and compatibility.
    /// New desktop callers use `issue_admitted` for session/id/tick binding and
    /// server-side idempotency.
    pub fn issue(&mut self, order: &Order) -> Result<OrderReply, String> {
        self.issue_with_trace(order, None)
    }

    pub(super) fn issue_with_trace(
        &mut self, order: &Order, trace: Option<serde_json::Value>,
    ) -> Result<OrderReply, String> {
        if self.uncertain_order { return Err("previous order outcome is uncertain; stop this attachment".into()); }
        if !self.view_current { return Err("no current verified spatial view".into()); }
        let handshake = self.handshake.as_ref().ok_or("missing spatial handshake")?;
        if !handshake.seat.can_issue_orders { return Err("spatial viewer seat cannot issue orders".into()); }
        let view_tick = self.replica.header().ok_or("missing spatial header")?.tick;
        // First GUI placement slice: query the actual clicked origin on the
        // same bounded worker before sending PLACE. The query is advisory,
        // not a reservation. The native receiver rechecks the held ID.
        if !self.placement_query_allows(order)? {
            return Ok(OrderReply::Error { message: "ready product changed".into(), fatal: false });
        }
        self.uncertain_order = true;
        let mut body = json!({"cmd": "order", "order": order});
        if let Some(trace) = trace { body["trace"] = trace; }
        let reply: OrderReply = self.post_raw("/request", body, true)
            .map_err(|failure| failure.message)?;
        self.accept_receipt(reply, view_tick)
    }

    /// Bounded idempotent admission for the v2 wire. A queued reply is still
    /// admission only; the next verified committed view is the execution proof.
    pub(super) fn issue_admitted(
        &mut self, order: &Order, trace: Option<serde_json::Value>, admission: OrderAdmission,
    ) -> Result<OrderReply, String> {
        self.ensure_handshake()?;
        if self.uncertain_order { return Err("previous order outcome is uncertain; stop this attachment".into()); }
        if !self.view_current { return Err("no current verified spatial view".into()); }
        let handshake = self.handshake.as_ref().ok_or("missing spatial handshake")?;
        if !handshake.seat.can_issue_orders { return Err("spatial viewer seat cannot issue orders".into()); }
        let view_tick = self.replica.header().ok_or("missing spatial header")?.tick;
        if admission.observed_tick != view_tick {
            return Err("order tick differs from the current verified view".into());
        }
        if admission.client_order_id == 0 || admission.client_order_id <= self.last_client_order_id {
            return Err("stale or duplicate client order identity".into());
        }
        if !self.placement_query_allows(order)? {
            return Ok(OrderReply::Error { message: "ready product changed".into(), fatal: false });
        }
        self.uncertain_order = true;
        let mut body = json!({
            "order": order,
            "client_order_id": admission.client_order_id.to_string(),
            "observed_tick": admission.observed_tick.to_string(),
        });
        if let Some(trace) = trace { body["trace"] = trace; }
        let reply: OrderReply = self.post_raw("/request_v2", body, true)
            .map_err(|failure| failure.message)?;
        let accepted = self.accept_receipt(reply, view_tick)?;
        self.last_client_order_id = admission.client_order_id;
        Ok(accepted)
    }
}

fn gateway_error_detail(bytes: &[u8], authorization: &str) -> Option<String> {
    let json: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    let raw = json.get("error")?.as_str()?;
    let token = authorization.strip_prefix("Bearer ").filter(|value| !value.is_empty())?;
    let redacted = raw.replace(token, "[redacted]");
    let detail: String = redacted.chars().take(512)
        .map(|ch| if ch.is_control() { ' ' } else { ch }).collect();
    (!detail.trim().is_empty()).then_some(detail)
}

#[cfg(all(test, tests_app_match))]
mod error_detail_tests {
    use super::gateway_error_detail;

    #[test]
    fn gateway_error_detail_preserves_reason_not_token_or_control_characters() {
        let token = "a".repeat(64);
        let body = serde_json::to_vec(&serde_json::json!({
            "error": format!("invalid view\nBearer {token}")
        })).unwrap();
        assert_eq!(
            gateway_error_detail(&body, &format!("Bearer {token}")).as_deref(),
            Some("invalid view Bearer [redacted]")
        );
        assert!(gateway_error_detail(b"not JSON", "Bearer token").is_none());
    }
}
