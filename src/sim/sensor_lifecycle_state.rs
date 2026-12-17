//! State that `sensor_lifecycle` owns.

/// Ares BuildingExt+4C SensorArrayActiveCounter: Activate (10016D60) counts
/// every call and adds the sensors only from zero; Deactivate (10016DB0)
/// removes them only while the count is positive, then clears it.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(transparent)]
pub struct SensorArrayCounter(i32);

impl SensorArrayCounter {
    /// Counts one activation; true when it was the first, so the sensors go up.
    pub fn activate(&mut self) -> bool {
        let was = self.0;
        self.0 = was.wrapping_add(1);
        was == 0
    }

    /// True when the count was positive, so the sensors come down; the count
    /// is then cleared. A zero or wrapped negative count is kept.
    pub fn deactivate(&mut self) -> bool {
        if self.0 <= 0 {
            return false;
        }
        self.0 = 0;
        true
    }

    pub fn is_active(self) -> bool {
        self.0 > 0
    }

    pub fn is_zero(self) -> bool {
        self.0 == 0
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn count(self) -> i32 {
        self.0
    }
}
