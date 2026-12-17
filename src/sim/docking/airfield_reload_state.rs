//! State that `docking::airfield_reload` owns.

/// Ares' per-docker timers (BuildingExt DockReloadTimers): for each radio
/// slot, the frame its docker next reloads, -1 once it was released. Ares
/// grows the vector to the slot count before each visit; a slot it never
/// wrote reads 0 here.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct DockReloadTimers {
    frames: Vec<i32>,
}

impl DockReloadTimers {
    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    pub fn get(&self, slot: usize) -> i32 {
        self.frames.get(slot).copied().unwrap_or(0)
    }

    pub fn set(&mut self, slot: usize, frame: i32) {
        if self.frames.len() <= slot {
            self.frames.resize(slot + 1, 0);
        }
        self.frames[slot] = frame;
    }
}
