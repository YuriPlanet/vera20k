//! The GameEntity methods of `airstrike`.

use super::GameEntity;

impl GameEntity {
    pub fn airstrike_link(&self) -> Option<u64> {
        self.seldom.airstrike.link()
    }
    /// Phobos `TechnoExt::AirstrikeTargetingMe`: the single manager that owns
    /// this target's marker, independent of the Techno+294 link.
    pub fn airstrike_marker(&self) -> Option<u64> {
        self.seldom.airstrike.marker_owner()
    }
    /// The Structure Techno+294 designation link. Phobos' separate
    /// `AirstrikeTargetingMe` marker lives in [`Self::airstrike_marker`] for
    /// every Techno kind.
    pub fn airstrike_owner(&self) -> Option<u64> {
        self.seldom.airstrike.link()
    }
}
