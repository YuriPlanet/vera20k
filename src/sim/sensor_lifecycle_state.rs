//! State that `sensor_lifecycle` owns.

use crate::sim::intern::InternedId;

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

/// NPATCH (#2972): the circle a building's opening actually stamped, so the
/// limbo removal debits exactly that owner, centre and radius pair. Native
/// re-reads the live owner and `CloakRadiusInCells=` at removal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct BuildingSensorDeposit {
    owner: InternedId,
    center: (u16, u16),
    sight: Option<u16>,
    detect_radius: Option<u16>,
}

impl BuildingSensorDeposit {
    /// The circle an opening stamped: `owner`'s sight and detection radii
    /// around `center`.
    pub const fn new(
        owner: InternedId,
        center: (u16, u16),
        sight: Option<u16>,
        detect_radius: Option<u16>,
    ) -> Self {
        Self {
            owner,
            center,
            sight,
            detect_radius,
        }
    }

    /// The House the circle was credited to.
    pub const fn owner(&self) -> InternedId {
        self.owner
    }

    /// The circle's centre cell.
    pub const fn center(&self) -> (u16, u16) {
        self.center
    }

    /// The `CloakRadiusInCells=` sight radius it stamped, if any.
    pub const fn sight(&self) -> Option<u16> {
        self.sight
    }

    /// The disguise-detection radius it stamped, if any.
    pub const fn detect_radius(&self) -> Option<u16> {
        self.detect_radius
    }
}
