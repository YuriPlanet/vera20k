//! Decoding lobby messages and authenticating relay and watch grants
//! (`Layer::Services`). Response dispatch into shell/client owners lives in
//! `crate::app::shell_wol_driver::live_service::responses` (`Layer::Entry`).

use super::wire;
pub(crate) use crate::app::services_protocol::DecodedRelayGrant;
use anyhow::{Result, anyhow, ensure};
use base64::Engine;
use serde_json::Value;
use std::net::SocketAddrV4;

pub(crate) fn decode<T: serde::de::DeserializeOwned>(value: Value) -> Result<T> {
    serde_json::from_value(value).map_err(|_| anyhow!("invalid lobby message"))
}

pub(crate) fn relay_uuid(value: &str) -> Result<[u8; 16]> {
    ensure!(
        value.len() == 36
            && [8, 13, 18, 23]
                .into_iter()
                .all(|i| value.as_bytes()[i] == b'-'),
        "invalid relay identity"
    );
    let compact = value.replace('-', "");
    ensure!(
        compact.len() == 32 && compact.is_ascii(),
        "invalid relay identity"
    );
    let mut bytes = [0; 16];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&compact[index * 2..index * 2 + 2], 16)
            .map_err(|_| anyhow!("invalid relay identity"))?;
    }
    Ok(bytes)
}

pub(crate) fn validate_online_identity(player_id: &str, nickname: &str) -> Result<()> {
    crate::app::frontend::skirmish_session::validate_online_handle(nickname)?;
    relay_uuid(player_id)?;
    Ok(())
}

/// The ticket, keys and gameplay clock every relay grant carries, decoded
/// and size-checked; whose they are is the caller's to check.
fn decode_grant_fields(
    ticket: &str,
    packet_key: &str,
    payload_key: &str,
    ordering_certificate: &str,
) -> Result<(DecodedRelayGrant, crate::net::udp::OrderingCertificate)> {
    ensure!(
        ticket.len() <= 160
            && packet_key.len() == 43
            && payload_key.len() == 43
            // Base64 of a 66-byte VO1C or a 67-byte VO2C certificate.
            && matches!(ordering_certificate.len(), 88 | 90),
        "invalid relay grant"
    );
    let decode = |text: &str| {
        base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(text)
            .map_err(|_| anyhow!("invalid relay grant"))
    };
    let key = |text: &str| -> Result<[u8; 32]> {
        decode(text)?
            .try_into()
            .map_err(|_| anyhow!("invalid relay grant"))
    };
    let (ticket, key, payload_key) = (decode(ticket)?, key(packet_key)?, key(payload_key)?);
    let ordering_certificate = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(ordering_certificate)
        .map_err(|_| anyhow!("invalid gameplay clock"))?;
    let certificate = crate::net::udp::OrderingCertificate::parse(&ordering_certificate)
        .map_err(|_| anyhow!("invalid gameplay clock"))?;
    let grant = DecodedRelayGrant {
        ticket,
        key,
        payload_key,
        ordering_certificate,
        federation: None,
    };
    Ok((grant, certificate))
}

pub(crate) fn decode_relay_grant(
    grant: &wire::RelayGrant,
    match_id: &str,
    player_id: &str,
) -> Result<DecodedRelayGrant> {
    let (mut decoded, certificate) = decode_grant_fields(
        &grant.ticket,
        &grant.packet_key,
        &grant.payload_key,
        &grant.ordering_certificate,
    )?;
    let parsed = crate::net::udp::RelayTicket::parse(&decoded.ticket)
        .map_err(|_| anyhow!("invalid relay grant"))?;
    ensure!(
        parsed.source == grant.source_index
            && parsed.room == relay_uuid(match_id)?
            && parsed.player == relay_uuid(player_id)?
            && certificate.room == parsed.room
            && certificate.sources_mask & (1 << parsed.source) != 0,
        "relay grant identity differs"
    );
    decoded.federation = grant
        .federation
        .as_ref()
        .map(|roster| {
            ensure!(roster.len() <= 1024, "invalid relay roster");
            base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(roster)
                .map_err(|_| anyhow!("invalid relay roster"))
        })
        .transpose()?;
    Ok(decoded)
}

/// A watcher's grant (`watch_started`, `watch_renewed`): a watch ticket
/// for `match_id` with that match's keys and gameplay clock, no source of
/// its own and one relay even in a federated match.
pub(crate) fn decode_watch_grant(
    grant: &wire::WatchGrant,
    match_id: &str,
) -> Result<DecodedRelayGrant> {
    let (decoded, certificate) = decode_grant_fields(
        &grant.ticket,
        &grant.packet_key,
        &grant.payload_key,
        &grant.ordering_certificate,
    )?;
    let parsed = crate::net::udp::RelayWatchTicket::parse(&decoded.ticket)
        .map_err(|_| anyhow!("invalid watch grant"))?;
    ensure!(
        parsed.room == relay_uuid(match_id)? && certificate.room == parsed.room,
        "watch grant identity differs"
    );
    Ok(decoded)
}

/// A spawn.ini `[Relay]` section carries the same `game_started` grant fields
/// (docs/en/spawn.md); admit it through the lobby's own decoder.
pub(crate) fn decode_external_relay_grant(
    address: SocketAddrV4,
    ticket: String,
    packet_key: String,
    payload_key: String,
    ordering_certificate: String,
    federation: Option<String>,
    source_index: u8,
    match_id: &str,
    player_id: &str,
) -> Result<DecodedRelayGrant> {
    decode_relay_grant(
        &wire::RelayGrant {
            address,
            ticket,
            packet_key,
            payload_key,
            source_index,
            ordering_certificate,
            federation,
        },
        match_id,
        player_id,
    )
}
