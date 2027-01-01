//! Match resources for selection/status rendering and the drag rectangle.
//!
//! Display-parent health replay shares the centered SHP resources here;
//! placement, conditional status and UI/debug consumers retain their assets.
//! The presentation layer chooses their native draw order and material.
//!
//! ## Dependency rules
//! - Part of render/ — reads from sim/ (Selected, Position) but NEVER mutates sim state.

use crate::assets::asset_manager::AssetManager;
use crate::assets::pal_file::Palette;
use crate::assets::shp_file::ShpFile;
use crate::map::terrain::{self, TILE_HEIGHT, TILE_WIDTH};
use crate::render::batch::{BatchRenderer, BatchTexture, SpriteInstance};
use crate::render::gpu::GpuContext;
use crate::render::interface_picture::PictureSizes;
use crate::sim::production::production_types::{BuildingPlacementCell, BuildingPlacementPreview};

/// Drag rectangle color — white.
/// RESIDUAL: `Tactical::DrawBandBoxRect @ 0x006DA180` draws colour 15 of the
/// PALETTE.PAL Convert (0x0087F6C4, `0x006DA1D2..0x006DA1F7`); VERA draws pure white.
const DRAG_RECT_COLOR: [u8; 4] = [255, 255, 255, 255];
/// Depth for the drag rectangle — always in front of everything.
const DRAG_RECT_DEPTH: f32 = 0.001;

/// Thickness of the drag rectangle outline in pixels (1px = RA2 original style).
const DRAG_RECT_THICKNESS: f32 = 1.0;

/// VERA formation line dots: a circle [`FORMATION_DOT_SIZE`] world pixels
/// across, as rects (left, top, width, height, alpha) inside its box. A
/// 4-pixel core and, around it, the circle's remaining pixels fainter. No
/// two rects overlap, so each pixel is blended once.
const FORMATION_DOT_SIZE: f32 = 6.0;
const FORMATION_DOT_CORE_ALPHA: f32 = 0.75;
const FORMATION_DOT_EDGE_ALPHA: f32 = 0.35;
const FORMATION_DOT: [(f32, f32, f32, f32, f32); 5] = [
    (1.0, 0.0, 4.0, 1.0, FORMATION_DOT_EDGE_ALPHA),
    (1.0, 5.0, 4.0, 1.0, FORMATION_DOT_EDGE_ALPHA),
    (0.0, 1.0, 1.0, 4.0, FORMATION_DOT_EDGE_ALPHA),
    (5.0, 1.0, 1.0, 4.0, FORMATION_DOT_EDGE_ALPHA),
    (1.0, 1.0, 4.0, 4.0, FORMATION_DOT_CORE_ALPHA),
];
/// Manages textures and rendering for selection overlays.
pub struct SelectionOverlay {
    /// Solid color texture for drag rectangle lines.
    drag_texture: BatchTexture,
    /// Full physical PLACE frame table in its original palette. Active cells
    /// select frame0 or slope+2 through the common centered SHP owner.
    placement_shape: Option<CenteredShapeStrip>,
    /// Solid white texture reused for order markers/cursor feedback.
    white_texture: BatchTexture,
    /// Diamond outline texture for debug cell grid visualization.
    diamond_outline_texture: BatchTexture,
    /// White filled-diamond texture for debug pathgrid/path overlays.
    diamond_filled_texture: BatchTexture,
    /// Full PIPBRD frame table for selected mobile health backgrounds.
    pipbrd: Option<CenteredShapeStrip>,
    /// PIPS2.SHP: all raw frames, shared by cargo and MindControl scales.
    /// Native LoadPipAssets5F76B0 binds AC1480; DrawPipScalePips709AEF
    /// selects this shape for nonbuildings, in PALETTE.PAL/Convert87F6C4.
    scale_pips: Option<CenteredShapeStrip>,
    /// BOMBCURS.SHP, the Crazy Ivan bomb clock.
    bomb_clock: Option<CenteredShapeStrip>,
    /// LoadPipAssets5F77A6..77DD, DrawExtras6F5EC8 (PALETTE.PAL).
    talk_bubble: Option<CenteredShapeStrip>,
    /// WRENCH.SHP, the repairing building's wrench.
    repair_wrench: Option<CenteredShapeStrip>,
    /// POWEROFF.SHP, which only Ares draws (TechnoClass_DrawExtras_PowerOff
    /// 10049FE0, hook 0x6F526C).
    power_off: Option<CenteredShapeStrip>,
    /// Full PIPS: health, rank, raw garrison Pip values and self-heal.
    /// Native LoadPipAssets 5F76B0 binds AC147C; both use Convert 87F6C4.
    pips: Option<CenteredShapeStrip>,
    /// One optional custom SHP per `[DigitalDisplayTypes]` catalog entry, in
    /// catalog order. `None` for an entry without `Shape=` or a missing file;
    /// Phobos then draws that display with the game font.
    digital_shapes: Vec<Option<CenteredShapeStrip>>,
    /// Ares/Phobos custom insignia SHPs keyed by their normalized file name.
    insignia_shapes: NamedStrips,
    /// Ares `IvanBomb.Image` SHPs keyed by their file name, MOUSEPAL like
    /// the BOMBCURS.SHP they replace; a name that did not load is absent.
    ares_bomb_images: NamedStrips,
    /// Phobos `Pips.Shield.Background`/`Pips.Background`: custom shield-board
    /// SHPs keyed by file name, loaded once per match.
    shield_backgrounds: NamedStrips,
    /// Kratos `HealthText` custom digit SHPs keyed by their normalised file
    /// name, loaded once per match while Kratos plays.
    health_text_shapes: NamedStrips,
    /// Kratos `BuildingRange.Mode=SHP` files (`BuildingRange.SHP=`), loaded
    /// once per match while Kratos plays and drawn in PALETTE.PAL.
    building_range_shapes: NamedStrips,
}

/// Strips loaded from the files rules keys name, by name, each also at an
/// index, so a draw can name the strip an instance was cut from
/// ([`SelectionOverlay::bomb_strip`]) without holding a borrow of it.
#[derive(Default)]
struct NamedStrips {
    strips: Vec<CenteredShapeStrip>,
    by_name: std::collections::HashMap<String, usize>,
}

impl NamedStrips {
    fn insert(&mut self, name: String, strip: CenteredShapeStrip) {
        self.by_name.insert(name, self.strips.len());
        self.strips.push(strip);
    }

    fn index(&self, name: &str) -> Option<usize> {
        self.by_name.get(name).copied()
    }

    fn get(&self, name: &str) -> Option<&CenteredShapeStrip> {
        self.strips.get(self.index(name)?)
    }
}

/// Every frame of one SHP packed side by side at its stored size, each with
/// the offset `CC_Draw_Shape @ 0x004AED70` gives a centered draw (flag
/// `0x200`): back by the integer canvas half, then on by the stored frame
/// origin.
pub struct CenteredShapeStrip {
    texture: BatchTexture,
    /// A native sheet has one source texel per world pixel. Replacement
    /// pictures use their own scale, padding and mip chain.
    native_sheet: bool,
    atlas_w: f32,
    atlas_h: f32,
    /// `SHPStruct::Width` — the authored canvas, used by Phobos's digital
    /// display `Shape.PercentageFrame` and its align math.
    shape_w: u32,
    /// `SHPStruct::Height`.
    shape_h: u32,
    frames: Vec<CenteredShapeFrame>,
}

struct CenteredShapeFrame {
    x: u32,
    w: u32,
    h: u32,
    /// Centered draw: stored origin minus the integer canvas half.
    offset: (i32, i32),
    /// `BlitterFlags::None` draw: the stored frame origin is the offset.
    raw_offset: (i32, i32),
}

impl CenteredShapeStrip {
    pub fn is_native_sheet(&self) -> bool {
        self.native_sheet
    }

    pub fn texture(&self) -> &BatchTexture {
        &self.texture
    }

    /// Number of frames the source SHP carries.
    pub fn frame_count(&self) -> usize {
        self.frames.len()
    }

    /// `frame` drawn centered on `point`; `None` for a frame the file lacks
    /// or one without pixels.
    pub fn instance(&self, frame: usize, point: (f32, f32), depth: f32) -> Option<SpriteInstance> {
        let f = self.frames.get(frame).filter(|f| f.w > 0 && f.h > 0)?;
        Some(SpriteInstance {
            position: [point.0 + f.offset.0 as f32, point.1 + f.offset.1 as f32],
            size: [f.w as f32, f.h as f32],
            uv_origin: [f.x as f32 / self.atlas_w, 0.0],
            uv_size: [f.w as f32 / self.atlas_w, f.h as f32 / self.atlas_h],
            depth,
            tint: [1.0, 1.0, 1.0],
            alpha: 1.0,
            ..Default::default()
        })
    }

    /// `frame` drawn without `BlitterFlags::Centered`, the way
    /// `ShapeTextPrinter::PrintShape` places each digital-display glyph:
    /// the stored frame origin is added to the point, with no canvas-half
    /// subtraction.
    pub fn raw_instance(
        &self,
        frame: usize,
        point: (f32, f32),
        depth: f32,
    ) -> Option<SpriteInstance> {
        let f = self.frames.get(frame).filter(|f| f.w > 0 && f.h > 0)?;
        Some(SpriteInstance {
            position: [
                point.0 + f.raw_offset.0 as f32,
                point.1 + f.raw_offset.1 as f32,
            ],
            size: [f.w as f32, f.h as f32],
            uv_origin: [f.x as f32 / self.atlas_w, 0.0],
            uv_size: [f.w as f32 / self.atlas_w, f.h as f32 / self.atlas_h],
            depth,
            tint: [1.0, 1.0, 1.0],
            alpha: 1.0,
            ..Default::default()
        })
    }

    /// `SHPStruct::Width`.
    pub fn width(&self) -> u32 {
        self.shape_w
    }

    /// `SHPStruct::Height`.
    pub fn height(&self) -> u32 {
        self.shape_h
    }
    /// Cell47EC90 active ordinary draw -> CC_Draw_Shape4AED70. Its native
    /// flags20600 pick the plain53-row Convert's RLE row4960A0: opaque stores
    /// without A/Z interaction. Source: placement_render native execution.
    pub fn building_placement_instance(
        &self,
        draw: PlacementCellDraw,
        alpha: f32,
    ) -> Option<SpriteInstance> {
        let PlacementCellDraw {
            cell,
            frame,
            autofill,
        } = draw;
        // Caller supplies the unraised tile point;47EC90 adds30 to X and
        // subtracts15*signed_level+1 from Y before the centered shape draw.
        // iso_to_screen includes that signed level and VERA's shared row bias.
        let (x, y) = terrain::iso_to_screen(cell.coord.0, cell.coord.1, cell.level as u8);
        let mut instance = self.instance(frame, (x + 30.0, y - 1.0), 0.0)?;
        instance.palette_light = crate::render::palette_light::PaletteLight::plain(53, 1000);
        // Wall auto-fill connectors always draw at 75% translucency (25% source)
        // independently of Phobos cursor-grid translucency.
        instance.alpha = placement_cell_alpha(autofill, alpha);
        Some(instance)
    }

    /// Decode every SHP frame in its named palette with
    /// `ShpFile::frame_to_rgba`, keeping its indices. This is the same
    /// resource path for windowed loading and offscreen GPU checks.
    ///
    /// VERA-only, experimental (`docs/en/picture-model-art.md`, "Interface
    /// art"): every interface strip loads here, so `NAME.png` beside the SHP,
    /// in the same lookup, is drawn in its place when it fits, sized by
    /// `sizes` (`render::interface_picture`); it needs no SHP.
    pub fn from_assets_on_device(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        assets: &AssetManager,
        sizes: PictureSizes<'_>,
        shp_name: &str,
        pal_name: &str,
    ) -> Option<Self> {
        use crate::render::interface_picture::{ArtShape, find};
        use crate::render::shell_ui_style_assets::{decode_ui_shp, ui_art_candidates};
        let shp = ui_art_candidates(assets, shp_name).find_map(|asset| {
            if assets.mod_selected() {
                decode_ui_shp(asset.bytes).ok()
            } else {
                ShpFile::from_bytes(asset.bytes).ok()
            }
        });
        let picture = find(
            shp_name,
            shp.as_ref().map(ArtShape::of_shp),
            sizes,
            false,
            |name| {
                ui_art_candidates(assets, name)
                    .next()
                    .map(|asset| asset.bytes)
            },
        )
        .and_then(|found| found.game_frames());
        let strip = match picture {
            Some(frames) => Self::from_picture_on_device(device, queue, batch, &frames, None)?,
            None => {
                let palette = ui_art_candidates(assets, pal_name)
                    .find_map(|asset| Palette::from_bytes(asset.bytes).ok())?;
                Self::from_shp_on_device(device, queue, batch, shp.as_ref()?, &palette)?
            }
        };
        log::info!(
            "{shp_name} strip in {pal_name}: {}x{}, {} frames",
            strip.atlas_w,
            strip.atlas_h,
            strip.frames.len()
        );
        Some(strip)
    }

    /// [`Self::from_assets_on_device`] for a parsed SHP and an already
    /// built palette, such as a House's ColorScheme Convert.
    pub fn from_shp_on_device(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        shp: &ShpFile,
        palette: &Palette,
    ) -> Option<Self> {
        Self::from_shp_frames_on_device(device, queue, batch, shp, 0..shp.frames.len(), palette)
    }

    /// [`Self::from_shp_on_device`] for some of the SHP's frames, which the
    /// strip numbers from 0. The frames lie side by side in one texture, so a
    /// long animation can pass the device's `max_texture_dimension_2d` (8192
    /// on many phones and integrated chips) where the frame to draw fits.
    /// `None` when they don't fit or the SHP has no such frames; an empty
    /// frame draws nothing.
    pub fn from_shp_frames_on_device(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        shp: &ShpFile,
        range: std::ops::Range<usize>,
        palette: &Palette,
    ) -> Option<Self> {
        let shp_frames = shp.frames.get(range.clone())?;
        let atlas_w: u32 = shp_frames
            .iter()
            .map(|f| u32::from(f.frame_width))
            .sum::<u32>()
            .max(1);
        let atlas_h: u32 = shp_frames
            .iter()
            .map(|f| u32::from(f.frame_height))
            .max()
            .unwrap_or(0)
            .max(1);
        if atlas_w.max(atlas_h) > device.limits().max_texture_dimension_2d {
            return None;
        }
        let mut rgba = vec![0u8; (atlas_w * atlas_h * 4) as usize];
        // Preserve the original indices for the shared Convert palette
        // resolver. Raw-color icon consumers keep their default PaletteLight;
        // placement supplies its native plain Convert instead.
        let mut indices = vec![0u8; (atlas_w * atlas_h) as usize];
        let mut frames = Vec::with_capacity(shp_frames.len());
        let mut x = 0;
        for (frame_index, frame) in range.zip(shp_frames) {
            let (w, h) = (u32::from(frame.frame_width), u32::from(frame.frame_height));
            let frame_rgba = shp.frame_to_rgba(frame_index, palette).ok()?;
            let row = w as usize;
            for py in 0..h {
                let src = (py * w) as usize;
                let dst = (py * atlas_w + x) as usize;
                indices[dst..dst + row].copy_from_slice(&frame.pixels[src..src + row]);
                rgba[dst * 4..(dst + row) * 4]
                    .copy_from_slice(&frame_rgba[src * 4..(src + row) * 4]);
            }
            frames.push(CenteredShapeFrame {
                x,
                w,
                h,
                offset: (
                    i32::from(frame.frame_x) - i32::from(shp.width / 2),
                    i32::from(frame.frame_y) - i32::from(shp.height / 2),
                ),
                raw_offset: (i32::from(frame.frame_x), i32::from(frame.frame_y)),
            });
            x += w;
        }
        Some(Self {
            native_sheet: true,
            texture: batch.create_texture_on_device(
                device,
                queue,
                &rgba,
                atlas_w,
                atlas_h,
                Some(&indices),
            ),
            atlas_w: atlas_w as f32,
            atlas_h: atlas_h as f32,
            shape_w: u32::from(shp.width),
            shape_h: u32::from(shp.height),
            frames,
        })
    }

    /// VERA-only, experimental (docs/en/picture-model-art.md):
    /// [`Self::from_shp_on_device`] for a declared picture's frames,
    /// house-colour pixels in `ramp`. Each frame is its drawn rectangle at the
    /// origin a stored SHP frame has, centred by the `PictureSize=` canvas; an
    /// empty frame draws nothing, as an SHP's. The strip is one picture page
    /// (`picture_atlas::PicturePage`) at the picture's own resolution with its
    /// mip levels, sampled at the level the camera needs, frames side by side
    /// with empty game pixels between them so no level's filtering crosses
    /// from one to the next. The Phobos placement preview and the interface
    /// pictures call it.
    pub fn from_picture_on_device(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        picture: &crate::render::picture_atlas::GamePictureFrames,
        ramp: Option<&[crate::assets::pal_file::Color; crate::render::picture_atlas::RAMP_SIZE]>,
    ) -> Option<Self> {
        use crate::render::picture_atlas::{HouseColor, PageSprite, PicturePage};
        let house = ramp.map_or(HouseColor::Own, HouseColor::Baked);
        // The strip is small: its frames at the picture's own resolution
        // are streamed once and kept.
        let sprites: Vec<Option<PageSprite>> = picture.hd_page_sprites(house);
        // Every frame of one picture has its page scale.
        let scale = sprites
            .iter()
            .flatten()
            .map(|sprite| sprite.scale)
            .next()
            .unwrap_or(1);
        let gap = 1 << crate::render::picture_atlas::ZOOM_OUT_LEVELS;
        let word = |value: u32| i32::try_from(value).unwrap_or(i32::MAX);
        let [canvas_w, canvas_h] = picture.canvas;
        let mut frames = Vec::with_capacity(sprites.len());
        let mut placed: Vec<(&PageSprite, [u32; 2])> = Vec::new();
        let mut x = gap;
        for sprite in &sprites {
            let Some(sprite) = sprite else {
                frames.push(CenteredShapeFrame {
                    x,
                    w: 0,
                    h: 0,
                    offset: (0, 0),
                    raw_offset: (0, 0),
                });
                continue;
            };
            let [w, h] = sprite.size;
            placed.push((sprite, [x, 0]));
            let [left, top] = sprite.origin.map(word);
            frames.push(CenteredShapeFrame {
                x,
                w,
                h,
                offset: (left - word(canvas_w / 2), top - word(canvas_h / 2)),
                raw_offset: (left, top),
            });
            x += w + gap;
        }
        // Frames sit on the page's top row: below them, the gap.
        let height = sprites
            .iter()
            .flatten()
            .map(|sprite| sprite.size[1])
            .max()
            .unwrap_or(0);
        let max_side = device.limits().max_texture_dimension_2d;
        let page = PicturePage::compose(scale, [x, height + gap], max_side, &placed);
        let [atlas_w, atlas_h] = page.uv_extent();
        Some(Self {
            native_sheet: false,
            texture: crate::render::picture_zoom::page_texture(device, queue, batch, &page),
            atlas_w,
            atlas_h,
            shape_w: canvas_w,
            shape_h: canvas_h,
            frames,
        })
    }

    /// The PLACE instances of [`placement_cell_draws`], in its order.
    pub fn build_building_preview(
        &self,
        draws: &[PlacementCellDraw],
        alpha: f32,
    ) -> Vec<SpriteInstance> {
        draws
            .iter()
            .filter_map(|draw| self.building_placement_instance(*draw, alpha))
            .collect()
    }
}

/// Alpha for one placement cell: wall auto-fill connectors stay at fixed 75%
/// translucency (25% source) even when a Phobos translucent grid dims cursor cells.
pub(crate) const fn placement_cell_alpha(autofill: bool, grid_alpha: f32) -> f32 {
    if autofill { 0.25 } else { grid_alpha }
}

/// One PLACE.SHP draw of building/wall placement: the cell, its frame, and
/// whether it is a translucent wall auto-fill connector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlacementCellDraw {
    pub cell: BuildingPlacementCell,
    pub frame: usize,
    pub autofill: bool,
}

/// `BuildingPlacement_OverlayRenderer @ 0x006D5030`'s PLACE cells in draw
/// order. With a building armed, a mouse outside the tactical rect
/// (`0x006D505B..0x006D50A7`) returns at `0x006D571B` before either grid.
/// The current grid walks its bounds X outer, Y inner, and wall auto-fill
/// follows it. The pending grid (`0x006D550C..0x006D56F3`) then walks the
/// saved foundation that `SetPendingFoundation @ 0x004A8D50` marked with flag
/// 4 until the PLACE event resolves. `Cell47EC90` draws a flag-4 cell with
/// frame 1, whichever grid reaches it, instead of its admission frame.
///
/// Ares 10015340/100153B0 (hooks 4A8C77/4A8DD7) lift SetActiveFoundation's
/// 120- and SetPendingFoundation's 50-cell copies; previews hold the whole
/// list. The ordinary preview holds its bit-2 active cells, possibly sparse
/// or outside declared X/Y; sorting keeps the draw order independent of stock
/// row-major or Custom X-first list order, never regrouped by color.
pub fn placement_cell_draws(
    current: Option<&BuildingPlacementPreview>,
    pending: Option<&BuildingPlacementPreview>,
    cursor_over_battlefield: bool,
) -> Vec<PlacementCellDraw> {
    if current.is_some() && !cursor_over_battlefield {
        return Vec::new();
    }
    let pending = pending.map_or(&[][..], |preview| preview.cells.as_slice());
    let x_outer = |cells: &[BuildingPlacementCell]| {
        let mut cells = cells.to_vec();
        cells.sort_by_key(|cell| (cell.coord.0 as i16, cell.coord.1 as i16));
        cells
    };
    let admission_frame = |cell: BuildingPlacementCell| {
        if cell.valid {
            0
        } else {
            usize::from(cell.slope) + 2
        }
    };
    let mut draws = Vec::new();
    if let Some(current) = current {
        for cell in x_outer(&current.cells) {
            let marked = pending.iter().any(|mark| mark.coord == cell.coord);
            let frame = if marked { 1 } else { admission_frame(cell) };
            draws.push(PlacementCellDraw {
                cell,
                frame,
                autofill: false,
            });
        }
        draws.extend(
            current
                .wall_autofill_cells
                .iter()
                .map(|&cell| PlacementCellDraw {
                    cell,
                    frame: admission_frame(cell),
                    autofill: true,
                }),
        );
    }
    draws.extend(x_outer(pending).into_iter().map(|cell| PlacementCellDraw {
        cell,
        frame: 1,
        autofill: false,
    }));
    draws
}

impl SelectionOverlay {
    /// Create a new SelectionOverlay with procedurally-generated textures.
    /// If `assets` is provided, loads pips.shp for authentic RA2 health bar rendering.
    /// `sizes` gives the interface pictures' `PictureSize=`
    /// (`render::interface_picture`).
    pub fn new(
        gpu: &GpuContext,
        batch: &BatchRenderer,
        assets: Option<&AssetManager>,
        sizes: PictureSizes<'_>,
    ) -> Self {
        Self::new_on_device(gpu.device(), gpu.queue(), batch, assets, sizes)
    }

    /// The same resource construction for windowed rendering and GPU checks.
    pub fn new_on_device(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        assets: Option<&AssetManager>,
        sizes: PictureSizes<'_>,
    ) -> Self {
        let drag_texture: BatchTexture = batch.create_texture_on_device(
            device,
            queue,
            &generate_solid_color(DRAG_RECT_COLOR),
            2,
            2,
            None,
        );
        // Display4A885B..4A8873 binds PLACE; InitGame52BF26..52BFC1
        // binds PALETTE.PAL's plain Convert87F6C4. Missing retail art has no
        // invented procedural substitute.
        let placement_shape = assets.and_then(|assets| {
            CenteredShapeStrip::from_assets_on_device(
                device,
                queue,
                batch,
                assets,
                sizes,
                "place.shp",
                "palette.pal",
            )
        });
        let white_texture: BatchTexture = batch.create_texture_on_device(
            device,
            queue,
            &generate_solid_color([255, 255, 255, 255]),
            2,
            2,
            None,
        );
        let diamond_outline_texture: BatchTexture = batch.create_texture_on_device(
            device,
            queue,
            &generate_diamond_outline(),
            TILE_WIDTH as u32,
            TILE_HEIGHT as u32,
            None,
        );
        let diamond_filled_texture: BatchTexture = batch.create_texture_on_device(
            device,
            queue,
            &generate_diamond_cell([255, 255, 255, 255]),
            TILE_WIDTH as u32,
            TILE_HEIGHT as u32,
            None,
        );

        // LoadPipAssets 5F76B0 binds PIPBRD at AC1478. DrawHealthBar 6F68AE/
        // 6F6947 selects raw frame 1/0; 4AED70 owns the stored centering.
        let pipbrd = assets.and_then(|assets| {
            CenteredShapeStrip::from_assets_on_device(
                device,
                queue,
                batch,
                assets,
                sizes,
                "pipbrd.shp",
                "palette.pal",
            )
        });

        // Native Init_Game52BF26/52BFC1 builds Convert87F6C4 from the
        // literal PALETTE.PAL; keep the SHP's full raw frame table. The
        // common centered owner applies each stored frame's own origin.
        let scale_pips = assets.and_then(|assets| {
            CenteredShapeStrip::from_assets_on_device(
                device,
                queue,
                batch,
                assets,
                sizes,
                "pips2.shp",
                "palette.pal",
            )
        });

        // `Rules+0xFE0`, BOMBCURS.SHP by name (0x0066C5F4), drawn through the
        // convert `[0x0087F6C8]` that Init_Game builds from MOUSEPAL.PAL
        // (0x0052C13D..0x0052C1DD).
        let talk_bubble = assets.and_then(|assets| {
            CenteredShapeStrip::from_assets_on_device(
                device,
                queue,
                batch,
                assets,
                sizes,
                "talkbubl.shp",
                "palette.pal",
            )
        });
        let bomb_clock = assets.and_then(|assets| {
            CenteredShapeStrip::from_assets_on_device(
                device,
                queue,
                batch,
                assets,
                sizes,
                "bombcurs.shp",
                "mousepal.pal",
            )
        });
        // WRENCH.SHP by name (`0x0045E99E` into `[0x0089DDC8]`), drawn
        // through the same Init52C1D8 MOUSEPAL N1 Convert. Per-parent Extras
        // selects its packed E00 material; keep raw frame origins/indices here.
        let repair_wrench = assets.and_then(|assets| {
            CenteredShapeStrip::from_assets_on_device(
                device,
                queue,
                batch,
                assets,
                sizes,
                "wrench.shp",
                "mousepal.pal",
            )
        });
        // POWEROFF.SHP by name (0x0045E970, beside WRENCH.SHP); Ares draws
        // it through the same MOUSEPAL Convert.
        let power_off = assets.and_then(|assets| {
            CenteredShapeStrip::from_assets_on_device(
                device,
                queue,
                batch,
                assets,
                sizes,
                "poweroff.shp",
                "mousepal.pal",
            )
        });
        // Original 5F76B0 /52BF26..52BFC1: one PIPS.SHP/PALETTE.PAL
        // resource serves health6F66BA/6F6A4A, rank70AA4F and self-heal70A6BB.
        // Keep every frame's native origin and original index plane.
        let pips = assets.and_then(|assets| {
            CenteredShapeStrip::from_assets_on_device(
                device,
                queue,
                batch,
                assets,
                sizes,
                "pips.shp",
                "palette.pal",
            )
        });

        Self {
            drag_texture,
            placement_shape,
            white_texture,
            diamond_outline_texture,
            diamond_filled_texture,
            pipbrd,
            scale_pips,
            bomb_clock,
            talk_bubble,
            repair_wrench,
            power_off,
            pips,
            digital_shapes: Vec::new(),
            insignia_shapes: NamedStrips::default(),
            ares_bomb_images: NamedStrips::default(),
            shield_backgrounds: NamedStrips::default(),
            health_text_shapes: NamedStrips::default(),
            building_range_shapes: NamedStrips::default(),
        }
    }

    /// Load every weapon's Ares `IvanBomb.Image` candidates once per match:
    /// `read<SHPStruct*>` (Ares.dll 10040640) loads the file at Rules read
    /// and keeps the pointer; TechnoClass_DrawExtras_IvanBombImage
    /// (10056CC0, hook 0x6F523C) draws it through BOMBCURS's MOUSEPAL convert.
    /// The match loader calls it when the Rules were read the Ares way.
    pub fn load_ares_bomb_images(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        assets: &AssetManager,
        rules: &crate::rules::ruleset::RuleSet,
    ) {
        let names: std::collections::BTreeSet<&str> = rules
            .weapons_iter()
            .flat_map(|weapon| {
                weapon
                    .ares_ivan_bomb
                    .image_names()
                    .iter()
                    .map(String::as_str)
            })
            .collect();
        for name in names {
            if let Some(strip) = CenteredShapeStrip::from_assets_on_device(
                device,
                queue,
                batch,
                assets,
                PictureSizes::Art(rules.art()),
                &name.to_ascii_lowercase(),
                "mousepal.pal",
            ) {
                self.ares_bomb_images.insert(name.to_owned(), strip);
            }
        }
    }

    /// The bomb image for a carrier whose `IvanBomb.Image` candidates are
    /// `names`: the last that loaded (its index, for [`Self::bomb_strip`]),
    /// else BOMBCURS.SHP (None). Runs in every game: the caller passes no
    /// names unless the Rules were read the Ares way.
    pub fn bomb_image(&self, names: &[String]) -> Option<(Option<usize>, &CenteredShapeStrip)> {
        let image = names
            .iter()
            .rev()
            .find_map(|name| self.ares_bomb_images.index(name));
        Some((image, self.bomb_strip(image)?))
    }

    /// The strip a bomb clock was cut from: an `IvanBomb.Image`
    /// ([`Self::bomb_image`]'s index), else BOMBCURS.SHP.
    pub fn bomb_strip(&self, image: Option<usize>) -> Option<&CenteredShapeStrip> {
        match image {
            Some(index) => self.ares_bomb_images.strips.get(index),
            None => self.bomb_clock(),
        }
    }

    /// Load each `[DigitalDisplayTypes]` entry's `Shape=`/`Palette=` once per
    /// match, matching `DigitalDisplayTypeClass`'s retained `SHPStruct*`.
    pub fn load_digital_display_shapes(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        assets: &AssetManager,
        types: &[crate::rules::digital_display::DigitalDisplayType],
        sizes: PictureSizes<'_>,
    ) {
        self.digital_shapes = types
            .iter()
            .map(|entry| {
                let mut candidates: Vec<&str> = entry
                    .shape_history
                    .iter()
                    .rev()
                    .map(String::as_str)
                    .collect();
                let shape = entry.shape.as_deref()?;
                if candidates.first().copied() != Some(shape) {
                    candidates.insert(0, shape);
                }
                let palette = digital_display_palette(assets, entry.palette_name());
                if palette != entry.palette_name() {
                    log::warn!(
                        "Phobos DigitalDisplay {}: cannot load {}; drawing Shape in {palette}",
                        entry.name,
                        entry.palette_name()
                    );
                }
                // Phobos keeps the previously loaded `SHPStruct*` when a later
                // `Shape=` cannot load. Try the newest name first and retain the
                // first successful image, exactly like that pointer.
                let mut loaded = None;
                for shape in candidates {
                    if let Some(strip) = CenteredShapeStrip::from_assets_on_device(
                        device, queue, batch, assets, sizes, shape, palette,
                    ) {
                        loaded = Some(strip);
                        break;
                    }
                    log::warn!(
                        "Phobos DigitalDisplay {}: cannot load {shape} / {palette}; trying an earlier Shape",
                        entry.name
                    );
                }
                if loaded.is_none() {
                    log::warn!(
                        "Phobos DigitalDisplay {}: no Shape candidate loaded; using text",
                        entry.name
                    );
                }
                loaded
            })
            .collect();
    }

    /// One catalog entry's custom SHP, when loaded.
    pub fn digital_shape(&self, index: usize) -> Option<&CenteredShapeStrip> {
        self.digital_shapes.get(index)?.as_ref()
    }

    /// Custom insignia SHP names to load for this Rules set: Phobos's
    /// `DrawInsignia` replaces the rank leaf when Phobos plays, otherwise
    /// Ares's rank leaf uses its own insignia whenever Ares plays.
    fn insignia_shape_names(
        rules: &crate::rules::ruleset::RuleSet,
    ) -> std::collections::BTreeSet<String> {
        let mut names = std::collections::BTreeSet::new();
        if rules.phobos() {
            for object in rules.all_objects() {
                let insignia = &object.phobos_insignia;
                for variant in std::iter::once(&insignia.base)
                    .chain(insignia.weapons.iter())
                    .chain(insignia.passengers.iter())
                {
                    names.extend(variant.images.iter().flatten().cloned());
                }
            }
            for entry in rules.insignia_types().entries() {
                names.extend(entry.images.iter().flatten().cloned());
            }
        } else if rules.ares() {
            // Ares's own draw runs only without Phobos's DrawInsignia.
            for object in rules.all_objects() {
                names.extend(object.ares_insignia.images.iter().flatten().cloned());
            }
        }
        names
    }

    /// Load every TechnoType/`[InsigniaTypes]` insignia SHP once per match.
    /// Ares and Phobos load each `Promotable<SHPStruct*>` through the SHP
    /// reader, draw it with `PALETTE.PAL` (Ares 1004E1FD's 0x87F6C4) and
    /// retain the pointer for the match.
    pub fn load_insignia_shapes(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        assets: &AssetManager,
        rules: &crate::rules::ruleset::RuleSet,
    ) {
        for name in Self::insignia_shape_names(rules) {
            let strip = CenteredShapeStrip::from_assets_on_device(
                device,
                queue,
                batch,
                assets,
                PictureSizes::Art(rules.art()),
                &name,
                "palette.pal",
            );
            if strip.is_none() {
                log::warn!("insignia: cannot load {name}");
            }
            if let Some(strip) = strip {
                self.insignia_shapes.insert(name, strip);
            }
        }
    }

    /// One custom insignia SHP by normalized file name, when loaded.
    pub fn insignia_shape(&self, name: &str) -> Option<&CenteredShapeStrip> {
        self.insignia_shapes.get(name)
    }

    /// Load every Kratos `HealthText` custom SHP (`UseSHP=yes`) named by the
    /// rules, once per match. Kratos `PrintTextManager` uses PALETTE.PAL
    /// (`PALETTE_PAL`), the same palette as the stock pips.
    pub fn load_health_text_shapes(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        assets: &AssetManager,
        rules: &crate::rules::ruleset::RuleSet,
    ) {
        if !rules.kratos() {
            return;
        }
        let mut names = std::collections::BTreeSet::new();
        for object in rules.all_objects() {
            for state in object.kratos_health_text().states.iter() {
                if state.use_shp && !state.shp.eq_ignore_ascii_case("none") {
                    names.insert(state.shp.clone());
                }
            }
        }
        for warhead in rules.warheads_iter() {
            let mut damage_names = Vec::new();
            warhead
                .kratos_damage_text()
                .referenced_shp_names(&mut damage_names);
            names.extend(damage_names);
        }
        for name in names {
            let strip = CenteredShapeStrip::from_assets_on_device(
                device,
                queue,
                batch,
                assets,
                PictureSizes::Art(rules.art()),
                &name,
                "palette.pal",
            );
            if strip.is_none() {
                log::warn!("HealthText/DamageText: cannot load {name}");
            }
            if let Some(strip) = strip {
                self.health_text_shapes.insert(name, strip);
            }
        }
    }

    /// One Kratos `HealthText` custom SHP by normalised file name, when loaded.
    pub fn health_text_shape(&self, name: &str) -> Option<&CenteredShapeStrip> {
        self.health_text_shapes.get(name)
    }

    /// One Kratos `DamageText` custom SHP by normalised file name, when loaded.
    pub fn damage_text_shape(&self, name: &str) -> Option<&CenteredShapeStrip> {
        self.health_text_shapes.get(name)
    }

    /// Load every Kratos `BuildingRange.Mode=SHP` file named by building
    /// rules, once per match. Kratos `FileSystem::PALETTE_PAL` is used for
    /// `DrawSHP`, the same palette as the stock pips.
    pub fn load_building_range_shapes(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        assets: &AssetManager,
        rules: &crate::rules::ruleset::RuleSet,
    ) {
        if !rules.kratos() {
            return;
        }
        let mut names = std::collections::BTreeSet::new();
        for object in rules.all_objects() {
            if let Some(name) = object.kratos_building_range().effective_shp_file() {
                names.insert(name.to_owned());
            }
        }
        for name in names {
            let strip = CenteredShapeStrip::from_assets_on_device(
                device,
                queue,
                batch,
                assets,
                PictureSizes::Art(rules.art()),
                &name,
                "palette.pal",
            );
            if strip.is_none() {
                log::warn!("BuildingRange: cannot load {name}");
            }
            if let Some(strip) = strip {
                self.building_range_shapes.insert(name, strip);
            }
        }
    }

    /// One Kratos `BuildingRange` SHP by normalised file name, when loaded.
    pub fn building_range_shape(&self, name: &str) -> Option<&CenteredShapeStrip> {
        self.building_range_shapes.get(name)
    }

    /// The Crazy Ivan bomb clock art (BOMBCURS.SHP), when the assets have it.
    pub fn talk_bubble(&self) -> Option<&CenteredShapeStrip> {
        self.talk_bubble.as_ref()
    }

    pub fn bomb_clock(&self) -> Option<&CenteredShapeStrip> {
        self.bomb_clock.as_ref()
    }

    /// The repair wrench art (WRENCH.SHP), when the assets have it.
    pub fn repair_wrench(&self) -> Option<&CenteredShapeStrip> {
        self.repair_wrench.as_ref()
    }

    /// The power-off marker art (POWEROFF.SHP), when the assets have it.
    pub fn power_off(&self) -> Option<&CenteredShapeStrip> {
        self.power_off.as_ref()
    }

    /// Physical PIPS.SHP shared by health, rank14/15/19 and self-heal13/20.
    pub fn pips(&self) -> Option<&CenteredShapeStrip> {
        self.pips.as_ref()
    }

    /// Physical PIPBRD.SHP selected-background frames 0/1.
    pub fn pipbrd(&self) -> Option<&CenteredShapeStrip> {
        self.pipbrd.as_ref()
    }

    /// Load the custom shield-board SHPs named by `[ShieldTypes]` entries and
    /// `[AudioVisual] Pips.Shield.Background`, once per match. A type without
    /// `Pips.Background` falls back to the global name. The names are Phobos
    /// inputs, so a game with Phobos off loads none of them.
    pub fn load_shield_backgrounds(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        assets: &AssetManager,
        rules: &crate::rules::ruleset::RuleSet,
    ) {
        let mut names = std::collections::BTreeSet::new();
        if let Some(name) = rules.shield_globals().pips_background() {
            names.insert(name.to_owned());
        }
        for name in rules.shield_type_names() {
            if let Some(ty) = rules.shield_type(name)
                && let Some(background) = ty.pips_background()
            {
                names.insert(background.to_owned());
            }
        }
        for name in names {
            let strip = CenteredShapeStrip::from_assets_on_device(
                device,
                queue,
                batch,
                assets,
                PictureSizes::Art(rules.art()),
                &name,
                "palette.pal",
            );
            if strip.is_none() {
                log::warn!("shield background: cannot load {name}");
            }
            if let Some(strip) = strip {
                self.shield_backgrounds.insert(name, strip);
            }
        }
    }

    /// One custom shield-board SHP by file name, when loaded.
    pub fn shield_background(&self, name: &str) -> Option<&CenteredShapeStrip> {
        self.shield_backgrounds.get(name)
    }

    /// VERA formation line: one round dot per unit at the given world-pixel
    /// points, as world-surface stores for the ground pass (`draw_passes`,
    /// "ground_marks"): drawn on the finished ground and before the buildings
    /// and objects, which cover them. `tint` is the Move action line's
    /// colour, drawn see-through: a core with a fainter edge of the same
    /// colour.
    pub fn build_formation_dots(
        world_points: &[(f32, f32)],
        tint: [f32; 3],
    ) -> Vec<SpriteInstance> {
        let mut instances = Vec::with_capacity(world_points.len() * FORMATION_DOT.len());
        for &(x, y) in world_points {
            let corner = [
                x.round() - FORMATION_DOT_SIZE / 2.0,
                y.round() - FORMATION_DOT_SIZE / 2.0,
            ];
            for &(left, top, width, height, alpha) in &FORMATION_DOT {
                instances.push(SpriteInstance {
                    position: [corner[0] + left, corner[1] + top],
                    size: [width, height],
                    uv_origin: [0.0, 0.0],
                    uv_size: [1.0, 1.0],
                    tint,
                    alpha,
                    ..Default::default()
                });
            }
        }
        instances
    }

    /// Four edges in world pixels. The sprite pass subtracts the camera.
    pub fn drag_edges(
        (left, top, right, bottom): (f32, f32, f32, f32),
        camera_x: f32,
        camera_y: f32,
    ) -> [SpriteInstance; 4] {
        let w = right - left;
        let h = bottom - top;
        let t = DRAG_RECT_THICKNESS;
        let x = camera_x + left;
        let y = camera_y + top;
        [
            ([x, y], [w, t]),
            ([x, camera_y + bottom - t], [w, t]),
            ([x, y], [t, h]),
            ([camera_x + right - t, y], [t, h]),
        ]
        .map(|(position, size)| SpriteInstance {
            position,
            size,
            uv_size: [1.0; 2],
            depth: DRAG_RECT_DEPTH,
            tint: [1.0; 3],
            alpha: 1.0,
            ..Default::default()
        })
    }

    /// Get the drag rect texture for drawing the selection box.
    pub fn drag_texture(&self) -> &BatchTexture {
        &self.drag_texture
    }

    pub fn placement_shape(&self) -> Option<&CenteredShapeStrip> {
        self.placement_shape.as_ref()
    }

    pub fn white_texture(&self) -> &BatchTexture {
        &self.white_texture
    }

    /// Get the diamond outline texture for debug cell grid visualization.
    pub fn diamond_outline_texture(&self) -> &BatchTexture {
        &self.diamond_outline_texture
    }

    /// Get the white filled-diamond texture for debug pathgrid/path overlays.
    pub fn diamond_filled_texture(&self) -> &BatchTexture {
        &self.diamond_filled_texture
    }

    /// The one PIPS2.SHP strip: raw frame0 empty,1 occupied,3/4 overload,
    /// and2/5 ore/gem. Callers supply native frame IDs, not atlas variants.
    pub fn scale_pips(&self) -> Option<&CenteredShapeStrip> {
        self.scale_pips.as_ref()
    }
}

/// Generate a 2x2 solid color texture (4 identical pixels).
fn generate_solid_color(color: [u8; 4]) -> Vec<u8> {
    let mut rgba: Vec<u8> = Vec::with_capacity(16);
    for _ in 0..4 {
        rgba.extend_from_slice(&color);
    }
    rgba
}

/// Generate a 1px-thick diamond outline texture (TILE_WIDTH x TILE_HEIGHT).
/// White outline on transparent background — tinted per-instance for debug coloring.
fn generate_diamond_outline() -> Vec<u8> {
    let w: u32 = TILE_WIDTH as u32;
    let h: u32 = TILE_HEIGHT as u32;
    let cx: f32 = w as f32 / 2.0;
    let cy: f32 = h as f32 / 2.0;
    let mut rgba: Vec<u8> = vec![0u8; (w * h * 4) as usize];
    for py in 0..h {
        for px in 0..w {
            let dist: f32 = (px as f32 - cx).abs() / cx + (py as f32 - cy).abs() / cy;
            // Draw pixels near the diamond edge (within ~1.5px of dist=1.0).
            let edge_dist: f32 = (dist - 1.0).abs() * cx;
            if edge_dist < 1.5 {
                let alpha: f32 = (1.5 - edge_dist).min(1.0);
                let idx: usize = ((py * w + px) * 4) as usize;
                rgba[idx] = 255;
                rgba[idx + 1] = 255;
                rgba[idx + 2] = 255;
                rgba[idx + 3] = (alpha * 255.0) as u8;
            }
        }
    }
    rgba
}

/// Generate an isometric diamond-shaped cell texture (TILE_WIDTH x TILE_HEIGHT).
/// The diamond inscribes the tile rectangle with 1px anti-aliased edges.
fn generate_diamond_cell(color: [u8; 4]) -> Vec<u8> {
    let w: u32 = TILE_WIDTH as u32;
    let h: u32 = TILE_HEIGHT as u32;
    let cx: f32 = (w as f32) / 2.0;
    let cy: f32 = (h as f32) / 2.0;
    let mut rgba: Vec<u8> = vec![0u8; (w * h * 4) as usize];
    for py in 0..h {
        for px in 0..w {
            // Normalized diamond distance: 0 at center, 1 at edge.
            let dist: f32 = (px as f32 - cx).abs() / cx + (py as f32 - cy).abs() / cy;
            if dist <= 1.0 {
                // Anti-alias: fade out over the last ~1px before the edge.
                let edge_fade: f32 = ((1.0 - dist) * cx).min(1.0);
                let alpha: u8 = (color[3] as f32 * edge_fade) as u8;
                let idx: usize = ((py * w + px) * 4) as usize;
                rgba[idx] = color[0];
                rgba[idx + 1] = color[1];
                rgba[idx + 2] = color[2];
                rgba[idx + 3] = alpha;
            }
        }
    }
    rgba
}

/// The palette a `[DigitalDisplayTypes]` Shape draws in. Phobos
/// `CustomPalette::LoadFromINI` (`src/Utilities/Constructs.cpp:42-61`) keeps no
/// Convert when the named `Palette=` file does not load, and
/// `DigitalDisplayTypeClass` draws through
/// `Palette.GetOrDefaultConvert(FileSystem::PALETTE_PAL)`
/// (`src/New/Type/DigitalDisplayTypeClass.cpp:262, 275`), so the Shape still
/// draws, in `PALETTE.PAL`. Residual: the reader's `~~~` theater suffix
/// (`ApplyTheaterSuffixToString`) is not applied to the name.
fn digital_display_palette<'a>(assets: &AssetManager, name: &'a str) -> &'a str {
    use crate::render::shell_ui_style_assets::ui_art_candidates;
    if ui_art_candidates(assets, name).any(|asset| Palette::from_bytes(asset.bytes).is_ok()) {
        name
    } else {
        "palette.pal"
    }
}

#[cfg(all(test, tests_render_s_z))]
mod tests {
    use super::*;

    #[test]
    fn ares_insignia_shapes_load_for_a_stock_way_key_only_ares_game() {
        let rules = |text: &str| {
            let ini = crate::rules::ini_parser::IniFile::from_str(text);
            crate::rules::ruleset::RuleSet::from_ini(&ini).expect("insignia rules")
        };
        let text = "[VehicleTypes]\n0=HERO\n[HERO]\n\
                    Insignia.Rookie=herostcr\nInsignia.Veteran=herostbr\nInsignia.Elite=herostar\n";
        let shared = rules(text);
        assert!(!shared.reads_ares_way());
        assert!(!shared.ares());
        assert!(
            SelectionOverlay::insignia_shape_names(&shared).is_empty(),
            "shared keys alone load no Ares insignia"
        );

        let key_only = rules(&format!("[General]\nEnemyInsignia=no\n{text}"));
        assert!(!key_only.reads_ares_way());
        assert!(key_only.ares());
        let names = SelectionOverlay::insignia_shape_names(&key_only);
        assert!(names.contains("herostcr.shp"));
        assert!(names.contains("herostbr.shp"));
        assert!(names.contains("herostar.shp"));

        let off = rules(&format!("[General]\nEnemyInsignia=no\nAres=no\n{text}"));
        assert!(!off.ares());
        assert!(SelectionOverlay::insignia_shape_names(&off).is_empty());
    }

    #[test]
    fn a_digital_display_palette_that_does_not_load_draws_in_palette_pal() {
        let root = crate::map::source::test_support::TestDirectory::new("digital-display-palette");
        root.write("palette.pal", &[0; 768]);
        root.write("digits.pal", &[0; 768]);
        let assets = AssetManager::from_loose_root_for_test(root.path());
        // A mod may name a palette that none of its archives ship.
        assert_eq!(
            digital_display_palette(&assets, "interior.pal"),
            "palette.pal"
        );
        assert_eq!(digital_display_palette(&assets, "digits.pal"), "digits.pal");
    }

    /// 100x60 frames, each one pixel further right on a 1000x80 canvas. The
    /// second is empty.
    fn wide_shape(count: u16) -> ShpFile {
        ShpFile {
            width: 1000,
            height: 80,
            frames: (0..count)
                .map(|index| {
                    let [w, h] = if index == 1 { [0, 0] } else { [100, 60] };
                    crate::assets::shp_file::ShpFrame {
                        frame_x: index,
                        frame_y: 5,
                        frame_width: w,
                        frame_height: h,
                        format: 0,
                        radar_color: [0; 3],
                        pixels: vec![1; usize::from(w * h)],
                    }
                })
                .collect(),
        }
    }

    #[test]
    #[ignore = "requires a wgpu adapter"]
    fn one_frame_draws_as_in_its_strip_and_needs_no_room_for_the_others() {
        let gpu = crate::render::terrain_draw_gpu_tests::Gpu::new();
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, format);
        let palette = Palette::from_bytes(&[0; 768]).unwrap();
        let (device, queue) = (&gpu.device, &gpu.queue);
        let frames = |shp: &ShpFile, range| {
            CenteredShapeStrip::from_shp_frames_on_device(
                device, queue, &batch, shp, range, &palette,
            )
        };
        let placed = |strip: &CenteredShapeStrip, frame| {
            strip
                .instance(frame, (400.0, 300.0), 0.0)
                .map(|instance| (instance.position, instance.size))
        };

        let shape = wide_shape(4);
        let strip = frames(&shape, 0..4).unwrap();
        for frame in 0..4 {
            let single = frames(&shape, frame..frame + 1).unwrap();
            assert_eq!(placed(&single, 0), placed(&strip, frame), "{frame}");
            assert_eq!(placed(&single, 0).is_none(), frame == 1, "{frame}");
        }
        assert!(frames(&shape, 4..5).is_none(), "no such frame");
        assert_eq!(frames(&wide_shape(0), 0..0).unwrap().frame_count(), 0);

        // Side by side the frames pass the device's texture limit.
        let count = device.limits().max_texture_dimension_2d as usize / 100 + 2;
        let shape = wide_shape(count as u16);
        assert!(frames(&shape, 0..count).is_none());
        assert_eq!(frames(&shape, 40..41).unwrap().frame_count(), 1);
    }

    fn grid(cells: &[(u16, u16, bool)]) -> BuildingPlacementPreview {
        BuildingPlacementPreview {
            rx: 0,
            ry: 0,
            width: 1,
            height: 1,
            valid: true,
            in_build_area: true,
            foundation_visible: true,
            reason: None,
            cells: cells
                .iter()
                .map(|&(x, y, valid)| BuildingPlacementCell {
                    coord: (x, y),
                    valid,
                    level: 0,
                    slope: 0,
                })
                .collect(),
            wall_autofill_cells: Vec::new(),
        }
    }

    fn drawn(draws: &[PlacementCellDraw]) -> Vec<((u16, u16), usize)> {
        draws
            .iter()
            .map(|draw| (draw.cell.coord, draw.frame))
            .collect()
    }

    #[test]
    fn the_pending_grid_draws_frame_one_after_the_current_grid() {
        // 0x006D550C..0x006D56F3 follow the current grid; Cell47EC90 draws a
        // flag-4 cell with frame 1 even when the current grid reaches it.
        let current = grid(&[(11, 10, true), (10, 10, false)]);
        let pending = grid(&[(12, 10, true), (11, 10, true)]);
        assert_eq!(
            drawn(&placement_cell_draws(Some(&current), Some(&pending), true)),
            vec![((10, 10), 2), ((11, 10), 1), ((11, 10), 1), ((12, 10), 1)]
        );
    }

    #[test]
    fn an_armed_building_hides_both_grids_off_the_battlefield() {
        // 0x006D505B..0x006D50A7 return at 0x006D571B; with nothing armed
        // the pending grid draws wherever the mouse is.
        let current = grid(&[(10, 10, true)]);
        let pending = grid(&[(12, 10, true)]);
        assert!(placement_cell_draws(Some(&current), Some(&pending), false).is_empty());
        assert_eq!(
            drawn(&placement_cell_draws(None, Some(&pending), false)),
            vec![((12, 10), 1)]
        );
    }

    #[test]
    fn wall_autofill_cells_are_tagged_translucent_while_cursor_stays_opaque() {
        let mut current = grid(&[(10, 10, true)]);
        current.wall_autofill_cells = vec![
            BuildingPlacementCell {
                coord: (11, 10),
                valid: true,
                level: 0,
                slope: 0,
            },
            BuildingPlacementCell {
                coord: (12, 10),
                valid: true,
                level: 0,
                slope: 0,
            },
        ];
        let draws = placement_cell_draws(Some(&current), None, true);
        assert_eq!(draws.len(), 3);
        assert!(!draws[0].autofill);
        assert!(draws[1].autofill);
        assert!(draws[2].autofill);
        assert_eq!(placement_cell_alpha(draws[0].autofill, 1.0), 1.0);
        assert_eq!(placement_cell_alpha(draws[1].autofill, 1.0), 0.25);
        assert_eq!(placement_cell_alpha(draws[0].autofill, 0.5), 0.5);
        assert_eq!(placement_cell_alpha(draws[1].autofill, 0.5), 0.25);
    }

    #[test]
    fn drag_edges_cover_the_same_pixels_as_the_pointer_rectangle() {
        let edges = SelectionOverlay::drag_edges((10., 4., 30., 10.), -7.5, 6.25);
        assert_eq!(
            edges.map(|e| (e.position, e.size)),
            [
                ([2.5, 10.25], [20., 1.]),
                ([2.5, 15.25], [20., 1.]),
                ([2.5, 10.25], [1., 6.]),
                ([21.5, 10.25], [1., 6.]),
            ]
        );
        for edge in edges {
            assert_eq!(edge.uv_origin, [0.; 2]);
            assert_eq!(edge.uv_size, [1.; 2]);
            assert_eq!(edge.depth, DRAG_RECT_DEPTH);
            assert_eq!(edge.tint, [1.; 3]);
            assert_eq!(edge.alpha, 1.);
        }
    }

    #[test]
    fn formation_dots_are_placed_in_world_pixels() {
        let dots = SelectionOverlay::build_formation_dots(&[(100.4, 50.6)], [0.0, 1.0, 0.0]);
        // The 4x4 core of the 6-pixel dot centred on the rounded point.
        let core = dots
            .iter()
            .find(|dot| dot.size == [4.0, 4.0])
            .expect("the dot's core");
        assert_eq!(core.position, [98.0, 49.0]);
    }
}
