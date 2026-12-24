//! Terrain for the instanced voxel vertex shader. A page describes the cells
//! under many nearby units, with the one-cell north/west and two-cell south/east
//! apron the depth probes need. One texture row per page, one upload per picture.

use super::{CellCoord, DepthCell};

use crate::map::bridge_facts::{
    BRIDGE_FLAG_DESTROYED_OR_RAMP, BRIDGE_FLAG_EXTRA_SIDE, BRIDGE_FLAG_STRUCTURAL,
};
use crate::map::cell_index::MAX_CELL_SIDE;

/// Maximum absolute base adjustment when the GPU supplies the terrain term.
pub const MAX_ADJUST: i32 = 8192;

/// Keep a clipped vertical body inside the stored depth range. Its bottom
/// seed can move by the pan plus the view height, and the row walk by at
/// most another third of the height. Leave 32 rows for terrain (-2..=22),
/// quantisation, rounding and the one-row seed offset. This also covers
/// tall views at wide zoom when the camera has not panned far.
pub fn bounded_view(view_height: f32, pan: f32) -> bool {
    const MARGIN: i32 = crate::render::native_z::DEFAULT_Z - MAX_ADJUST - 32;
    view_height > 0.0 && pan.abs() + view_height * (4.0 / 3.0) <= MARGIN as f32
}

/// Bit 13 on a page-backed voxel asks the vertex shader to add the
/// cell's palette brightness. The other low bits retain the sprite's
/// native depth flags. SHP draws have a separate encoding.
pub const CELL_LIGHT: u32 = 1 << 13;
pub const GRADIENT_MASK: u32 = ((1 << 15) - 1) & !CELL_LIGHT;
const LIGHT_BIAS: i32 = 1 << 19;
const SPECIAL: u32 =
    BRIDGE_FLAG_STRUCTURAL | BRIDGE_FLAG_DESTROYED_OR_RAMP | BRIDGE_FLAG_EXTRA_SIDE;

#[cfg(all(test, tests_render_a_r))]
#[path = "foot_depth_gpu_tests.rs"]
mod tests;

const SIDE: usize = 16;
const PITCH: usize = SIDE + 3;
const WORDS: usize = PITCH * PITCH;
const PAGES: usize = 128;
const ACROSS: usize = MAX_CELL_SIDE as usize / SIDE;
const _: () = assert!(ACROSS * SIDE == MAX_CELL_SIDE as usize);

// A 19 by 19 upload only pays for itself when many units need the same
// neighborhood. Track density, never terrain facts, across pictures.
const WARMUP: u8 = 64;
const REJECTED: u8 = u8::MAX;
const _: () = assert!(PAGES < REJECTED as usize);

#[derive(Clone, Copy, Default)]
struct Page {
    uses: u8,
    crowded: bool,
    /// One-based row index, zero before a pack attempt.
    row: u8,
}

#[derive(Default)]
pub struct DepthPages {
    directory: Vec<Page>,
    words: Vec<u32>,
}

impl DepthPages {
    /// Upper bits of a voxel gradient for the shader, or zero for CPU depth.
    /// Bits 15..16 encode diagonal, north/south or east/west. Bits 17..24
    /// are the two local coordinates and 25..31 address the uploaded row.
    pub fn gradient(
        &mut self,
        [x, y]: CellCoord,
        facing: u16,
        mut lookup: impl FnMut(CellCoord) -> DepthCell,
    ) -> u32 {
        let (x, y) = (x as usize, y as usize);
        if x >= ACROSS * SIDE || y >= ACROSS * SIDE {
            return 0;
        }
        if self.directory.is_empty() {
            self.directory.resize(ACROSS * ACROSS, Page::default());
        }
        let entry = &mut self.directory[y / SIDE * ACROSS + x / SIDE];
        entry.uses = entry.uses.saturating_add(1);
        if entry.row == 0 {
            let threshold = if entry.crowded { 4 } else { WARMUP };
            if entry.uses <= threshold {
                return 0;
            }
            let page = self.words.len() / WORDS;
            if page == PAGES || !pack_page(&mut self.words, x, y, &mut lookup) {
                entry.row = REJECTED;
                return 0;
            }
            entry.row = 1 + page as u8;
        }
        if entry.row == REJECTED {
            return 0;
        }
        let axis = match crate::util::direction_tables::dir_from_facing16(facing) {
            0 | 4 => 2,
            2 | 6 => 3,
            _ => 1,
        };
        let page = u32::from(entry.row - 1);
        let local = ((y % SIDE) * SIDE + x % SIDE) as u32;
        (page << 25) | (local << 17) | (axis << 15)
    }

    fn address(key: u32) -> Option<usize> {
        if key & (3 << 15) == 0 {
            return None;
        }
        let x = (key >> 17) as usize & 15;
        let y = (key >> 21) as usize & 15;
        let page = (key >> 25) as usize;
        Some(page * WORDS + (y + 1) * PITCH + x + 1)
    }

    /// The shadow anchor uses this same cell. Ramps need more than its
    /// level, and bridge decks never enter these pages.
    pub fn flat_level(&self, key: u32) -> Option<i8> {
        let word = *self.words.get(Self::address(key)?)?;
        (word & 256 == 0).then_some(word as i8)
    }

    /// The renderer uses either classic or smooth lighting this frame.
    /// Share its signed brightness per occupied cell. A zero upper field
    /// means no unit has needed this cell's light yet.
    pub fn set_light(&mut self, key: u32, read: impl FnOnce() -> i32) -> bool {
        let Some(cell) = Self::address(key).and_then(|index| self.words.get_mut(index)) else {
            return false;
        };
        if *cell >> 12 == 0 {
            let value = read();
            if !(-LIGHT_BIAS + 1..LIGHT_BIAS).contains(&value) {
                return false;
            }
            *cell |= ((value + LIGHT_BIAS) as u32) << 12;
        }
        true
    }

    pub(crate) fn rows(&self) -> &[[u32; WORDS]] {
        self.words.as_chunks::<WORDS>().0
    }

    pub(crate) fn clear(&mut self) {
        for page in &mut self.directory {
            page.crowded = page.uses > WARMUP;
            page.uses = 0;
            page.row = 0;
        }
        self.words.clear();
    }
}

fn pack_page(
    words: &mut Vec<u32>,
    x: usize,
    y: usize,
    lookup: &mut impl FnMut(CellCoord) -> DepthCell,
) -> bool {
    let start = words.len();
    let left = (x / SIDE * SIDE) as i16 - 1;
    let top = (y / SIDE * SIDE) as i16 - 1;
    words.reserve(WORDS);
    for dy in 0..PITCH as i16 {
        for dx in 0..PITCH as i16 {
            let at = [left + dx, top + dy];
            let cell = lookup(at);
            // These need the CPU's alias, column, tunnel or split rules.
            if cell.is_dummy || cell.coord != at || cell.low_bridge || cell.flags & SPECIAL != 0 {
                words.truncate(start);
                return false;
            }
            words.push(
                u32::from(cell.level as u8)
                    | (u32::from(cell.ramp != 0) << 8)
                    | (u32::from(cell.tmp_height > 36) << 9)
                    | (u32::from(cell.overlay_rock.is_some()) << 10)
                    | (u32::from(cell.overlay_rock == Some(true)) << 11),
            );
        }
    }
    true
}

const fn extent(rows: usize) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width: WORDS as u32,
        height: rows as u32,
        depth_or_array_layers: 1,
    }
}

pub(crate) fn texture(device: &wgpu::Device) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        texture_binding_view_dimension: None,
        label: Some("Voxel terrain depth pages"),
        size: extent(PAGES),
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R32Uint,
        usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}
