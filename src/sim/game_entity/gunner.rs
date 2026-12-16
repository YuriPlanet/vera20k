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
    /// Phobos `TechnoExt::ChargeTurretTimer` (`Ext/Techno/Body.h:42`,
    /// `Hooks.cpp:225-255`): counts a `ChargeTurret.Delays=` interval in
    /// place of the rearm timer. A stock Techno never starts it, so the
    /// default (stopped) timer keeps stock behavior; old saves load as
    /// stopped.
    #[serde(default)]
    charge_turret_timer: crate::sim::timer::CdTimer,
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
            charge_turret_timer: crate::sim::timer::CdTimer::from_raw(
                crate::sim::timer::PAUSED_START_FRAME,
                0,
            ),
        }
    }
}

impl GameEntity {
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_charge_turret_state_for_test(
        &mut self,
        delay: i32,
        timer: crate::sim::timer::CdTimer,
    ) {
        self.seldom.turret_selection.charge_turret_delay = delay;
        self.seldom.turret_selection.charge_turret_timer = timer;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn charge_turret_state_for_test(&self) -> (i32, crate::sim::timer::CdTimer) {
        (
            self.seldom.turret_selection.charge_turret_delay,
            self.seldom.turret_selection.charge_turret_timer,
        )
    }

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
    ///
    /// Phobos `SetChargeTurretDelay` (`Ext/Techno/Hooks.Firing.cpp:997-1013`,
    /// hooks `0x6FE4A4` and `0x6FF29E`): when the fired weapon carries a
    /// `ChargeTurret.Delays=` list, the entry for this burst slot (the last
    /// entry covers slots past the list; `burst_slot` is the 0-based slot,
    /// negative/wrapped as Phobos' `size_t` sees it) replaces +2F8 and starts
    /// `ChargeTurretTimer` when positive. A zero or negative entry leaves +2F8
    /// at the rearm duration and leaves the timer as it was.
    pub(crate) fn rearm_after_fire(
        &mut self,
        rearm_timer: &mut crate::sim::combat::rof::RearmTimer,
        frame: i32,
        duration: i32,
        charge_turret_delays: &[i32],
        burst_slot: i32,
    ) {
        let selection = &mut self.seldom.turret_selection;
        selection.charge_turret_delay = duration;
        if !charge_turret_delays.is_empty() {
            let index = usize::try_from(burst_slot)
                .ok()
                .filter(|&slot| slot < charge_turret_delays.len())
                .unwrap_or(charge_turret_delays.len() - 1);
            let delay = charge_turret_delays[index];
            if delay > 0 {
                selection.charge_turret_delay = delay;
                selection.charge_turret_timer.start(frame, delay);
            }
        }
        rearm_timer.start(frame, duration);
    }

    /// Whether [`Self::update_charge_turret`] runs for `object`'s type: a
    /// charge turret with turrets, not a Gattling. Others keep their index.
    pub(crate) fn charges_turret(object: &ObjectType) -> bool {
        object.gunner_turrets.is_charge_turret() && object.turret_count > 0 && !object.is_gattling
    }

    /// TechnoAI6FA4FB..6FA5BE, after target validity and before missions,
    /// with Phobos `TechnoClass_AI_ChargeTurret` (`Ext/Techno/Hooks.cpp:225`,
    /// hook `0x6FA540`): `ChargeTurretTimer` overrides the rearm countdown
    /// whenever it has started (`HasStarted()`), and an unstarted timer's
    /// `Expired()` clears it with `Stop()`. The signed wrapping product
    /// precedes IDIV, then the result is clamped. Only drawing reads this
    /// index; no weapon, timer or RNG is changed.
    pub(crate) fn update_charge_turret(
        &mut self,
        frame: i32,
        object: &ObjectType,
        rearm_timer: crate::sim::combat::rof::RearmTimer,
    ) {
        if !Self::charges_turret(object) {
            return;
        }
        let delay = self.seldom.turret_selection.charge_turret_delay;
        if delay <= 0 {
            if self.seldom.turret_selection.current_turret_index != 0 {
                self.seldom.turret_selection.current_turret_index = 0;
            }
            return;
        }
        let (time_left, stop_timer) = self.charge_turret_reading(frame, rearm_timer);
        if stop_timer {
            self.seldom.turret_selection.charge_turret_timer = Default::default();
        }
        let index = Self::charge_turret_index_from(time_left, delay, object);
        // An unchanged index writes nothing.
        if self.seldom.turret_selection.current_turret_index != index {
            self.seldom.turret_selection.current_turret_index = index;
        }
    }

    /// Phobos `TechnoClass_AI_ChargeTurret`: the time left the formula reads,
    /// and whether the stopped/expired branch writes `Stop()` on the timer.
    fn charge_turret_reading(
        &self,
        frame: i32,
        rearm_timer: crate::sim::combat::rof::RearmTimer,
    ) -> (i32, bool) {
        let timer = self.seldom.turret_selection.charge_turret_timer;
        if timer.is_ticking() || timer.has_time_left(frame) {
            (timer.remaining(frame), false)
        } else {
            // `else if (ChargeTurretTimer.Expired()) ChargeTurretTimer.Stop();`
            (rearm_timer.remaining(frame), !timer.in_progress(frame))
        }
    }

    fn charge_turret_index_from(time_left: i32, delay: i32, object: &ObjectType) -> i32 {
        (object.turret_count.wrapping_mul(time_left) / delay).clamp(0, object.turret_count - 1)
    }

    /// Whether [`Self::update_charge_turret`] writes nothing at `frame` and
    /// at every later frame while the object stays as it is: not a charge
    /// turret, or its index already the one the step computes from a
    /// countdown that no longer runs (paused or out; a running one moves the
    /// index as it falls). A started `ChargeTurretTimer` replaces the rearm
    /// countdown, so a running one keeps the object awake and an unstarted one
    /// that `Stop()` would change also blocks rest.
    pub(crate) fn charge_turret_rests(
        &self,
        frame: i32,
        object: &ObjectType,
        rearm_timer: crate::sim::combat::rof::RearmTimer,
    ) -> bool {
        if !Self::charges_turret(object) {
            return true;
        }
        let delay = self.seldom.turret_selection.charge_turret_delay;
        if delay <= 0 {
            let timer = rearm_timer.timer();
            return (timer.is_paused() || timer.expired(frame))
                && self.seldom.turret_selection.current_turret_index == 0;
        }
        let charge_timer = self.seldom.turret_selection.charge_turret_timer;
        let rearm = rearm_timer.timer();
        let (time_left, moves) = if charge_timer.is_ticking() || charge_timer.has_time_left(frame) {
            (
                charge_timer.remaining(frame),
                charge_timer.is_ticking() && charge_timer.has_time_left(frame),
            )
        } else {
            if !charge_timer.in_progress(frame) && charge_timer != Default::default() {
                return false;
            }
            (
                rearm_timer.remaining(frame),
                !(rearm.is_paused() || rearm.expired(frame)),
            )
        };
        if moves {
            return false;
        }
        self.seldom.turret_selection.current_turret_index
            == Self::charge_turret_index_from(time_left, delay, object)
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
