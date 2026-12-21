//! Shared Layer-0 values and constants.
//!
//! Every item here is plain data or a constant with no dependency above
//! `serde`; rules, map, command records, simulation and the Wasm ABI re-export
//! the relevant paths.

pub mod game_options;
pub mod intern_id;
pub mod mission_type;
pub mod production_types;
pub mod target_kind;

/// Capacity supported by this engine's cell addressing.
pub const MAX_CELL_SIDE: u16 = 1024;

/// VERA seats up to thirty players in a network room.
pub const NETWORK_PLAYER_SLOT_COUNT: usize = 30;

/// Largest client message (RFC 15.4, `client_send_message`).
pub const MAX_MESSAGE_BYTES: usize = 96;

#[cfg(all(test, tests_values))]
mod tests;
