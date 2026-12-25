//! State that `world::world_orders` owns.

/// Techno `+0x338`: the native InfantryType index of the infantryman that
/// captured this object. The Techno constructor stores -1 (`0x006F2EC8`). An
/// engineer's capture stores its type after the owner change
/// (`InfantryClass::PerCellProcess`, `0x00519A42` and `0x00519F94`, one per
/// capture arm; [`Self::record`]). The vehicle capture store
/// (`InfantryClass::TryThiefVehicleCapture`, `0x00520465`) shares this same
/// metadata; Unit survivor creation and the house's build-limit query read it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct CapturedInfantryType(i32);

impl CapturedInfantryType {
    /// The Techno constructor's -1.
    pub const fn constructed() -> Self {
        Self(-1)
    }

    /// The captor's native InfantryType index, or -1.
    pub const fn get(self) -> i32 {
        self.0
    }

    /// The capture receivers' store of the native InfantryType index.
    pub fn record(&mut self, native_index: i32) {
        self.0 = native_index;
    }
}
