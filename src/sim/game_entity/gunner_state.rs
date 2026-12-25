//! State that `game_entity::gunner` owns.

/// The current weapon (`TechnoClass+0x138`) and turret (`+0x124`), and the
/// charge turret's saved rearm duration (`+0x2F8`). The Techno constructor
/// stores 0, -1 and 0 (`0x006F2B99..0x006F2BCA`, `0x006F2E98`).
///
/// Only this module's operations write it: `SetGunnerWeapon` the pair
/// ([`GameEntity::set_gunner_weapon`]), FireAt the duration
/// ([`GameEntity::rearm_after_fire`]) and the charge AI the turret
/// ([`GameEntity::update_charge_turret`]). Combat selection and turret facing
/// read the weapon; indexed voxel drawing reads the turret.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TurretSelection {
    current_weapon_number: i32,
    current_turret_index: i32,
    charge_turret_delay: i32,
    /// Phobos `TechnoExt::ChargeTurretTimer` (`Ext/Techno/Body.h:42`,
    /// `Hooks.cpp:225-255`): counts a `ChargeTurret.Delays=` interval in
    /// place of the rearm timer. A stock Techno never starts it, so the
    /// default (stopped) timer keeps stock behavior; old saves load as
    /// stopped.
    #[serde(default)]
    charge_turret_timer: crate::sim::timer::CdTimer,
}

impl TurretSelection {
    /// The weapon the object fires now (`CurrentWeaponNumber`).
    pub fn select_weapon(&mut self, weapon: i32) {
        self.current_weapon_number = weapon;
    }

    /// The turret the object shows now (`CurrentTurretNumber`).
    pub fn select_turret(&mut self, turret: i32) {
        self.current_turret_index = turret;
    }

    /// A fire's charge turret delay before any per-burst entry.
    pub fn rearm_charge(&mut self, delay: i32) {
        self.charge_turret_delay = delay;
    }

    /// A per-burst `ChargeTurret.Delays=` entry starts the charge timer.
    pub fn start_charge(&mut self, frame: i32, delay: i32) {
        self.charge_turret_delay = delay;
        self.charge_turret_timer.start(frame, delay);
    }

    /// The charge timer stops.
    pub fn stop_charge(&mut self) {
        self.charge_turret_timer = Default::default();
    }

    /// `charge_turret_timer`.
    pub fn charge_turret_timer(&self) -> crate::sim::timer::CdTimer {
        self.charge_turret_timer
    }

    /// `charge_turret_delay`.
    pub fn charge_turret_delay(&self) -> i32 {
        self.charge_turret_delay
    }

    /// `current_turret_index`.
    pub fn current_turret_index(&self) -> i32 {
        self.current_turret_index
    }

    /// `current_weapon_number`.
    pub fn current_weapon_number(&self) -> i32 {
        self.current_weapon_number
    }

    /// The Techno constructor's values.
    pub const fn constructed() -> Self {
        Self {
            current_weapon_number: 0,
            current_turret_index: -1,
            charge_turret_delay: 0,
            charge_turret_timer: crate::sim::timer::CdTimer::from_raw(
                crate::sim::timer::PAUSED_START_FRAME,
                0,
            ),
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl TurretSelection {
    /// Install a fixture's charge turret delay and timer.
    pub fn set_charge_for_test(&mut self, delay: i32, timer: crate::sim::timer::CdTimer) {
        self.charge_turret_delay = delay;
        self.charge_turret_timer = timer;
    }

    /// Install a fixture's charge turret delay.
    pub fn set_charge_delay_for_test(&mut self, delay: i32) {
        self.charge_turret_delay = delay;
    }
}
