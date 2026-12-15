//! Authoritative current weapon/turret pair and charge-model index.
//! Native executable controls: tools/spatial_oracle/ifv_turret_switching.{py,json,md}.

use super::GameEntity;
use crate::rules::object_type::{ObjectType, WEAPON_SLOT_COUNT};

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
pub(crate) struct TurretSelection {
    current_weapon_number: i32,
    current_turret_index: i32,
    charge_turret_delay: i32,
}

impl TurretSelection {
    pub(super) const fn current_weapon_number(&self) -> i32 {
        self.current_weapon_number
    }

    /// The Techno constructor's values.
    pub(crate) const fn constructed() -> Self {
        Self {
            current_weapon_number: 0,
            current_turret_index: -1,
            charge_turret_delay: 0,
        }
    }
}

impl GameEntity {
    #[inline]
    pub fn current_weapon_number(&self) -> i32 {
        if (self.effective_seldom_fire_flags() & super::SELDOM_FIRE_WEAPON_NUMBER) == 0 {
            debug_assert_eq!(self.seldom.turret_selection.current_weapon_number, 0);
            return 0;
        }
        self.seldom.turret_selection.current_weapon_number
    }

    pub fn current_turret_index(&self) -> i32 {
        self.seldom.turret_selection.current_turret_index
    }

    /// Ares TechnoClass_Update (Ares.dll 1004B320, hook 0x6F9E50, `#1208`):
    /// a `PassengerTurret=` type's current turret (`+0x124`) is its passenger
    /// count, at most 17 and `TurretCount - 1`.
    pub(crate) fn update_passenger_turret(&mut self, object: &ObjectType) {
        if object.techno_combat().movement().passenger_turret() {
            let passengers =
                i32::try_from(self.passenger_role().passenger_count()).unwrap_or(i32::MAX);
            self.seldom.turret_selection.current_turret_index =
                passengers.min(17).min(object.turret_count.wrapping_sub(1));
        }
    }

    /// TechnoClass::SetGunnerWeapon70DC70 -> TechnoType7178B0 (Ares
    /// TechnoClass_SwitchGunner 10042480 reads indices from 18 on).
    /// Charge types retain both words; out-of-range signed modes select mode0.
    /// This changes no timer, attachment or RNG state.
    /// `ares` is [`RuleSet::ares`](crate::rules::ruleset::RuleSet::ares).
    pub fn set_gunner_weapon(&mut self, mode: i32, object: &ObjectType, ares: bool) {
        if object.gunner_turrets.is_charge_turret() {
            return;
        }
        // SwitchGunner hook10042480 validates against WeaponCount when Ares
        // plays; stock retains the original eighteen-record boundary.
        let limit = if ares {
            object.weapon_count
        } else {
            WEAPON_SLOT_COUNT as i32
        };
        let mode = if (0..limit).contains(&mode) { mode } else { 0 };
        self.seldom.turret_selection.current_weapon_number = mode;
        self.set_seldom_fire_flag(super::SELDOM_FIRE_WEAPON_NUMBER, mode != 0);
        self.seldom.turret_selection.current_turret_index =
            object.gunner_turrets.turret_for_weapon(mode);
    }

    /// Retain GetROF's final duration in +2F8 as well as starting the dense
    /// rearm timer. Other rearm writers do not change this saved word.
    pub(crate) fn rearm_after_fire(
        &mut self,
        rearm_timer: &mut crate::sim::combat::rof::RearmTimer,
        frame: i32,
        duration: i32,
    ) {
        self.seldom.turret_selection.charge_turret_delay = duration;
        rearm_timer.start(frame, duration);
    }

    /// Whether [`Self::update_charge_turret`] runs for `object`'s type: a
    /// charge turret with turrets, not a Gattling. Others keep their index.
    pub(crate) fn charges_turret(object: &ObjectType) -> bool {
        object.gunner_turrets.is_charge_turret() && object.turret_count > 0 && !object.is_gattling
    }

    /// TechnoAI6FA4FB..6FA5BE, after target validity and before missions.
    /// The signed wrapping product precedes IDIV, then the result is clamped.
    /// Only drawing reads this index; no weapon, timer or RNG is changed.
    pub(crate) fn update_charge_turret(
        &mut self,
        frame: i32,
        object: &ObjectType,
        rearm_timer: crate::sim::combat::rof::RearmTimer,
    ) {
        if !Self::charges_turret(object) {
            return;
        }
        let index = self.charge_turret_index(frame, object, rearm_timer);
        // An unchanged index writes nothing.
        if self.seldom.turret_selection.current_turret_index != index {
            self.seldom.turret_selection.current_turret_index = index;
        }
    }

    /// The index [`Self::update_charge_turret`] computes at `frame`.
    fn charge_turret_index(
        &self,
        frame: i32,
        object: &ObjectType,
        rearm_timer: crate::sim::combat::rof::RearmTimer,
    ) -> i32 {
        let rearm_remaining = rearm_timer.remaining(frame);
        let delay = self.seldom.turret_selection.charge_turret_delay;
        if delay <= 0 {
            0
        } else {
            (object.turret_count.wrapping_mul(rearm_remaining) / delay)
                .clamp(0, object.turret_count - 1)
        }
    }

    /// Whether [`Self::update_charge_turret`] writes nothing at `frame` and
    /// at every later frame while the object stays as it is: not a charge
    /// turret, or its index already the one the step computes from a rearm
    /// countdown that no longer runs (paused or out; a running one moves the
    /// index as it falls).
    pub(crate) fn charge_turret_rests(
        &self,
        frame: i32,
        object: &ObjectType,
        rearm_timer: crate::sim::combat::rof::RearmTimer,
    ) -> bool {
        if !Self::charges_turret(object) {
            return true;
        }
        let timer = rearm_timer.timer();
        (timer.is_paused() || timer.expired(frame))
            && self.seldom.turret_selection.current_turret_index
                == self.charge_turret_index(frame, object, rearm_timer)
    }

    /// Raw native state for component oracle inputs; production uses the
    /// constructor, SetGunnerWeapon and charge AI above.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_gunner_selection_for_test(&mut self, weapon: i32, turret: i32) {
        self.seldom.turret_selection.current_weapon_number = weapon;
        self.set_seldom_fire_flag(super::SELDOM_FIRE_WEAPON_NUMBER, weapon != 0);
        self.seldom.turret_selection.current_turret_index = turret;
    }
}

#[cfg(all(test, tests_sim_c_g))]
#[path = "gunner_tests.rs"]
mod tests;
