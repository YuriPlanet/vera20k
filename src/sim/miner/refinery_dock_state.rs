//! State that `miner::refinery_dock` owns.

/// The type whose model a harvester shows while its unload latch
/// (Unit+0x6D1) is set: the type's `UnloadingClass=`, which raising the latch
/// installs and dropping it clears. Only the latch's two writers here touch
/// it; the unit drawers read it in place of the object's own type.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct UnloadImage {
    image: Option<crate::sim::intern::InternedId>,
}

impl UnloadImage {
    /// The dock's unload image, or none.
    pub fn show(&mut self, image: Option<crate::sim::intern::InternedId>) {
        self.image = image;
    }

    /// The unloading type, while the latch is set.
    pub const fn image(self) -> Option<crate::sim::intern::InternedId> {
        self.image
    }

    /// Install a fixture's image.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, image: Option<crate::sim::intern::InternedId>) {
        self.image = image;
    }
}
