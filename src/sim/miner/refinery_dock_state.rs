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

/// StorageClass FindFirstUsedSlot6C9820 scans native type slots in ascending
/// order; RemoveAmount6C96B0 removes that slot only. Both vehicle Unload and
/// slave deposit use this owner. Native controls: refinery_dock.json.
pub fn drain_first_slot(
    cargo: &mut Vec<crate::sim::miner::miner_state::CargoBale>,
    limit: i32,
) -> Option<(crate::rules::tiberium_type::TiberiumTypeId, i32)> {
    let slot = cargo.iter().map(|bale| bale.tiberium_type).min()?;
    let available = cargo
        .iter()
        .filter(|bale| bale.tiberium_type == slot)
        .count();
    // Phobos `HarvesterDumpAmount`: a positive cap drains that many bales, a
    // slot with fewer drains what it holds; `limit` 0 keeps the whole slot.
    let drained = if limit <= 0 {
        available
    } else {
        available.min(limit as usize)
    };
    let mut bales: i32 = 0;
    let mut drained_bales = 0usize;
    cargo.retain(|bale| {
        if bale.tiberium_type == slot && drained_bales < drained {
            drained_bales += 1;
            bales += 1;
            false
        } else {
            true
        }
    });
    Some((slot, bales))
}
