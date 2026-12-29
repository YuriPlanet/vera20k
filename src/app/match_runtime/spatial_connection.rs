// SPDX-License-Identifier: GPL-3.0-only
//! Blocking loopback transport for the experimental spatial replica. Its
//! owner must run on an I/O worker, never on the GUI or simulation thread.
//! The diagnostic gateway is not an Internet-facing player protocol.

use std::io::Read;
use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde_json::json;

use super::spatial_replica::{ExpectedWorld, MAX_REPLY_BYTES, Order, OrderReply, Rect, Replica};

pub struct Connection {
    base: String,
    authorization: String,
    agent: ureq::Agent,
    expected: ExpectedWorld,
    replica: Replica,
    view_current: bool,
    last_sequence: u64,
    last_order_tick: u64,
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
            expected, replica: Replica::default(), view_current: false,
            last_sequence: 0, last_order_tick: 0, uncertain_order: false,
        })
    }

    fn post<T: DeserializeOwned>(&self, path: &str, body: serde_json::Value) -> Result<T, String> {
        let url = format!("{}{path}", self.base);
        let mut response = self.agent.post(&url)
            .header("Authorization", &self.authorization)
            .send_json(body)
            // Do not include transport diagnostics that may contain credentials.
            .map_err(|_| "spatial gateway transport failed".to_owned())?;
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
            return Err(match detail {
                Some(detail) => format!("spatial gateway {path} returned HTTP {status}: {detail}"),
                None => format!("spatial gateway {path} returned HTTP {status}"),
            });
        }
        let mut bytes = Vec::new();
        response.body_mut().as_reader().take((MAX_REPLY_BYTES + 1) as u64)
            .read_to_end(&mut bytes).map_err(|_| "spatial gateway response incomplete".to_owned())?;
        if bytes.len() > MAX_REPLY_BYTES { return Err("spatial gateway response exceeds budget".into()); }
        serde_json::from_slice(&bytes).map_err(|_| "invalid spatial gateway response".into())
    }

    pub fn replica(&self) -> &Replica { &self.replica }
    pub fn order_uncertain(&self) -> bool { self.uncertain_order }

    /// A failed poll leaves the old picture untouched and disables orders
    /// until a successful poll. An unacknowledged server baseline is repaired
    /// by the gateway's next full response; there is no blind delta apply.
    pub fn poll(&mut self, rect: Rect) -> Result<&Replica, String> {
        self.view_current = false;
        if !rect.valid(self.expected.width, self.expected.height) {
            return Err("invalid spatial interest".into());
        }
        if self.replica.header().is_none() {
            log::info!("spatial first view request: ({}, {}) {}x{}; local map {}x{}",
                rect.x, rect.y, rect.width, rect.height, self.expected.width, self.expected.height);
        }
        let patch = self.post("/view", json!({"rect": rect, "baseline": self.replica.baseline()}))?;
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
            || header.tick != key.tick || !header.factories.iter().any(|f|
                header.ready_building_product(&key.type_name, f.category) == Some(key.product))
        { return Ok(None); }
        let reply = self.post("/request", json!({
            "cmd": "placement_held", "type_name": key.type_name,
            "product": key.product, "x": key.origin.0, "y": key.origin.1,
        }))?;
        key.validate_reply(reply, (self.expected.width, self.expected.height)).map_err(str::to_owned)
    }

    /// Call only after the local content handshake. A successful queued
    /// response is admission, not execution; the subsequent picture is the
    /// evidence for the outcome. An explicit nonfatal refusal is not retried.
    pub fn issue(&mut self, order: &Order) -> Result<OrderReply, String> {
        self.issue_with_trace(order, None)
    }

    pub(super) fn issue_with_trace(
        &mut self, order: &Order, trace: Option<serde_json::Value>,
    ) -> Result<OrderReply, String> {
        if self.uncertain_order { return Err("previous order outcome is uncertain; stop this attachment".into()); }
        if !self.view_current { return Err("no current verified spatial view".into()); }
        let view_tick = self.replica.header().ok_or("missing spatial header")?.tick;
        // First GUI placement slice: query the actual clicked origin on the
        // same bounded worker before sending PLACE. The query is advisory,
        // not a reservation. The native receiver rechecks the held ID.
        if let Order::PlaceHeld { type_name, product, x, y } = order {
            let header = self.replica.header().ok_or("missing spatial header")?;
            if !header.factories.iter().any(|f|
                header.ready_building_product(type_name, f.category) == Some(*product))
            {
                return Ok(OrderReply::Error { message: "ready product changed".into(), fatal: false });
            }
            let response: serde_json::Value = self.post("/request", json!({
                "cmd":"placement", "type_name":type_name, "x":x, "y":y,
            }))?;
            if response.get("event").and_then(|v| v.as_str()) != Some("placement")
                || !["valid", "in_build_area", "foundation_visible"].iter()
                    .all(|key| response.get(*key).and_then(|v| v.as_bool()) == Some(true))
            {
                return Ok(OrderReply::Error { message: "native placement query refused this origin".into(), fatal: false });
            }
        }
        self.uncertain_order = true;
        let mut body = json!({"cmd": "order", "order": order});
        if let Some(trace) = trace { body["trace"] = trace; }
        let reply: OrderReply = self.post("/request", body)?;
        match &reply {
            OrderReply::Queued { tick, sequence } if *tick >= view_tick && *tick >= self.last_order_tick
                && *tick <= 9_007_199_254_740_991 && *sequence > self.last_sequence && *sequence <= 9_007_199_254_740_991 => {
                self.last_sequence = *sequence;
                self.last_order_tick = *tick;
            }
            OrderReply::Error { fatal: false, .. } => {}
            _ => return Err("invalid or fatal spatial order receipt; outcome uncertain".into()),
        }
        self.uncertain_order = false;
        Ok(reply)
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
