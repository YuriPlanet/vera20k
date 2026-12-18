//! State that `aircraft::carryall` owns.

/// `FootClass+0x424` IsOnCarryall: the cargo a Carryall took aboard
/// (`0x00417297`) until its drop (`0x00416C66`) or an ordinary aircraft
/// unload (`0x00415548`) clears it; the constructor clears it (`0x006F2FF3`).
/// The aircraft unload's team gate reads it (`0x0041556A`), and the Unit and
/// Techno drawing (`0x0073C36C`, `0x00706481`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct OnCarryall(bool);

impl OnCarryall {
    /// Whether a Carryall carries the object.
    pub const fn get(self) -> bool {
        self.0
    }

    pub fn set(&mut self, carried: bool) {
        self.0 = carried;
    }
}
