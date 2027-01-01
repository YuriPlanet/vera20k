//! Gattling wind-up component state and voxel turret animation counter.

use crate::rules::gattling_type::GattlingStages;
use crate::rules::phobos_rate_down::PhobosRateDown;

/// Gattling weapon stage, accumulated charge value, and transient sound-loop latch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct GattlingState {
    stage: i32,
    value: i32,
    /// Not saved: reload clears it and reinitialises the loop handle.
    #[serde(skip)]
    report_latch: bool,
    /// Phobos `TechnoExt::AccumulatedGattlingValue`: decay ticks accumulated
    /// while `RateDown.Delay` holds the value back.
    #[serde(default)]
    rate_down_accumulated: i32,
    /// Phobos `TechnoExt::ShouldUpdateGattlingValue`: false until the first
    /// decay after a charge, so the delay applies to that first stretch.
    #[serde(default)]
    rate_down_should_update: bool,
    /// Phobos `TechnoExt::LastTargetID`, `0xFFFFFFFF` while no target set the
    /// reset. Only a `RateDown.Reset` reset writes it.
    #[serde(default = "no_rate_down_target")]
    rate_down_last_target: u32,
}

fn no_rate_down_target() -> u32 {
    u32::MAX
}

impl Default for GattlingState {
    fn default() -> Self {
        Self {
            stage: 0,
            value: 0,
            report_latch: false,
            rate_down_accumulated: 0,
            rate_down_should_update: false,
            rate_down_last_target: u32::MAX,
        }
    }
}

const DEFAULT_GATTLING_STATE: GattlingState = GattlingState {
    stage: 0,
    value: 0,
    report_latch: false,
    rate_down_accumulated: 0,
    rate_down_should_update: false,
    rate_down_last_target: u32::MAX,
};

impl crate::util::sparse::SparseDefault for GattlingState {
    fn sparse_default() -> &'static Self {
        &DEFAULT_GATTLING_STATE
    }
}

/// What a charge step did beyond updating stage and value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Increase {
    /// The stage rose: the loop is hard-stopped.
    pub stage_up: bool,
    /// The report branch ran: its draw picked `item` from the `Report=` list
    /// of weapon `weapon_index` (`2 * stage`, after any stage-up).
    pub report: Option<Report>,
}

/// One report pick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Report {
    pub weapon_index: i32,
    pub item: u32,
}

/// What a Phobos-delayed decay writes to the gattling value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RateDownWrite {
    /// Still inside `RateDown.Delay` (or the delay is negative): leave the
    /// value alone.
    Skip,
    /// Native zeroes the value when the decay amount is zero.
    Zero,
    Subtract(i32),
}

impl GattlingState {
    pub fn stage(&self) -> i32 {
        self.stage
    }

    pub fn value(&self) -> i32 {
        self.value
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn report_latch(&self) -> bool {
        self.report_latch
    }

    /// Store a non-negative stage; negative values are ignored.
    pub fn set_stage(&mut self, stage: i32) {
        if stage >= 0 {
            self.stage = stage;
        }
    }

    /// Store a non-negative value; negative values are ignored.
    pub fn set_value(&mut self, value: i32) {
        if value >= 0 {
            self.value = value;
        }
    }

    /// Subtract `amount`, clamping to zero when negative or when `amount == 0`.
    pub fn decrease_value(&mut self, amount: i32) {
        let value = self.value.wrapping_sub(amount);
        self.value = if value < 0 || amount == 0 { 0 } else { value };
    }

    /// Building idle decay: decrease by `RateDown` and drop one stage if below
    /// the current stage's threshold, leaving the report latch unchanged.
    pub fn idle_decay(&mut self, table: &GattlingStages, elite: bool) {
        self.decrease_value(table.rate_down());
        self.step_down_if_below(table, elite);
    }

    /// Building idle decay under the Phobos `DecreaseValue` hook
    /// (`0x70DE40`): the accumulated ticks wait out `RateDown.Delay` and use
    /// the cover rate at low ammo. The native stage test still runs.
    pub fn idle_decay_phobos(
        &mut self,
        table: &GattlingStages,
        elite: bool,
        settings: &PhobosRateDown,
        ammo: i32,
    ) {
        let write = self.decrease_rate_down_write(settings, ammo, table.rate_down());
        self.apply_rate_down_write(write);
        self.step_down_if_below(table, elite);
    }

    fn step_down_if_below(&mut self, table: &GattlingStages, elite: bool) {
        let stage = self.stage;
        if stage > 0 && self.value < table.threshold(stage, elite) {
            self.set_stage(stage - 1);
        }
    }

    /// Phobos `DecreaseValue` hook write (`0x70DE40`): one accumulated tick
    /// per call, waits out `RateDown.Delay` while `ShouldUpdateGattlingValue`
    /// is clear, then subtracts `rateDown * remain` and clears the
    /// accumulator.
    fn decrease_rate_down_write(
        &mut self,
        settings: &PhobosRateDown,
        ammo: i32,
        stock_rate: i32,
    ) -> RateDownWrite {
        if settings.delay < 0 {
            return RateDownWrite::Skip;
        }
        self.rate_down_accumulated = self.rate_down_accumulated.wrapping_add(1);
        let mut remain = self.rate_down_accumulated;
        if !self.rate_down_should_update {
            remain = remain.wrapping_sub(settings.delay);
        }
        if remain <= 0 {
            return RateDownWrite::Skip;
        }
        self.rate_down_accumulated = 0;
        self.rate_down_should_update = true;
        let rate = settings.rate_down(stock_rate, ammo);
        if rate == 0 {
            return RateDownWrite::Zero;
        }
        RateDownWrite::Subtract(rate.wrapping_mul(remain))
    }

    /// Phobos `UpdateGattlingStage` hook write (`0x70E01E`): the same delay
    /// over the call's `ticks`; zero ticks zero the value, while a negative
    /// delay leaves the value untouched.
    fn update_rate_down_write(
        &mut self,
        settings: &PhobosRateDown,
        ammo: i32,
        ticks: i32,
        stock_rate: i32,
    ) -> RateDownWrite {
        if settings.delay < 0 {
            return RateDownWrite::Skip;
        }
        self.rate_down_accumulated = self.rate_down_accumulated.wrapping_add(ticks);
        let mut remain = self.rate_down_accumulated;
        if !self.rate_down_should_update {
            remain = remain.wrapping_sub(settings.delay);
        }
        if remain <= 0 && ticks != 0 {
            return RateDownWrite::Skip;
        }
        self.rate_down_accumulated = 0;
        self.rate_down_should_update = true;
        if ticks == 0 {
            return RateDownWrite::Zero;
        }
        let rate = settings.rate_down(stock_rate, ammo);
        if rate == 0 {
            return RateDownWrite::Zero;
        }
        RateDownWrite::Subtract(rate.wrapping_mul(remain))
    }

    fn apply_rate_down_write(&mut self, write: RateDownWrite) {
        match write {
            RateDownWrite::Skip => {}
            RateDownWrite::Zero => self.value = 0,
            RateDownWrite::Subtract(step) => {
                let value = self.value.wrapping_sub(step);
                self.value = if value <= 0 { 0 } else { value };
            }
        }
    }

    /// Phobos `TechnoExt::UpdateGattlingRateDownReset`
    /// (`Ext/Techno/Body.Update.cpp:633`): with `RateDown.Reset=yes`, a new,
    /// changed or lost target zeroes the value, stage and decay accumulator.
    /// Returns whether the old stage was non-zero so the caller can run the
    /// native `GattlingRateDown(0)` call.
    pub fn reset_rate_down(
        &mut self,
        settings: &PhobosRateDown,
        target_unique: Option<u32>,
    ) -> bool {
        if !settings.reset {
            return false;
        }
        let key = target_unique.unwrap_or(u32::MAX);
        if target_unique.is_some() && self.rate_down_last_target == key {
            return false;
        }
        let old_stage = self.stage;
        self.rate_down_last_target = key;
        self.rate_down_accumulated = 0;
        self.rate_down_should_update = false;
        self.value = 0;
        self.stage = 0;
        old_stage != 0
    }

    /// Charge the gattling state by `ticks`, optionally cycling when enabled.
    pub fn increase(
        &mut self,
        table: &GattlingStages,
        elite: bool,
        ticks: i32,
        phobos_active: bool,
        ares_cycle: Option<bool>,
        report_count: impl Fn(i32) -> Option<i32>,
        mut stop: impl FnMut(),
        next_random: impl FnOnce() -> u32,
    ) -> Increase {
        // Phobos `TechnoClass_GattlingRateUp_GattlingRateDownReset`
        // (`0x70DE70`): every spin-up restarts the rate-down delay state while
        // the extension is active.
        if phobos_active {
            self.rate_down_accumulated = 0;
            self.rate_down_should_update = false;
        }
        let stages = table.weapon_stages();
        let before = self.value;
        let below_cap = before < table.threshold(stages, elite);
        if below_cap {
            self.value = before.wrapping_add(table.rate_up().wrapping_mul(ticks));
        }
        let tested = match ares_cycle {
            None => before,
            Some(cyclic) => {
                if !below_cap && cyclic {
                    self.value = 0;
                    self.stage = 0;
                    stop();
                    self.report_latch = false;
                }
                self.value
            }
        };
        let mut effects = Increase::default();
        let mut stage = self.stage;
        if stage >= 0
            && stage < stages.wrapping_sub(1)
            && table.threshold(stage + 1, elite) <= tested
        {
            stage += 1;
            self.stage = stage;
            self.report_latch = false;
            effects.stage_up = true;
            stop();
        }
        if !self.report_latch {
            let weapon_index = stage.wrapping_mul(2);
            if let Some(count) = report_count(weapon_index).filter(|&count| count > 0) {
                stop();
                let item = next_random() % count as u32;
                self.report_latch = true;
                effects.report = Some(Report { weapon_index, item });
            }
        }
        effects
    }

    /// Decay the gattling stage by `ticks`, releasing any latched sound loop.
    pub fn update(
        &mut self,
        table: &GattlingStages,
        elite: bool,
        ticks: i32,
        release: impl FnOnce(),
    ) -> bool {
        let released = self.report_latch;
        release();
        self.report_latch = false;
        let step = table.rate_down().wrapping_mul(ticks);
        let value = self.value.wrapping_sub(step);
        self.value = if value < 0 || step == 0 { 0 } else { value };
        self.step_down_if_below(table, elite);
        released
    }

    /// [`Self::update`] under the Phobos `UpdateGattlingStage` decay hook
    /// (`0x70E01E`): the release at `0x70E013` precedes the hook, and the
    /// native stage test still follows the hook's value write.
    pub fn update_phobos(
        &mut self,
        table: &GattlingStages,
        elite: bool,
        ticks: i32,
        settings: &PhobosRateDown,
        ammo: i32,
        release: impl FnOnce(),
    ) -> bool {
        let released = self.report_latch;
        release();
        self.report_latch = false;
        let write = self.update_rate_down_write(settings, ammo, ticks, table.rate_down());
        self.apply_rate_down_write(write);
        self.step_down_if_below(table, elite);
        released
    }

    /// Release any held report loop on limbo.
    pub fn limbo(&mut self, release: impl FnOnce()) -> bool {
        release();
        std::mem::take(&mut self.report_latch)
    }

    /// Construct from explicit fields for fixtures.
    #[cfg(any(test, feature = "test-support"))]
    pub fn from_fields(stage: i32, value: i32, report_latch: bool) -> Self {
        Self {
            stage,
            value,
            report_latch,
            ..Self::default()
        }
    }

    /// Install the Phobos rate-down fields for fixtures.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_rate_down_state_for_test(
        &mut self,
        accumulated: i32,
        should_update: bool,
        last_target: u32,
    ) {
        self.rate_down_accumulated = accumulated;
        self.rate_down_should_update = should_update;
        self.rate_down_last_target = last_target;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn rate_down_state_for_test(&self) -> (i32, bool, u32) {
        (
            self.rate_down_accumulated,
            self.rate_down_should_update,
            self.rate_down_last_target,
        )
    }

    /// Rewinding within a replay keeps the sound-loop decision. Player
    /// saves clear it on purpose. Repeating the decision consumes RNG.
    pub fn resume_report_loop(&mut self) {
        self.report_latch = true;
    }

    /// Whether a `Report=` loop handle is still held.
    pub const fn report_latched(&self) -> bool {
        self.report_latch
    }
}

/// Voxel turret animation frame counter (read only by presentation).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct TurretAnimCounter {
    frame: i32,
}

impl TurretAnimCounter {
    pub const fn frame(self) -> i32 {
        self.frame
    }

    pub fn advance(&mut self) {
        self.frame = self.frame.wrapping_add(1);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, frame: i32) {
        self.frame = frame;
    }
}
