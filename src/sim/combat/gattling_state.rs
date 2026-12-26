//! Gattling wind-up component state and voxel turret animation counter.

use crate::rules::gattling_type::GattlingStages;

/// Gattling weapon stage, accumulated charge value, and transient sound-loop latch.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct GattlingState {
    stage: i32,
    value: i32,
    /// Not saved: reload clears it and reinitialises the loop handle.
    #[serde(skip)]
    report_latch: bool,
}

const DEFAULT_GATTLING_STATE: GattlingState = GattlingState {
    stage: 0,
    value: 0,
    report_latch: false,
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
        let stage = self.stage;
        if stage > 0 && self.value < table.threshold(stage, elite) {
            self.set_stage(stage - 1);
        }
    }

    /// Charge the gattling state by `ticks`, optionally cycling when enabled.
    pub fn increase(
        &mut self,
        table: &GattlingStages,
        elite: bool,
        ticks: i32,
        ares_cycle: Option<bool>,
        report_count: impl Fn(i32) -> Option<i32>,
        mut stop: impl FnMut(),
        next_random: impl FnOnce() -> u32,
    ) -> Increase {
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
        if self.stage > 0 && self.value < table.threshold(self.stage, elite) {
            self.stage -= 1;
        }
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
        }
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
