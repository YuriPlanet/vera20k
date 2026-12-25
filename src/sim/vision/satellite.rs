// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! A SpySat pass is a window on the projected fog plane. Derive the orbit
//! from match time so snapshots, pauses and additional uplinks share a phase.

use crate::map::playfield::PlayfieldBounds;

const PERIOD_MS: u64 = 60_000;
const CROSSING_MS: i32 = 20_000;
const DWELL_MS: i32 = 6_000;
const SUBCELL: i32 = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SatellitePass {
    // Horizontal coordinates use x-y in subcells. Vertical bounds are
    // inclusive rows of x+y on the same lattice as ordinary unit sight.
    front: i32,
    tail: i32,
    left: i32,
    right: i32,
    top: i32,
    bottom: i32,
}

impl SatellitePass {
    pub fn at(bounds: PlayfieldBounds, time_ms: u64) -> Option<Self> {
        let elapsed = (time_ms % PERIOD_MS) as i32;
        if elapsed >= CROSSING_MS + DWELL_MS {
            return None;
        }
        // Only valid, representable map dimensions can supply a pass.
        let [base, x, y, width, height] = [
            bounds.base,
            bounds.off_fc,
            bounds.off_100,
            bounds.off_104,
            bounds.off_108,
        ];
        if base <= 0
            || width <= 0
            || height <= 0
            || [base, x, y, width, height]
                .iter()
                .any(|&v| u16::try_from(v).is_err())
        {
            return None;
        }
        let minute = time_ms / PERIOD_MS;
        let left = 2 * x - base;
        let right = left + 2 * width;
        let (start, end) = if minute.is_multiple_of(2) {
            (left, right)
        } else {
            (right, left)
        };
        let position = |t: i32| {
            start * SUBCELL
                + (i64::from((end - start) * SUBCELL) * i64::from(t) / i64::from(CROSSING_MS))
                    as i32
        };

        // Start in the centre and skip a lane each minute. Partition the
        // actual playable rows, including any remainder on asymmetric maps.
        let rows = 2 * height + 2;
        let lanes = rows.min(5);
        let stride = if lanes == 5 { 2 } else { 1 };
        let lane = (lanes / 2 + (minute % lanes as u64) as i32 * stride) % lanes;
        let edge = |i| base + 2 * y + rows * i / lanes;
        Some(Self {
            front: position(elapsed),
            tail: position(elapsed - DWELL_MS),
            left: left + 1,
            right: right - 1,
            top: edge(lane) + 1,
            bottom: edge(lane + 1),
        })
    }

    /// Screen-space diamond coordinates shared by the two radar projections.
    /// A cell centre is one projected row below its northern corner.
    pub fn projected(self) -> [f32; 6] {
        [
            self.front as f32 / SUBCELL as f32,
            self.tail as f32 / SUBCELL as f32,
            self.top as f32 + 0.5,
            self.bottom as f32 + 1.5,
            self.left as f32 - 0.5,
            self.right as f32 + 0.5,
        ]
    }

    pub(super) fn illuminate(self, [width, height]: [u16; 2], light: &mut [u8]) {
        let lo = self.front.min(self.tail);
        let hi = self.front.max(self.tail);
        // Clip the rotated rectangle per row. Visit just the moving window,
        // with a one-cell feather at each end for the fog renderer.
        let left = (lo.div_euclid(SUBCELL) - 1).max(self.left);
        let right = (hi.div_euclid(SUBCELL) + 1).min(self.right);
        let first = ((self.top - right) / 2).max(0);
        let last = ((self.bottom - left) / 2).min(i32::from(height) - 1);
        for y in first..=last {
            let row = y as usize * usize::from(width);
            let begin = (left + y).max(self.top - y).max(0);
            let end = (right + y).min(self.bottom - y).min(i32::from(width) - 1);
            for x in begin..=end {
                let at = (x - y) * SUBCELL;
                let distance = (at - lo).min(hi - at);
                let strength = (128 + distance.div_euclid(2)).clamp(0, 255) as u8;
                let cell = &mut light[row + x as usize];
                *cell = (*cell).max(strength);
            }
        }
    }
}

#[cfg(all(test, tests_sim_world))]
mod tests {
    use super::*;

    const MAP: PlayfieldBounds = PlayfieldBounds {
        base: 26,
        off_fc: 3,
        off_100: 4,
        off_104: 20,
        off_108: 17,
    };

    #[test]
    fn each_minute_changes_direction_and_every_playable_cell_gets_one_pass() {
        let mut count = [0_u8; 64 * 64];
        for minute in 0..5 {
            let start = minute * PERIOD_MS;
            let first = SatellitePass::at(MAP, start).unwrap();
            let last = SatellitePass::at(MAP, start + 20_000).unwrap();
            assert_eq!(first.front < last.front, minute % 2 == 0);
            assert!(SatellitePass::at(MAP, start + 26_000).is_none());
            assert!(SatellitePass::at(MAP, start + PERIOD_MS - 1).is_none());
            let mut track = [0_u8; 64 * 64];
            for seconds in (0..26).step_by(2) {
                SatellitePass::at(MAP, start + seconds * 1_000)
                    .unwrap()
                    .illuminate([64, 64], &mut track);
            }
            for (visits, strength) in count.iter_mut().zip(track) {
                *visits += u8::from(strength >= 128);
            }
        }
        for y in 0..64 {
            for x in 0..64 {
                let expected = MAP.contains_geometry_packed(x, y);
                assert_eq!(count[(y * 64 + x) as usize], u8::from(expected), "{x},{y}");
            }
        }
    }

    #[test]
    fn the_front_and_tail_follow_game_time_and_leave_existing_sight_alone() {
        let sample = |ms| {
            let mut light = [0; 64 * 64];
            light[25 * 64 + 25] = 255;
            let pass = SatellitePass::at(MAP, ms).unwrap();
            pass.illuminate([64, 64], &mut light);
            assert_eq!(light[25 * 64 + 25], 255);
            light[26 * 64 + 26]
        };
        assert!(sample(9_933) < 128);
        assert_eq!(sample(10_000), 128);
        assert_eq!(sample(13_000), 255);
        assert_eq!(sample(16_000), 128);
        assert!(sample(16_066) < 128);
        assert_eq!(sample(18_000), 0);
        assert_eq!(
            SatellitePass::at(MAP, 13_000),
            SatellitePass::at(MAP, 613_000)
        );
    }

    #[test]
    fn invalid_map_limits_cannot_spill_outside_the_view() {
        for value in [0, -1, i32::MIN, i32::MAX] {
            let invalid = PlayfieldBounds {
                off_104: value,
                ..MAP
            };
            assert!(SatellitePass::at(invalid, 12_000).is_none());
        }
        let pass = SatellitePass::at(MAP, 12_000).unwrap();
        let mut short = [0; 2];
        pass.illuminate([2, 1], &mut short);
        assert_eq!(short, [0, 0]);
    }
}
