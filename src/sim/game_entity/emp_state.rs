//! State that `game_entity::emp` owns.

use std::hash::Hash;

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct EmpState {
    remaining: i32,
    sparkle: Option<u64>,
    last_mission: i32,
}

pub const DEFAULT_EMP_STATE: EmpState = EmpState {
    remaining: 0,
    sparkle: None,
    last_mission: -1,
};

impl Default for EmpState {
    fn default() -> Self {
        // Installed TechnoExt constructor10042D20/10042D27.
        DEFAULT_EMP_STATE
    }
}

impl crate::util::sparse::SparseDefault for EmpState {
    fn sparse_default() -> &'static Self {
        &DEFAULT_EMP_STATE
    }
}

impl EmpState {
    /// The EMP frames left (Techno+504).
    pub fn remaining(&self) -> i32 {
        self.remaining
    }

    /// Ares' held sparkle animation.
    pub fn sparkle(&self) -> Option<u64> {
        self.sparkle
    }

    /// Ares TechnoExt+14 EMPLastMission.
    pub fn last_mission(&self) -> i32 {
        self.last_mission
    }

    /// The EMP holds the object `remaining` more frames.
    pub fn run_for(&mut self, remaining: i32) {
        self.remaining = remaining;
    }

    /// UpdateSparkle10062FE0 holds its new sparkle.
    pub fn hold_sparkle(&mut self, anim: u64) {
        self.sparkle = Some(anim);
    }

    /// The held sparkle expired.
    pub fn clear_sparkle(&mut self) {
        self.sparkle = None;
    }

    /// The held sparkle leaves the object.
    pub fn take_sparkle(&mut self) -> Option<u64> {
        self.sparkle.take()
    }

    /// EnableEMPEffect2 saves the mission DisableEMPEffect2 restores.
    pub fn save_last_mission(&mut self, raw: i32) {
        self.last_mission = raw;
    }
}
