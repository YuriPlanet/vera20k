//! The visibility last sampled by each primary radar pixel. A Map cell
//! notification schedules its projected rectangle, while the tracker and
//! old viewport outline schedule individual pixels.

use super::compose::RadarVisibility;
use super::geometry::NativeRadarSurfaceGeometry;
use super::terrain::{DUMMY_CELL, NO_CELL};
use crate::sim::vision::{FLAG_GAP_FOG, FLAG_REVEALED};

pub(super) struct DirtyRadarPixels {
    geometry: NativeRadarSurfaceGeometry,
    width: usize,
    marks: Vec<bool>,
}

impl DirtyRadarPixels {
    pub fn new(geometry: NativeRadarSurfaceGeometry) -> Self {
        let (width, height) = geometry.generated_size();
        Self {
            geometry,
            width: width as usize,
            marks: vec![false; (width * height) as usize],
        }
    }

    pub fn mark_cell(&mut self, cell: (u16, u16)) {
        if let Some(rect) = self.geometry.dirty_cell_pixels(cell) {
            self.mark_rect(rect);
        }
    }

    pub fn mark_rect(&mut self, [left, top, right, bottom]: [i32; 4]) {
        let (w, h) = self.geometry.generated_size();
        let left = left.clamp(0, w);
        let right = right.clamp(left, w);
        for row in top.clamp(0, h) as usize..bottom.clamp(0, h) as usize {
            let start = row * self.width;
            self.marks[start + left as usize..start + right as usize].fill(true);
        }
    }

    /// Radar event erase (0x00660540) invokes XSurface's pixel callback on
    /// each of its four old edges, independent of the event's draw colour.
    pub fn mark_outline(&mut self, corners: [(i32, i32); 4]) {
        let (w, h) = self.geometry.generated_size();
        for i in 0..4 {
            let from = corners[i];
            let to = corners[(i + 1) % 4];
            crate::render::surface_line::visit_line_inclusive(
                from.into(),
                to.into(),
                [0, 0, w, h],
                |[x, y]| self.mark((x, y)),
            );
        }
    }

    pub fn mark(&mut self, pixel: (i32, i32)) {
        if let Some(index) = self.index(pixel) {
            self.marks[index] = true;
        }
    }

    pub fn mark_aperture(&mut self, (x, y): (u32, u32)) {
        let (ox, oy) = self.geometry.aperture_offset();
        self.mark((x as i32 - ox, y as i32 - oy));
    }

    pub fn contains_aperture(&self, (x, y): (u32, u32)) -> bool {
        let (ox, oy) = self.geometry.aperture_offset();
        self.index((x as i32 - ox, y as i32 - oy))
            .is_some_and(|index| self.marks[index])
    }

    pub fn marked_aperture_pixels(&self) -> impl Iterator<Item = (i32, i32)> + '_ {
        let (ox, oy) = self.geometry.aperture_offset();
        self.marks
            .iter()
            .enumerate()
            .filter(|(_, marked)| **marked)
            .map(move |(i, _)| (ox + (i % self.width) as i32, oy + (i / self.width) as i32))
    }

    pub fn any(&self) -> bool {
        self.marks.contains(&true)
    }

    fn index(&self, (x, y): (i32, i32)) -> Option<usize> {
        let (width, height) = self.geometry.generated_size();
        if (0..width).contains(&x) && (0..height).contains(&y) {
            Some(y as usize * self.width + x as usize)
        } else {
            None
        }
    }
}

/// The same raised Cell pair that `compose.wgsl` uses with the live plane.
pub(super) fn sample_visibility(plane: RadarVisibility<'_>, cells: [u32; 2]) -> u8 {
    let flags_of = |cell| match plane {
        RadarVisibility::Revealed => FLAG_REVEALED,
        RadarVisibility::Plane { dummy, .. } if cell == DUMMY_CELL => dummy,
        RadarVisibility::Plane { flags, size, .. } => {
            let (x, y) = (cell as u16, (cell >> 16) as u16);
            if x < size.0 && y < size.1 {
                flags[usize::from(y) * usize::from(size.0) + usize::from(x)]
            } else {
                0
            }
        }
        RadarVisibility::Shrouded => 0,
        RadarVisibility::Pixels { .. } => unreachable!("sample a live visibility plane"),
    };
    let first = flags_of(cells[0]);
    let second = if cells[1] == NO_CELL {
        first
    } else {
        flags_of(cells[1])
    };
    ((first | second) & FLAG_REVEALED) | ((first & second) & FLAG_GAP_FOG)
}

/// A new radar, or `RefreshRadar @ 0x00657CE0`, samples the whole surface.
pub(super) fn fill_visibility(cache: &mut Vec<u8>, cells: &[[u32; 2]], plane: RadarVisibility<'_>) {
    cache.clear();
    cache.extend(cells.iter().map(|&pair| sample_visibility(plane, pair)));
}

pub(super) fn repaint_visibility(
    cache: &mut [u8],
    cells: &[[u32; 2]],
    plane: RadarVisibility<'_>,
    dirty: &DirtyRadarPixels,
) {
    debug_assert_eq!(cache.len(), cells.len());
    for ((value, &pair), &marked) in cache.iter_mut().zip(cells).zip(&dirty.marks) {
        if marked {
            *value = sample_visibility(plane, pair);
        }
    }
}
