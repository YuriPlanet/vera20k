//! Watch-ticket parsing and external watch-grant decoding (`Layer::Services`).
//! Event application against shell/client owners lives in
//! `crate::app::shell_wol_driver::live_service::events` (`Layer::Entry`).

use super::responses::decode_watch_grant;
use super::wire;
use crate::app::services_protocol::DecodedRelayGrant;
use anyhow::Result;
use base64::Engine;
use std::net::SocketAddrV4;

/// Whether a spawn.ini `[Relay] Ticket` is a watch ticket (docs/en/spawn.md
/// "Watching"): the relay protocol's own parser decides, not a version byte
/// copied here.
pub(crate) fn relay_ticket_is_watch(ticket: &str) -> bool {
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(ticket)
        .is_ok_and(|bytes| crate::net::udp::RelayWatchTicket::parse(&bytes).is_ok())
}

/// A watcher spawn.ini's `[Relay]` grant, admitted through the lobby path's
/// own watch decoder: the ticket and certificate are `match_id`'s. A watch
/// ticket names no source and no player of the match.
pub(crate) fn decode_external_watch_grant(
    address: SocketAddrV4,
    ticket: String,
    packet_key: String,
    payload_key: String,
    ordering_certificate: String,
    match_id: &str,
) -> Result<DecodedRelayGrant> {
    decode_watch_grant(
        &wire::WatchGrant {
            address,
            ticket,
            packet_key,
            payload_key,
            ordering_certificate,
        },
        match_id,
    )
}
