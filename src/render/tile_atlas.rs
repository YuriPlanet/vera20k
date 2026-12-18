//! Texture atlas for terrain tiles — packs many tile images into one GPU texture.
//!
//! Instead of one GPU texture per tile (expensive context switches), all tile
//! images are packed into a single large texture. Each tile gets a UV rectangle
//! that the Z-depth terrain shader uses to sample the correct region.
//!
//! ## Atlas layout and zoom-out mipmaps
//! Tiles are shelf-packed (tallest first, left-to-right in rows) into slots
//! aligned to `1 << (mip_levels - 1)` (up to 6 levels / 32 px alignment, so a
//! standard 60×30 tile fits in a 64×32 slot with padding to spare). Each tile's
//! base plane keeps unmodified level-0 RGBA for pixel-exact 100%/zoomed-in
//! rendering and crisp cutouts, while its paired sRGB mip chain is generated
//! strictly inside its own slot in linear light:
//! - Only visible terrain pixels (excluding outside-diamond transparency and
//!   palette-index-0 slope filler via `TileImage::mip_mask`) contribute to
//!   downsampled mip levels `1..mip_levels`, weighted by covered level-0 pixel
//!   count.
//! - Every mip level `0..mip_levels` dilates uncovered slot texels from that
//!   tile's own covered edges so bilinear/trilinear filtering maintains steady
//!   brightness with no diamond-edge seams, slope seams, or atlas bleed.
//!
//! ## Dependency rules
//! - Part of render/ — depends on render/gpu, render/batch.
//! - Reads TileKey/TileImage from map/theater (simple data types, no logic).

use std::collections::HashMap;

use crate::map::theater::{TileImage, TileKey};
use crate::render::atlas_growth;
use crate::render::batch::{BatchRenderer, BatchTexture};
use crate::util::lookup_hash::LookupMap;

/// Padding between tiles in the atlas (pixels) at level 0.
const TILE_PADDING: u32 = 1;

/// Maximum mip levels built for zoom-out terrain filtering (levels 0..=5:
/// 100%, 50%, 25%, 12.5%, 6.25%, 3.125%). A standard 60×30 tile fits in a
/// 64×32 block (2×1 texels at level 5) with minimal packing overhead while
/// covering deep zoom-out levels smoothly.
pub const MAX_MIP_LEVELS: u32 = 6;

/// UV coordinates and rendering metadata for a tile within the atlas texture.
#[derive(Debug, Clone, Copy)]
pub struct TileUV {
    /// Top-left UV coordinate in the atlas (0.0..1.0).
    pub uv_origin: [f32; 2],
    /// UV width and height (0.0..1.0).
    pub uv_size: [f32; 2],
    /// Actual pixel dimensions of this tile image.
    pub pixel_size: [f32; 2],
    /// Draw offset from the standard diamond origin (in pixels).
    /// A cliff tile with extra data above the diamond has draw_offset[1] < 0.
    pub draw_offset: [f32; 2],
}

/// A GPU texture atlas containing all terrain tiles for the current map.
///
/// Created once at map load time. The batch renderer uses `get_uv()` to
/// look up per-tile UV coordinates when building sprite instances.
pub struct TileAtlas {
    /// The GPU texture containing all packed tiles, as encoded colour.
    pub texture: BatchTexture,
    /// Parallel R8 depth atlas — same UV layout as color, one byte per pixel.
    /// Contains per-pixel Z-depth from TMP files for occlusion (cliffs, ramps).
    pub depth_texture_view: wgpu::TextureView,
    /// Pre-built bind group for the Z-depth pipeline (color + sampler + R8
    /// depth + sRGB mip view + mip parameters).
    /// Used by `draw_with_buffer_zdepth()` in the render pass. VERA-only,
    /// experimental: the HD twin's binding while [`Self::bind_hd_twin`] has
    /// it on.
    pub zdepth_bind_group: wgpu::BindGroup,
    /// Number of mip levels built in the tile atlas (`1..=MAX_MIP_LEVELS`).
    mip_levels: u32,
    /// Tile key → UV rectangle + rendering metadata. Lookup-only: the
    /// terrain instance build reads it for every visible cell each draw.
    uv_map: LookupMap<TileKey, TileUV>,
    /// VERA's HD art terrain (`render::hd_terrain::RgbaTwin`), when this
    /// start has a pack with tiles.
    hd: Option<crate::render::hd_terrain::RgbaTwin>,
}

impl TileAtlas {
    /// VERA-only, experimental (`docs/en/zoom-one-pass.md`): whether the tile
    /// draws read the atlas's HD twin this frame (`on`: the camera is at 100%
    /// or zoomed in with HD art on, `render::hd_art::bind_hd_twins`), which
    /// `zdepth_bind_group` then binds; the twin is made the first time and
    /// takes a few more pack pictures each frame.
    pub fn bind_hd_twin(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        on: bool,
    ) {
        let Some(twin) = self.hd.as_mut() else {
            return;
        };
        let depth = &self.depth_texture_view;
        twin.bind(device, queue, &mut self.zdepth_bind_group, on, |hd| {
            batch.create_zdepth_hd_bind_group(device, hd, depth)
        });
    }

    /// VERA-only, experimental: a number that changes whenever the HD
    /// twin's art changes under `zdepth_bind_group` (`RgbaTwin::generation`).
    pub fn hd_generation(&self) -> u64 {
        self.hd
            .as_ref()
            .map_or(0, crate::render::hd_terrain::RgbaTwin::generation)
    }

    /// Look up UV and rendering data for a tile. Returns None if not in the atlas.
    pub fn get_uv(&self, key: TileKey) -> Option<TileUV> {
        self.uv_map.get(&key).copied()
    }

    /// Number of tiles in the atlas.
    pub fn tile_count(&self) -> usize {
        self.uv_map.len()
    }

    /// Number of mip levels resident in the tile atlas (`1..=MAX_MIP_LEVELS`).
    pub fn mip_level_count(&self) -> u32 {
        self.mip_levels
    }
}

/// Build a texture atlas from pre-loaded tile images using aligned shelf packing
/// and per-tile linear-light zoom-out mipmaps.
pub fn build_atlas(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    batch: &BatchRenderer,
    tiles: &HashMap<TileKey, TileImage>,
) -> TileAtlas {
    if tiles.is_empty() {
        let rgba: Vec<u8> = vec![0u8; 4];
        let texture: BatchTexture =
            batch.create_encoded_texture_on_device(device, queue, &rgba, 1, 1);
        let depth_texture_view = create_r8_texture(device, queue, &[0u8], 1, 1);
        let zdepth_bind_group =
            batch.create_zdepth_bind_group_on_device(device, &texture.view, &depth_texture_view);
        return TileAtlas {
            texture,
            depth_texture_view,
            zdepth_bind_group,
            mip_levels: 1,
            uv_map: LookupMap::default(),
            hd: None,
        };
    }

    let max_texture_dim: u32 = device.limits().max_texture_dimension_2d;
    let built = build_atlas_cpu(tiles, max_texture_dim);

    log::info!(
        "Tile atlas: {}x{} px ({:.1} MB, {} mip levels), {} tiles (shelf-packed)",
        built.width,
        built.height,
        (built.total_gpu_bytes() as f64) / (1024.0 * 1024.0),
        built.mip_levels,
        built.uv_map.len()
    );

    let (texture, srgb_mip_view) = if built.mip_levels > 1 {
        let (tex, mip_view) = batch.create_encoded_mip_texture_on_device(
            device,
            queue,
            &built.base_rgba,
            &built.mip_chain_rgba,
            [built.width, built.height],
            built.mip_levels,
        );
        (tex, Some(mip_view))
    } else {
        let tex = batch.create_encoded_texture_on_device(
            device,
            queue,
            &built.base_rgba,
            built.width,
            built.height,
        );
        (tex, None)
    };

    if built.left_out > 0 {
        log::error!(
            "Tile atlas: {} tiles past the {}x{} px page this GPU allows are left out",
            built.left_out,
            built.width,
            built.height
        );
    }

    let depth_texture_view =
        create_r8_texture(device, queue, &built.depth_buf, built.width, built.height);
    let zdepth_bind_group = match &srgb_mip_view {
        Some(mip_view) => batch.create_zdepth_mip_bind_group_on_device(
            device,
            &texture.view,
            mip_view,
            &depth_texture_view,
        ),
        None => {
            batch.create_zdepth_bind_group_on_device(device, &texture.view, &depth_texture_view)
        }
    };

    log::info!(
        "Tile depth atlas: {}x{} R8 ({:.1} KB)",
        built.width,
        built.height,
        (built.width as u64 * built.height as u64) as f64 / 1024.0,
    );

    // The HD twin hashes unmodified 1x tile bytes (`hd_terrain::RgbaTwin`).
    let hd = crate::render::hd_art::pack_available()
        .then(|| {
            crate::render::hd_terrain::RgbaTwin::new(
                "tile atlas",
                built.base_rgba,
                [built.width, built.height],
                built.pictures,
                [255, 0, 255],
            )
        })
        .flatten();

    TileAtlas {
        texture,
        depth_texture_view,
        zdepth_bind_group,
        mip_levels: built.mip_levels,
        uv_map: built.uv_map,
        hd,
    }
}

/// CPU-side planned layout for the tile atlas at a chosen mip level count.
struct AtlasLayoutPlan {
    width: u32,
    height: u32,
    mip_levels: u32,
    slot_sizes: Vec<[u32; 2]>,
    placements: Vec<atlas_growth::ShelfPlacement>,
}

/// CPU-built tile atlas planes ready for GPU upload and unit-test inspection.
struct BuiltAtlasCpu {
    width: u32,
    height: u32,
    mip_levels: u32,
    /// Exact unmodified level-0 RGBA (pixel-exact 100%/zoomed-in reads, crisp
    /// cutouts, and HD twin hash source).
    base_rgba: Vec<u8>,
    /// Contiguous dilated sRGB mip chain (`0..mip_levels`, empty when
    /// `mip_levels == 1`), uploaded directly without a second CPU copy.
    mip_chain_rgba: Vec<u8>,
    depth_buf: Vec<u8>,
    uv_map: LookupMap<TileKey, TileUV>,
    pictures: Vec<([u32; 2], [u32; 2])>,
    left_out: usize,
}

impl BuiltAtlasCpu {
    fn total_gpu_bytes(&self) -> usize {
        self.base_rgba.len() + self.mip_chain_rgba.len()
    }

    #[cfg(all(test, tests_render_s_z))]
    fn mip_level(&self, level: u32) -> &[u8] {
        let mut offset = 0usize;
        for l in 0..level {
            let w = (self.width >> l).max(1) as usize;
            let h = (self.height >> l).max(1) as usize;
            offset += w * h * 4;
        }
        let w = (self.width >> level).max(1) as usize;
        let h = (self.height >> level).max(1) as usize;
        &self.mip_chain_rgba[offset..offset + w * h * 4]
    }
}

/// Choose the deepest mip chain (`MAX_MIP_LEVELS` down to 1) whose block-aligned
/// shelves fit inside `max_texture_dim` without dropping tiles.
fn plan_atlas_layout(sizes: &[[u32; 2]], max_texture_dim: u32) -> AtlasLayoutPlan {
    let max_texture_dim = max_texture_dim.max(1);
    for mip_levels in (2..=MAX_MIP_LEVELS).rev() {
        let align = 1u32 << (mip_levels - 1);
        if max_texture_dim < align {
            continue;
        }
        let aligned_max_dim = max_texture_dim - (max_texture_dim % align);
        let mut slot_sizes = Vec::with_capacity(sizes.len());
        let mut fits_all = true;
        for &[w, h] in sizes {
            let Some(sw) = w
                .checked_add(TILE_PADDING)
                .and_then(|v| v.checked_next_multiple_of(align))
            else {
                fits_all = false;
                break;
            };
            let Some(sh) = h
                .checked_add(TILE_PADDING)
                .and_then(|v| v.checked_next_multiple_of(align))
            else {
                fits_all = false;
                break;
            };
            if sw > aligned_max_dim || sh > aligned_max_dim {
                fits_all = false;
                break;
            }
            slot_sizes.push([sw, sh]);
        }
        if !fits_all {
            continue;
        }
        let plan = atlas_growth::plan_initial_shelves(
            &slot_sizes,
            atlas_growth::InitialShelfPolicy {
                padding: 0,
                max_dim: aligned_max_dim,
                split_pages: false,
            },
        );
        let used_height = plan.single_page_height();
        let used_width = plan
            .placements
            .iter()
            .map(|placed| placed.origin[0] + slot_sizes[placed.index][0])
            .max()
            .unwrap_or(align);
        if plan.placements.len() == sizes.len()
            && used_width <= aligned_max_dim
            && used_height <= aligned_max_dim
        {
            return AtlasLayoutPlan {
                width: used_width.max(align),
                height: used_height.max(align),
                mip_levels,
                slot_sizes,
                placements: plan.placements,
            };
        }
    }

    // Fallback: single-level atlas with 1px padding (identical to pre-mipmap layout).
    let plan = atlas_growth::plan_initial_shelves(
        sizes,
        atlas_growth::InitialShelfPolicy {
            padding: TILE_PADDING,
            max_dim: max_texture_dim,
            split_pages: false,
        },
    );
    let used_height = plan.single_page_height();
    if used_height > max_texture_dim {
        log::warn!(
            "Tile atlas height {} exceeds GPU limit {} even at max width {}",
            used_height,
            max_texture_dim,
            plan.width
        );
    }
    AtlasLayoutPlan {
        width: plan.width.max(1),
        height: used_height.min(max_texture_dim).max(1),
        mip_levels: 1,
        slot_sizes: sizes.to_vec(),
        placements: plan.placements,
    }
}

/// Build all CPU-side atlas buffers: unmodified level-0 RGBA, multi-level
/// dilated sRGB mip chain, depth plane, and UV map.
fn build_atlas_cpu(tiles: &HashMap<TileKey, TileImage>, max_texture_dim: u32) -> BuiltAtlasCpu {
    let sorted_keys = packing_order(tiles.keys().copied());
    let sizes: Vec<[u32; 2]> = sorted_keys
        .iter()
        .map(|key| [tiles[key].width, tiles[key].height])
        .collect();
    let layout = plan_atlas_layout(&sizes, max_texture_dim);
    let atlas_width = layout.width;
    let atlas_height = layout.height;
    let mip_levels = layout.mip_levels;

    let atlas_pixels = (atlas_width as usize) * (atlas_height as usize);
    let mut base_rgba: Vec<u8> = vec![0u8; atlas_pixels * 4];
    let (mut mip_chain_rgba, mip_level_ranges) = if mip_levels > 1 {
        let mut ranges = Vec::with_capacity(mip_levels as usize);
        let mut offset = 0usize;
        for level in 0..mip_levels {
            let w = (atlas_width >> level).max(1) as usize;
            let h = (atlas_height >> level).max(1) as usize;
            let len = w * h * 4;
            ranges.push((offset, offset + len));
            offset += len;
        }
        (vec![0u8; offset], ranges)
    } else {
        (Vec::new(), Vec::new())
    };
    let mut depth_buf: Vec<u8> = vec![0u8; atlas_pixels];
    let mut uv_map: LookupMap<TileKey, TileUV> =
        LookupMap::with_capacity_and_hasher(layout.placements.len(), Default::default());
    let aw: f32 = atlas_width as f32;
    let ah: f32 = atlas_height as f32;
    let mut pictures = Vec::with_capacity(layout.placements.len());
    let mut left_out = 0usize;

    let srgb_tables = (mip_levels > 1).then(SrgbTables::new);
    let mut scratch = TileMipScratch::default();

    for placed in &layout.placements {
        let [px, py] = placed.origin;
        let key = sorted_keys[placed.index];
        let tile: &TileImage = &tiles[&key];
        let slot_size = layout.slot_sizes[placed.index];
        if py.saturating_add(tile.height) > atlas_height
            || px.saturating_add(tile.width) > atlas_width
        {
            left_out += 1;
            continue;
        }
        blit_tile(&mut base_rgba, atlas_width, px, py, tile);
        if let Some(tables) = &srgb_tables {
            scratch.build_tile_slot_mips(
                tile,
                TileSlotTarget {
                    atlas_size: [atlas_width, atlas_height],
                    origin: [px, py],
                    slot_size,
                    mip_levels,
                },
                tables,
                &mut mip_chain_rgba,
                &mip_level_ranges,
            );
        }
        blit_depth(&mut depth_buf, atlas_width, px, py, tile);
        let tile_rgba_bytes = (tile.width as usize)
            .saturating_mul(tile.height as usize)
            .saturating_mul(4);
        if tile.rgba.len() == tile_rgba_bytes {
            pictures.push(([px, py], [tile.width, tile.height]));
        }

        uv_map.insert(
            key,
            TileUV {
                uv_origin: [px as f32 / aw, py as f32 / ah],
                uv_size: [tile.width as f32 / aw, tile.height as f32 / ah],
                pixel_size: [tile.width as f32, tile.height as f32],
                draw_offset: [tile.offset_x as f32, tile.offset_y as f32],
            },
        );
    }

    BuiltAtlasCpu {
        width: atlas_width,
        height: atlas_height,
        mip_levels,
        base_rgba,
        mip_chain_rgba,
        depth_buf,
        uv_map,
        pictures,
        left_out,
    }
}

/// Target slot geometry for one tile's mipmap generation pass.
#[derive(Clone, Copy)]
struct TileSlotTarget {
    atlas_size: [u32; 2],
    origin: [u32; 2],
    slot_size: [u32; 2],
    mip_levels: u32,
}

/// Reusable BFS buffers for per-level edge dilation.
#[derive(Default)]
struct DilationScratch {
    filled: Vec<bool>,
    queued: Vec<bool>,
    frontier: Vec<u32>,
    next_frontier: Vec<u32>,
    wave_colors: Vec<[f32; 3]>,
}

/// Reusable scratch buffers for per-tile mipmap generation and edge dilation.
#[derive(Default)]
struct TileMipScratch {
    lin_levels: Vec<Vec<[f32; 3]>>,
    weight_levels: Vec<Vec<f32>>,
    dilation: DilationScratch,
}

impl TileMipScratch {
    /// Build all mip levels (`0..target.mip_levels`) for one tile strictly within
    /// its aligned slot `[px..px+sw, py..py+sh)`.
    fn build_tile_slot_mips(
        &mut self,
        tile: &TileImage,
        target: TileSlotTarget,
        srgb: &SrgbTables,
        mip_chain: &mut [u8],
        level_ranges: &[(usize, usize)],
    ) {
        let expected_rgba = (tile.width as usize)
            .saturating_mul(tile.height as usize)
            .saturating_mul(4);
        if tile.width == 0 || tile.height == 0 || tile.rgba.len() != expected_rgba {
            return;
        }

        let levels = target.mip_levels as usize;
        if self.lin_levels.len() < levels {
            self.lin_levels.resize_with(levels, Vec::new);
            self.weight_levels.resize_with(levels, Vec::new);
        }

        let [sw, sh] = target.slot_size;
        let sw_usize = sw as usize;
        let count0 = sw_usize * (sh as usize);
        self.lin_levels[0].clear();
        self.lin_levels[0].resize(count0, [0.0; 3]);
        self.weight_levels[0].clear();
        self.weight_levels[0].resize(count0, 0.0);

        let pixel_count = (tile.width as usize).saturating_mul(tile.height as usize);
        let use_mip_mask = tile.mip_mask.len() == pixel_count
            && (0..pixel_count).any(|i| tile.rgba[i * 4 + 3] > 0 && tile.mip_mask[i] != 0);

        let mut any_covered = false;
        let tw = tile.width as usize;
        let th = tile.height as usize;
        for y in 0..th {
            for x in 0..tw {
                let p_idx = y * tw + x;
                let src = p_idx * 4;
                let a = tile.rgba[src + 3];
                let covered = a > 0 && (!use_mip_mask || tile.mip_mask[p_idx] != 0);
                if covered {
                    any_covered = true;
                    let dst = y * sw_usize + x;
                    self.lin_levels[0][dst] = [
                        srgb.decode[usize::from(tile.rgba[src])],
                        srgb.decode[usize::from(tile.rgba[src + 1])],
                        srgb.decode[usize::from(tile.rgba[src + 2])],
                    ];
                    self.weight_levels[0][dst] = f32::from(a) / 255.0;
                }
            }
        }

        if !any_covered {
            return;
        }

        // Downsample levels 1..mip_levels strictly from covered pixels (before
        // dilating level 0) so transparent corners never bias mip averages.
        for level in 1..levels {
            let prev_w = (sw >> (level - 1)) as usize;
            let cur_w = (sw >> level) as usize;
            let cur_h = (sh >> level) as usize;
            let cur_count = cur_w * cur_h;

            let (head, tail) = self.lin_levels.split_at_mut(level);
            let prev_lin = &head[level - 1];
            let cur_lin = &mut tail[0];
            let (w_head, w_tail) = self.weight_levels.split_at_mut(level);
            let prev_weight = &w_head[level - 1];
            let cur_weight = &mut w_tail[0];

            cur_lin.clear();
            cur_lin.resize(cur_count, [0.0; 3]);
            cur_weight.clear();
            cur_weight.resize(cur_count, 0.0);

            for y in 0..cur_h {
                let sy0 = (y * 2) * prev_w;
                let sy1 = (y * 2 + 1) * prev_w;
                for x in 0..cur_w {
                    let sx0 = x * 2;
                    let sx1 = sx0 + 1;
                    let children = [sy0 + sx0, sy0 + sx1, sy1 + sx0, sy1 + sx1];
                    let mut total_w = 0.0f32;
                    let mut acc = [0.0f32; 3];
                    for idx in children {
                        let w = prev_weight[idx];
                        if w > 0.0 {
                            total_w += w;
                            let c = prev_lin[idx];
                            acc[0] += c[0] * w;
                            acc[1] += c[1] * w;
                            acc[2] += c[2] * w;
                        }
                    }
                    let dst = y * cur_w + x;
                    if total_w > 0.0 {
                        let inv = 1.0 / total_w;
                        cur_lin[dst] = [acc[0] * inv, acc[1] * inv, acc[2] * inv];
                        cur_weight[dst] = total_w;
                    }
                }
            }
        }

        // Dilate uncovered texels at every level strictly within this tile's slot,
        // then write directly into the contiguous atlas mip chain.
        for (level, &(start, end)) in level_ranges.iter().enumerate().take(levels) {
            let cur_w = sw >> level;
            let cur_h = sh >> level;
            self.dilation.dilate_uncovered(
                &mut self.lin_levels[level],
                &self.weight_levels[level],
                cur_w,
                cur_h,
            );

            let atlas_w = (target.atlas_size[0] >> level) as usize;
            let dst_ox = (target.origin[0] >> level) as usize;
            let dst_oy = (target.origin[1] >> level) as usize;
            let atlas_buf = &mut mip_chain[start..end];
            let cur_lin = &self.lin_levels[level];
            let cur_weight = &self.weight_levels[level];
            let cur_w_usize = cur_w as usize;
            let cur_h_usize = cur_h as usize;

            for y in 0..cur_h_usize {
                for x in 0..cur_w_usize {
                    let slot_idx = y * cur_w_usize + x;
                    let dst = ((dst_oy + y) * atlas_w + (dst_ox + x)) * 4;
                    if level == 0 && cur_weight[slot_idx] > 0.0 && x < tw && y < th {
                        let src = (y * tw + x) * 4;
                        atlas_buf[dst] = tile.rgba[src];
                        atlas_buf[dst + 1] = tile.rgba[src + 1];
                        atlas_buf[dst + 2] = tile.rgba[src + 2];
                        atlas_buf[dst + 3] = 255;
                    } else {
                        let c = cur_lin[slot_idx];
                        atlas_buf[dst] = srgb.encode_u8(c[0]);
                        atlas_buf[dst + 1] = srgb.encode_u8(c[1]);
                        atlas_buf[dst + 2] = srgb.encode_u8(c[2]);
                        atlas_buf[dst + 3] = 255;
                    }
                }
            }
        }
    }
}

impl DilationScratch {
    /// Fill every uncovered (`weight == 0`) texel inside a single tile slot using
    /// isotropic wave-by-wave 8-connected BFS dilation in linear light.
    fn dilate_uncovered(&mut self, lin: &mut [[f32; 3]], weight: &[f32], width: u32, height: u32) {
        let count = (width as usize) * (height as usize);
        self.filled.clear();
        self.filled.resize(count, false);
        self.queued.clear();
        self.queued.resize(count, false);
        self.frontier.clear();

        let mut uncovered_count = 0usize;
        for (i, &w) in weight.iter().enumerate() {
            if w > 0.0 {
                self.filled[i] = true;
            } else {
                uncovered_count += 1;
            }
        }
        if uncovered_count == 0 || uncovered_count == count {
            return;
        }

        let w_i = width as i32;
        let h_i = height as i32;
        const OFFSETS: [(i32, i32, f32); 8] = [
            (-1, 0, 2.0),
            (1, 0, 2.0),
            (0, -1, 2.0),
            (0, 1, 2.0),
            (-1, -1, 1.0),
            (1, -1, 1.0),
            (-1, 1, 1.0),
            (1, 1, 1.0),
        ];

        for y in 0..h_i {
            for x in 0..w_i {
                let idx = (y * w_i + x) as usize;
                if !self.filled[idx] {
                    continue;
                }
                for &(dx, dy, _) in &OFFSETS {
                    let nx = x + dx;
                    let ny = y + dy;
                    if nx >= 0 && nx < w_i && ny >= 0 && ny < h_i {
                        let nidx = (ny * w_i + nx) as usize;
                        if !self.filled[nidx] && !self.queued[nidx] {
                            self.queued[nidx] = true;
                            self.frontier.push(nidx as u32);
                        }
                    }
                }
            }
        }

        while !self.frontier.is_empty() {
            self.wave_colors.clear();
            self.wave_colors.reserve(self.frontier.len());
            for &raw_idx in &self.frontier {
                let idx = raw_idx as i32;
                let x = idx % w_i;
                let y = idx / w_i;
                let mut sum = [0.0f32; 3];
                let mut total_w = 0.0f32;
                for &(dx, dy, nw) in &OFFSETS {
                    let nx = x + dx;
                    let ny = y + dy;
                    if nx >= 0 && nx < w_i && ny >= 0 && ny < h_i {
                        let nidx = (ny * w_i + nx) as usize;
                        if self.filled[nidx] {
                            let c = lin[nidx];
                            sum[0] += c[0] * nw;
                            sum[1] += c[1] * nw;
                            sum[2] += c[2] * nw;
                            total_w += nw;
                        }
                    }
                }
                let inv = if total_w > 0.0 { 1.0 / total_w } else { 0.0 };
                self.wave_colors.push([sum[0] * inv, sum[1] * inv, sum[2] * inv]);
            }

            for (&raw_idx, &color) in self.frontier.iter().zip(self.wave_colors.iter()) {
                let idx = raw_idx as usize;
                lin[idx] = color;
                self.filled[idx] = true;
            }

            self.next_frontier.clear();
            for &raw_idx in &self.frontier {
                let idx = raw_idx as i32;
                let x = idx % w_i;
                let y = idx / w_i;
                for &(dx, dy, _) in &OFFSETS {
                    let nx = x + dx;
                    let ny = y + dy;
                    if nx >= 0 && nx < w_i && ny >= 0 && ny < h_i {
                        let nidx = (ny * w_i + nx) as usize;
                        if !self.filled[nidx] && !self.queued[nidx] {
                            self.queued[nidx] = true;
                            self.next_frontier.push(nidx as u32);
                        }
                    }
                }
            }
            std::mem::swap(&mut self.frontier, &mut self.next_frontier);
        }
    }
}

/// Precomputed sRGB decode and sqrt-indexed linear-to-sRGB encode tables.
/// Indexing by `sqrt(linear)` spreads resolution uniformly across dark tones
/// where `c^(1/2.4)` has its steepest slope, keeping encode error below 1/25
/// of an sRGB step while avoiding per-texel `powf()` calls during atlas load.
struct SrgbTables {
    decode: [f32; 256],
    encode_sqrt: Box<[u8; 4096]>,
}

impl SrgbTables {
    fn new() -> Self {
        let decode = std::array::from_fn(|i| srgb_decode_channel(i as f32 / 255.0));
        let mut encode_sqrt = Box::new([0u8; 4096]);
        for (i, slot) in encode_sqrt.iter_mut().enumerate() {
            let u = i as f32 / 4095.0;
            *slot = linear_to_srgb_u8(u * u);
        }
        Self {
            decode,
            encode_sqrt,
        }
    }

    #[inline]
    fn encode_u8(&self, linear: f32) -> u8 {
        let idx = (linear.clamp(0.0, 1.0).sqrt() * 4095.0 + 0.5) as usize;
        self.encode_sqrt[idx.min(4095)]
    }
}

/// IEC 61966-2-1 sRGB decode matching `palette_light.wgsl::srgb_decode`.
fn srgb_decode_channel(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// IEC 61966-2-1 sRGB encode matching `palette_light.wgsl::srgb_encode`.
fn srgb_encode_channel(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.0031308 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

fn linear_to_srgb_u8(c: f32) -> u8 {
    (srgb_encode_channel(c) * 255.0).round().clamp(0.0, 255.0) as u8
}

/// Create an R8Unorm GPU texture from a single-channel byte buffer.
fn create_r8_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    data: &[u8],
    width: u32,
    height: u32,
) -> wgpu::TextureView {
    use wgpu::util::DeviceExt;
    let texture = device.create_texture_with_data(
        queue,
        &wgpu::TextureDescriptor {
            texture_binding_view_dimension: None,
            label: Some("Tile Depth Atlas R8"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        data,
    );
    texture.create_view(&Default::default())
}

/// Copy tile depth bytes (R8) into the depth atlas buffer at position (px, py).
fn blit_depth(depth_buf: &mut [u8], atlas_width: u32, px: u32, py: u32, tile: &TileImage) {
    let tw = tile.width as usize;
    let th = tile.height as usize;
    let aw = atlas_width as usize;
    let px = px as usize;
    let py = py as usize;
    for y in 0..th {
        let src_start: usize = y * tw;
        let src_end: usize = src_start + tw;
        let dst_start: usize = (py + y) * aw + px;
        let dst_end: usize = dst_start + tw;
        if src_end <= tile.depth.len() && dst_end <= depth_buf.len() {
            depth_buf[dst_start..dst_end].copy_from_slice(&tile.depth[src_start..src_end]);
        }
    }
}

/// Copy tile RGBA pixels into the atlas buffer at position (px, py).
fn blit_tile(rgba: &mut [u8], atlas_width: u32, px: u32, py: u32, tile: &TileImage) {
    let tw_bytes = (tile.width as usize) * 4;
    let th = tile.height as usize;
    let aw = atlas_width as usize;
    let px = px as usize;
    let py = py as usize;
    for y in 0..th {
        let src_start: usize = y * tw_bytes;
        let src_end: usize = src_start + tw_bytes;
        let dst_start: usize = ((py + y) * aw + px) * 4;
        let dst_end: usize = dst_start + tw_bytes;
        if src_end <= tile.rgba.len() && dst_end <= rgba.len() {
            rgba[dst_start..dst_end].copy_from_slice(&tile.rgba[src_start..src_end]);
        }
    }
}

/// The order tiles enter the shared shelf plan. The plan sorts tallest first
/// and keeps input order between equal heights, so the whole key, variant
/// included, breaks those ties: the tile map's own order differs per run.
fn packing_order(keys: impl IntoIterator<Item = TileKey>) -> Vec<TileKey> {
    let mut keys: Vec<TileKey> = keys.into_iter().collect();
    keys.sort_by_key(|key| (key.tile_id, key.sub_tile, key.variant));
    keys
}

#[cfg(all(test, tests_render_s_z))]
mod tests {
    use super::*;

    fn diamond_tile(
        width: u32,
        height: u32,
        inside_color: impl Fn(u32, u32) -> [u8; 3],
        outside_rgb: [u8; 3],
    ) -> TileImage {
        let mut rgba = Vec::with_capacity((width * height * 4) as usize);
        for y in 0..height {
            let row_w = if y + 1 >= height {
                0
            } else {
                4 * (y + 1).min(height - 1 - y)
            };
            let x0 = (width.saturating_sub(row_w)) / 2;
            let x1 = x0 + row_w;
            for x in 0..width {
                if row_w > 0 && x >= x0 && x < x1 {
                    let [r, g, b] = inside_color(x, y);
                    rgba.extend_from_slice(&[r, g, b, 255]);
                } else {
                    rgba.extend_from_slice(&[outside_rgb[0], outside_rgb[1], outside_rgb[2], 0]);
                }
            }
        }
        TileImage {
            width,
            height,
            offset_x: 0,
            offset_y: 0,
            rgba,
            depth: vec![0; (width * height) as usize],
            mip_mask: Vec::new(),
        }
    }

    /// Variants of one sub-tile pack in variant order whatever order the tile
    /// map hands them over, so the atlas layout is the same on every run.
    #[test]
    fn variants_of_one_sub_tile_pack_in_variant_order() {
        let key = |tile_id, sub_tile, variant| TileKey {
            tile_id,
            sub_tile,
            variant,
        };
        assert_eq!(
            packing_order([key(4, 1, 2), key(4, 1, 0), key(3, 9, 1), key(4, 1, 1)]),
            [key(3, 9, 1), key(4, 1, 0), key(4, 1, 1), key(4, 1, 2)]
        );
    }

    #[test]
    fn srgb_decode_encode_round_trips_every_byte() {
        let tables = SrgbTables::new();
        for byte in 0..=255u8 {
            let lin = tables.decode[usize::from(byte)];
            assert_eq!(linear_to_srgb_u8(lin), byte);
            assert_eq!(tables.encode_u8(lin), byte);
        }
        // Check dense interior linear samples agree with exact IEC sRGB encode.
        for step in 0..=1000u32 {
            let lin = step as f32 / 1000.0;
            let exact = linear_to_srgb_u8(lin);
            let fast = tables.encode_u8(lin);
            assert!(
                fast.abs_diff(exact) <= 1,
                "lin={lin}: exact={exact}, fast={fast}"
            );
        }
    }

    /// Multi-level mipmaps align every tile slot to `2^(mip_levels - 1)` so no
    /// two tiles share a mip texel at any level, and adjacent high-contrast
    /// tiles never bleed into each other.
    #[test]
    fn multi_level_mips_are_block_aligned_and_isolated_per_tile() {
        let mut tiles = HashMap::new();
        let red_key = TileKey {
            tile_id: 0,
            sub_tile: 0,
            variant: 0,
        };
        let green_key = TileKey {
            tile_id: 1,
            sub_tile: 0,
            variant: 0,
        };
        let blue_key = TileKey {
            tile_id: 2,
            sub_tile: 0,
            variant: 0,
        };
        let cliff_key = TileKey {
            tile_id: 3,
            sub_tile: 0,
            variant: 0,
        };
        // Use magenta [255, 0, 255] in transparent corners to prove transparent
        // outside-diamond pixels never leak into level-0 dilation or mips.
        tiles.insert(
            red_key,
            diamond_tile(60, 30, |_, _| [220, 40, 20], [255, 0, 255]),
        );
        tiles.insert(
            green_key,
            diamond_tile(60, 30, |_, _| [30, 210, 50], [0, 0, 252]),
        );
        tiles.insert(
            blue_key,
            diamond_tile(60, 30, |_, _| [20, 60, 230], [0, 0, 0]),
        );
        tiles.insert(
            cliff_key,
            diamond_tile(60, 55, |_, _| [180, 140, 90], [0, 0, 252]),
        );

        let built = build_atlas_cpu(&tiles, 4096);
        assert_eq!(built.mip_levels, MAX_MIP_LEVELS);
        assert!(!built.mip_chain_rgba.is_empty());
        let align = 1u32 << (built.mip_levels - 1);
        assert_eq!(built.width % align, 0);
        assert_eq!(built.height % align, 0);

        for (key, expected_rgb) in [
            (red_key, [220u8, 40, 20]),
            (green_key, [30, 210, 50]),
            (blue_key, [20, 60, 230]),
            (cliff_key, [180, 140, 90]),
        ] {
            let uv = built.uv_map[&key];
            let px = (uv.uv_origin[0] * built.width as f32).round() as u32;
            let py = (uv.uv_origin[1] * built.height as f32).round() as u32;
            assert_eq!(px % align, 0, "tile x origin aligned");
            assert_eq!(py % align, 0, "tile y origin aligned");
            let tile = &tiles[&key];
            let sw = (tile.width + TILE_PADDING).next_multiple_of(align);
            let sh = (tile.height + TILE_PADDING).next_multiple_of(align);

            // Base RGBA preserves unmodified level-0 bytes (including transparent corners
            // for HD twin hashing and exact 100% cutouts).
            for y in 0..tile.height {
                for x in 0..tile.width {
                    let src = ((y * tile.width + x) * 4) as usize;
                    let dst = (((py + y) * built.width + (px + x)) * 4) as usize;
                    assert_eq!(&built.base_rgba[dst..dst + 4], &tile.rgba[src..src + 4]);
                }
            }

            // Every mip level 0..MAX_MIP_LEVELS in this tile's slot is purely this tile's color
            // (never magenta/blue/black outside-diamond corners or neighbour tiles).
            for level in 0..built.mip_levels {
                let aw = built.width >> level;
                let ox = px >> level;
                let oy = py >> level;
                let lw = sw >> level;
                let lh = sh >> level;
                let level_buf = built.mip_level(level);
                for y in 0..lh {
                    for x in 0..lw {
                        let dst = (((oy + y) * aw + (ox + x)) * 4) as usize;
                        assert_eq!(
                            &level_buf[dst..dst + 4],
                            &[expected_rgb[0], expected_rgb[1], expected_rgb[2], 255],
                            "key={key:?} level={level} ({x},{y})"
                        );
                    }
                }
            }
        }
    }

    /// Slope/ramp tiles carry opaque palette-index-0 chroma-key blue filler
    /// inside their diamond for level-0 parity, which must be excluded from
    /// every mip level so slope ridges never get bluish seams when zoomed out.
    #[test]
    fn slope_index_zero_filler_is_excluded_from_mips_but_kept_at_level_zero() {
        let key = TileKey {
            tile_id: 7,
            sub_tile: 0,
            variant: 0,
        };
        let grass = [140u8, 150, 60];
        let chroma_blue = [0u8, 0, 124];
        let mut tile = diamond_tile(
            60,
            30,
            |_, y| if y < 15 { grass } else { chroma_blue },
            chroma_blue,
        );
        // Mark top half as non-zero terrain indices and bottom half as index-0 filler.
        let mut mask = vec![0u8; 60 * 30];
        for y in 0..15u32 {
            for x in 0..60u32 {
                let idx = (y * 60 + x) as usize;
                if tile.rgba[idx * 4 + 3] > 0 {
                    mask[idx] = 42;
                }
            }
        }
        tile.mip_mask = mask;
        let bottom_src = (20 * 60 + 30) * 4;
        let expected_bottom: [u8; 4] = tile.rgba[bottom_src..bottom_src + 4].try_into().unwrap();

        let built = build_atlas_cpu(&HashMap::from([(key, tile)]), 4096);
        assert_eq!(built.mip_levels, MAX_MIP_LEVELS);
        // Level-0 base RGBA keeps the exact unmodified bottom chroma-blue pixel for 100% parity.
        let bottom_dst = (20 * built.width as usize + 30) * 4;
        assert_eq!(
            &built.base_rgba[bottom_dst..bottom_dst + 4],
            &[chroma_blue[0], chroma_blue[1], chroma_blue[2], 255]
        );
        assert_eq!(
            &built.base_rgba[bottom_dst..bottom_dst + 4],
            &expected_bottom
        );
        // Every mip level 0..MAX_MIP_LEVELS must be pure grass with zero chroma-key blue!
        for level in 0..built.mip_levels {
            let aw = built.width >> level;
            let ah = built.height >> level;
            let level_buf = built.mip_level(level);
            for y in 0..ah {
                for x in 0..aw {
                    let dst = ((y * aw + x) * 4) as usize;
                    assert_eq!(
                        &level_buf[dst..dst + 4],
                        &[grass[0], grass[1], grass[2], 255],
                        "level={level} ({x},{y}) leaked slope filler"
                    );
                }
            }
        }
    }

    /// High-contrast checkerboard tiles average in linear light so far-zoom
    /// mips maintain steady brightness instead of darkening toward sRGB 128.
    #[test]
    fn mip_downsampling_preserves_linear_light_brightness() {
        let key = TileKey {
            tile_id: 0,
            sub_tile: 0,
            variant: 0,
        };
        let tile = diamond_tile(
            60,
            30,
            |x, y| if (x + y) % 2 == 0 { [255; 3] } else { [0; 3] },
            [0, 0, 252],
        );
        let built = build_atlas_cpu(&HashMap::from([(key, tile)]), 4096);
        assert_eq!(built.mip_levels, MAX_MIP_LEVELS);
        // True linear mean of 0 and 255 is 0.5 -> sRGB ~188 (sRGB mean would be 128).
        let expected = linear_to_srgb_u8(0.5);
        assert_eq!(expected, 188);
        for level in 1..built.mip_levels {
            let aw = built.width >> level;
            let ah = built.height >> level;
            // Sample the interior center texel of the diamond at every mip level.
            let cx = aw / 2;
            let cy = ah / 2;
            let at = ((cy * aw + cx) * 4) as usize;
            let got = built.mip_level(level)[at];
            assert!(
                got.abs_diff(expected) <= 2,
                "level {level}: expected linear-light average ~{expected}, got {got}"
            );
        }
    }

    /// Tight GPU texture limits step `mip_levels` down cleanly rather than
    /// overflowing the texture limit or dropping tiles.
    #[test]
    fn constrained_gpu_limit_steps_down_mip_levels_cleanly() {
        // 36 tiles of 40x30 need 64x32 slots at align=32 (4 per row -> 9 rows =
        // 288 > 256), so max_dim=256 must step down to align=16 (48x32 slots,
        // 5 per row -> 8 rows = 256 <= 256) with 5 mip levels and zero drops.
        let mut tiles = HashMap::new();
        for i in 0..36u16 {
            tiles.insert(
                TileKey {
                    tile_id: i,
                    sub_tile: 0,
                    variant: 0,
                },
                diamond_tile(40, 30, |_, _| [100, 120, 80], [0, 0, 0]),
            );
        }
        let built = build_atlas_cpu(&tiles, 256);
        assert_eq!(built.left_out, 0);
        assert_eq!(built.uv_map.len(), 36);
        assert!(built.width <= 256 && built.height <= 256);
        assert_eq!(built.mip_levels, 5);
        let align = 1u32 << (built.mip_levels - 1);
        assert_eq!(built.width % align, 0);
        assert_eq!(built.height % align, 0);
    }

    /// When even 2-level alignment cannot fit inside `max_texture_dim`, the
    /// planner falls back cleanly to a single-level atlas with zero tile drops.
    #[test]
    fn full_fallback_to_single_level_when_aligned_slots_cannot_fit() {
        // One 63x31 tile fits inside max_dim=64 at mip_levels=1 (63 + 1 pad = 64),
        // whereas mip_levels=2 aligns 63+1=64 (fits width) and 31+1=32 -> fits!
        // Use 64x32 so 64+1=65 exceeds aligned_max_dim=64 at every mip_levels >= 2,
        // forcing clean fallback to mip_levels=1 with the tile still placed.
        let key = TileKey {
            tile_id: 0,
            sub_tile: 0,
            variant: 0,
        };
        let tile = diamond_tile(64, 32, |_, _| [90, 140, 200], [0, 0, 0]);
        let built = build_atlas_cpu(&HashMap::from([(key, tile)]), 64);
        assert_eq!(built.mip_levels, 1);
        assert!(built.mip_chain_rgba.is_empty());
        assert_eq!(built.left_out, 0);
        assert_eq!(built.uv_map.len(), 1);
    }

    /// If a TMP tile's opaque pixels are all palette index 0, `mip_mask` falls
    /// back to alpha coverage so the mip slot never collapses to black.
    #[test]
    fn all_index_zero_tile_falls_back_to_alpha_coverage() {
        let key = TileKey {
            tile_id: 1,
            sub_tile: 0,
            variant: 0,
        };
        let fill = [80u8, 120, 160];
        let mut tile = diamond_tile(60, 30, |_, _| fill, [0, 0, 0]);
        tile.mip_mask = vec![0u8; 60 * 30];
        let built = build_atlas_cpu(&HashMap::from([(key, tile)]), 4096);
        assert_eq!(built.mip_levels, MAX_MIP_LEVELS);
        for level in 0..built.mip_levels {
            let level_buf = built.mip_level(level);
            assert_eq!(&level_buf[0..4], &[fill[0], fill[1], fill[2], 255]);
        }
    }

    /// Downsampling weights each 2x2 child block by its covered level-0 pixel
    /// count so a partially covered edge block (1 pixel) has 1/4 the weight of
    /// an adjacent fully covered block (4 pixels) at mip level 2.
    #[test]
    fn non_uniform_area_weighted_downsampling_at_deep_mips() {
        let key = TileKey {
            tile_id: 2,
            sub_tile: 0,
            variant: 0,
        };
        let mut rgba = vec![0u8; 8 * 8 * 4];
        // Top-left 2x2 quadrant (x in 0..2, y in 0..2): 4 opaque white pixels (linear 1.0).
        for y in 0..2usize {
            for x in 0..2usize {
                let i = (y * 8 + x) * 4;
                rgba[i..i + 4].copy_from_slice(&[255, 255, 255, 255]);
            }
        }
        // Top-right 2x2 quadrant (x in 2..4, y in 0..2): only 1 opaque black pixel (linear 0.0).
        let i = 2 * 4;
        rgba[i..i + 4].copy_from_slice(&[0, 0, 0, 255]);

        let tile = TileImage {
            width: 8,
            height: 8,
            offset_x: 0,
            offset_y: 0,
            rgba,
            depth: vec![0; 64],
            mip_mask: Vec::new(),
        };
        let built = build_atlas_cpu(&HashMap::from([(key, tile)]), 4096);
        assert_eq!(built.mip_levels, MAX_MIP_LEVELS);
        // Level-2 texel (0,0) aggregates the 4x4 region x in 0..4, y in 0..4:
        // 4 pixels of linear 1.0 + 1 pixel of linear 0.0 => linear mean 4/5 = 0.8.
        // (An unweighted 2x2 average of level-1 blocks would have given 0.5 -> sRGB 188.)
        let expected = linear_to_srgb_u8(0.8);
        let got = built.mip_level(2)[0];
        assert!(
            got.abs_diff(expected) <= 1,
            "level 2 area-weighted mean expected ~{expected} (not unweighted 188), got {got}"
        );
    }

    /// Tiles whose dimensions are exact multiples of `align` (64x32, 32x32) and
    /// tiny tiles (4x4) keep >= 1px transparent padding in `base_rgba` and stay
    /// strictly isolated across every mip level.
    #[test]
    fn exact_align_multiple_and_tiny_tiles_keep_padding_and_isolation() {
        let mut tiles = HashMap::new();
        let k64 = TileKey {
            tile_id: 0,
            sub_tile: 0,
            variant: 0,
        };
        let k32 = TileKey {
            tile_id: 1,
            sub_tile: 0,
            variant: 0,
        };
        let k4 = TileKey {
            tile_id: 2,
            sub_tile: 0,
            variant: 0,
        };
        let c64 = [210u8, 60, 40];
        let c32 = [40u8, 200, 70];
        let c4 = [50u8, 80, 220];
        let solid = |w: u32, h: u32, rgb: [u8; 3]| TileImage {
            width: w,
            height: h,
            offset_x: 0,
            offset_y: 0,
            rgba: [rgb[0], rgb[1], rgb[2], 255].repeat((w * h) as usize),
            depth: vec![0; (w * h) as usize],
            mip_mask: Vec::new(),
        };
        tiles.insert(k64, solid(64, 32, c64));
        tiles.insert(k32, solid(32, 32, c32));
        tiles.insert(k4, solid(4, 4, c4));

        let built = build_atlas_cpu(&tiles, 4096);
        assert_eq!(built.mip_levels, MAX_MIP_LEVELS);
        let align = 1u32 << (built.mip_levels - 1);
        for (key, rgb, w, h) in [
            (k64, c64, 64u32, 32u32),
            (k32, c32, 32, 32),
            (k4, c4, 4, 4),
        ] {
            let uv = built.uv_map[&key];
            let px = (uv.uv_origin[0] * built.width as f32).round() as u32;
            let py = (uv.uv_origin[1] * built.height as f32).round() as u32;
            assert_eq!(px % align, 0);
            assert_eq!(py % align, 0);
            let sw = (w + TILE_PADDING).next_multiple_of(align);
            let sh = (h + TILE_PADDING).next_multiple_of(align);
            assert!(sw >= w + TILE_PADDING && sh >= h + TILE_PADDING);
            // 1px border immediately outside the tile in `base_rgba` stays transparent.
            let right_pad = ((py as usize) * (built.width as usize) + (px + w) as usize) * 4;
            assert_eq!(built.base_rgba[right_pad + 3], 0);
            let bottom_pad = (((py + h) as usize) * (built.width as usize) + px as usize) * 4;
            assert_eq!(built.base_rgba[bottom_pad + 3], 0);
            // Every mip level inside the tile's slot matches its own solid colour.
            for level in 0..built.mip_levels {
                let aw = (built.width >> level) as usize;
                let ox = (px >> level) as usize;
                let oy = (py >> level) as usize;
                let lw = (sw >> level) as usize;
                let lh = (sh >> level) as usize;
                let buf = built.mip_level(level);
                for y in 0..lh {
                    for x in 0..lw {
                        let dst = ((oy + y) * aw + (ox + x)) * 4;
                        assert_eq!(&buf[dst..dst + 4], &[rgb[0], rgb[1], rgb[2], 255]);
                    }
                }
            }
        }
    }

    fn test_gpu() -> (wgpu::Device, wgpu::Queue) {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::PRIMARY,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = crate::render::gpu::block_on(instance.request_adapter(
            &wgpu::RequestAdapterOptions {
                compatible_surface: None,
                ..Default::default()
            },
        ))
        .expect("explicit GPU regression test requires a wgpu adapter");
        crate::render::gpu::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("Tile atlas mipmap test device"),
            ..Default::default()
        }))
        .expect("request offscreen test device")
    }

    fn render_tile_instances(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &mut BatchRenderer,
        atlas: &TileAtlas,
        instances: &[crate::render::batch::SpriteInstance],
        size: [u32; 2],
        camera_pos: [f32; 2],
        zoom: f32,
    ) -> Vec<[u8; 4]> {
        use std::time::Duration;
        use wgpu::util::DeviceExt;

        let format = batch.target_format();
        batch.write_camera(
            queue,
            crate::render::batch::CameraUniform {
                screen_size: [size[0] as f32, size[1] as f32],
                camera_pos,
                zoom,
                world_origin_y: 0.0,
                world_height: 512.0,
                _pad: 0.0,
                native_z_origin_y: 0.0,
                native_z_pan: 0.0,
            },
        );
        let extent = wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        };
        let color = device.create_texture(&wgpu::TextureDescriptor {
            texture_binding_view_dimension: None,
            label: Some("Tile mip test color"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let depth = device.create_texture(&wgpu::TextureDescriptor {
            texture_binding_view_dimension: None,
            label: Some("Tile mip test depth"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let color_view = color.create_view(&Default::default());
        let depth_view = depth.create_view(&Default::default());
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Tile mip test instances"),
            contents: bytemuck::cast_slice(instances),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Tile mip test pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color_view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(crate::render::native_z::STORED_DEPTH_CLEAR),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            batch.draw_with_buffer_zdepth(
                &mut pass,
                &atlas.zdepth_bind_group,
                &buffer,
                instances.len() as u32,
            );
        }
        let readback = crate::render::frame_readback::PendingTextureReadback::encode(
            device, &mut encoder, &color, format, size[0], size[1],
        )
        .expect("encode readback");
        let submission = queue.submit([encoder.finish()]);
        readback
            .finish(device, submission, Duration::from_secs(10))
            .expect("finish readback")
            .as_chunks::<4>()
            .0
            .iter()
            .map(|bgra| [bgra[2], bgra[1], bgra[0], bgra[3]])
            .collect()
    }

    fn tile_instance(
        atlas: &TileAtlas,
        key: TileKey,
        position: [f32; 2],
        z_adjust: f32,
        palette_light: crate::render::palette_light::PaletteLight,
    ) -> crate::render::batch::SpriteInstance {
        let uv = atlas.get_uv(key).expect("tile in atlas");
        crate::render::batch::SpriteInstance {
            position,
            size: uv.pixel_size,
            uv_origin: uv.uv_origin,
            uv_size: uv.uv_size,
            depth: 0.5,
            tint: [1.0; 3],
            alpha: 1.0,
            z_adjust,
            palette_light,
            ..Default::default()
        }
    }

    /// Adjacent diamond tiles tiled across a patch must have zero diamond-edge
    /// seams, zero outside-diamond color bleed, and zero atlas bleed from
    /// contrasting neighbouring tiles at every zoom level down to deep zoom.
    #[test]
    #[ignore = "requires a wgpu adapter"]
    fn gpu_mipmapped_diamond_tiling_has_no_seams_or_atlas_bleed() {
        let (device, queue) = test_gpu();
        let mut batch = BatchRenderer::new_with_device(
            &device,
            &queue,
            wgpu::TextureFormat::Bgra8UnormSrgb,
        );
        let green_key = TileKey {
            tile_id: 1,
            sub_tile: 0,
            variant: 0,
        };
        let red_key = TileKey {
            tile_id: 0,
            sub_tile: 0,
            variant: 0,
        };
        let blue_key = TileKey {
            tile_id: 2,
            sub_tile: 0,
            variant: 0,
        };
        let green = [40u8, 180, 60];
        let mut tiles = HashMap::new();
        // Surround the green tile in the atlas with saturated red and blue tiles
        // and put bright magenta in every tile's transparent diamond corners.
        tiles.insert(
            red_key,
            diamond_tile(60, 30, |_, _| [255, 0, 0], [255, 0, 255]),
        );
        tiles.insert(
            green_key,
            diamond_tile(60, 30, |_, _| green, [0, 0, 252]),
        );
        tiles.insert(
            blue_key,
            diamond_tile(60, 30, |_, _| [0, 0, 255], [255, 255, 0]),
        );
        // Also verify a tall cliff/extra-data tile (60x55) renders cleanly at
        // 50%, 25%, and 12.5% zoom with zero outside-diamond or atlas bleed.
        let cliff_key = TileKey {
            tile_id: 3,
            sub_tile: 0,
            variant: 0,
        };
        let cliff_color = [170u8, 125, 85];
        tiles.insert(
            cliff_key,
            diamond_tile(60, 55, |_, _| cliff_color, [255, 0, 255]),
        );
        let atlas = build_atlas(&device, &queue, &batch, &tiles);
        assert_eq!(atlas.mip_level_count(), MAX_MIP_LEVELS);

        // Tile a 32x32 isometric diamond patch so fractional zooms sweep across
        // full subpixel vertex-snapping periods (e.g., 150px at zoom = 1/3.1).
        // Safe interior covers world [630..1230] x [300..660] (600x360 world px).
        let mut instances = Vec::new();
        for ry in 0..32i32 {
            for rx in 0..32i32 {
                let sx = (rx - ry) * 30 + 930;
                let sy = (rx + ry) * 15;
                instances.push(tile_instance(
                    &atlas,
                    green_key,
                    [sx as f32, sy as f32],
                    -30.0,
                    crate::render::palette_light::PaletteLight::default(),
                ));
            }
        }

        // Test 200%, 100%, power-of-two zoom-outs down to ultra-deep 1.5625%,
        // plus non-power-of-two continuous wheel zooms and fractional scroll.
        for (zoom, world_origin) in [
            (2.0f32, [660.0f32, 330.0]),
            (1.0, [660.0, 330.0]),
            (0.75, [660.35, 330.7]),
            (1.0 / 1.35, [660.15, 330.9]),
            (1.0 / 1.7, [660.25, 330.4]),
            (0.5, [660.0, 330.0]),
            (1.0 / 2.3, [660.4, 330.9]),
            (95.0 / 240.0, [660.6, 330.9]),
            (1.0 / 2.7, [660.1, 330.3]),
            (1.0 / 3.1, [660.6, 330.9]),
            (0.25, [660.4, 330.6]),
            (0.125, [660.0, 330.0]),
            (0.0625, [660.0, 330.0]),
            (0.03125, [660.0, 330.0]),
            (0.015625, [660.0, 330.0]),
        ] {
            let span_w = if zoom > 1.0 { 180.0 } else { 540.0 };
            let span_h = if zoom > 1.0 { 90.0 } else { 300.0 };
            let out_w = ((span_w * zoom).floor() as u32).max(2);
            let out_h = ((span_h * zoom).floor() as u32).max(2);
            let pixels = render_tile_instances(
                &device,
                &queue,
                &mut batch,
                &atlas,
                &instances,
                [out_w, out_h],
                world_origin,
                zoom,
            );
            for (idx, px) in pixels.iter().enumerate() {
                let x = idx as u32 % out_w;
                let y = idx as u32 / out_w;
                assert!(
                    px[0].abs_diff(green[0]) <= 1
                        && px[1].abs_diff(green[1]) <= 1
                        && px[2].abs_diff(green[2]) <= 1
                        && px[3] == 255,
                    "zoom={zoom} pixel ({x},{y}) expected uniform green {green:?}, got {px:?}"
                );
            }
        }

        let cliff_inst = tile_instance(
            &atlas,
            cliff_key,
            [0.0, 0.0],
            -30.0,
            crate::render::palette_light::PaletteLight::default(),
        );
        for zoom in [0.5f32, 0.25, 0.125] {
            let out_w = ((60.0 * zoom).ceil() as u32).max(2);
            let out_h = ((55.0 * zoom).ceil() as u32).max(2);
            let pixels = render_tile_instances(
                &device,
                &queue,
                &mut batch,
                &atlas,
                &[cliff_inst],
                [out_w, out_h],
                [0.0, 0.0],
                zoom,
            );
            let mut covered = 0usize;
            for px in &pixels {
                if *px == [0, 0, 0, 255] {
                    continue;
                }
                covered += 1;
                assert!(
                    px[0].abs_diff(cliff_color[0]) <= 1
                        && px[1].abs_diff(cliff_color[1]) <= 1
                        && px[2].abs_diff(cliff_color[2]) <= 1,
                    "tall cliff zoom={zoom} expected {cliff_color:?}, got {px:?}"
                );
            }
            assert!(covered > 0, "tall cliff zoom={zoom} drew no pixels");
        }
    }

    /// High-contrast terrain texture stays pixel-exact at 100% and 200% zoom,
    /// while 50%, 25%, and 12.5% zoom smoothly filter it with steady linear
    /// brightness and crisp diamond cutouts + depth occlusion.
    #[test]
    #[ignore = "requires a wgpu adapter"]
    fn gpu_zoom_exact_at_100_smooth_steady_brightness_and_depth_when_zoomed_out() {
        let (device, queue) = test_gpu();
        let mut batch = BatchRenderer::new_with_device(
            &device,
            &queue,
            wgpu::TextureFormat::Bgra8UnormSrgb,
        );
        let checker_key = TileKey {
            tile_id: 0,
            sub_tile: 0,
            variant: 0,
        };
        let front_key = TileKey {
            tile_id: 1,
            sub_tile: 0,
            variant: 0,
        };
        // Checkerboard alternating dark [40, 40, 40] and bright [220, 220, 220].
        let dark = [40u8, 40, 40];
        let bright = [220u8, 220, 220];
        let checker = diamond_tile(
            60,
            30,
            |x, y| if (x + y) % 2 == 0 { bright } else { dark },
            [0, 0, 252],
        );
        let mut front = diamond_tile(60, 30, |_, _| [200, 60, 40], [0, 0, 252]);
        // In TMP ZData, larger z_byte pushes pixels farther from the camera:
        // left half z_byte=0 (nearer), right half z_byte=20 (farther).
        for y in 0..30u32 {
            for x in 0..60u32 {
                front.depth[(y * 60 + x) as usize] = if x < 30 { 0 } else { 20 };
            }
        }
        let atlas = build_atlas(
            &device,
            &queue,
            &batch,
            &HashMap::from([(checker_key, checker), (front_key, front)]),
        );
        let light = crate::render::palette_light::PaletteLight::default();

        // 1. At 100% zoom, single checkerboard diamond is pixel-exact with crisp black exterior.
        let inst_100 = tile_instance(&atlas, checker_key, [0.0, 0.0], -30.0, light);
        let px_100 = render_tile_instances(
            &device,
            &queue,
            &mut batch,
            &atlas,
            &[inst_100],
            [60, 30],
            [0.0, 0.0],
            1.0,
        );
        // Corners outside the diamond stay black (crisp cutout).
        assert_eq!(px_100[0], [0, 0, 0, 255]);
        assert_eq!(px_100[59], [0, 0, 0, 255]);
        // Center row y=14 alternates exact bright and dark pixels.
        assert_eq!(px_100[14 * 60 + 28][0], bright[0]);
        assert_eq!(px_100[14 * 60 + 29][0], dark[0]);
        assert_eq!(px_100[14 * 60 + 30][0], bright[0]);

        // 2. At 200% zoom, still pixel-exact 2x2 blocks (no linear blur).
        let px_200 = render_tile_instances(
            &device,
            &queue,
            &mut batch,
            &atlas,
            &[inst_100],
            [120, 60],
            [0.0, 0.0],
            2.0,
        );
        assert_eq!(px_200[28 * 120 + 56][0], bright[0]);
        assert_eq!(px_200[28 * 120 + 57][0], bright[0]);
        assert_eq!(px_200[28 * 120 + 58][0], dark[0]);
        assert_eq!(px_200[28 * 120 + 59][0], dark[0]);

        // 2b. Zoom inside ZOOM_EXACT_MIN slack (1.0 - 5e-5) stays pixel-exact.
        let px_slack = render_tile_instances(
            &device,
            &queue,
            &mut batch,
            &atlas,
            &[inst_100],
            [60, 30],
            [0.0, 0.0],
            1.0 - 5e-5,
        );
        assert_eq!(px_slack[14 * 60 + 28][0], bright[0]);
        assert_eq!(px_slack[14 * 60 + 29][0], dark[0]);

        // 3. At 50% and 25% zoom, checkerboard is smoothly filtered with linear-light
        // steady brightness (expected ~164, NOT sRGB-darkened ~130) and crisp corners,
        // both with default tint and with native PaletteLight.
        let expected_linear = 0.5
            * (srgb_decode_channel(bright[0] as f32 / 255.0)
                + srgb_decode_channel(dark[0] as f32 / 255.0));
        let expected_srgb = linear_to_srgb_u8(expected_linear);
        // Linear-light mean of sRGB 40 and 220 is ~164 (vs sRGB mean 130).
        assert!((160..=168).contains(&expected_srgb), "got {expected_srgb}");
        let native_light =
            crate::render::palette_light::PaletteLight::new([1000; 3], 53, 1000, false);

        for (zoom, out_size, center) in [
            (0.5f32, [30u32, 15], [15u32, 7]),
            (0.25f32, [15u32, 8], [7u32, 3]),
        ] {
            for pl in [light, native_light] {
                let inst = tile_instance(&atlas, checker_key, [0.0, 0.0], -30.0, pl);
                let px = render_tile_instances(
                    &device,
                    &queue,
                    &mut batch,
                    &atlas,
                    &[inst],
                    out_size,
                    [0.0, 0.0],
                    zoom,
                );
                // Corner outside the diamond remains cleanly discarded.
                assert_eq!(px[0], [0, 0, 0, 255], "zoom={zoom} top-left corner cutout");
                let c = px[(center[1] * out_size[0] + center[0]) as usize];
                // Native RGB565 quantization steps by 8 on R/B and 4 on G.
                let tol = if pl == light { 3 } else { 8 };
                assert!(
                    c[0].abs_diff(expected_srgb) <= tol,
                    "zoom={zoom} pl={pl:?} center expected steady linear brightness ~{expected_srgb}, got {c:?}"
                );
            }
        }

        // 4. Depth occlusion at 50% zoom: `back` sits at z_adjust=-20 (z=32748),
        // `front_inst` at z_adjust=-30 has left half z=32738 (nearer -> wins) and
        // right half z=32758 (farther -> occluded by `back`).
        let back = tile_instance(&atlas, checker_key, [0.0, 0.0], -20.0, light);
        let front_inst = tile_instance(&atlas, front_key, [0.0, 0.0], -30.0, light);
        let px_depth = render_tile_instances(
            &device,
            &queue,
            &mut batch,
            &atlas,
            &[back, front_inst],
            [30, 15],
            [0.0, 0.0],
            0.5,
        );
        let left_px = px_depth[7 * 30 + 10];
        assert!(
            left_px[0] > 180 && left_px[1] < 80,
            "left half should be occluded by nearer front tile, got {left_px:?}"
        );
        let right_px = px_depth[7 * 30 + 20];
        assert!(
            right_px[0].abs_diff(expected_srgb) <= 4 && right_px[0].abs_diff(right_px[1]) <= 2,
            "right half should stay behind nearer back tile, got {right_px:?}"
        );
    }

    /// A sloped tile whose lower diamond half carries opaque palette-index-0
    /// chroma-key blue filler (`mip_mask == 0`) must render without any bluish
    /// seam along the slope ridge at 75%, 50%, 25%, and 12.5% zoom while
    /// remaining bit-exact at 100% zoom.
    #[test]
    #[ignore = "requires a wgpu adapter"]
    fn gpu_slope_tile_with_index_zero_filler_renders_without_blue_seams() {
        let (device, queue) = test_gpu();
        let mut batch = BatchRenderer::new_with_device(
            &device,
            &queue,
            wgpu::TextureFormat::Bgra8UnormSrgb,
        );
        let slope_key = TileKey {
            tile_id: 10,
            sub_tile: 0,
            variant: 0,
        };
        let grass = [140u8, 150, 60];
        let chroma_blue = [0u8, 0, 124];
        let mut slope = diamond_tile(
            60,
            30,
            |_, y| if y < 15 { grass } else { chroma_blue },
            chroma_blue,
        );
        let mut mask = vec![0u8; 60 * 30];
        for y in 0..15u32 {
            for x in 0..60u32 {
                let idx = (y * 60 + x) as usize;
                if slope.rgba[idx * 4 + 3] > 0 {
                    mask[idx] = 17;
                }
            }
        }
        slope.mip_mask = mask;

        let atlas = build_atlas(&device, &queue, &batch, &HashMap::from([(slope_key, slope)]));
        let light = crate::render::palette_light::PaletteLight::default();
        let inst = tile_instance(&atlas, slope_key, [0.0, 0.0], -30.0, light);

        // At 100% zoom, both the grass top half and unmodified bottom filler match level 0.
        let px_100 = render_tile_instances(
            &device,
            &queue,
            &mut batch,
            &atlas,
            &[inst],
            [60, 30],
            [0.0, 0.0],
            1.0,
        );
        assert_eq!(px_100[10 * 60 + 30], [grass[0], grass[1], grass[2], 255]);
        assert_eq!(
            px_100[20 * 60 + 30],
            [chroma_blue[0], chroma_blue[1], chroma_blue[2], 255]
        );

        // At 75%, 50%, 25%, and 12.5% zoom, EVERY drawn pixel of the tile must be
        // pure grass (no bluish chroma-key bleed along y=14..15!).
        for zoom in [0.75f32, 0.5, 0.25, 0.125] {
            let out_w = ((60.0 * zoom).ceil() as u32).max(2);
            let out_h = ((30.0 * zoom).ceil() as u32).max(2);
            let pixels = render_tile_instances(
                &device,
                &queue,
                &mut batch,
                &atlas,
                &[inst],
                [out_w, out_h],
                [0.0, 0.0],
                zoom,
            );
            let mut covered = 0usize;
            for (idx, px) in pixels.iter().enumerate() {
                if *px == [0, 0, 0, 255] {
                    continue;
                }
                covered += 1;
                assert!(
                    px[0].abs_diff(grass[0]) <= 1
                        && px[1].abs_diff(grass[1]) <= 1
                        && px[2].abs_diff(grass[2]) <= 1,
                    "zoom={zoom} pixel ({},{}) leaked chroma-key blue: {px:?}",
                    idx as u32 % out_w,
                    idx as u32 / out_w,
                );
            }
            assert!(covered > 0, "zoom={zoom} drew no slope pixels");
        }
    }
}
