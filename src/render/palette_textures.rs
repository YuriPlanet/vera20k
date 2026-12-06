//! Palette + per-house RGB ramp GPU resources for voxel sprite shading.
//!
//! Owns the theater and native global UNITSNO palettes (256 RGB entries each)
//! and the per-game house
//! ramps (16 RGB entries × N_houses). Consumed by the voxel sprite
//! fragment shader to translate atlas-tile palette indices into final RGB:
//!
//!   if (16 <= byte < 32) → rgb = house_ramp[house_idx][byte - 16]
//!   else                 → rgb = palette[byte]
//!
//! The atlas tile stores the post-VPL-shaded, pre-house-remap palette
//! index. Remap and palette lookup happen at fragment-shader time, so the
//! atlas does not need to be rebuilt on house list changes — only the
//! `house_ramp_tex` is re-uploaded.
//!
//! Mirrors `Palette::with_house_colors(ramp: &[Color; 16])` semantics
//! (RGB substitution at indices 16..32), just done on GPU.
//!
//! ## Dependency rules
//! - Part of render/ — depends on assets/pal_file (Palette) and
//!   rules/house_colors (HouseColorIndex). No sim deps.

use crate::assets::pal_file::Palette;
use crate::render::gpu::GpuContext;
use crate::rules::house_colors::{
    HouseColorIndex, HouseColorRamps, NO_REMAP, RELATION_ALLY, RELATION_ENEMY, RELATION_SELF,
};

/// Rows of the per-house ramp texture: row 0 is the no-remap fallback and
/// row `hc + 1` holds `[Colors]` entry `hc`, so every `u8` entry below
/// `NO_REMAP` has a row. A mod may list more than 32 schemes; a 32-row
/// texture dropped entry 41 and drew its vehicles black.
pub const HOUSE_RAMP_ROWS: u32 = 256;

/// Number of palette entries (RA2 standard: 256 colors).
pub const PALETTE_ENTRIES: u32 = 256;

/// House remap range size: palette indices [16, 32) get house-color RGB
/// substitution. Matches the per-scheme band length in `house_colors`.
pub const RAMP_SIZE: u32 = 16;

/// GPU resources for voxel sprite color resolution.
pub struct PaletteSet {
    /// 256×2 Rgba8Unorm texture: row 0 is the theater palette, row 1
    /// is the native global UNITSNO.PAL Convert palette (without house remap).
    /// Unorm so shaders read the raw `.pal` display bytes as the encoded
    /// colour the shared palette conversion takes.
    pub palette_tex: wgpu::Texture,
    pub palette_view: wgpu::TextureView,
    /// 16 × HOUSE_RAMP_ROWS Rgba8Unorm texture: house_ramp[house][i] = RGB substitute
    /// for palette byte (16 + i). Row 0 is the no-remap fallback — populated
    /// with the theater palette's [16, 32) RGB range, so units with
    /// `HouseColorIndex == NO_REMAP` (civilians, neutrals) render their
    /// remap-range bytes as the theater palette would (instead of black).
    pub house_ramp_tex: wgpu::Texture,
    pub house_ramp_view: wgpu::TextureView,
    /// Bind group containing both textures + a point sampler.
    pub bind_group: wgpu::BindGroup,
    pub bind_group_layout: wgpu::BindGroupLayout,
    /// Point sampler (no filtering — atlas is integer-indexed).
    pub sampler: wgpu::Sampler,
}

impl PaletteSet {
    /// Build a new PaletteSet from the current theater palette and the active house list.
    /// `houses[i]` becomes row `i + 1` of the house ramp texture.
    /// Row 0 is the no-remap fallback (theater palette's [16, 32) range).
    pub fn new(
        gpu: &GpuContext,
        palette: &Palette,
        global_palette: &Palette,
        ramps: &HouseColorRamps,
        houses: &[HouseColorIndex],
    ) -> Self {
        Self::new_on_device(
            gpu.device(),
            gpu.queue(),
            palette,
            global_palette,
            ramps,
            houses,
        )
    }

    pub(crate) fn new_on_device(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        palette: &Palette,
        global_palette: &Palette,
        ramps: &HouseColorRamps,
        houses: &[HouseColorIndex],
    ) -> Self {
        let mut palette_bytes = palette.to_rgba_bytes();
        palette_bytes.extend(global_palette.to_rgba_bytes());
        let palette_tex: wgpu::Texture = device.create_texture(&wgpu::TextureDescriptor {
            #[cfg(not(target_os = "horizon"))]
            texture_binding_view_dimension: None,
            label: Some("voxel_palette_tex"),
            size: wgpu::Extent3d {
                width: PALETTE_ENTRIES,
                height: 2,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &palette_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &palette_bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(PALETTE_ENTRIES * 4),
                rows_per_image: Some(2),
            },
            wgpu::Extent3d {
                width: PALETTE_ENTRIES,
                height: 2,
                depth_or_array_layers: 1,
            },
        );
        let palette_view: wgpu::TextureView = palette_tex.create_view(&Default::default());

        let house_ramp_bytes: Vec<u8> = build_house_ramp_bytes(palette, ramps, houses);
        let house_ramp_tex: wgpu::Texture = device.create_texture(&wgpu::TextureDescriptor {
            #[cfg(not(target_os = "horizon"))]
            texture_binding_view_dimension: None,
            label: Some("voxel_house_ramp_tex"),
            size: wgpu::Extent3d {
                width: RAMP_SIZE,
                height: HOUSE_RAMP_ROWS,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &house_ramp_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &house_ramp_bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(RAMP_SIZE * 4),
                rows_per_image: Some(HOUSE_RAMP_ROWS),
            },
            wgpu::Extent3d {
                width: RAMP_SIZE,
                height: HOUSE_RAMP_ROWS,
                depth_or_array_layers: 1,
            },
        );
        let house_ramp_view: wgpu::TextureView = house_ramp_tex.create_view(&Default::default());

        let sampler: wgpu::Sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("voxel_palette_sampler"),
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        // Binding 0: theater palette (Rgba8Unorm).
        // Binding 1: per-house RGB ramp (Rgba8Unorm).
        // Binding 2: point sampler.
        let bind_group_layout: wgpu::BindGroupLayout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("voxel_palette_bgl"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: false },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: false },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::NonFiltering),
                        count: None,
                    },
                ],
            });

        let bind_group: wgpu::BindGroup = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("voxel_palette_bg"),
            layout: &bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&palette_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&house_ramp_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });

        Self {
            palette_tex,
            palette_view,
            house_ramp_tex,
            house_ramp_view,
            bind_group,
            bind_group_layout,
            sampler,
        }
    }
}

/// Build the per-house ramp texture as HOUSE_RAMP_ROWS × 16 RGBA bytes, row-major.
/// Row 0 = theater palette's [16, 32) range (no-remap fallback for units
/// whose `HouseColorIndex == NO_REMAP`). Sampling this row reproduces the
/// raw palette colors for remap-range bytes.
///
/// Rows are **value-indexed**: house index `hc` writes row `hc.0 + 1`, matching
/// the shader's `house_color_to_remap_row(hc)`. This is required because
/// `HouseColorIndex` is now a (sparse) `[Colors]` entry index — position-indexed
/// rows would only line up while indices were dense `0..N`. `NO_REMAP` houses are
/// skipped (they sample row 0). Unwritten rows stay zero-filled (never sampled).
fn build_house_ramp_bytes(
    palette: &Palette,
    ramps: &HouseColorRamps,
    houses: &[HouseColorIndex],
) -> Vec<u8> {
    let row_bytes: usize = (RAMP_SIZE * 4) as usize;
    let mut out: Vec<u8> = vec![0u8; (HOUSE_RAMP_ROWS * RAMP_SIZE * 4) as usize];
    // Row 0: theater palette [16, 32) — no-remap fallback.
    for (i, c) in palette.colors()[16..16 + RAMP_SIZE as usize]
        .iter()
        .enumerate()
    {
        let off = i * 4;
        out[off] = c.r;
        out[off + 1] = c.g;
        out[off + 2] = c.b;
        out[off + 3] = 255;
    }
    // Per-house rows, indexed by value: row = hc.0 + 1.
    for &house in houses {
        if house == NO_REMAP {
            continue; // NO_REMAP samples row 0 (the theater fallback above).
        }
        let row: usize = house.0 as usize + 1;
        if row >= HOUSE_RAMP_ROWS as usize {
            continue; // unreachable: every entry below NO_REMAP has a row.
        }
        let row_start: usize = row * row_bytes;
        let ramp = ramps.ramp(house);
        for (i, c) in ramp.iter().enumerate() {
            let off: usize = row_start + i * 4;
            out[off] = c.r;
            out[off + 1] = c.g;
            out[off + 2] = c.b;
            out[off + 3] = 255;
        }
    }
    // VERA relation-colour rows are always present (rows 249/250/251 = index
    // + 1) so the "relation colours" toggle's self/ally/enemy bands exist on
    // every map, independent of which houses are active. They are written even
    // when no house currently uses them, matching how `house_color_to_remap_row`
    // routes `RELATION_*` indices to these rows.
    for relation in [RELATION_SELF, RELATION_ALLY, RELATION_ENEMY] {
        let row: usize = relation.0 as usize + 1;
        let row_start: usize = row * row_bytes;
        for (j, c) in ramps.ramp(relation).iter().enumerate() {
            let off: usize = row_start + j * 4;
            out[off] = c.r;
            out[off + 1] = c.g;
            out[off + 2] = c.b;
            out[off + 3] = 255;
        }
    }
    out
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;
    use crate::assets::pal_file::Color;

    fn dummy_palette() -> Palette {
        Palette::from_rgb(|i| {
            if (16..32).contains(&i) {
                [i, 100, 200]
            } else {
                [0, 0, 0]
            }
        })
    }

    /// 16 distinct schemes (one per entry index) so each ramp differs and a
    /// value-indexed row can be matched against `ramps.ramp(hc)`.
    fn test_ramps() -> HouseColorRamps {
        let schemes: Vec<crate::rules::color_scheme::ColorSchemeEntry> = (0..16u8)
            .map(|i| crate::rules::color_scheme::ColorSchemeEntry {
                name: format!("S{i}"),
                hsv: [i.wrapping_mul(15), 200, 240],
            })
            .collect();
        HouseColorRamps::from_schemes(&schemes)
    }

    fn assert_row_matches(bytes: &[u8], row: usize, ramp: &[Color; RAMP_SIZE as usize]) {
        let row_bytes: usize = (RAMP_SIZE * 4) as usize;
        let row_start = row * row_bytes;
        for (i, c) in ramp.iter().enumerate() {
            let off = row_start + i * 4;
            assert_eq!(bytes[off], c.r, "row {row} r at i={i}");
            assert_eq!(bytes[off + 1], c.g, "row {row} g at i={i}");
            assert_eq!(bytes[off + 2], c.b, "row {row} b at i={i}");
            assert_eq!(bytes[off + 3], 255, "row {row} a at i={i}");
        }
    }

    #[test]
    fn build_house_ramp_row0_mirrors_theater_palette_range() {
        let pal: Palette = dummy_palette();
        let bytes: Vec<u8> = build_house_ramp_bytes(&pal, &HouseColorRamps::default(), &[]);
        for i in 0..RAMP_SIZE as usize {
            let off: usize = i * 4;
            assert_eq!(bytes[off], (16 + i) as u8, "row 0 r at i={}", i);
            assert_eq!(bytes[off + 1], 100);
            assert_eq!(bytes[off + 2], 200);
            assert_eq!(bytes[off + 3], 255);
        }
    }

    #[test]
    fn build_house_ramp_rows_are_value_indexed() {
        // Sparse indices {1, 5, 10} must land on rows {2, 6, 11} (= hc.0 + 1),
        // matching the shader's house_color_to_remap_row.
        let pal: Palette = dummy_palette();
        let ramps = test_ramps();
        let houses = [HouseColorIndex(1), HouseColorIndex(5), HouseColorIndex(10)];
        let bytes: Vec<u8> = build_house_ramp_bytes(&pal, &ramps, &houses);
        for &hc in &houses {
            assert_row_matches(&bytes, hc.0 as usize + 1, ramps.ramp(hc));
        }
        // A non-listed row stays zero-filled (e.g. row 4 = index 3, not present).
        let row_bytes: usize = (RAMP_SIZE * 4) as usize;
        let row4_start = 4 * row_bytes;
        for i in 0..row_bytes {
            assert_eq!(bytes[row4_start + i], 0, "row 4 byte {} not zero", i);
        }
    }

    #[test]
    fn build_house_ramp_keeps_entries_past_the_thirty_second() {
        let pal: Palette = dummy_palette();
        let schemes: Vec<crate::rules::color_scheme::ColorSchemeEntry> = (0..255u8)
            .map(|i| crate::rules::color_scheme::ColorSchemeEntry {
                name: format!("S{i}"),
                hsv: [i, 200, 240],
            })
            .collect();
        let ramps = HouseColorRamps::from_schemes(&schemes);
        for hc in [HouseColorIndex(41), HouseColorIndex(254)] {
            assert!(ramps.ramp(hc).iter().any(|c| c.r | c.g | c.b != 0));
            let bytes = build_house_ramp_bytes(&pal, &ramps, &[hc]);
            assert_row_matches(&bytes, hc.0 as usize + 1, ramps.ramp(hc));
        }
    }

    #[test]
    fn build_house_ramp_skips_no_remap() {
        // NO_REMAP houses must not write a per-house row (they sample row 0).
        // The three relation rows are written for every build, so they are the
        // only rows past 0 allowed to hold colour.
        let pal: Palette = dummy_palette();
        let ramps = test_ramps();
        let bytes: Vec<u8> = build_house_ramp_bytes(&pal, &ramps, &[NO_REMAP]);
        let row_bytes: usize = (RAMP_SIZE * 4) as usize;
        let relation_rows = [
            RELATION_SELF.0 as usize + 1,
            RELATION_ALLY.0 as usize + 1,
            RELATION_ENEMY.0 as usize + 1,
        ];
        for row in 1..HOUSE_RAMP_ROWS as usize {
            if relation_rows.contains(&row) {
                continue;
            }
            let start = row * row_bytes;
            for byte in &bytes[start..start + row_bytes] {
                assert_eq!(*byte, 0, "NO_REMAP wrote a per-house row");
            }
        }
    }
}
