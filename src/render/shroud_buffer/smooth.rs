// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Presentation-only smoothing for the translucent fog of war. Keep history
//! on the flat world lattice, so moving the camera never drags fog with it.

use super::{CellBlits, NEUTRAL, TRANSPARENT};
use crate::map::terrain::{TILE_HEIGHT, TILE_WIDTH};

const DX: i32 = TILE_WIDTH as i32 / 2;
const DY: i32 = TILE_HEIGHT as i32 / 2;
// The cubic filter reaches two cells along either map axis.
pub(super) const MARGIN: [i32; 2] = [4 * DX, 4 * DY];
// Response times for a pair of cascaded low-pass filters. A change of
// destination retains both the current brightness and its momentum.
// Let sight open a little faster than it closes, without a long trail.
const OPEN_MS: f32 = 52.0;
const CLOSE_MS: f32 = 62.0;

/// Four consecutive rows in map coordinates, centered between cell centers.
/// Each row has four light values and four bits identifying the samples
/// that can contribute to the mist. Shroud still affects the light.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct Patch {
    origin: [i32; 2],
    rows: [[u8; 4]; 4],
    explored: [u8; 4],
}

#[derive(Clone, Copy)]
struct Response {
    dt: f32,
    decay: f32,
}

impl Response {
    fn new(elapsed: u64, response_ms: f32) -> Self {
        let dt = elapsed as f32 / response_ms;
        Self {
            dt,
            decay: (-dt).exp(),
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Sample {
    first: f32,
    second: f32,
    value: u8,
    target: u8,
    valid: bool,
    explored: bool,
}

impl Sample {
    fn advance(self, target: u8, explored: bool, open: Response, close: Response) -> Self {
        let goal = f32::from(target);
        let settled = Self {
            first: goal,
            second: goal,
            value: target,
            target,
            valid: true,
            explored,
        };
        if !self.valid || (self.target == target && self.value == target && self.first == goal) {
            return settled;
        }
        // Exact step response over the elapsed presentation time. Changing
        // the target on each tick cannot restart or stall the transition.
        let step = if goal > self.second { open } else { close };
        let delta = self.first - goal;
        let first = goal + delta * step.decay;
        let second = goal + (self.second - goal + delta * step.dt) * step.decay;
        if (first - goal).abs() < 0.25 && (second - goal).abs() < 0.25 {
            return settled;
        }
        Self {
            first,
            second,
            value: second.round() as u8,
            ..settled
        }
    }
}

// Projected rows are staggered. Advancing one map cell increases the row
// and moves one column right (+X) or left (+Y). Pad for the outer stencils.
#[derive(Default)]
struct Grid {
    left: i32,
    top: i32,
    width: usize,
    height: usize,
    data: Vec<Sample>,
}

impl Grid {
    fn prepare(&mut self, blits: &[CellBlits], camera: [i32; 2]) {
        self.height = 0;
        self.data.clear();
        let (Some(first), Some(last)) = (blits.first(), blits.last()) else {
            return;
        };
        let (mut left, mut right) = (first.origin[0], first.origin[0]);
        for blit in blits {
            left = left.min(blit.origin[0]);
            right = right.max(blit.origin[0]);
        }
        self.left = (left + camera[0]) / DX - 4;
        self.top = (first.origin[1] + camera[1]) / DY - 4;
        self.width = ((right - left) / DX + 9) as usize;
        self.height = ((last.origin[1] - first.origin[1]) / DY + 9) as usize;
        self.data
            .resize(self.width * self.height, Sample::default());
    }

    fn index(&self, x: i32, y: i32) -> Option<usize> {
        let col = (x - self.left) as usize;
        let row = (y - self.top) as usize;
        (col < self.width && row < self.height).then(|| row * self.width + col)
    }

    fn patch(&self, index: usize, origin: [i32; 2]) -> Patch {
        let first = index - 2 * self.width;
        let mut explored = [0; 4];
        let rows = std::array::from_fn(|j| {
            let row = first + j * (self.width - 1);
            std::array::from_fn(|i| {
                let sample = self.data[row + i * (self.width + 1)];
                explored[j] |= u8::from(sample.explored) << i;
                sample.value
            })
        });
        Patch {
            origin,
            rows,
            explored,
        }
    }
}

pub(super) struct SmoothFog {
    tones: [u8; 16],
    previous: Grid,
    current: Grid,
    pub(super) patches: Vec<Patch>,
    pub(super) moving: bool,
    pub(super) has_dense_mist: bool,
}

impl SmoothFog {
    pub(super) fn new(frames: &[Vec<u8>], canvas: [u32; 2]) -> Option<Self> {
        if canvas != [TILE_WIDTH as u32, TILE_HEIGHT as u32] || frames.len() < 16 {
            return None;
        }
        // Keep the art's own bright and dim levels. A partial edge contributes
        // the mean of its written pixels, excluding the transparent corners.
        let tones = std::array::from_fn(|i| {
            let mut sum = 0u32;
            let mut count = 0;
            for &pixel in &frames[i] {
                if pixel != TRANSPARENT {
                    sum += u32::from(pixel);
                    count += 1;
                }
            }
            (sum + count / 2)
                .checked_div(count)
                .unwrap_or(u32::from(NEUTRAL)) as u8
        });
        Some(Self {
            tones,
            previous: Grid::default(),
            current: Grid::default(),
            patches: Vec::new(),
            moving: false,
            has_dense_mist: false,
        })
    }

    pub(super) fn dim_range(&self) -> f32 {
        f32::from(NEUTRAL.saturating_sub(self.tones[15]).max(1))
    }

    pub(super) fn reset(&mut self) {
        self.current.height = 0;
        self.moving = false;
        self.has_dense_mist = false;
    }

    pub(super) fn update(&mut self, blits: &[CellBlits], camera: [i32; 2], elapsed: u64) {
        std::mem::swap(&mut self.previous, &mut self.current);
        self.current.prepare(blits, camera);
        let open = Response::new(elapsed, OPEN_MS);
        let close = Response::new(elapsed, CLOSE_MS);
        self.moving = false;
        self.has_dense_mist = false;
        // Positive filter weights cannot deepen the darkest eligible
        // sample. Allow for 8-bit rounding below the 0.76 drift threshold.
        let dense = NEUTRAL - (self.dim_range() * 0.75) as u8;
        self.patches.clear();
        let tone = |frame: u16| {
            self.tones
                .get(usize::from(frame))
                .copied()
                .unwrap_or(NEUTRAL)
        };
        let position = |blit: &CellBlits| {
            (
                (blit.origin[0] + camera[0]) / DX,
                (blit.origin[1] + camera[1]) / DY,
            )
        };
        for blit in blits {
            let (x, y) = position(blit);
            let old = self
                .previous
                .index(x, y)
                .map(|i| self.previous.data[i])
                .unwrap_or_default();
            let [ground, mut fog] = blit.frames.map(tone);
            if blit.unit_light > 0 {
                let dim = self.tones[15];
                let range = u16::from(NEUTRAL.saturating_sub(dim));
                let lift = (range * u16::from(blit.unit_light) + 127) / 255;
                fog = fog.max(dim + lift as u8);
            }
            let target = ground.saturating_sub(NEUTRAL.saturating_sub(fog));
            // Re-evaluate eligibility even when the light is still fading.
            let explored = blit.frames[0] == 0 && blit.frames[1] != super::NO_FRAME;
            let sample = old.advance(target, explored, open, close);
            self.has_dense_mist |= explored && sample.value < dense;
            self.moving |= sample.first != f32::from(target) || sample.second != f32::from(target);
            let index = self.current.index(x, y).unwrap();
            self.current.data[index] = sample;
        }
        self.patches.extend(blits.iter().map(|blit| {
            let (x, y) = position(blit);
            let index = self.current.index(x, y).unwrap();
            self.current.patch(index, blit.origin)
        }));
    }
}

#[cfg(all(test, tests_render_s_z))]
mod tests {
    use super::*;

    fn field() -> SmoothFog {
        let mut frames = vec![vec![66, TRANSPARENT]; 16];
        frames[0][0] = NEUTRAL;
        assert!(SmoothFog::new(&frames[..15], [60, 30]).is_none());
        assert!(SmoothFog::new(&frames, [32, 24]).is_none());
        SmoothFog::new(&frames, [60, 30]).unwrap()
    }

    fn cell(ground: u16, fog: u16, light: u8) -> CellBlits {
        CellBlits {
            origin: [-DX, DY],
            frames: [ground, fog],
            unit_light: light,
        }
    }

    fn read(fog: &mut SmoothFog, blit: CellBlits, camera: [i32; 2], ms: u64) -> u8 {
        fog.update(&[blit], camera, ms);
        fog.patches[0].rows[1][1]
    }

    #[test]
    fn all_sixteen_mist_bits_follow_the_same_cells_as_the_light_filter() {
        let mut fog = field();
        let mut cells = Vec::new();
        for y in -1..=2 {
            for x in -1..=2 {
                let mut blit = if x == y {
                    cell(0, 15, 0)
                } else {
                    cell(15, 0, 0)
                };
                blit.origin = [(x - y) * DX, (x + y) * DY];
                cells.push(blit);
            }
        }
        cells.sort_by_key(|cell| cell.origin[1]);
        let center = cells.iter().position(|cell| cell.origin == [0, 0]).unwrap();
        fog.update(&cells, [0; 2], 0);
        assert_eq!(fog.patches[center].rows, [[66; 4]; 4]);
        assert_eq!(fog.patches[center].explored, [1, 2, 4, 8]);

        // The fog channel is disabled after defeat. Its mist must vanish
        // even while a previous light value is fading.
        cells[center].frames = [0, super::super::NO_FRAME];
        fog.update(&cells, [0; 2], 1);
        assert!(fog.moving);
        assert_eq!(fog.patches[center].explored, [1, 0, 4, 8]);
    }

    #[test]
    fn only_dense_explored_fog_needs_mist_animation() {
        let mut fog = field();
        for (sample, visible) in [
            (cell(0, 15, 0), true),
            (cell(0, 15, 128), false),
            (cell(0, 0, 0), false),
            (cell(15, 15, 0), false),
            (cell(0, super::super::NO_FRAME, 0), false),
        ] {
            fog.reset();
            read(&mut fog, sample, [0; 2], 0);
            assert_eq!(fog.has_dense_mist, visible);
        }
    }

    #[test]
    fn clearing_and_returning_stay_close_as_a_unit_passes() {
        let mut fog = field();
        let dark = cell(0, 15, 0);
        let bright = cell(0, 0, 0);
        let low = read(&mut fog, dark, [0; 2], 0);
        let opened = read(&mut fog, bright, [0; 2], 96) - low;
        fog.reset();
        let high = read(&mut fog, bright, [0; 2], 0);
        let closed = high - read(&mut fog, dark, [0; 2], 96);

        // Near halfway, the visible edge leads the returning edge slightly.
        let span = high - low;
        assert!(closed < span / 2 && opened > span / 2);
        assert!(opened - closed <= span / 8);
    }

    #[test]
    fn brightness_retains_velocity_on_retarget_and_rests_after_reversing() {
        let mut field = field();
        let dark = cell(0, 15, 0);
        let bright = cell(0, 0, 0);
        assert_eq!(read(&mut field, dark, [0; 2], 0), 66);
        let rising = read(&mut field, bright, [0; 2], 70);
        assert!((67..127).contains(&rising));
        let turned = read(&mut field, dark, [0; 2], 5);
        assert!(turned >= rising && turned < 127);
        assert!(field.moving);
        assert_eq!(read(&mut field, dark, [0; 2], 1000), 66);
        assert!(!field.moving);
        // Full unit sight changes only the fog contribution.
        field.reset();
        assert_eq!(read(&mut field, cell(15, 15, 255), [0; 2], 0), 66);
        field.reset();
        assert_eq!(read(&mut field, cell(15, 15, 0), [0; 2], 0), 5);
    }

    #[test]
    fn scrolling_tracks_the_world_and_fades_are_frame_rate_independent() {
        let mut field = field();
        let dark = cell(0, 15, 0);
        let bright = cell(0, 0, 0);
        read(&mut field, dark, [0; 2], 0);
        let once = read(&mut field, bright, [0; 2], 96);
        field.reset();
        read(&mut field, dark, [0; 2], 0);
        for n in 1..=6 {
            let camera = [n * 7, -n * 3];
            let mut blit = bright;
            blit.origin = [bright.origin[0] - camera[0], bright.origin[1] - camera[1]];
            let value = read(&mut field, blit, camera, 16);
            if n == 6 {
                assert_eq!(value, once);
            }
        }
        assert_eq!(read(&mut field, bright, [3000, 1500], 0), 127);
        assert!(!field.moving);
        field.update(&[], [0; 2], 0);
        assert_eq!(read(&mut field, dark, [0; 2], 0), 66);
    }
}
