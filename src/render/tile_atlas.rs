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
use crate::render::atlas_mips::{
    self, SlotMipScratch, SlotMipSource, SlotMipTarget, SrgbTables,
};
use crate::render::batch::{BatchRenderer, BatchTexture};
use crate::util::lookup_hash::LookupMap;

/// Padding between tiles in the atlas (pixels) at level 0.
const TILE_PADDING: u32 = 1;

/// Maximum mip levels built for zoom-out terrain filtering (levels 0..=5:
/// 100%, 50%, 25%, 12.5%, 6.25%, 3.125%). A standard 60×30 tile fits in a
/// 64×32 block (2×1 texels at level 5) with minimal packing overhead while
/// covering deep zoom-out levels smoothly.
pub use crate::render::atlas_mips::MAX_MIP_LEVELS;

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
    /// Whether this tile carries per-pixel TMP Z-depth bytes (`z_byte`).
    pub has_z_data: bool,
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
    /// VERA's HD art ground (`render::hd_ground`), when the pack has one.
    ground: Option<crate::render::hd_ground::HdGround>,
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
        // Below 1x, keep the native tile mips. They exclude slope filler
        // even when a partial pack provides custom outlines for objects.
        // Ground materials have their own zoom and independent binding.
        let depth = &self.depth_texture_view;
        twin.bind(device, queue, &mut self.zdepth_bind_group, on, |hd| {
            batch.create_zdepth_hd_bind_group(device, hd, depth)
        });
    }

    /// VERA-only, experimental: a number that changes whenever the HD
    /// twin's art changes under `zdepth_bind_group` (`RgbaTwin::generation`).
    pub fn hd_generation(&self) -> u64 {
        let twin = self
            .hd
            .as_ref()
            .map_or(0, crate::render::hd_terrain::RgbaTwin::generation);
        let ground = self
            .ground
            .as_ref()
            .map_or(0, crate::render::hd_ground::HdGround::generation);
        twin.wrapping_add(ground << 32)
    }

    /// VERA-only: whether this frame's ground draws from the pack's materials
    /// (`on`: HD art is on), at every zoom (`hd_ground::HdGround::update`).
    pub fn update_ground(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        on: bool,
    ) {
        if let Some(ground) = self.ground.as_mut() {
            ground.update(device, queue, batch, on);
        }
    }

    /// VERA-only: HD art's ground, when the pack has one for this map.
    pub fn ground(&self) -> Option<&crate::render::hd_ground::HdGround> {
        self.ground.as_ref()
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
            ground: None,
        };
    }

    let max_texture_dim: u32 = device.limits().max_texture_dimension_2d;
    let preserve_hd_headroom = crate::render::hd_terrain::twin_available(device);
    let BuiltAtlasCpu {
        width,
        height,
        mip_levels,
        base_rgba,
        mip_chain_rgba,
        depth_buf,
        uv_map,
        pictures,
        left_out,
    } = build_atlas_cpu_with_options(
        tiles,
        max_texture_dim,
        preserve_hd_headroom,
        batch.world_mip_levels(),
    );
    let total_gpu_bytes = base_rgba.len() + mip_chain_rgba.len();

    log::info!(
        "Tile atlas: {}x{} px ({:.1} MB, {} mip levels), {} tiles (shelf-packed)",
        width,
        height,
        (total_gpu_bytes as f64) / (1024.0 * 1024.0),
        mip_levels,
        uv_map.len()
    );

    let (texture, srgb_mip_view) = if mip_levels > 1 {
        let (tex, mip_view) = batch.create_encoded_mip_texture_on_device(
            device,
            queue,
            &base_rgba,
            &mip_chain_rgba,
            [width, height],
            mip_levels,
        );
        (tex, Some(mip_view))
    } else {
        let tex = batch.create_encoded_texture_on_device(device, queue, &base_rgba, width, height);
        (tex, None)
    };
    drop(mip_chain_rgba);

    if left_out > 0 {
        log::error!(
            "Tile atlas: {} tiles past the {}x{} px page this GPU allows are left out",
            left_out,
            width,
            height
        );
    }

    let depth_texture_view = create_r8_texture(device, queue, &depth_buf, width, height);
    drop(depth_buf);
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
        width,
        height,
        (width as u64 * height as u64) as f64 / 1024.0,
    );

    let ground =
        crate::render::hd_ground::HdGround::new(device, &base_rgba, [width, height], &pictures);
    // The HD twin hashes unmodified 1x tile bytes (`hd_terrain::RgbaTwin`).
    let hd = preserve_hd_headroom
        .then(|| {
            crate::render::hd_terrain::RgbaTwin::new(
                "tile atlas",
                base_rgba,
                [width, height],
                pictures,
                [255, 0, 255],
                false,
                mip_levels,
            )
        })
        .flatten();

    TileAtlas {
        texture,
        depth_texture_view,
        zdepth_bind_group,
        mip_levels,
        uv_map,
        hd,
        ground,
    }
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

#[cfg(all(test, tests_render_s_z))]
impl BuiltAtlasCpu {
    fn mip_level(&self, level: u32) -> &[u8] {
        atlas_mips::mip_level_slice(&self.mip_chain_rgba, self.width, self.height, level)
    }
}

/// Build all CPU-side atlas buffers without HD-twin headroom constraints.
#[cfg(all(test, tests_render_s_z))]
fn build_atlas_cpu(tiles: &HashMap<TileKey, TileImage>, max_texture_dim: u32) -> BuiltAtlasCpu {
    build_atlas_cpu_with_options(tiles, max_texture_dim, false, MAX_MIP_LEVELS)
}

/// Build all CPU-side atlas buffers: unmodified level-0 RGBA, multi-level
/// dilated sRGB mip chain, depth plane, and UV map.
fn build_atlas_cpu_with_options(
    tiles: &HashMap<TileKey, TileImage>,
    max_texture_dim: u32,
    preserve_hd_headroom: bool,
    max_mip_levels: u32,
) -> BuiltAtlasCpu {
    let sorted_keys = packing_order(tiles.keys().copied());
    let sizes: Vec<[u32; 2]> = sorted_keys
        .iter()
        .map(|key| [tiles[key].width, tiles[key].height])
        .collect();
    let layout = atlas_mips::plan_atlas_layout(
        &sizes,
        atlas_mips::AtlasLayoutOptions {
            padding: TILE_PADDING,
            max_mip_levels,
            max_texture_dim,
            preserve_hd_headroom,
            needs_mips: None,
            log_label: "Tile atlas",
        },
    );
    let atlas_width = layout.width;
    let atlas_height = layout.height;
    let mip_levels = layout.mip_levels;

    let atlas_pixels = (atlas_width as usize) * (atlas_height as usize);
    let mut base_rgba: Vec<u8> = vec![0u8; atlas_pixels * 4];
    let (mut mip_chain_rgba, mip_level_ranges) =
        atlas_mips::allocate_mip_chain(atlas_width, atlas_height, mip_levels);
    let mut depth_buf: Vec<u8> = vec![0u8; atlas_pixels];
    let mut uv_map: LookupMap<TileKey, TileUV> =
        LookupMap::with_capacity_and_hasher(layout.placements.len(), Default::default());
    let aw: f32 = atlas_width as f32;
    let ah: f32 = atlas_height as f32;
    let mut pictures = Vec::with_capacity(layout.placements.len());
    let mut left_out = 0usize;

    let srgb_tables = (mip_levels > 1).then(SrgbTables::new);
    let mut scratch = SlotMipScratch::default();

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
            scratch.build_slot_mips(
                SlotMipSource {
                    width: tile.width,
                    height: tile.height,
                    rgba: &tile.rgba,
                    mip_mask: &tile.mip_mask,
                },
                SlotMipTarget {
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
                has_z_data: tile.depth.iter().any(|&b| b != 0),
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

/// Create an R8Unorm GPU texture from a single-channel byte buffer.
fn create_r8_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    data: &[u8],
    width: u32,
    height: u32,
) -> wgpu::TextureView {
    #[cfg(target_os = "horizon")]
    {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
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
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        crate::render::batch::write_texture_level_chunked_horizon(
            device,
            queue,
            &texture,
            0,
            width,
            height,
            1,
            data,
            "Tile Depth Atlas R8",
        );
        texture.create_view(&Default::default())
    }
    #[cfg(not(target_os = "horizon"))]
    {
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
    use crate::render::atlas_mips::{linear_to_srgb_u8, srgb_decode_channel};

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

    #[test]
    fn static_preview_keeps_base_colour_and_depth_without_mipmaps() {
        let key = TileKey {
            tile_id: 7,
            sub_tile: 0,
            variant: 0,
        };
        let tile = diamond_tile(60, 55, |x, y| [x as u8, y as u8, 90], [0, 0, 252]);
        let tiles = HashMap::from([(key, tile)]);
        let normal = build_atlas_cpu(&tiles, 4096);
        let preview = build_atlas_cpu_with_options(&tiles, 4096, false, 1);
        assert_eq!(preview.mip_levels, 1);
        assert!(preview.mip_chain_rgba.is_empty());
        let frame = |atlas: &BuiltAtlasCpu| {
            let uv = atlas.uv_map[&key];
            let x = (uv.uv_origin[0] * atlas.width as f32).round() as usize;
            let y = (uv.uv_origin[1] * atlas.height as f32).round() as usize;
            let mut bytes = Vec::new();
            for row in y..y + 55 {
                let start = row * atlas.width as usize + x;
                bytes.extend_from_slice(&atlas.base_rgba[4 * start..4 * (start + 60)]);
                bytes.extend_from_slice(&atlas.depth_buf[start..start + 60]);
            }
            bytes
        };
        assert_eq!(frame(&preview), frame(&normal));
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

        // With preserve_hd_headroom=true at max_dim=512 (hd_limit=256), the
        // same 36 tiles step down to 5 mip levels so the 2x HD twin stays <= 512.
        let hd_built = build_atlas_cpu_with_options(&tiles, 512, true, MAX_MIP_LEVELS);
        assert_eq!(hd_built.left_out, 0);
        assert_eq!(hd_built.uv_map.len(), 36);
        assert_eq!(hd_built.mip_levels, 5);
        assert!(hd_built.width * 2 <= 512 && hd_built.height * 2 <= 512);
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
                subpixel_offset: [0.0; 2],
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
            let count = instances.len() as u32;
            match atlas.ground().and_then(|ground| ground.draw()) {
                Some(ground) => batch.draw_ground_range(
                    &mut pass,
                    ground,
                    &atlas.zdepth_bind_group,
                    &buffer,
                    0..count,
                ),
                None => batch.draw_with_buffer_zdepth(
                    &mut pass,
                    &atlas.zdepth_bind_group,
                    &buffer,
                    count,
                ),
            }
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

    /// HD art's ground (`hd_ground`): a planned tile draws its material's
    /// colour times its shade, at every zoom; a tile the pack does not know,
    /// and the part a plan leaves out, keep the tile's own pixels, and the
    /// cutout stays the tile's.
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    #[ignore = "requires a GPU adapter"]
    fn gpu_hd_ground_draws_materials_where_the_plan_says() {
        let (device, queue) = test_gpu();
        let mut batch =
            BatchRenderer::new_with_device(&device, &queue, wgpu::TextureFormat::Bgra8UnormSrgb);
        let key = |tile_id| TileKey {
            tile_id,
            sub_tile: 0,
            variant: 0,
        };
        let tiles: HashMap<TileKey, TileImage> = [(1, [200, 40, 40]), (2, [40, 40, 200])]
            .into_iter()
            .map(|(id, colour)| (key(id), diamond_tile(60, 30, |_, _| colour, [0; 3])))
            .collect();
        let mut atlas = build_atlas(&device, &queue, &batch, &tiles);
        let page = [atlas.texture.width, atlas.texture.height];
        let origin = |id| {
            let uv = atlas.get_uv(key(id)).unwrap().uv_origin;
            [0, 1].map(|axis| (uv[axis] * page[axis] as f32).round() as u32)
        };

        let temp = crate::assets::asset_manager::test_support::TestDirectory::new("hd-ground");
        let dir = temp.path();
        let picture = |name: &str, side: u32, colour: [u8; 4]| {
            image::RgbaImage::from_pixel(side, side, image::Rgba(colour))
                .save(dir.join(name))
                .unwrap();
        };
        picture("grass.png", 2048, [60, 160, 60, 128]);
        picture("waves.png", 1024, [128, 128, 128, 128]);
        // All grass at three quarters light, but for a corner left out.
        image::RgbaImage::from_fn(60, 30, |x, _| {
            image::Rgba([if x < 40 { 255 } else { 0 }, 0, 0, 96])
        })
        .save(dir.join("plans_t.png"))
        .unwrap();
        std::fs::write(
            dir.join("plans_t.tsv"),
            "00000000000000aa\t0\t0\t60\t30\tgrass\n",
        )
        .unwrap();
        let known = [(origin(1), [60, 30], 0xaa), (origin(2), [60, 30], 0xbb)];
        atlas.ground =
            crate::render::hd_ground::HdGround::loaded(&device, &queue, &batch, dir, page, &known);
        assert!(
            atlas
                .ground
                .as_ref()
                .is_some_and(|ground| ground.draw().is_some())
        );

        let light = crate::render::palette_light::PaletteLight::default();
        let instances = [
            tile_instance(&atlas, key(1), [0.0, 0.0], 0.0, light),
            tile_instance(&atlas, key(2), [60.0, 0.0], 0.0, light),
        ];
        let near = |pixel: [u8; 4], colour: [i32; 3]| {
            (0..3).all(|c| (i32::from(pixel[c]) - colour[c]).abs() <= 6)
        };
        for zoom in [1.0, 1.5, 2.0] {
            let size = [(120.0 * zoom) as u32, (30.0 * zoom) as u32];
            let pixels = render_tile_instances(
                &device, &queue, &mut batch, &atlas, &instances, size, [0.0; 2], zoom,
            );
            let at =
                |x: f32, y: f32| pixels[((y * zoom) as u32 * size[0] + (x * zoom) as u32) as usize];
            assert!(
                near(at(25.5, 15.5), [45, 120, 45]),
                "grass at {zoom}: {:?}",
                at(25.5, 15.5)
            );
            assert!(
                near(at(50.5, 15.5), [200, 40, 40]),
                "left out at {zoom}: {:?}",
                at(50.5, 15.5)
            );
            assert!(
                near(at(90.5, 15.5), [40, 40, 200]),
                "unknown at {zoom}: {:?}",
                at(90.5, 15.5)
            );
            assert!(
                near(at(1.5, 1.5), [0, 0, 0]),
                "cutout at {zoom}: {:?}",
                at(1.5, 1.5)
            );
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

    /// Fractional zoom-in (`1.5x`) applies sharp bilinear filtering via
    /// level-0 dilated sRGB `t_mip`: texel interiors stay crisp, 1-screen-pixel
    /// seams blend in linear light (no uneven 1px/2px stripes), diamond cutouts
    /// and neighbor isolation stay exact, while integer `2.0x` stays nearest.
    #[test]
    #[ignore = "requires a wgpu adapter"]
    fn gpu_fractional_zoom_in_sharp_bilinear_keeps_interiors_crisp_and_seams_smooth() {
        let (device, queue) = test_gpu();
        let mut batch = BatchRenderer::new_with_device(
            &device,
            &queue,
            wgpu::TextureFormat::Bgra8UnormSrgb,
        );
        let stripe_key = TileKey {
            tile_id: 0,
            sub_tile: 0,
            variant: 0,
        };
        let neighbor_key = TileKey {
            tile_id: 1,
            sub_tile: 0,
            variant: 0,
        };
        let dark = [40u8, 40, 40];
        let bright = [220u8, 220, 220];
        // Vertical 1-px stripes inside the 60x30 diamond surrounded by magenta
        // transparent corners and a saturated magenta neighbor tile.
        let stripe = diamond_tile(
            60,
            30,
            |x, _| if x % 2 == 0 { bright } else { dark },
            [255, 0, 255],
        );
        let neighbor = diamond_tile(60, 30, |_, _| [255, 0, 255], [255, 0, 255]);
        let atlas = build_atlas(
            &device,
            &queue,
            &batch,
            &HashMap::from([(stripe_key, stripe), (neighbor_key, neighbor)]),
        );
        let light = crate::render::palette_light::PaletteLight::default();
        let inst = tile_instance(&atlas, stripe_key, [0.0, 0.0], -30.0, light);

        // At 1.5x zoom (90x45 output), every 2 source texels span 3 screen pixels:
        // pixel 3k is bright interior (220), pixel 3k+1 is the linear-light seam
        // (~164), and pixel 3k+2 is dark interior (40).
        let px_150 = render_tile_instances(
            &device,
            &queue,
            &mut batch,
            &atlas,
            &[inst],
            [90, 45],
            [0.0, 0.0],
            1.5,
        );
        assert_eq!(px_150[0], [0, 0, 0, 255], "1.5x cutout corner must stay black");
        let expected_mid = linear_to_srgb_u8(
            0.5 * (srgb_decode_channel(bright[0] as f32 / 255.0)
                + srgb_decode_channel(dark[0] as f32 / 255.0)),
        );
        // Sample center row y=22 across interior x in 36..54 (aligned to 3px period).
        let row = 22 * 90;
        for k in 12..18usize {
            let p0 = px_150[row + k * 3];
            let p1 = px_150[row + k * 3 + 1];
            let p2 = px_150[row + k * 3 + 2];
            assert!(
                p0[0].abs_diff(bright[0]) <= 2 && p0[0] == p0[1] && p0[1] == p0[2],
                "1.5x bright interior k={k}: got {p0:?}"
            );
            assert!(
                p1[0].abs_diff(expected_mid) <= 6 && p1[0].abs_diff(p1[1]) <= 2,
                "1.5x linear seam k={k}: expected ~{expected_mid}, got {p1:?}"
            );
            assert!(
                p2[0].abs_diff(dark[0]) <= 2 && p2[0] == p2[1] && p2[1] == p2[2],
                "1.5x dark interior k={k}: got {p2:?}"
            );
        }
        // Every drawn pixel stays neutral grey (zero magenta corner/neighbor bleed).
        for px in &px_150 {
            assert!(
                px[0].abs_diff(px[1]) <= 2 && px[1].abs_diff(px[2]) <= 2,
                "1.5x magenta bleed detected: {px:?}"
            );
        }

        // Exact integer 2.0x zoom remains bit-exact 2px nearest stripes.
        let px_200 = render_tile_instances(
            &device,
            &queue,
            &mut batch,
            &atlas,
            &[inst],
            [120, 60],
            [0.0, 0.0],
            2.0,
        );
        let row2 = 28 * 120;
        assert_eq!(px_200[row2 + 56][0], bright[0]);
        assert_eq!(px_200[row2 + 57][0], bright[0]);
        assert_eq!(px_200[row2 + 58][0], dark[0]);
        assert_eq!(px_200[row2 + 59][0], dark[0]);
    }
}
