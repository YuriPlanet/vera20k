//! The Foot body-animation counter and the Unit firing and death counters,
//! which `animation` advances.

/// `FootClass+0x538`, the persistent body-animation counter. Unit SHP and
/// Unit/Aircraft voxel drawing reduce it against the selected model's frame count.
/// MoveSound also consumes its delta; this is serialized and hashed state. It
/// advances on absolute binary-frame cadence in `FootClass::AI`
/// (`0x004DA886..0x004DAA01`, `animation::tick_foot_body_frame_counter`) and never
/// resets on a visual transition or deployment. It is a native dword, so the
/// increment wraps.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct BodyFrameCounter {
    value: u32,
}

impl BodyFrameCounter {
    /// The counter.
    pub const fn get(self) -> u32 {
        self.value
    }

    /// `FootClass::AI`'s increment.
    pub fn advance(&mut self) {
        self.value = self.value.wrapping_add(1);
    }

    /// Install a fixture's counter.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, value: u32) {
        self.value = value;
    }
}

/// UnitClass+6C0. Original7353E0 constructs -1; successful Unit741421
/// seeds the signed-byte ART FiringFrames countdown. Unit7363C9 advances it
/// before Foot AI. A limboed parasite has no Logic visit and retains the value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct UnitFiringCounter {
    value: i32,
}

impl Default for UnitFiringCounter {
    fn default() -> Self {
        Self { value: -1 }
    }
}

impl UnitFiringCounter {
    /// Native signed countdown; -1 selects the non-firing body branch.
    pub const fn get(self) -> i32 {
        self.value
    }

    pub fn advance(&mut self) {
        self.value = self.value.wrapping_sub(1).max(-1);
    }

    /// Seed the countdown from the art's signed-byte `FiringFrames=`: a
    /// positive count starts it at `2 * FiringFrames - 1`; otherwise it
    /// stays as it is. Only `animation::commit_unit_firing_counter` calls it.
    pub fn seed(&mut self, firing_frames: i8) {
        if firing_frames > 0 {
            self.value = i32::from(firing_frames) * 2 - 1;
        }
    }

    /// Whether the countdown moves: every value but the resting -1, which
    /// `animation::tick_unit_firing_counter` leaves as it is.
    pub const fn counting(self) -> bool {
        self.value != -1
    }

    #[cfg(any(test, feature = "test-support"))]
    /// Install an original comparison or persistence fixture's raw counter.
    pub fn set_for_test(&mut self, value: i32) {
        self.value = value;
    }
}

/// UnitClass+6D8, the art `DeathFrames=` counter. The constructor stores -1
/// (`0x00735416`); a lethal hit on a type with `DeathFrames=` above zero
/// starts it at 0 (`UnitClass::ReceiveDamage`, `0x00737DB1..0x00737DBF`), and
/// `UnitClass::AI` counts it (`0x0073635B..0x0073637D`) until the count passes
/// `MaxDeathCounter=`. While it runs the Unit's vt+0x37C (`0x00746C90`)
/// answers yes and its SHP body draws death frames (`0x0073C6AD`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct UnitDeathCounter {
    value: i32,
}

impl Default for UnitDeathCounter {
    fn default() -> Self {
        Self { value: -1 }
    }
}

impl UnitDeathCounter {
    pub const fn get(self) -> i32 {
        self.value
    }

    /// Every value but the constructor's -1.
    pub const fn running(self) -> bool {
        self.value != -1
    }

    /// `0x00737DB1..0x00737DBF`: the first lethal hit starts the count, a
    /// later one leaves it. Returns whether this hit started it.
    pub fn start(&mut self) -> bool {
        if self.value != -1 {
            return false;
        }
        self.value = 0;
        true
    }

    /// `0x00736366..0x0073637D`: store the next count and answer whether the
    /// one before it had reached `max` (a signed compare).
    pub fn advance(&mut self, max: i32) -> bool {
        let old = self.value;
        self.value = old.wrapping_add(1);
        max <= old
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, value: i32) {
        self.value = value;
    }
}
