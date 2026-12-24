//! Multiplayer via deterministic lockstep.
//!
//! net/ carries LAN and online datagrams (the socket pair and, online, the
//! client relay route), their reliable and global delivery, the event-packet
//! codec and command exchange, each match's live command session and lockstep
//! timing, and the LAN lobby and setup message codecs.
//!
//! Deterministic lockstep works because:
//! 1. All players run the same simulation code
//! 2. All sim math uses fixed-point (no float divergence across machines)
//! 3. Only input commands are transmitted, not game state
//! 4. Each tick processes the same commands in the same order
//!
//! ## Dependency rules
//! - net/ depends on the command vocabulary in sim/, util/, and
//!   `vera20k_relay_protocol`, plus the neutral `vera20k-values` vocabulary
//!   reached through the command crate.
//! - net/ does not depend on assets/, rules/, map/, render/, ui/ or audio/
//!   in production; its tests may drive those layers through dev-dependencies.

pub mod command_exchange;
pub mod event_packet;
pub mod global;
pub mod live_commands;
pub mod lockstep;
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub mod relay_probes;
pub mod reliable;
pub mod udp;

pub mod lan_messages;

#[cfg(any(test, feature = "test-support"))]
pub mod fault_proxy;

// Each player of an online room is one of its relay's sources. Checked here,
// where the slot count and the relay meet, so the launch contract below the
// simulation does not depend on the relay protocol.
const _: () = assert!(
    crate::NETWORK_PLAYER_SLOT_COUNT <= vera20k_relay_protocol::MAX_PEERS as usize
);
