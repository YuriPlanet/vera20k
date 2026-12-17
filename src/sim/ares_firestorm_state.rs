//! State that `ares_firestorm` owns.

/// A straight piece (connected north and south, or east and west) shows
/// neither anim.
pub const STRAIGHT_PIECES: [u32; 2] = [0b0101, 0b1010];

/// BuildingClass::FirestormWallFrame (`+0x61C`, constructor 0) of an Ares
/// firestorm wall section: its four connections (bit `direction / 2` for a
/// same-House section north, east, south or west) plus 32 while powered.
/// Only `Simulation::ares_update_firewall` writes it; the body draw reads
/// it (`ares_static_image_frame`).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(transparent)]
pub struct FirestormWallFrame(u32);

impl FirestormWallFrame {
    pub fn frame(self) -> u32 {
        self.0
    }

    pub fn is_zero(self) -> bool {
        self.0 == 0
    }

    pub fn connections(self) -> u32 {
        self.0 & 0xF
    }

    pub fn is_straight(self) -> bool {
        STRAIGHT_PIECES.contains(&self.connections())
    }

    /// UpdateFirewall's frame store (`10013280`): true when it changed.
    pub fn store(&mut self, frame: u32) -> bool {
        let changed = self.0 != frame;
        self.0 = frame;
        changed
    }
}
