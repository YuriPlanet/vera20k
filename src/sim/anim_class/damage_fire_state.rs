//! State that `anim_class::damage_fire` owns.

use super::AnimId;

/// A building's damage fires: the transition cache (`BuildingClass+0x5E8`),
/// distinct from the generic damaged-art state, and the eight fixed AnimClass
/// ownership slots (`+0x5C8..+0x5E4`). `BuildingClass::Update` calls the
/// producer (or the `0x0043FCA4` recovery) before storing the cache
/// (`0x0043FC92`, `0x0043FCBE`); an anim's expiry clears its slot.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DamageFires {
    pub(super) active: bool,
    pub(super) anim_ids: [Option<AnimId>; 8],
}

impl DamageFires {
    /// A damage fire takes `slot`.
    pub fn fill_slot(&mut self, slot: usize, anim: AnimId) {
        self.anim_ids[slot] = Some(anim);
    }

    /// `slot`'s damage fire is gone.
    pub fn clear_slot(&mut self, slot: usize) {
        self.anim_ids[slot] = None;
    }

    /// `43FCBE` stores the transition state (`+0x5E8`).
    pub fn store_transition(&mut self, active: bool) {
        self.active = active;
    }

    /// The cached transition state.
    pub const fn is_active(&self) -> bool {
        self.active
    }

    /// The eight slots.
    pub const fn anim_ids(&self) -> &[Option<AnimId>; 8] {
        &self.anim_ids
    }

    /// Install a fixture's slot.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_slot_for_test(&mut self, slot: usize, id: Option<AnimId>) {
        self.anim_ids[slot] = id;
    }
}

/// An object that never lit a fire keeps no slots in the `EntityStore` damage-fires column.
impl crate::util::sparse::SparseDefault for DamageFires {
    fn sparse_default() -> &'static Self {
        static DEFAULT: std::sync::LazyLock<DamageFires> =
            std::sync::LazyLock::new(DamageFires::default);
        &DEFAULT
    }
}
