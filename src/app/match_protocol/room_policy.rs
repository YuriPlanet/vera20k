//! A VERA game room's Auto-ready: whether its guests accept the host's
//! options by themselves. The host's switch rides in the room's options as
//! `auto_ready`: online to a lobby that lists `auto_ready_option`
//! (docs/en/lobby-protocol.md "Auto-ready"), and always on LAN. Missing is
//! on, the behaviour from before the switch ([`RoomPolicy::LEGACY`]).

/// How a guest's game accepts the host's options.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadyMode {
    /// The player presses Accept (the ready star on its own row).
    Manual,
    /// The game accepts each options revision as soon as it can.
    Auto,
}

impl ReadyMode {
    /// Whether the guest's game accepts without the player.
    pub fn automatic(self) -> bool {
        !matches!(self, Self::Manual)
    }
}

/// How one room's guests accept, as far as a game acts on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RoomPolicy {
    pub ready_mode: ReadyMode,
}

impl Default for RoomPolicy {
    fn default() -> Self {
        Self::LEGACY
    }
}

impl RoomPolicy {
    /// A game's behaviour before Auto-ready: every guest accepts by itself.
    pub const LEGACY: Self = Self {
        ready_mode: ReadyMode::Auto,
    };

    /// A room whose options carry the host's Auto-ready.
    pub const fn auto_ready(on: bool) -> Self {
        Self {
            ready_mode: if on {
                ReadyMode::Auto
            } else {
                ReadyMode::Manual
            },
        }
    }
}
