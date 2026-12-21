//! Pure production component state types owned by `vera20k-sim-world` and
//! embedded in building entity records.

use crate::sim::timer::CdTimer;

/// `BuildingClass+0x550..+0x558`, the wait before the building's computer
/// factory tries its finished object again. The constructor starts it with no
/// duration (`0x0043B7A7`, `0x0043B7AD`); a placement that must wait restarts
/// it for `[General] PlacementDelay=` (`0x004501CB..0x004501F7`). Only
/// `production::factory_ai` writes or reads it.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(transparent)]
pub struct AiPlacementTimer {
    timer: CdTimer,
}

impl AiPlacementTimer {
    /// The timer, for the state hash.
    pub fn timer(self) -> CdTimer {
        self.timer
    }

    pub fn restart(&mut self, frame: i32, delay: i32) {
        self.timer = CdTimer::started(frame, delay);
    }

    pub fn expired(self, frame: i32) -> bool {
        self.timer.expired(frame)
    }
}

/// A building's repair byte, `BuildingClass+0x6E8`: the repair step pays for
/// each `RepairStep=` of health while it is on. The constructor clears it;
/// `production::toggle_repair` switches it and the repair step
/// (`0x00450813..0x004509BB`) stops it when the owner cannot pay or the
/// building is whole. `BuildingClass::ChangeOwner` stops it without a sound
/// (`0x00448CE8`, [`Self::stop_on_capture`]). The other reader is the wrench
/// `TechnoClass::DrawExtras` draws over a repairing building.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct RepairByte {
    on: bool,
}

impl RepairByte {
    /// The building is repairing.
    pub const fn is_on(self) -> bool {
        self.on
    }

    /// Start building repair.
    pub fn start(&mut self) {
        self.on = true;
    }

    /// Stop building repair.
    pub fn stop(&mut self) {
        self.on = false;
    }

    /// Toggle building repair.
    pub fn toggle(&mut self) {
        self.on = !self.on;
    }

    /// Silent stop on owner change/capture.
    pub fn stop_on_capture(&mut self) {
        self.on = false;
    }

    /// Install a fixture's byte.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, on: bool) {
        self.on = on;
    }
}

/// Computer-controlled building sale and auto-repair latches.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AiSellRepair {
    was_attacked_by_enemy: bool,
    ai_sellable: bool,
    ai_repairable: bool,
}

impl AiSellRepair {
    pub const fn was_attacked_by_enemy(self) -> bool {
        self.was_attacked_by_enemy
    }

    pub const fn ai_sellable(self) -> bool {
        self.ai_sellable
    }

    pub const fn ai_repairable(self) -> bool {
        self.ai_repairable
    }

    pub fn hit_by_enemy(&mut self) {
        self.was_attacked_by_enemy = true;
    }

    pub fn construct(&mut self, sellable: bool) {
        self.ai_sellable = sellable;
    }

    pub fn read_map_line(&mut self, sellable: bool, repairable: bool) {
        self.ai_sellable = sellable;
        self.ai_repairable = repairable;
    }

    pub fn make_repairable(&mut self) {
        self.ai_repairable = true;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_was_attacked_by_enemy_for_test(&mut self, value: bool) {
        self.was_attacked_by_enemy = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_ai_sellable_for_test(&mut self, value: bool) {
        self.ai_sellable = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_ai_repairable_for_test(&mut self, value: bool) {
        self.ai_repairable = value;
    }
}
