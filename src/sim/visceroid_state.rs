//! State that `visceroid` owns.

/// UnitClass `+0x6D4` `IdleWanderDirection`: the direction a visceroid's
/// wander last took, -1 for none (constructor `0x00735410`). Only
/// [`Simulation::unit_update_visceroid`] writes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct IdleWander {
    direction: i32,
}

impl Default for IdleWander {
    fn default() -> Self {
        Self { direction: -1 }
    }
}

impl IdleWander {
    /// The visceroid wanders on in `direction`.
    pub fn turn_to(&mut self, direction: i32) {
        self.direction = direction;
    }

    /// `direction`.
    pub fn direction(&self) -> i32 {
        self.direction
    }

    pub fn hash_state(&self, hasher: &mut impl std::hash::Hasher) {
        std::hash::Hash::hash(&self.direction, hasher);
    }
}
