//! Drive/Ship locomotor slope cache and global-frame transition timer state.

use crate::sim::timer::CdTimer;

/// Drive/Ship slope interpolation duration in frames.
pub const SLOPE_TRANSITION_FRAMES: u8 = 3;

/// Persistent slope interpolation state owned by one active or stashed Drive/Ship locomotor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SlopeTransitionState {
    previous_slope: u8,
    current_slope: u8,
    start_frame: i32,
    transition_total: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlopeRenderPhase {
    Stable(u8),
    Transition {
        from_slope: u8,
        to_slope: u8,
        phase_num: i32,
        phase_den: u8,
    },
}

impl SlopeTransitionState {
    pub fn at_binary_frame(binary_frame: u32) -> Self {
        Self {
            previous_slope: 0,
            current_slope: 0,
            start_frame: binary_frame as i32,
            transition_total: 0,
        }
    }

    pub fn snap(&mut self, sampled_slope: u8, binary_frame: u32) {
        self.previous_slope = sampled_slope;
        self.current_slope = sampled_slope;
        self.start_frame = binary_frame as i32;
        self.transition_total = 0;
    }

    pub fn sample_process_entry(&mut self, sampled_slope: u8, binary_frame: u32) {
        if sampled_slope == self.current_slope {
            return;
        }
        self.previous_slope = self.current_slope;
        self.current_slope = sampled_slope;
        self.start_frame = binary_frame as i32;
        self.transition_total = SLOPE_TRANSITION_FRAMES;
    }

    pub fn remaining(&self, binary_frame: u32) -> i32 {
        CdTimer::from_raw(self.start_frame, i32::from(self.transition_total))
            .remaining(binary_frame as i32)
    }

    pub fn render_phase(&self, binary_frame: u32) -> SlopeRenderPhase {
        let remaining = self.remaining(binary_frame);
        if self.transition_total == 0 || remaining == 0 {
            return SlopeRenderPhase::Stable(self.current_slope);
        }
        let phase_num = i32::from(self.transition_total).wrapping_sub(remaining);
        if phase_num >= i32::from(self.transition_total) {
            SlopeRenderPhase::Stable(self.current_slope)
        } else {
            SlopeRenderPhase::Transition {
                from_slope: self.previous_slope,
                to_slope: self.current_slope,
                phase_num,
                phase_den: self.transition_total,
            }
        }
    }

    pub const fn previous_slope(&self) -> u8 {
        self.previous_slope
    }

    pub const fn current_slope(&self) -> u8 {
        self.current_slope
    }

    pub fn hash_fields(&self) -> (u8, u8, i32, u8) {
        (
            self.previous_slope,
            self.current_slope,
            self.start_frame,
            self.transition_total,
        )
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn from_fields_for_test(
        previous_slope: u8,
        current_slope: u8,
        start_frame: i32,
        transition_total: u8,
    ) -> Self {
        Self {
            previous_slope,
            current_slope,
            start_frame,
            transition_total,
        }
    }
}
