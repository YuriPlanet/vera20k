//! VERA's optional HD radar (`[VERA] HdRadar=`, off by default).
//!
//! When the sidebar draws at a whole multiple of its own pixels (a zoomed
//! match, or a larger sidebar), the radar can use them: its generated primary
//! is built at the same multiple, so map cells the native surface averages
//! together get their own pixels. Presentation only; the simulation never
//! reads it.
//!
//! - Terrain: the native sampler (`GenerateTerrainSurface @ 0x006547C0`) at
//!   the larger size, kept beside the native surface by [`super::terrain`].
//! - Shroud and fog: each HD pixel takes the cell the native inverse
//!   (`RenderCellPixel @ 0x00655CB8`) names for it at the larger zoom, raised
//!   and tested under the same rule as the native pixels.
//! - Objects, radar events and beacons keep their native pixels and are drawn
//!   over the terrain as blocks, so they cover the cells they always did.
//! - A click takes the cell under its HD pixel ([`super::interaction`]).
//!
//! The GPU composes it from the native composite ([`super::compose`]).

use crate::render::batch::{BatchRenderer, BatchTexture};

use super::compose::{PICTURE_FORMAT, RadarVisibility, SurfaceTextures, input_texture, write_rows};
use super::geometry::NativeRadarSurfaceGeometry;
use super::helpers::{MINIMAP_HEIGHT, MINIMAP_WIDTH};
use super::visibility_cache::{DirtyRadarPixels, fill_visibility, sample_visibility};

/// The HD radar's inputs and picture on the GPU.
pub(super) struct HdRadar {
    scale: u32,
    /// The HD aperture, `scale` times the native 140x108: the minimap's copy
    /// frame reads it with the native texture's normalized coordinates.
    picture: BatchTexture,
    textures: SurfaceTextures,
    cells: Vec<[u32; 2]>,
    flags: Vec<u8>,
    pub(super) visibility: wgpu::Texture,
    /// The HD terrain revision `textures` holds.
    revision: u64,
    /// Where the HD surface starts in the HD aperture: native's centring
    /// (`RebuildRadarSurfaces @ 0x00654650`) times `scale`.
    origin: [i32; 2],
    size: [i32; 2],
}

impl HdRadar {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        native: NativeRadarSurfaceGeometry,
        scale: u32,
        shroud_cells: Vec<[u32; 2]>,
        (words, revision): (&[u16], u64),
    ) -> Self {
        let geometry = native.subdivided(scale);
        let offset = native.aperture_offset();
        let scaled = scale as i32;
        let (width, height) = geometry.generated_size();
        Self {
            scale,
            picture: batch.create_render_target_texture(
                device,
                MINIMAP_WIDTH * scale,
                MINIMAP_HEIGHT * scale,
                PICTURE_FORMAT,
            ),
            textures: SurfaceTextures::new(device, queue, (width, height), &shroud_cells, words),
            cells: shroud_cells,
            flags: Vec::new(),
            visibility: input_texture(
                device,
                "HD radar visibility",
                [width.max(1) as u32, height.max(1) as u32],
                wgpu::TextureFormat::R8Uint,
            ),
            revision,
            origin: [offset.0.max(0) * scaled, offset.1.max(0) * scaled],
            size: [width, height],
        }
    }

    pub const fn scale(&self) -> u32 {
        self.scale
    }

    pub const fn origin(&self) -> [i32; 2] {
        self.origin
    }

    pub const fn size(&self) -> [i32; 2] {
        self.size
    }

    pub fn picture(&self) -> &BatchTexture {
        &self.picture
    }

    pub(super) fn textures(&self) -> &SurfaceTextures {
        &self.textures
    }

    pub fn has_cached_visibility(&self) -> bool {
        !self.flags.is_empty()
    }

    /// Each fine texel keeps its own last visible cell pair. A mark on the
    /// primary repaints exactly the HD block corresponding to that pixel.
    pub fn repaint_visibility(
        &mut self,
        queue: &wgpu::Queue,
        seed: Option<RadarVisibility<'_>>,
        live: RadarVisibility<'_>,
        dirty: &DirtyRadarPixels,
    ) -> bool {
        let [w, h] = self.size;
        let mut rows = h..0;
        if let Some(plane) = seed {
            fill_visibility(&mut self.flags, &self.cells, plane);
            rows = 0..h;
        }
        let scale = self.scale as i32;
        for (x, y) in dirty.marked_aperture_pixels() {
            let left = x * scale - self.origin[0];
            let top = y * scale - self.origin[1];
            for v in top.max(0)..(top + scale).min(h) {
                for u in left.max(0)..(left + scale).min(w) {
                    let i = (v * w + u) as usize;
                    let flag = sample_visibility(live, self.cells[i]);
                    if self.flags[i] != flag {
                        self.flags[i] = flag;
                        rows.start = rows.start.min(v);
                        rows.end = rows.end.max(v + 1);
                    }
                }
            }
        }
        if self.flags.is_empty() || rows.is_empty() {
            return false;
        }
        write_rows(
            queue,
            &self.visibility,
            rows.start as u32,
            w as u32,
            &self.flags[(rows.start * w) as usize..(rows.end * w) as usize],
        );
        true
    }

    /// Upload the HD terrain where its revision changed.
    /// Upload `words` if they changed, returning whether they did.
    pub fn refresh(&mut self, queue: &wgpu::Queue, (words, revision): (&[u16], u64)) -> bool {
        let changed = revision != self.revision;
        if changed {
            self.textures.write_words(queue, words);
            self.revision = revision;
        }
        changed
    }
}
