//! The GameEntity methods of `building_entry`.

use super::GameEntity;

impl GameEntity {
    /// `FootClass::Is_Seeking_Building_Entry @ 0x004E0080`.
    pub fn seeking_building_entry(&self) -> bool {
        self.seldom.building_entry.seeking()
    }
}

#[cfg(any(test, feature = "test-support"))]
impl GameEntity {
    /// Sets `+0x68F` as a seek that found an absorber would.
    pub fn set_should_enter_absorber_for_test(&mut self, value: bool) {
        self.seldom.building_entry.seek_absorber(value);
    }
}
