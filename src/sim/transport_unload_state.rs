//! State that `transport_unload` owns.

/// `UnitClass+0x6E4`: the passengers a transport's Unload keeps aboard.
/// `UnitClass::Mission_Unload @ 0x0073D630` state 0 writes it
/// (`0x0073D830`/`0x0073D83C`: a `TurretCount > 0` transport keeps one unless
/// it carries exactly one) and state 3's `cargo > keep` gate reads it
/// (`0x0073D8C3`). Zero for every other object; hashed only when non-zero.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct UnloadKeep {
    count: u32,
}

impl UnloadKeep {
    /// How many passengers the turreted transport keeps (`0x0073D86C`).
    pub fn keep(&mut self, count: u32) {
        self.count = count;
    }

    /// The passengers kept aboard.
    pub const fn count(self) -> u32 {
        self.count
    }
}
