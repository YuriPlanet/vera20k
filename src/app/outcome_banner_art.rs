//! Process-lifetime and match-side `GRFXTXT` / `[EndGameScreens]` outcome
//! banner art, decoded from SHP/PAL into a GPU texture.

use crate::assets::{asset_manager::AssetManager, pal_file::Palette, shp_file::ShpFile};
use crate::render::batch::{BatchRenderer, BatchTexture, SpriteInstance};
use crate::render::gpu::GpuContext;
use crate::render::shell_ui_style_assets::{decode_ui_shp, ui_art_candidates};

struct Frame {
    size: [u32; 2],
    offset: [u16; 2],
    atlas_x: u32,
}

/// Process-lifetime GRFXTXT art. The frames retain SHP header coordinates.
pub(crate) struct OutcomeBannerArt {
    texture: BatchTexture,
    canvas: [i32; 2],
    atlas: [u32; 2],
    frames: Vec<Frame>,
}

/// InitGame52C1EF..52C302's literal overlay files.
const STOCK_IMAGE: &str = "GRFXTXT.SHP";
const STOCK_PALETTE: &str = "GRFXTXT.PAL";

impl OutcomeBannerArt {
    pub(crate) fn build(
        gpu: &GpuContext,
        batch: &BatchRenderer,
        assets: &AssetManager,
    ) -> Option<Self> {
        Self::build_slots(gpu, batch, assets, None, None)
    }

    /// `Game_LoadUI_LoadSideData` (`0x1002F4A0`) hands the local side's
    /// `GraphicalText.Image=` / `.Palette=` to the slot writer at `0x1002ECC0`,
    /// and the draw resolves each slot through `0x1002DF10` / `0x1002DF00`,
    /// which answer InitGame's literal surface whenever that slot is unset or
    /// never loaded. Each slot therefore falls back on its own.
    pub(crate) fn build_for_side(
        gpu: &GpuContext,
        batch: &BatchRenderer,
        assets: &AssetManager,
        image: Option<&str>,
        palette: Option<&str>,
    ) -> Option<Self> {
        Self::build_slots(gpu, batch, assets, image, palette)
    }

    fn build_slots(
        gpu: &GpuContext,
        batch: &BatchRenderer,
        assets: &AssetManager,
        image: Option<&str>,
        palette: Option<&str>,
    ) -> Option<Self> {
        // A named image that will not parse falls back to InitGame's literal
        // surface, which is what the native slot lookup does.
        Self::build_exact(gpu, batch, assets, image.unwrap_or(STOCK_IMAGE), palette)
            .or_else(|| Self::build_exact(gpu, batch, assets, STOCK_IMAGE, palette))
    }

    /// One named SHP/PAL pair, no fallback: the country cards
    /// (`[EndGameScreens]`) must never quietly show the retail banner instead.
    pub(crate) fn build_exact(
        gpu: &GpuContext,
        batch: &BatchRenderer,
        assets: &AssetManager,
        image: &str,
        palette: Option<&str>,
    ) -> Option<Self> {
        let texture_limit = gpu.device().limits().max_texture_dimension_2d;
        let (shp, atlas_width, atlas_height) =
            ui_art_candidates(assets, image).find_map(|asset| {
                let shp = if assets.mod_selected() {
                    decode_ui_shp(asset.bytes).ok()?
                } else {
                    ShpFile::from_bytes(asset.bytes).ok()?
                };
                // 6D4E8D sign-extends the SHP frame count. The invalid-count
                // branch uses text.
                if (shp.frames.len() as i16) <= 0 {
                    return None;
                }
                let width = shp
                    .frames
                    .iter()
                    .map(|frame| u32::from(frame.frame_width))
                    .sum::<u32>();
                let height = shp
                    .frames
                    .iter()
                    .map(|frame| u32::from(frame.frame_height))
                    .max()?;
                if width == 0 || height == 0 || width.max(height) > texture_limit {
                    return None;
                }
                log::debug!("Outcome banner {image} resolved from {}", asset.source);
                Some((shp, width, height))
            })?;
        // 6D4E20 draws the frame with CC_Draw_Shape SHAPE_NORMAL through the
        // GRFXTXT ConvertClass: the shared palette conversion, index 0 skipped.
        let palette_for = |name| {
            ui_art_candidates(assets, name).find_map(|asset| Palette::from_bytes(asset.bytes).ok())
        };
        let palette = palette
            .and_then(palette_for)
            .or_else(|| palette_for(STOCK_PALETTE))?;
        let mut rgba = vec![0; atlas_width.checked_mul(atlas_height)?.checked_mul(4)? as usize];
        let mut x = 0;
        let mut frames = Vec::with_capacity(shp.frames.len());
        for (index, frame) in shp.frames.iter().enumerate() {
            let pixels = shp.frame_to_rgba(index, &palette).ok()?;
            let width = u32::from(frame.frame_width);
            let height = u32::from(frame.frame_height);
            for row in 0..height {
                for col in 0..width {
                    let from = ((row * width + col) * 4) as usize;
                    let to = ((row * atlas_width + x + col) * 4) as usize;
                    let pixel: [u8; 4] = pixels[from..from + 4].try_into().ok()?;
                    // 52C235..52C283 shifts raw PAL bytes then 48E740 binds
                    // the converter. Reuse the enrolled RGB565 presentation
                    // boundary shared by native sidebar/loading surfaces.
                    rgba[to..to + 4].copy_from_slice(
                        &crate::render::native_surface_format::ACTIVE_RETAIL_RGB565_PRESENTATION
                            .quantize_rgba8(pixel),
                    );
                }
            }
            frames.push(Frame {
                size: [width, height],
                offset: [frame.frame_x, frame.frame_y],
                atlas_x: x,
            });
            x += width;
        }
        Some(Self {
            texture: batch.create_texture(gpu, &rgba, atlas_width, atlas_height),
            canvas: [i32::from(shp.width as i16), i32::from(shp.height as i16)],
            atlas: [atlas_width, atlas_height],
            frames,
        })
    }

    pub(crate) fn texture(&self) -> &BatchTexture {
        &self.texture
    }

    pub(crate) fn quad(
        &self,
        index: usize,
        view: [i32; 2],
        camera: [f32; 2],
    ) -> Option<SpriteInstance> {
        let frame = self.frames.get(index)?;
        let origin = centered_origin(view, self.canvas);
        Some(SpriteInstance {
            position: [
                origin[0] as f32 + f32::from(frame.offset[0]) + camera[0],
                origin[1] as f32 + f32::from(frame.offset[1]) + camera[1],
            ],
            size: frame.size.map(|value| value as f32),
            uv_origin: [frame.atlas_x as f32 / self.atlas[0] as f32, 0.0],
            uv_size: [
                frame.size[0] as f32 / self.atlas[0] as f32,
                frame.size[1] as f32 / self.atlas[1] as f32,
            ],
            depth: 0.00022,
            tint: [1.0; 3],
            alpha: 1.0,
            ..Default::default()
        })
    }

    pub(crate) fn has_usable_art(&self) -> bool {
        !self.frames.is_empty() && self.canvas[0] > 0 && self.canvas[1] > 0
    }

    /// Fit the whole picture inside the tactical viewport and centre it.
    /// Retail's frames are already the size of their slot and keep
    /// [`Self::quad`]'s native crop; a country card is a full-screen
    /// composition and must not lose its edges to the sidebar.
    pub(crate) fn fit_quad(&self, view: [i32; 2], camera: [f32; 2]) -> Option<SpriteInstance> {
        let frame = self.frames.first()?;
        if self.canvas[0] <= 0 || self.canvas[1] <= 0 || view[0] <= 0 || view[1] <= 0 {
            return None;
        }
        let scale = (view[0] as f32 / self.canvas[0] as f32)
            .min(view[1] as f32 / self.canvas[1] as f32)
            .min(1.0);
        if scale <= 0.0 {
            return None;
        }
        let size = [self.canvas[0] as f32 * scale, self.canvas[1] as f32 * scale];
        Some(SpriteInstance {
            position: [
                (view[0] as f32 - size[0]) / 2.0 + f32::from(frame.offset[0]) * scale + camera[0],
                (view[1] as f32 - size[1]) / 2.0 + f32::from(frame.offset[1]) * scale + camera[1],
            ],
            size,
            uv_origin: [frame.atlas_x as f32 / self.atlas[0] as f32, 0.0],
            uv_size: [
                frame.size[0] as f32 / self.atlas[0] as f32,
                frame.size[1] as f32 / self.atlas[1] as f32,
            ],
            depth: 0.00022,
            tint: [1.0; 3],
            alpha: 1.0,
            ..Default::default()
        })
    }
}

pub(crate) fn centered_origin(view: [i32; 2], canvas: [i32; 2]) -> [i32; 2] {
    // 6D4E99..6D4EB7 uses signed subtraction/division toward zero. Negative
    // origins crop against the tactical rectangle, never fit/scale the shape.
    std::array::from_fn(|axis| view[axis].wrapping_sub(canvas[axis]) / 2)
}
