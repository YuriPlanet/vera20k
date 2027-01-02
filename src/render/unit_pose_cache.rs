//! Per-frame sprites of posed bodies: tilted (crashing) bodies, pitched
//! rockets, rocking Drive/Ship/Hover unit parts and tumbling voxel debris.
//!
//! `FlyLocomotionClass` Draw_Matrix's crashing arm (`0x004CF610`) and
//! `JumpjetLocomotionClass`'s `TiltCrashJumpjet=` arm (`0x0054DCC0`) key their
//! draw -1, so the native voxel cache never holds such a pose: the body is
//! rasterized afresh every frame with its current roll and pitch.
//! `RocketLocomotionClass::Draw_Matrix` (`0x00663470`) keys a pitched missile
//! -1 too, except at the block's PitchInitial or stored PitchFinal product,
//! whose cached image is the one a fresh render gives. `VoxelAnimClass::DrawIt` (`0x00749B70`) renders
//! its piece fresh every frame too. This page renders the posed bodies on
//! screen. Equal unit poses share a slot within each presentation frame
//! ([`VxlPoseFrameCache::begin_frame`]); overflow grows retained GPU pages.
//! Before the frame's draws, each image rasterized on the CPU is written to
//! its page and the GPU voxel raster draws the rest
//! ([`VxlPoseFrameCache::encode`], [`crate::render::voxel_gpu`]).
//!
//! It also keeps stable keys' raster-style variants on retained pages
//! ([`VxlPoseFrameCache::render_styled`], [`crate::render::voxel_image_cache`]).
//! A key and style determine that clean image, so one render serves the match.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use crate::assets::asset_manager::AssetManager;
use crate::assets::vpl_file::VplFile;
use crate::render::atlas_growth::{SPRITE_PADDING, ShelfCursor};
use crate::render::batch::{BatchRenderer, BatchTexture};
use crate::render::unit_atlas::{
    PoseTilt, UnitImages, UnitModel, UnitShadowPart, UnitSpriteEntry, UnitSpriteKey, load_vpl,
};
use crate::render::voxel_gpu::{GpuImage, PagePass, VoxelGpu};
use crate::render::vxl_raster::{VoxelImage, VxlLighting, VxlSprite};

const PAGE_SIZE: u32 = 1024;
/// Both pose bindings share the native texture and shelf. The high bit
/// selects the HD binding, leaving native-only slots unchanged.
const HD_BINDING: usize = 1 << (usize::BITS - 1);

fn physical_page(slot: usize) -> usize {
    slot & !HD_BINDING
}

/// Maximum pages retained for stable-part masked unit shadows.
const MAX_STABLE_SHADOW_PAGES: usize = 2;

/// Where [`VxlPoseFrameCache::render_live`] keeps its image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LivePage {
    /// Nowhere: it matches a clean render, and the render only writes depth.
    None,
    /// A retained page, for a cache record.
    Retained,
    /// This frame's page, for an uncached render.
    Frame,
}

#[derive(Default)]
pub struct VxlPoseFrameCache {
    pages: Vec<PosePage>,
    /// Only frame-local derived sprites. Unit models belong to the atlas.
    unit_poses: HashMap<UnitSpriteKey, HashMap<(PoseTiltKey, bool), UnitSpriteEntry>>,
    /// Bounded cross-frame cache for masked unit shadows composed strictly from
    /// immutable `UnitAtlas` body/turret/barrel parts (e.g. Teleport/Hover/Ship
    /// and sloped Drive shadows).
    stable_shadow_atlas: Option<std::sync::Weak<()>>,
    stable_shadows: HashMap<StableShadowKey, UnitSpriteEntry>,
    stable_shadows_overflowed: bool,
    /// Reusable staging buffer for CPU texture uploads (avoids per-sprite Vec allocs).
    cpu_upload_scratch: Vec<u8>,
    /// Use the atlas lighting table when available, including for GPU submission.
    vpl: Option<Option<Arc<VplFile>>>,
    /// Bullets and debris select loose image files, independent of unit types.
    image_models: BTreeMap<String, ImageModel>,
    /// Stable images in an explicit raster style, with their pool bytes.
    stable_styles: HashMap<(UnitSpriteKey, bool), Option<(UnitSpriteEntry, u32)>>,
    /// Stable native depth programs use the same immutable models and VPL
    /// as the pose pages. The loader resets them together on asset changes.
    buffered_bodies: BufferedBodies,
    /// This picture's use of the buffered draw path, for the spawn benchmark.
    pub buffered_draws: BufferedDraws,
    /// The GPU raster that draws the images it admits.
    gpu: VoxelGpu,
    /// This frame samples double-resolution voxel pictures.
    hd: bool,
    /// The voxel image cache's generation the retained pages were last
    /// checked against ([`Self::release_dropped`]).
    records_generation: Option<u64>,
}

/// The native byte depth stays available for the next object's draw. With
/// a clean crop the existing atlas supplies the colour. A stale crop needs
/// a new GPU image made from the stores this depth map actually accepted.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct BufferedDraws {
    pub atlas: usize,
    pub gpu: usize,
    pub cpu: usize,
}

type BufferedBody = (
    crate::render::vxl_raster::BufferedVoxelRaster,
    Option<[i32; 4]>,
);

#[derive(Default)]
struct BufferedBodies {
    entries: crate::util::lookup_hash::LookupMap<UnitSpriteKey, Option<BufferedBody>>,
    bytes: usize,
}

impl BufferedBodies {
    /// Bound both geometry and negative lookups on maps with many mod units
    /// or HVA frames. The data can be rebuilt from the model at any time.
    const MAX_BYTES: usize = crate::render::vxl_raster::BufferedVoxelRaster::MAX_BYTES;
    const MAX_KEYS: usize = 256;

    fn get(
        &mut self,
        key: &UnitSpriteKey,
        prepare: impl FnOnce() -> Option<BufferedBody>,
    ) -> Option<&BufferedBody> {
        if !self.entries.contains_key(key) {
            let result = prepare().filter(|(raster, _)| {
                let [_, _, x, y, w, h] = raster.rect();
                // Every accepted store comes from at least one four-byte instruction.
                raster.bytes() <= Self::MAX_BYTES
                    && GpuImage::can_buffer([x, y, w, h], raster.bytes() / size_of::<u32>())
            });
            let bytes = result.as_ref().map_or(0, |(raster, _)| raster.bytes());
            if self.entries.len() >= Self::MAX_KEYS || self.bytes + bytes > Self::MAX_BYTES {
                self.entries.clear();
                self.bytes = 0;
            }
            self.bytes += bytes;
            self.entries.insert(key.clone(), result);
        }
        self.entries.get(key)?.as_ref()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PageKind {
    /// Emptied every presentation frame (`begin_frame`).
    Frame,
    /// Holds voxel image cache stale-depth records and raster-style variants
    /// until dropped by `release_dropped`.
    Retained,
    /// Bounded cross-frame cache for stable-part masked unit shadows.
    StableShadow,
}

struct PosePage {
    shelf: ShelfCursor,
    /// Frame-local: used this frame. Retained/StableShadow: placed on since the last encode.
    dirty: bool,
    kind: PageKind,
    texture: Option<BatchTexture>,
    /// The second binding shares the native texture and adds HD indices.
    hd_binding: Option<BatchTexture>,
    hd_rows: u32,
    hd_texture: Option<wgpu::TextureView>,
    /// The images on the page: this frame's, or a retained page's.
    images: Vec<PageImage>,
}

struct PageImage {
    corner: [u32; 2],
    size: [u32; 2],
    pixels: PagePixels,
    /// HD indices only. No auxiliary depth is needed after composition.
    hd: Option<Vec<u8>>,
}

enum PagePixels {
    /// Rasterized on the CPU, and written to the texture once.
    Cpu { indices: Vec<u8>, written: bool },
    /// A GPU pose holds the atlas model, key and tilt so it can be
    /// rasterized again on the CPU for the rare reads of its pixels
    /// ([`VxlPoseFrameCache::stamp_shadow_parts`]); nothing reads a bullet's
    /// or a debris piece's.
    Gpu {
        image: GpuImage,
        pose: Option<(UnitSpriteKey, PoseTilt, Arc<UnitModel>)>,
    },
}

/// Bit keys preserve every retained input, including signed zero and the
/// locomotor arm. Palette/house state is applied after rasterization.
#[derive(Debug, PartialEq, Eq, Hash)]
enum PoseTiltKey {
    Fly {
        angles: [u32; 2],
        aircraft_pitch: u32,
    },
    FlyNormal {
        pitch: u32,
        roll: u32,
        aircraft_pitch: u32,
    },
    Flight {
        facing: u16,
        angles: [u32; 3],
    },
    Jumpjet([u32; 2]),
    JumpjetPhobos {
        sideways: u8,
        forwards: u8,
    },
    Rocket(u32),
    Ground {
        angles: [u32; 2],
        tunnel_tilt: Option<u32>,
        body_facing: u8,
        slope_blend: Option<crate::map::voxel_pose::VxlSlopeBlend>,
        turret_offset: [i32; 3],
    },
    /// Sources are immutable atlas bodies or append-only pose-page regions.
    /// begin_frame clears this identity before either source can be reused.
    Shadow {
        body_offset: [i32; 2],
        parts: ShadowPartsKey,
    },
    /// Phobos `JumpjetTilt=` shadow: raw angle rotations invalidate native's
    /// key each draw, so the rotated stencil is frame-local. `masked` tells
    /// the empty-parts placeholder apart from an unmasked high-flight shadow.
    ShadowTilt {
        tilt: [u32; 2],
        body_offset: [i32; 2],
        masked: bool,
        parts: ShadowPartsKey,
    },
}

type ShadowPartKey = (bool, usize, [u32; 2], [u32; 2], [i32; 2]);

/// Up to 3 unit parts (hull, turret, barrel) stay inline with zero heap allocation.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum ShadowPartsKey {
    Inline { len: u8, items: [ShadowPartKey; 3] },
    Spill(Vec<ShadowPartKey>),
}

impl ShadowPartsKey {
    fn from_parts(parts: impl IntoIterator<Item = UnitShadowPart>) -> (Self, bool) {
        let mut inline = [(false, 0, [0; 2], [0; 2], [0; 2]); 3];
        let mut len = 0usize;
        let mut spill: Option<Vec<ShadowPartKey>> = None;
        let mut all_stable = true;
        for p in parts {
            all_stable &= !p.posed;
            let key = (
                p.posed,
                p.entry.page,
                p.entry.uv_origin.map(f32::to_bits),
                p.entry.pixel_size.map(f32::to_bits),
                p.point,
            );
            if let Some(vec) = &mut spill {
                vec.push(key);
            } else if len < 3 {
                inline[len] = key;
                len += 1;
            } else {
                let mut vec = Vec::with_capacity(4);
                vec.extend_from_slice(&inline);
                vec.push(key);
                spill = Some(vec);
            }
        }
        let key = match spill {
            Some(vec) => Self::Spill(vec),
            None => Self::Inline {
                len: len as u8,
                items: inline,
            },
        };
        (key, all_stable)
    }
}

#[derive(Debug, PartialEq, Eq, Hash)]
struct StableShadowKey {
    key: UnitSpriteKey,
    body_offset: [i32; 2],
    parts: ShadowPartsKey,
}

impl From<PoseTilt> for PoseTiltKey {
    fn from(tilt: PoseTilt) -> Self {
        match tilt {
            PoseTilt::Fly {
                angles,
                aircraft_pitch,
            } => Self::Fly {
                angles: angles.map(f32::to_bits),
                aircraft_pitch: aircraft_pitch.to_bits(),
            },
            PoseTilt::FlyNormal {
                pitch,
                roll,
                aircraft_pitch,
            } => Self::FlyNormal {
                pitch: pitch.to_bits(),
                roll: roll.to_bits(),
                aircraft_pitch: aircraft_pitch.to_bits(),
            },
            PoseTilt::Flight { facing, angles } => Self::Flight {
                facing,
                angles: angles.map(f32::to_bits),
            },
            PoseTilt::Jumpjet(angles) => Self::Jumpjet(angles.map(f32::to_bits)),
            PoseTilt::JumpjetPhobos { angles, extra } => {
                let [sideways, forwards] =
                    crate::render::vxl_raster::jumpjet_tilt_faces(angles, extra);
                Self::JumpjetPhobos { sideways, forwards }
            }
            PoseTilt::Rocket(pitch) => Self::Rocket(pitch.to_bits()),
            PoseTilt::Ground(pose) => Self::Ground {
                angles: pose.angles.map(f32::to_bits),
                tunnel_tilt: pose.tunnel_tilt.map(f32::to_bits),
                body_facing: pose.body_facing,
                slope_blend: pose.slope_blend,
                turret_offset: pose.turret_offset,
            },
        }
    }
}

struct ImageModel {
    model: Option<UnitModel>,
    /// Equal direct matrices share a page slot only within this frame.
    poses: BTreeMap<MatrixPoseKey, UnitSpriteEntry>,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct MatrixPoseKey {
    matrix: [u32; 16],
    frame: u32,
    use_hva: bool,
    lighting: VxlLighting,
    use_buffer: bool,
}

fn image_model<'a>(
    image_models: &'a mut BTreeMap<String, ImageModel>,
    asset_manager: &AssetManager,
    image: &str,
) -> &'a mut ImageModel {
    image_models
        .entry(image.to_owned())
        .or_insert_with(|| ImageModel {
            model: UnitModel::load(asset_manager, image, None),
            poses: BTreeMap::new(),
        })
}

impl VxlPoseFrameCache {
    /// Read only the visible body's frame-local pixels through their owner.
    /// Stable atlas pieces use the same native composite copy owner.
    pub fn stamp_shadow_parts(
        &self,
        atlas: &crate::render::unit_atlas::UnitAtlas,
        parts: impl IntoIterator<Item = UnitShadowPart>,
        body: &mut crate::render::unit_atlas::ShadowBody,
    ) -> bool {
        let mut stamped = false;
        for part in parts {
            stamped = true;
            if !part.posed {
                if !atlas.stamp_shadow_part(body, &part.entry, part.point) {
                    return false;
                }
                continue;
            }
            let [width, height] = part.entry.pixel_size.map(|v| v as u32);
            let Some(pixels) = self.entry_pixels(&part.entry) else {
                return false;
            };
            if !body.needs_coverage() {
                body.stamp_pose(&pixels, None, [width, height], part.point);
                continue;
            }
            let corner = part
                .entry
                .uv_origin
                .map(|v| (v * PAGE_SIZE as f32).round() as u32);
            let hd = self.pages[physical_page(part.entry.page)]
                .images
                .iter()
                .find(|image| image.corner == corner && image.size == [width, height])
                .and_then(|image| image.hd.as_deref());
            body.stamp_pose(&pixels, hd, [width, height], part.point);
        }
        stamped
    }

    /// The indices `entry` names on its page, as the page's texture holds
    /// them: each image's pixels, a GPU-drawn pose's rasterized again on the
    /// CPU on a clear depth map, as the GPU drew it, and zero elsewhere.
    /// None off the page, where a raster fails, or over a GPU-drawn bullet
    /// or debris piece.
    fn entry_pixels(&self, entry: &UnitSpriteEntry) -> Option<Vec<u8>> {
        let page = self.pages.get(physical_page(entry.page))?;
        let [x, y] = entry
            .uv_origin
            .map(|v| (v * PAGE_SIZE as f32).round() as u32);
        let [width, height] = entry.pixel_size.map(|v| v as u32);
        if x + width > PAGE_SIZE || y + height > PAGE_SIZE {
            return None;
        }
        let mut pixels = vec![0; (width * height) as usize];
        for image in &page.images {
            let [ix, iy] = image.corner;
            let [iw, ih] = image.size;
            let (left, right) = (x.max(ix), (x + width).min(ix + iw));
            let (top, bottom) = (y.max(iy), (y + height).min(iy + ih));
            if left >= right || top >= bottom {
                continue;
            }
            let rendered;
            let source = match &image.pixels {
                PagePixels::Cpu { indices, .. } => indices,
                PagePixels::Gpu {
                    image: gpu @ GpuImage::Buffered { .. },
                    ..
                } => {
                    rendered = gpu.buffered_indices()?;
                    &rendered
                }
                PagePixels::Gpu { pose, .. } => {
                    let (key, tilt, model) = pose.as_ref()?;
                    let vpl = self.vpl.as_ref().and_then(Option::as_deref);
                    let (sprite, _) = model.render_pose(key, vpl, *tilt, false, None, self.hd)?;
                    if [sprite.width, sprite.height] != image.size {
                        return None;
                    }
                    rendered = sprite.palette_indices;
                    &rendered
                }
            };
            let span = (right - left) as usize;
            for row in top..bottom {
                let from = ((row - iy) * iw + left - ix) as usize;
                let to = ((row - y) * width + left - x) as usize;
                pixels[to..to + span].copy_from_slice(&source[from..from + span]);
            }
        }
        Some(pixels)
    }

    /// Unit73C472's uncached low-flight shadow uses this frame's body mask.
    /// Shadows composed strictly from immutable `UnitAtlas` parts are cached
    /// across frames on bounded shadow pages; shadows referencing frame-local
    /// posed parts stay on frame-local pages.
    pub fn render_unit_shadow(
        &mut self,
        atlas: &crate::render::unit_atlas::UnitAtlas,
        key: &UnitSpriteKey,
        body_offset: [i32; 2],
        parts: impl IntoIterator<Item = UnitShadowPart> + Clone,
    ) -> Option<UnitSpriteEntry> {
        let (parts_key, all_stable) = ShadowPartsKey::from_parts(parts.clone());
        if all_stable {
            let atlas_epoch = atlas.epoch();
            let atlas_matches = match &self.stable_shadow_atlas {
                Some(epoch) => {
                    epoch.strong_count() > 0 && std::sync::Weak::ptr_eq(epoch, &atlas_epoch)
                }
                None => {
                    self.stable_shadow_atlas = Some(atlas_epoch);
                    true
                }
            };
            if atlas_matches && !self.stable_shadows_overflowed {
                let stable_key = StableShadowKey {
                    key: key.clone(),
                    body_offset,
                    parts: parts_key.clone(),
                };
                if let Some(&entry) = self.stable_shadows.get(&stable_key) {
                    return Some(entry);
                }
                let sprite = atlas.masked_shadow(key, body_offset, true, |body| {
                    self.stamp_shadow_parts(atlas, parts, body)
                })?;
                let bounds = Some([
                    sprite.offset_x as i32,
                    sprite.offset_y as i32,
                    sprite.width as i32,
                    sprite.height as i32,
                ]);
                if let Some(entry) = place_sprite_bounded(
                    &mut self.pages,
                    &sprite,
                    bounds,
                    PageKind::StableShadow,
                    MAX_STABLE_SHADOW_PAGES,
                ) {
                    self.stable_shadows.insert(stable_key, entry);
                    return Some(entry);
                }
                if sprite.width > PAGE_SIZE || sprite.height > PAGE_SIZE {
                    return None;
                }
                // Shadow cache pages are full for this frame; keep existing
                // entries alive for this frame and evict at the next begin_frame.
                self.stable_shadows_overflowed = true;
                let entry = place_sprite(&mut self.pages, sprite, bounds, PageKind::Frame)?;
                let pose_key = (
                    PoseTiltKey::Shadow {
                        body_offset,
                        parts: parts_key,
                    },
                    false,
                );
                self.unit_poses
                    .entry(key.clone())
                    .or_default()
                    .insert(pose_key, entry);
                return Some(entry);
            } else if !atlas_matches {
                // Another atlas was passed mid-frame: keep already-issued entries
                // intact for this frame and reset shadow cache on next begin_frame.
                self.stable_shadows_overflowed = true;
            }
        }
        let pose_key = (
            PoseTiltKey::Shadow {
                body_offset,
                parts: parts_key,
            },
            false,
        );
        if let Some(entry) = self
            .unit_poses
            .get(key)
            .and_then(|poses| poses.get(&pose_key))
        {
            return Some(*entry);
        }
        let sprite = atlas.masked_shadow(key, body_offset, self.hd, |body| {
            self.stamp_shadow_parts(atlas, parts, body)
        })?;
        let bounds = Some([
            sprite.offset_x as i32,
            sprite.offset_y as i32,
            sprite.width as i32,
            sprite.height as i32,
        ]);
        let entry = place_sprite(&mut self.pages, sprite, bounds, PageKind::Frame)?;
        self.unit_poses
            .entry(key.clone())
            .or_default()
            .insert(pose_key, entry);
        Some(entry)
    }

    /// Phobos `JumpjetTilt=` shadow: render the rotated stencil for this frame
    /// and optionally mask it with the current body parts.
    pub fn render_tilted_unit_shadow(
        &mut self,
        source: UnitImages<'_>,
        atlas: &crate::render::unit_atlas::UnitAtlas,
        key: &UnitSpriteKey,
        tilt: [f32; 2],
        body_offset: [i32; 2],
        parts: Option<Vec<UnitShadowPart>>,
    ) -> Option<UnitSpriteEntry> {
        let masked = parts.is_some();
        let parts = parts.unwrap_or_default();
        let (parts_key, _) = ShadowPartsKey::from_parts(parts.iter().copied());
        let pose_key = (
            PoseTiltKey::ShadowTilt {
                tilt: tilt.map(f32::to_bits),
                body_offset,
                masked,
                parts: parts_key,
            },
            false,
        );
        if let Some(entry) = self
            .unit_poses
            .get(key)
            .and_then(|poses| poses.get(&pose_key))
        {
            return Some(*entry);
        }
        let model = source.model(key)?;
        let (template, bounds, center) = model.render_shadow_pose(key, tilt, self.hd)?;
        let sprite = if masked {
            crate::render::unit_atlas::masked_shadow_sprite(
                template,
                center,
                body_offset,
                self.hd,
                |body| self.stamp_shadow_parts(atlas, parts.iter().copied(), body),
            )?
        } else {
            template
        };
        let entry = place_sprite(&mut self.pages, sprite, bounds, PageKind::Frame)?;
        self.unit_poses
            .entry(key.clone())
            .or_default()
            .insert(pose_key, entry);
        Some(entry)
    }

    /// Transient poses need their CPU raster only above native zoom.
    /// Retained pictures keep their HD data from first use, including ones
    /// cached before this view got close enough to sample them.
    pub fn set_hd_voxels(&mut self, hd: bool) {
        self.hd = hd;
    }

    /// Before a frame's draws: once the voxel image cache dropped records
    /// (its `generation` moved on: a pool flush, a new scenario, a loaded
    /// game), the retained pages none of its remaining records' images is
    /// on (`kept`) are emptied for new images, and the raster-style variants
    /// are rendered again when next drawn. Native frees the images with the
    /// records (`0x005F99E0`); without this the retained pages held every
    /// image a match ever stored, on the GPU and in their CPU copies.
    /// No draw of this frame has named a page yet, so none reads one emptied.
    pub fn release_dropped(
        &mut self,
        generation: u64,
        kept: impl FnOnce() -> std::collections::HashSet<usize>,
    ) {
        if self.records_generation.replace(generation) == Some(generation) {
            return;
        }
        self.stable_styles.clear();
        let kept = kept();
        for (index, page) in self.pages.iter_mut().enumerate() {
            if page.kind == PageKind::Retained
                && !kept.contains(&index)
                && !kept.contains(&(index | HD_BINDING))
            {
                page.images.clear();
                page.hd_rows = 0;
                page.shelf = ShelfCursor::new(PAGE_SIZE, PAGE_SIZE);
                page.dirty = false;
            }
        }
    }

    /// Invalidate all frame-local entries while retaining parsed models,
    /// raster-style variants, bounded stable shadows and page allocations.
    /// No live instance survives this presentation boundary.
    pub fn begin_frame(&mut self) {
        self.buffered_draws = BufferedDraws::default();
        self.unit_poses.clear();
        for image in self.image_models.values_mut() {
            image.poses.clear();
        }
        let atlas_dropped = self
            .stable_shadow_atlas
            .as_ref()
            .is_some_and(|epoch| epoch.strong_count() == 0);
        let reset_shadows = self.stable_shadows_overflowed || atlas_dropped;
        if reset_shadows {
            self.stable_shadows.clear();
            self.stable_shadow_atlas = None;
            self.stable_shadows_overflowed = false;
        }
        for page in self.pages.iter_mut() {
            if page.kind == PageKind::Frame
                || (reset_shadows && page.kind == PageKind::StableShadow)
            {
                page.images.clear();
                page.hd_rows = 0;
                page.shelf = ShelfCursor::new(PAGE_SIZE, PAGE_SIZE);
                page.dirty = false;
            }
        }
    }

    /// Rasterize a retained unit pose once per frame, depth-tested when
    /// `depth_tested` (0xB43180 at the draw). Missing models and oversized
    /// sprites are not drawable; page capacity never drops a part.
    pub fn render(
        &mut self,
        source: UnitImages<'_>,
        key: &UnitSpriteKey,
        tilt: PoseTilt,
        depth_tested: bool,
    ) -> Option<UnitSpriteEntry> {
        let pose_key = (PoseTiltKey::from(tilt), depth_tested);
        if let Some(entry) = self
            .unit_poses
            .get(key)
            .and_then(|poses| poses.get(&pose_key))
        {
            return Some(*entry);
        }
        let vpl = self.vpl.get_or_insert_with(|| source.palette()).as_deref();
        let model = source.model(key)?;
        let (image, bounds) = model.pose_image(key, vpl, tilt, depth_tested, self.hd)?;
        let pose = Some((key, tilt, &model));
        let entry = place_image(
            &mut self.pages,
            &mut self.gpu,
            vpl,
            image,
            bounds,
            pose,
            self.hd,
        )?;
        self.unit_poses
            .entry(key.clone())
            .or_default()
            .insert(pose_key, entry);
        Some(entry)
    }

    /// A stable key in the style706F02/706640 selected for its actual
    /// drawer or cached image. The model's own flag can differ after73B4D8.
    /// Keep the image and its pool bytes on a retained page.
    pub fn render_styled(
        &mut self,
        source: UnitImages<'_>,
        key: &UnitSpriteKey,
        depth_tested: bool,
    ) -> Option<(UnitSpriteEntry, u32)> {
        let style_key = (key.clone(), depth_tested);
        if let Some(image) = self.stable_styles.get(&style_key) {
            return *image;
        }
        let vpl = self.vpl.get_or_insert_with(|| source.palette()).as_deref();
        let image = source
            .model(key)
            .and_then(|model| {
                model.render_styled(key, vpl, None, &mut None, depth_tested, None, true)
            })
            .and_then(|(sprite, bounds)| {
                let bytes = crate::render::voxel_image_cache::sprite_pool_bytes(
                    &sprite.palette_indices,
                    [sprite.width, sprite.height],
                    [sprite.offset_x, sprite.offset_y],
                    bounds,
                );
                Some((
                    place_sprite(&mut self.pages, sprite, bounds, PageKind::Retained)?,
                    bytes,
                ))
            });
        self.stable_styles.insert(style_key, image);
        image
    }

    /// An unkeyed UseBuffer draw has no native image-pool byte count. Keep
    /// the serial depth update (0x00757980 / 0x00757BF0) and let the GPU
    /// supply the colour for stable single-part bodies. Other model layouts
    /// and the separate HD picture keep the existing live raster.
    pub fn uncached_body(
        &mut self,
        source: UnitImages<'_>,
        key: &UnitSpriteKey,
        depth: &mut crate::render::vxl_raster::DepthMap,
        stale: bool,
    ) -> Option<UnitSpriteEntry> {
        if !self.hd {
            let prepared = self.buffered_bodies.get(key, || {
                let vpl = self.vpl.get_or_insert_with(|| source.palette()).as_deref();
                let model = source.model(key)?;
                model.buffered_body(key, vpl)
            });
            if let Some((raster, bounds)) = prepared {
                if !stale {
                    raster.apply(depth, None);
                    self.buffered_draws.atlas += 1;
                    return None;
                }
                let [ox, oy, x, y, w, h] = raster.rect();
                let mut stores = Vec::new();
                raster.apply(depth, Some(&mut stores));
                let image = GpuImage::buffered([x, y, w, h], stores);
                let entry = place_on(
                    &mut self.pages,
                    PagePixels::Gpu { image, pose: None },
                    [w as u32, h as u32],
                    [ox as f32, oy as f32],
                    *bounds,
                    PageKind::Frame,
                    None,
                )?;
                self.buffered_draws.gpu += 1;
                return Some(entry);
            }
        }
        self.buffered_draws.cpu += 1;
        let page = if stale {
            LivePage::Frame
        } else {
            LivePage::None
        };
        self.render_live(source, key, None, depth, page)
            .map(|(entry, _)| entry)
    }

    /// A depth-tested render of a stable key (`tilt` None) or a posed body
    /// on the shared `depth` map ([`crate::render::voxel_image_cache`]): its
    /// image on `page`, with its pool bytes. None when `page` keeps none, or
    /// the model or key does not draw. The image cache counts its pixels, so
    /// it stays on the CPU.
    pub fn render_part(
        &mut self,
        source: UnitImages<'_>,
        part: crate::render::voxel_image_cache::PartRender,
        depth: &mut crate::render::vxl_raster::DepthMap,
        key: &UnitSpriteKey,
        tilt: Option<PoseTilt>,
        page: LivePage,
    ) -> Option<(UnitSpriteEntry, u32)> {
        if !part.live {
            return None;
        }
        self.render_live(
            source,
            key,
            tilt,
            depth,
            if part.stale { page } else { LivePage::None },
        )
    }

    fn render_live(
        &mut self,
        source: UnitImages<'_>,
        key: &UnitSpriteKey,
        tilt: Option<PoseTilt>,
        depth: &mut crate::render::vxl_raster::DepthMap,
        page: LivePage,
    ) -> Option<(UnitSpriteEntry, u32)> {
        let vpl = self.vpl.get_or_insert_with(|| source.palette()).as_deref();
        let model = source.model(key)?;
        let hd = page == LivePage::Retained || (page == LivePage::Frame && self.hd);
        let (sprite, bounds) = match tilt {
            Some(tilt) => model.render_pose(key, vpl, tilt, true, Some(depth), hd)?,
            None => model.render_depth_tested(key, vpl, Some(depth), hd)?,
        };
        let kind = match page {
            LivePage::None => return None,
            LivePage::Retained => PageKind::Retained,
            LivePage::Frame => PageKind::Frame,
        };
        let bytes = crate::render::voxel_image_cache::sprite_pool_bytes(
            &sprite.palette_indices,
            [sprite.width, sprite.height],
            [sprite.offset_x, sprite.offset_y],
            bounds,
        );
        Some((place_sprite(&mut self.pages, sprite, bounds, kind)?, bytes))
    }

    /// Rasterize one `VoxelAnimClass` piece's body and ground shadow at its
    /// bounce matrix and place both on this frame's page. The rules asset
    /// owner supplies the retained physical part (VoxelAnim74B4D0..74B5DB),
    /// including a copied source model; this draw never reloads it by name.
    /// None when the model does not resolve, the piece is not drawable or the
    /// sprite exceeds the page size. `depth` is the shared depth map the body
    /// reads and writes; None draws it on a clear one.
    pub fn render_tumble(
        &mut self,
        asset_manager: &AssetManager,
        model: &crate::rules::voxel_asset_catalog::VoxelPart,
        section: i32,
        matrix: glam::Mat4,
        use_buffer: bool,
        depth: Option<&mut crate::render::vxl_raster::DepthMap>,
    ) -> Option<(UnitSpriteEntry, Option<UnitSpriteEntry>)> {
        let vpl = self
            .vpl
            .get_or_insert_with(|| load_vpl(asset_manager))
            .as_deref();
        let hd = self.hd;
        if let Some(depth) = depth {
            let (body, shadow) =
                UnitModel::render_tumble(model, section, matrix, vpl, use_buffer, Some(depth), hd)?;
            let shadow = shadow
                .and_then(|sprite| place_sprite(&mut self.pages, sprite, None, PageKind::Frame));
            return Some((
                place_sprite(&mut self.pages, body, None, PageKind::Frame)?,
                shadow,
            ));
        }
        let (body, shadow) = UnitModel::tumble_images(model, section, matrix, vpl, use_buffer, hd)?;
        let shadow = shadow.and_then(|shadow| {
            place_image(&mut self.pages, &mut self.gpu, vpl, shadow, None, None, hd)
        });
        let body = place_image(&mut self.pages, &mut self.gpu, vpl, body, None, None, hd)?;
        Some((body, shadow))
    }

    /// Rasterize an image-file body at the supplied native matrix. Bullet
    /// Draw46B0C0 requires the retained VXL/HVA pair and frame0; debris's
    /// no-HVA/shadow policy stays with `render_tumble`. Failed image attempts
    /// are cached too, and the match/asset owner replaces this entire cache.
    /// `depth` is the shared depth map the draw reads and writes, whose image
    /// no other draw shares; None draws on a clear one.
    pub fn render_matrix(
        &mut self,
        asset_manager: &AssetManager,
        image: &str,
        matrix: glam::Mat4,
        frame: u32,
        use_hva: bool,
        lighting: VxlLighting,
        use_buffer: bool,
        depth: Option<&mut crate::render::vxl_raster::DepthMap>,
    ) -> Option<UnitSpriteEntry> {
        let live = depth.is_some();
        let key = MatrixPoseKey {
            matrix: matrix.to_cols_array().map(f32::to_bits),
            frame,
            use_hva,
            lighting,
            use_buffer,
        };
        if let Some(entry) = self
            .image_models
            .get(image)
            .and_then(|model| model.poses.get(&key))
            .filter(|_| !live)
        {
            return Some(*entry);
        }
        let vpl = self
            .vpl
            .get_or_insert_with(|| load_vpl(asset_manager))
            .as_deref();
        let hd = self.hd;
        let model = image_model(&mut self.image_models, asset_manager, image)
            .model
            .as_ref()?;
        let entry = match depth {
            Some(depth) => {
                let (sprite, bounds) = model.render_matrix(
                    matrix,
                    frame,
                    use_hva,
                    lighting,
                    vpl,
                    use_buffer,
                    Some(depth),
                    hd,
                )?;
                place_sprite(&mut self.pages, sprite, bounds, PageKind::Frame)?
            }
            None => {
                let (picture, bounds) =
                    model.matrix_image(matrix, frame, use_hva, lighting, vpl, use_buffer, hd)?;
                place_image(
                    &mut self.pages,
                    &mut self.gpu,
                    vpl,
                    picture,
                    bounds,
                    None,
                    hd,
                )?
            }
        };
        if !live {
            self.image_models.get_mut(image)?.poses.insert(key, entry);
        }
        Some(entry)
    }

    /// Draw this frame's pages, once per submission: write each CPU image
    /// not yet on its texture, then draw the GPU images of the pages used
    /// this frame. Bindings select the page carried by each entry; page
    /// changes never reorder the retained native Display sequence.
    pub fn encode(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        encoder: &mut wgpu::CommandEncoder,
    ) {
        let scratch = &mut self.cpu_upload_scratch;
        for page in &mut self.pages {
            let has_hd = page.hd_rows > 0;
            let first_hd = self.hd && has_hd && page.hd_texture.is_none();
            if !page.dirty && !first_hd {
                continue;
            }

            let texture = page.texture.get_or_insert_with(|| {
                batch.create_unit_page_texture(device, PAGE_SIZE, PAGE_SIZE)
            });
            if has_hd && (self.hd || page.hd_texture.is_some()) {
                let binding = page.hd_binding.get_or_insert_with(|| texture.clone());
                crate::render::unit_atlas::grow_hd_page(
                    device,
                    queue,
                    batch,
                    binding,
                    &mut page.hd_texture,
                    page.hd_rows,
                    page.kind != PageKind::Frame,
                );
            }
            if page.kind == PageKind::Frame {
                // Frame-local pages are cleared every frame, so coalesce all
                // unwritten CPU sprites on the page into one texture write
                // covering their padded bounding box before GPU poses run.
                let mut has_unwritten = false;
                let mut bounds: Option<[u32; 4]> = None;
                for image in &page.images {
                    if let PagePixels::Cpu { written, .. } = &image.pixels {
                        has_unwritten |= !*written;
                        let [x, y] = image.corner;
                        let right = (x + image.size[0] + SPRITE_PADDING).min(PAGE_SIZE);
                        let bottom = (y + image.size[1] + SPRITE_PADDING).min(PAGE_SIZE);
                        bounds = Some(match bounds {
                            Some([x0, y0, x1, y1]) => {
                                [x0.min(x), y0.min(y), x1.max(right), y1.max(bottom)]
                            }
                            None => [x, y, right, bottom],
                        });
                    }
                }
                if has_unwritten && let Some([x0, y0, x1, y1]) = bounds {
                    let bw = (x1 - x0) as usize;
                    let bh = (y1 - y0) as usize;
                    let len = bw * bh;
                    scratch.clear();
                    scratch.resize(len, 0);
                    for image in &mut page.images {
                        if let PagePixels::Cpu { indices, written } = &mut image.pixels {
                            *written = true;
                            let dx = (image.corner[0] - x0) as usize;
                            let dy = (image.corner[1] - y0) as usize;
                            let w = image.size[0] as usize;
                            for (row, pixels) in indices.chunks_exact(w.max(1)).enumerate() {
                                let at = (dy + row) * bw + dx;
                                scratch[at..at + w].copy_from_slice(pixels);
                            }
                        }
                    }
                    crate::render::atlas_growth::write_texels(
                        queue,
                        texture.view.texture(),
                        [x0, y0],
                        [bw as u32, bh as u32],
                        1,
                        &scratch[..len],
                    );
                }
                if self.hd
                    && let Some(hd) = &page.hd_texture
                {
                    for image in &page.images {
                        write_hd(queue, hd, image, scratch);
                    }
                }
            } else {
                for image in &mut page.images {
                    let fresh = match &mut image.pixels {
                        PagePixels::Cpu { indices, written } if !*written => {
                            *written = true;
                            write_padded(
                                queue,
                                texture.view.texture(),
                                image.corner,
                                image.size,
                                indices,
                                scratch,
                            );
                            true
                        }
                        PagePixels::Cpu { .. } => false,
                        PagePixels::Gpu { .. } => true,
                    };
                    if (first_hd || fresh)
                        && let Some(hd) = &page.hd_texture
                    {
                        write_hd(queue, hd, image, scratch);
                    }
                }
            }
        }
        let passes: Vec<_> = self
            .pages
            .iter()
            .filter(|page| page.dirty && page.kind == PageKind::Frame)
            .filter_map(|page| {
                Some(PagePass {
                    target: &page.texture.as_ref()?.view,
                    images: page
                        .images
                        .iter()
                        .filter_map(|image| match &image.pixels {
                            PagePixels::Gpu { image: gpu, .. } => Some((image.corner, gpu)),
                            PagePixels::Cpu { .. } => None,
                        })
                        .collect(),
                })
            })
            .collect();
        let vpl = self.vpl.as_ref().and_then(Option::as_deref);
        self.gpu
            .encode(device, queue, encoder, [PAGE_SIZE; 2], &passes, vpl);
        for page in self
            .pages
            .iter_mut()
            .filter(|page| page.kind != PageKind::Frame)
        {
            page.dirty = false;
        }
    }

    pub fn page_texture(&self, page: usize) -> Option<&BatchTexture> {
        let physical = self.pages.get(physical_page(page))?;
        if page & HD_BINDING != 0 && self.hd {
            physical.hd_binding.as_ref().or(physical.texture.as_ref())
        } else {
            physical.texture.as_ref()
        }
    }

    /// [`Self::encode`] alone in a submission, for a test that reads the
    /// pages.
    #[cfg(any(test, feature = "test-support"))]
    pub fn submit(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, batch: &BatchRenderer) {
        let mut encoder = device.create_command_encoder(&Default::default());
        self.encode(device, queue, batch, &mut encoder);
        let _ = queue.submit([encoder.finish()]);
    }

    /// The pixels `entry` names on its page.
    #[cfg(any(test, feature = "test-support"))]
    pub fn texels(&self, entry: UnitSpriteEntry) -> Vec<u8> {
        self.entry_pixels(&entry).expect("an entry on a page")
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn from_test_textures(textures: Vec<BatchTexture>) -> Self {
        Self {
            pages: textures
                .into_iter()
                .map(|texture| PosePage {
                    texture: Some(texture),
                    ..PosePage::new(PageKind::Frame)
                })
                .collect(),
            ..Self::default()
        }
    }

    /// Exercise production overflow allocation in GPU replay fixtures.
    #[cfg(any(test, feature = "test-support"))]
    pub fn fill_test_page(&mut self) -> UnitSpriteEntry {
        place_sprite(
            &mut self.pages,
            VxlSprite {
                palette_indices: vec![7; (PAGE_SIZE * PAGE_SIZE) as usize],
                depth: vec![0.; (PAGE_SIZE * PAGE_SIZE) as usize],
                width: PAGE_SIZE,
                height: PAGE_SIZE,
                offset_x: 0.,
                offset_y: 0.,
                hd: None,
            },
            None,
            PageKind::Frame,
        )
        .unwrap()
    }
}

/// Write a CPU image and the padding after it, zeroed, so no earlier image
/// shows through either.
fn write_padded(
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    [x, y]: [u32; 2],
    [width, height]: [u32; 2],
    indices: &[u8],
    scratch: &mut Vec<u8>,
) {
    let padding = SPRITE_PADDING * (texture.width() / PAGE_SIZE);
    let padded = [
        (width + padding).min(texture.width() - x),
        (height + padding).min(texture.height() - y),
    ];
    let len = (padded[0] * padded[1]) as usize;
    scratch.clear();
    scratch.resize(len, 0);
    for (row, pixels) in indices.chunks_exact(width.max(1) as usize).enumerate() {
        let at = row * padded[0] as usize;
        scratch[at..at + width as usize].copy_from_slice(pixels);
    }
    crate::render::atlas_growth::write_texels(queue, texture, [x, y], padded, 1, &scratch[..len]);
}

fn write_hd(
    queue: &wgpu::Queue,
    view: &wgpu::TextureView,
    image: &PageImage,
    scratch: &mut Vec<u8>,
) {
    if let Some(pixels) = &image.hd {
        write_padded(
            queue,
            view.texture(),
            image.corner.map(|v| v * 2),
            image.size.map(|v| v * 2),
            pixels,
            scratch,
        );
    }
}

/// Put one voxel image on this frame's pages: for the GPU raster where it
/// admits the image, else rasterized here. `pose` is a unit pose's key and
/// tilt. While zoomed in, every image is
/// rasterized here, which also makes its HD picture.
fn place_image(
    pages: &mut Vec<PosePage>,
    gpu: &mut VoxelGpu,
    vpl: Option<&VplFile>,
    image: VoxelImage<'_>,
    bounds: Option<[i32; 4]>,
    pose: Option<(&UnitSpriteKey, PoseTilt, &Arc<UnitModel>)>,
    hd: bool,
) -> Option<UnitSpriteEntry> {
    if !hd && let Some(admitted) = gpu.admit(&image, vpl) {
        let (size, offset) = image.frame();
        let pixels = PagePixels::Gpu {
            image: admitted,
            pose: pose.map(|(key, tilt, model)| (key.clone(), tilt, Arc::clone(model))),
        };
        return place_on(pages, pixels, size, offset, bounds, PageKind::Frame, None);
    }
    place_sprite(pages, image.render_cpu(vpl, hd)?, bounds, PageKind::Frame)
}

/// Put one rasterized sprite on a page of `kind` up to `max_pages` pages; returns
/// `None` if all pages of `kind` are full without consuming `sprite`.
fn place_sprite_bounded(
    pages: &mut Vec<PosePage>,
    sprite: &VxlSprite,
    native_draw_bounds: Option<[i32; 4]>,
    kind: PageKind,
    max_pages: usize,
) -> Option<UnitSpriteEntry> {
    let [width, height] = [sprite.width, sprite.height];
    if width > PAGE_SIZE || height > PAGE_SIZE {
        return None;
    }
    let hd = sprite
        .hd
        .as_ref()
        .filter(|v| v.palette_indices.len() == (4 * width * height) as usize);
    let mut existing = 0usize;
    let mut placed = None;
    for (index, page) in pages.iter_mut().enumerate() {
        if page.kind != kind {
            continue;
        }
        existing += 1;
        if let Some(position) = page.shelf.place(width, height) {
            placed = Some((index, position));
            break;
        }
    }
    let (page_index, [px, py]) = match placed {
        Some(found) => found,
        None if existing < max_pages => {
            pages.push(PosePage::new(kind));
            let index = pages.len() - 1;
            let position = pages[index].shelf.place(width, height)?;
            (index, position)
        }
        None => return None,
    };
    let page = &mut pages[page_index];
    let binding = page.binding(page_index, hd.is_some(), py + height);
    page.images.push(PageImage {
        corner: [px, py],
        size: [width, height],
        pixels: PagePixels::Cpu {
            indices: sprite.palette_indices.clone(),
            written: false,
        },
        hd: hd.map(|hd| hd.palette_indices.clone()),
    });
    page.dirty = true;
    Some(UnitSpriteEntry {
        uv_origin: [px as f32 / PAGE_SIZE as f32, py as f32 / PAGE_SIZE as f32],
        uv_size: [
            width as f32 / PAGE_SIZE as f32,
            height as f32 / PAGE_SIZE as f32,
        ],
        pixel_size: [width as f32, height as f32],
        offset_x: sprite.offset_x,
        offset_y: sprite.offset_y,
        native_draw_bounds,
        page: binding,
    })
}

/// Put one rasterized sprite on a page of `kind`.
fn place_sprite(
    pages: &mut Vec<PosePage>,
    sprite: VxlSprite,
    native_draw_bounds: Option<[i32; 4]>,
    kind: PageKind,
) -> Option<UnitSpriteEntry> {
    let size = [sprite.width, sprite.height];
    let offset = [sprite.offset_x, sprite.offset_y];
    let pixels = PagePixels::Cpu {
        indices: sprite.palette_indices,
        written: false,
    };
    place_on(
        pages,
        pixels,
        size,
        offset,
        native_draw_bounds,
        kind,
        sprite.hd,
    )
}

/// Put one image on a page of `kind`.
fn place_on(
    pages: &mut Vec<PosePage>,
    pixels: PagePixels,
    [width, height]: [u32; 2],
    [offset_x, offset_y]: [f32; 2],
    native_draw_bounds: Option<[i32; 4]>,
    page_kind: PageKind,
    hd: Option<std::sync::Arc<crate::render::vxl_raster::VxlHd>>,
) -> Option<UnitSpriteEntry> {
    if width > PAGE_SIZE || height > PAGE_SIZE {
        return None;
    }
    // Retain existing page identity: only the last used page of its kind
    // can grow. Earlier entries keep their UVs and page through all later
    // requests. A retained image goes on the first retained page with room,
    // so pages emptied by [`VxlPoseFrameCache::release_dropped`] fill again
    // before a new one is made; a shelf only adds, so no image moves.
    let hd = hd.filter(|v| v.palette_indices.len() == (4 * width * height) as usize);
    let kind: Vec<usize> = (0..pages.len())
        .filter(|&index| pages[index].kind == page_kind)
        .collect();
    let mut slot = if page_kind != PageKind::Frame {
        0
    } else {
        kind.iter()
            .rposition(|&index| pages[index].dirty)
            .unwrap_or(0)
    };
    let (page_index, [px, py]) = loop {
        let index = match kind.get(slot) {
            Some(&index) => index,
            None => {
                pages.push(PosePage::new(page_kind));
                pages.len() - 1
            }
        };
        if let Some(position) = pages[index].shelf.place(width, height) {
            break (index, position);
        }
        slot += 1;
    };
    let page = &mut pages[page_index];
    let binding = page.binding(page_index, hd.is_some(), py + height);
    page.images.push(PageImage {
        corner: [px, py],
        size: [width, height],
        pixels,
        hd: hd.map(|data| match Arc::try_unwrap(data) {
            Ok(image) => image.palette_indices,
            Err(image) => image.palette_indices.clone(),
        }),
    });
    page.dirty = true;
    Some(UnitSpriteEntry {
        uv_origin: [px as f32 / PAGE_SIZE as f32, py as f32 / PAGE_SIZE as f32],
        uv_size: [
            width as f32 / PAGE_SIZE as f32,
            height as f32 / PAGE_SIZE as f32,
        ],
        pixel_size: [width as f32, height as f32],
        offset_x,
        offset_y,
        native_draw_bounds,
        page: binding,
    })
}

impl PosePage {
    fn new(kind: PageKind) -> Self {
        Self {
            shelf: ShelfCursor::new(PAGE_SIZE, PAGE_SIZE),
            dirty: false,
            kind,
            texture: None,
            hd_binding: None,
            hd_rows: 0,
            hd_texture: None,
            images: Vec::new(),
        }
    }

    fn binding(&mut self, index: usize, hd: bool, bottom: u32) -> usize {
        if hd {
            self.hd_rows = self.hd_rows.max(2 * bottom);
            index | HD_BINDING
        } else {
            index
        }
    }

    /// Rows holding this frame's images: every closed shelf and the open one.
    #[cfg(test)]
    fn used_rows(&self) -> u32 {
        self.shelf.used_height().min(PAGE_SIZE)
    }
}

#[cfg(all(test, tests_render_s_z))]
mod tests {
    use super::*;
    use crate::render::atlas_growth::SPRITE_PADDING;

    fn ground_key(layer: crate::rules::voxel_frame_catalog::VxlLayer) -> UnitSpriteKey {
        UnitSpriteKey {
            type_id: "MTNK".into(),
            turret_index: 0,
            facing: 64,
            layer,
            frame: 0,
            slope_type: 0,
            barrel_pitch: 0,
        }
    }

    #[test]
    fn black_hawk_uses_atlas_colour_then_paints_a_turn_against_the_live_depth() {
        let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        let mut key = ground_key(crate::rules::voxel_frame_catalog::VxlLayer::Composite);
        key.type_id = "SHAD".into();
        let rules = Some(&battle.rules);
        let poses_atlas =
            crate::render::unit_atlas::UnitAtlas::from_test_entries(Default::default());
        let source = poses_atlas.images(&assets, rules);
        let mut cached = VxlPoseFrameCache::default();
        let mut original = VxlPoseFrameCache::default();
        let mut depth = Box::new([0; 65536]);
        let mut expected_depth = depth.clone();

        assert!(
            cached
                .uncached_body(source, &key, &mut depth, false)
                .is_none()
        );
        original.render_live(source, &key, None, &mut expected_depth, LivePage::None);
        assert!(depth.iter().any(|&z| z != 0));
        assert!(depth == expected_depth);
        assert_eq!(cached.buffered_draws.atlas, 1);

        key.facing = key.facing.wrapping_add(8);
        let clipped = cached
            .uncached_body(source, &key, &mut depth, true)
            .unwrap();
        let (reference, _) = original
            .render_live(source, &key, None, &mut expected_depth, LivePage::Frame)
            .unwrap();
        assert!(depth == expected_depth);
        assert_eq!(clipped.pixel_size, reference.pixel_size);
        assert_eq!(
            (clipped.offset_x, clipped.offset_y),
            (reference.offset_x, reference.offset_y)
        );
        let pixels = cached.texels(clipped);
        assert!(pixels.iter().any(|&c| c != 0));
        assert_eq!(pixels, original.texels(reference));
        assert_eq!(cached.buffered_draws.gpu, 1);
    }

    fn ground_pose(roll: f32) -> PoseTilt {
        PoseTilt::Ground(crate::render::vxl_raster::GroundPose {
            angles: [roll, 0.],
            tunnel_tilt: None,
            body_facing: 64,
            slope_blend: None,
            turret_offset: [0; 3],
        })
    }

    fn assert_same_entry(actual: UnitSpriteEntry, expected: UnitSpriteEntry) {
        assert_eq!(actual.page, expected.page);
        assert_eq!(actual.uv_origin, expected.uv_origin);
        assert_eq!(actual.uv_size, expected.uv_size);
        assert_eq!(actual.pixel_size, expected.pixel_size);
        assert_eq!(
            [actual.offset_x, actual.offset_y],
            [expected.offset_x, expected.offset_y]
        );
        assert_eq!(actual.native_draw_bounds, expected.native_draw_bounds);
    }

    #[test]
    fn repeated_real_ground_parts_reuse_one_frame_allocation() {
        let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        let poses_atlas =
            crate::render::unit_atlas::UnitAtlas::from_test_entries(Default::default());
        let source = poses_atlas.images(&assets, Some(&battle.rules));
        let mut cache = VxlPoseFrameCache::default();
        cache.begin_frame();
        for layer in [
            crate::rules::voxel_frame_catalog::VxlLayer::Body,
            crate::rules::voxel_frame_catalog::VxlLayer::Turret,
            crate::rules::voxel_frame_catalog::VxlLayer::Barrel,
        ] {
            let key = ground_key(layer);
            let first = cache
                .render(source, &key, ground_pose(0.25), false)
                .unwrap();
            let page = &cache.pages[first.page];
            let allocation = page.shelf;
            let images = page.images.len();
            let repeated = cache
                .render(source, &key, ground_pose(0.25), false)
                .unwrap();
            assert_same_entry(repeated, first);
            assert_eq!(
                cache.pages[first.page].shelf, allocation,
                "equal visible MTNK parts must not allocate a second rectangle"
            );
            assert_eq!(
                cache.pages[first.page].images.len(),
                images,
                "a repeated request draws no second image"
            );
        }
    }

    #[test]
    fn real_ground_parts_keep_page_identity_through_overflow() {
        let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        use crate::rules::voxel_frame_catalog::VxlLayer;
        let poses_atlas =
            crate::render::unit_atlas::UnitAtlas::from_test_entries(Default::default());
        let source = poses_atlas.images(&assets, Some(&battle.rules));
        let mut cache = VxlPoseFrameCache::default();
        cache.begin_frame();
        let first = cache
            .render(
                source,
                &ground_key(VxlLayer::Body),
                ground_pose(0.25),
                false,
            )
            .unwrap();
        let filled = cache.fill_test_page();
        assert_ne!(
            filled.page, first.page,
            "earlier body retains its original page"
        );
        let turret = cache
            .render(
                source,
                &ground_key(VxlLayer::Turret),
                ground_pose(0.25),
                false,
            )
            .expect("GTNK turret must remain drawable after a full overflow page");
        let barrel = cache
            .render(
                source,
                &ground_key(VxlLayer::Barrel),
                ground_pose(0.25),
                false,
            )
            .expect("GTNK barrel must remain drawable after a full overflow page");
        assert_ne!(turret.page, filled.page);
        assert_ne!(barrel.page, filled.page);
        let different = cache
            .render(
                source,
                &ground_key(VxlLayer::Body),
                ground_pose(-0.25),
                false,
            )
            .expect("a distinct ground pose remains drawable after earlier requests");
        assert_ne!(
            (different.page, different.uv_origin),
            (first.page, first.uv_origin)
        );
        let repeated = cache
            .render(
                source,
                &ground_key(VxlLayer::Body),
                ground_pose(0.25),
                false,
            )
            .unwrap();
        assert_same_entry(repeated, first);
        let page_count = cache.pages.len();
        let model = Arc::as_ptr(&source.model(&ground_key(VxlLayer::Body)).unwrap());
        cache.begin_frame();
        assert!(cache.unit_poses.is_empty());
        assert_eq!(
            cache.pages.len(),
            page_count,
            "reuse high-water page allocations"
        );
        assert!(
            cache
                .pages
                .iter()
                .all(|page| page.used_rows() == 0 && page.images.is_empty())
        );
        assert_eq!(
            Arc::as_ptr(&source.model(&ground_key(VxlLayer::Body)).unwrap()),
            model
        );
        let next = cache
            .render(
                source,
                &ground_key(VxlLayer::Body),
                ground_pose(-0.25),
                false,
            )
            .unwrap();
        assert_eq!(next.page, 0);
        assert_eq!(next.uv_origin, [0.; 2]);
        let after = cache
            .render(
                source,
                &ground_key(VxlLayer::Body),
                ground_pose(0.25),
                false,
            )
            .unwrap();
        assert_ne!(
            after.uv_origin, first.uv_origin,
            "a prior frame's positive pose cannot return stale UVs over the new negative pose"
        );
    }

    #[test]
    fn kirov_image_cache_reuses_poses_resets_frames_and_keeps_failed_attempts() {
        let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        let down = crate::render::vxl_raster::projectile_voxel_matrix(
            crate::sim::projectile::ProjectileVelocity::new(0, 0, -1).native(),
        )
        .unwrap();
        let east = crate::render::vxl_raster::projectile_voxel_matrix(
            crate::sim::projectile::ProjectileVelocity::new(1, 0, 0).native(),
        )
        .unwrap();
        let mut cache = VxlPoseFrameCache::default();
        cache.begin_frame();
        assert_eq!(cache.fill_test_page().page, 0);
        let first = cache
            .render_matrix(
                &assets,
                "ZBOMB",
                down,
                0,
                true,
                VxlLighting::Diffuse,
                false,
                None,
            )
            .unwrap();
        assert!(
            first.page > 0,
            "direct image poses share the overflow owner"
        );
        let cursor = cache.pages[first.page].shelf;
        let repeated = cache
            .render_matrix(
                &assets,
                "ZBOMB",
                down,
                0,
                true,
                VxlLighting::Diffuse,
                false,
                None,
            )
            .unwrap();
        assert_same_entry(repeated, first);
        assert_eq!(
            cache.pages[first.page].shelf, cursor,
            "equal simultaneous bombs must not consume extra page space"
        );
        let changed = cache
            .render_matrix(
                &assets,
                "ZBOMB",
                east,
                0,
                true,
                VxlLighting::Diffuse,
                false,
                None,
            )
            .unwrap();
        assert_ne!(first.uv_origin, changed.uv_origin);
        assert_eq!(cache.image_models["ZBOMB"].poses.len(), 2);
        for missing in ["VERA_MISSING_BULLET_IMAGE", ""] {
            assert!(
                cache
                    .render_matrix(
                        &assets,
                        missing,
                        down,
                        0,
                        true,
                        VxlLighting::Diffuse,
                        false,
                        None
                    )
                    .is_none()
            );
            assert!(cache.image_models[missing].model.is_none());
        }
        let parsed_model = cache.image_models["ZBOMB"].model.as_ref().unwrap() as *const UnitModel;
        cache.begin_frame();
        assert!(
            cache
                .image_models
                .values()
                .all(|model| model.poses.is_empty())
        );
        assert_eq!(
            cache.image_models["ZBOMB"].model.as_ref().unwrap() as *const UnitModel,
            parsed_model,
            "a frame reset retains the parsed immutable asset"
        );
        assert!(cache.pages.iter().all(|page| page.images.is_empty()));
        assert_eq!(cache.pages.iter().map(PosePage::used_rows).sum::<u32>(), 0);
        let next = cache
            .render_matrix(
                &assets,
                "ZBOMB",
                east,
                0,
                true,
                VxlLighting::Diffuse,
                false,
                None,
            )
            .unwrap();
        assert_eq!(next.page, 0, "the next frame reuses the first page");
        assert_eq!(
            next.uv_origin, first.uv_origin,
            "new frame starts at the first page slot, not a prior pose's slot"
        );
        assert!(
            cache.image_models["VERA_MISSING_BULLET_IMAGE"]
                .model
                .is_none()
        );
        assert!(
            cache.image_models[""].model.is_none(),
            "an empty attempted Image differs from no attempt"
        );
        let replacement = VxlPoseFrameCache::default();
        assert!(
            replacement.image_models.is_empty(),
            "match/asset replacement drops model and failure caches"
        );
    }

    /// Sprites pack left to right on shelves, padded apart, and the next
    /// frame starts the page afresh.
    #[test]
    fn placed_sprites_pack_on_shelves_until_the_next_frame() {
        let sprite = |width: u32, height: u32| VxlSprite {
            palette_indices: vec![7; (width * height) as usize],
            depth: vec![0.0; (width * height) as usize],
            width,
            height,
            offset_x: 0.0,
            offset_y: 0.0,
            hd: None,
        };
        let mut cache = VxlPoseFrameCache::default();
        cache.begin_frame();
        let first = place_sprite(&mut cache.pages, sprite(600, 40), None, PageKind::Frame).unwrap();
        let second =
            place_sprite(&mut cache.pages, sprite(600, 30), None, PageKind::Frame).unwrap();
        let row = |entry: UnitSpriteEntry| (entry.uv_origin[1] * PAGE_SIZE as f32) as u32;
        assert_eq!((row(first), row(second)), (0, 40 + SPRITE_PADDING));
        assert_eq!(cache.pages[0].used_rows(), 40 + SPRITE_PADDING + 30);
        assert_eq!(cache.texels(second), vec![7; 600 * 30]);
        cache.begin_frame();
        assert!(cache.pages.iter().all(|page| page.images.is_empty()));
        assert_eq!(cache.pages.iter().map(PosePage::used_rows).sum::<u32>(), 0);
    }

    /// Retained images last until the voxel image cache drops the records
    /// that name them: a page no remaining record is on is emptied and
    /// filled again, so a long match's flushes do not add page after page.
    #[test]
    fn retained_pages_are_reused_once_their_records_are_dropped() {
        let full = || VxlSprite {
            palette_indices: vec![7; (PAGE_SIZE * PAGE_SIZE) as usize],
            depth: vec![0.0; (PAGE_SIZE * PAGE_SIZE) as usize],
            width: PAGE_SIZE,
            height: PAGE_SIZE,
            offset_x: 0.0,
            offset_y: 0.0,
            hd: None,
        };
        let mut cache = VxlPoseFrameCache::default();
        cache.release_dropped(0, Default::default);
        // Two whole-page records fill two retained pages.
        let first = place_sprite(&mut cache.pages, full(), None, PageKind::Retained).unwrap();
        let second = place_sprite(&mut cache.pages, full(), None, PageKind::Retained).unwrap();
        assert_eq!((first.page, second.page, cache.pages.len()), (0, 1, 2));
        // The same generation lets go of nothing: a third page is made.
        cache.release_dropped(0, || panic!("no drop to look at"));
        let third = place_sprite(&mut cache.pages, full(), None, PageKind::Retained).unwrap();
        assert_eq!((third.page, cache.pages.len()), (2, 3));
        // The cache dropped every record but the one on page 1: pages 0 and
        // 2 take the next images, and page 1 keeps its own.
        cache.release_dropped(1, || [1].into());
        let again: Vec<_> = (0..2)
            .map(|_| {
                place_sprite(&mut cache.pages, full(), None, PageKind::Retained)
                    .unwrap()
                    .page
            })
            .collect();
        assert_eq!((again, cache.pages.len()), (vec![0, 2], 3));
        assert_eq!(cache.pages[1].images.len(), 1);
    }

    #[test]
    fn retail_spy_plane_normal_bank_rasterizes_both_signs_and_keeps_crash_identity() {
        use crate::render::unit_atlas::VxlLayer;

        let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        let key = UnitSpriteKey {
            type_id: "SPYP".into(),
            turret_index: 0,
            facing: 64,
            layer: VxlLayer::Body,
            frame: 0,
            slope_type: 0,
            barrel_pitch: 0,
        };
        let roll = battle
            .rules
            .object("SPYP")
            .expect("stock Spy Plane type")
            .fly_roll_angle_radians() as f32;
        let poses_atlas =
            crate::render::unit_atlas::UnitAtlas::from_test_entries(Default::default());
        let source = poses_atlas.images(&assets, Some(&battle.rules));
        let mut cache = VxlPoseFrameCache::default();
        cache.begin_frame();
        let positive = cache
            .render(
                source,
                &key,
                PoseTilt::FlyNormal {
                    pitch: 0.0,
                    roll,
                    aircraft_pitch: 0.0,
                },
                false,
            )
            .expect("stock SPYP VXL accepts a normal positive bank");
        let positive_texels = pose_texels(&cache, positive);
        let negative = cache
            .render(
                source,
                &key,
                PoseTilt::FlyNormal {
                    pitch: 0.0,
                    roll: -roll,
                    aircraft_pitch: 0.0,
                },
                false,
            )
            .expect("stock SPYP VXL accepts a normal negative bank");
        let negative_texels = pose_texels(&cache, negative);
        assert_ne!(positive.uv_origin, negative.uv_origin);
        assert_ne!(
            positive_texels, negative_texels,
            "bank sign changes VXL pixels"
        );

        // With pitch zero, the crash arm's X(roll)-then-Y(0) matrix equals
        // normal Y(0)-then-X(roll), but they remain distinct pose identities.
        let crash = cache
            .render(
                source,
                &key,
                PoseTilt::Fly {
                    angles: [roll, 0.0],
                    aircraft_pitch: 0.0,
                },
                false,
            )
            .expect("stock SPYP VXL accepts the existing crash pose");
        assert_ne!(positive.uv_origin, crash.uv_origin);
        assert_eq!(positive_texels, pose_texels(&cache, crash));

        let pitch = 20.0_f32.to_radians();
        let pitched_normal = cache
            .render(
                source,
                &key,
                PoseTilt::FlyNormal {
                    pitch,
                    roll,
                    aircraft_pitch: 0.0,
                },
                false,
            )
            .expect("stock SPYP VXL accepts a pitched normal-flight matrix");
        let pitched_crash = cache
            .render(
                source,
                &key,
                PoseTilt::Fly {
                    angles: [roll, pitch],
                    aircraft_pitch: 0.0,
                },
                false,
            )
            .expect("stock SPYP VXL accepts the existing pitched crash matrix");
        assert_ne!(
            pose_texels(&cache, pitched_normal),
            pose_texels(&cache, pitched_crash),
            "normal yaw→pitch→roll and crash yaw→roll→pitch keep their native matrix order"
        );
    }

    #[test]
    fn pose_tilt_key_distinguishes_aircraft_pitch() {
        let level_fly = PoseTiltKey::from(PoseTilt::Fly {
            angles: [0.1, 0.2],
            aircraft_pitch: 0.0,
        });
        let pitched_fly = PoseTiltKey::from(PoseTilt::Fly {
            angles: [0.1, 0.2],
            aircraft_pitch: 0.3,
        });
        assert_ne!(level_fly, pitched_fly);

        let level_normal = PoseTiltKey::from(PoseTilt::FlyNormal {
            pitch: 0.1,
            roll: 0.2,
            aircraft_pitch: 0.0,
        });
        let pitched_normal = PoseTiltKey::from(PoseTilt::FlyNormal {
            pitch: 0.1,
            roll: 0.2,
            aircraft_pitch: 0.3,
        });
        assert_ne!(level_normal, pitched_normal);
        assert_eq!(
            pitched_fly,
            PoseTiltKey::from(PoseTilt::Fly {
                angles: [0.1, 0.2],
                aircraft_pitch: 0.3,
            })
        );
    }

    fn pose_texels(cache: &VxlPoseFrameCache, entry: UnitSpriteEntry) -> Vec<u8> {
        cache.texels(entry)
    }

    #[test]
    #[ignore = "requires GPU texture readback"]
    fn hd_shadow_retained_pose_survives_first_zoom() {
        let gpu = crate::render::terrain_draw_gpu_tests::Gpu::new();
        let batch = BatchRenderer::new_with_device(
            &gpu.device,
            &gpu.queue,
            wgpu::TextureFormat::Bgra8UnormSrgb,
        );
        let mut cache = VxlPoseFrameCache::default();
        let sprite = VxlSprite {
            palette_indices: vec![1],
            depth: Vec::new(),
            width: 1,
            height: 1,
            offset_x: 0.,
            offset_y: 0.,
            hd: Some(Arc::new(crate::render::vxl_raster::VxlHd {
                palette_indices: vec![0, 1, 1, 0],
                depth: Vec::new(),
            })),
        };
        let entry = place_sprite(&mut cache.pages, sprite, None, PageKind::StableShadow).unwrap();
        cache.submit(&gpu.device, &gpu.queue, &batch);
        assert!(cache.pages[physical_page(entry.page)].hd_texture.is_none());
        cache.begin_frame();
        cache.set_hd_voxels(true);
        cache.submit(&gpu.device, &gpu.queue, &batch);
        let view = cache.pages[physical_page(entry.page)]
            .hd_texture
            .as_ref()
            .unwrap();
        assert_eq!(view.texture().height(), 2);
        assert_eq!(view.texture().format(), wgpu::TextureFormat::R8Uint);
        assert_eq!(gpu.read_uint_texels(view, [0, 0], [2, 2]), [0, 1, 1, 0]);

        // A subsequent store grows the texture. Retained rows and the
        // first sprite's transparent holes must survive the copy.
        let mut taller = VxlSprite {
            palette_indices: vec![7; 9],
            depth: Vec::new(),
            width: 1,
            height: 9,
            offset_x: 0.,
            offset_y: 0.,
            hd: Some(Arc::new(crate::render::vxl_raster::VxlHd {
                palette_indices: vec![7; 36],
                depth: Vec::new(),
            })),
        };
        let high = place_sprite_bounded(&mut cache.pages, &taller, None, PageKind::StableShadow, 2)
            .unwrap();
        assert_eq!(high.page, entry.page);
        taller.hd = None;
        let fallback =
            place_sprite_bounded(&mut cache.pages, &taller, None, PageKind::StableShadow, 2)
                .unwrap();
        assert_ne!(fallback.page, high.page);
        cache.submit(&gpu.device, &gpu.queue, &batch);
        let view = cache.pages[physical_page(entry.page)]
            .hd_texture
            .as_ref()
            .unwrap();
        assert_eq!(view.texture().height(), 32);
        assert_eq!(gpu.read_uint_texels(view, [0, 0], [2, 2]), [0, 1, 1, 0]);
        assert_eq!(gpu.read_uint_texels(view, [4, 0], [2, 18]), [7; 36]);
        assert_eq!(physical_page(high.page), physical_page(fallback.page));
        assert_eq!(fallback.uv_origin, [4.0 / PAGE_SIZE as f32, 0.0]);
        let native = cache.page_texture(fallback.page).unwrap();
        let hd = cache.page_texture(high.page).unwrap();
        assert_eq!(native.view, hd.view);
        assert_ne!(native.bind_group, hd.bind_group);
    }

    #[test]
    fn stable_masked_shadows_cache_across_frames_and_invalidate_on_atlas_change() {
        use crate::render::unit_atlas::{UnitAtlas, UnitShadowPart, VxlLayer};

        let shadow_key = UnitSpriteKey {
            type_id: "CMIN".into(),
            turret_index: 0,
            facing: 0,
            layer: VxlLayer::Shadow,
            frame: 0,
            slope_type: 0,
            barrel_pitch: 0,
        };
        let body_key = UnitSpriteKey {
            layer: VxlLayer::Body,
            ..shadow_key.clone()
        };
        let make_atlas = |body_fill: u8| {
            UnitAtlas::from_test_pixel_sprites(vec![
                (shadow_key.clone(), vec![1; 16 * 16], 16, 16),
                (body_key.clone(), vec![body_fill; 8 * 8], 8, 8),
            ])
        };
        let atlas_a = make_atlas(5);
        let body_a = atlas_a.get(&body_key).unwrap();
        let stable_part = UnitShadowPart {
            entry: body_a,
            point: [128 - 4, 128 - 4],
            posed: false,
        };

        let mut cache = VxlPoseFrameCache::default();
        cache.begin_frame();
        let first = cache
            .render_unit_shadow(&atlas_a, &shadow_key, [0, 0], [stable_part])
            .expect("stable masked shadow places on shadow cache page");
        assert_eq!(cache.pages[first.page].kind, PageKind::StableShadow);
        let expected_texels = cache.texels(first);
        assert!(expected_texels.iter().any(|&p| p == 0), "body masks shadow");
        assert!(
            expected_texels.iter().any(|&p| p != 0),
            "unmasked shadow remains"
        );

        // Across begin_frame(), stable masked shadow survives with zero re-allocation.
        cache.begin_frame();
        let count_before = cache.pages[first.page].images.len();
        let second = cache
            .render_unit_shadow(&atlas_a, &shadow_key, [0, 0], [stable_part])
            .expect("cached stable shadow hit");
        assert_same_entry(second, first);
        assert_eq!(cache.pages[first.page].images.len(), count_before);
        assert_eq!(cache.texels(second), expected_texels);

        // Posed parts stay frame-local and clear on begin_frame().
        let posed_entry = place_sprite(
            &mut cache.pages,
            VxlSprite {
                palette_indices: vec![3; 4 * 4],
                depth: vec![0.0; 16],
                width: 4,
                height: 4,
                offset_x: -2.0,
                offset_y: -2.0,
                hd: None,
            },
            None,
            PageKind::Frame,
        )
        .unwrap();
        let posed_part = UnitShadowPart {
            entry: posed_entry,
            point: [128 - 2, 128 - 2],
            posed: true,
        };
        let dynamic = cache
            .render_unit_shadow(&atlas_a, &shadow_key, [0, 0], [posed_part])
            .expect("posed masked shadow places on frame page");
        assert_eq!(cache.pages[dynamic.page].kind, PageKind::Frame);
        cache.begin_frame();
        assert!(cache.pages[dynamic.page].images.is_empty());

        // Switching to a new UnitAtlas falls back safely mid-frame without
        // disturbing already-issued entries, then resets shadow cache on next frame.
        let atlas_b = make_atlas(0);
        let body_b = atlas_b.get(&body_key).unwrap();
        let part_b = UnitShadowPart {
            entry: body_b,
            point: [128 - 4, 128 - 4],
            posed: false,
        };
        let mid_frame = cache
            .render_unit_shadow(&atlas_b, &shadow_key, [0, 0], [part_b])
            .expect("new atlas falls back to frame page mid-frame");
        assert_eq!(cache.pages[mid_frame.page].kind, PageKind::Frame);
        assert_eq!(cache.texels(first), expected_texels);

        cache.begin_frame();
        let fresh = cache
            .render_unit_shadow(&atlas_b, &shadow_key, [0, 0], [part_b])
            .expect("new atlas repopulates shadow cache after reset");
        assert_eq!(cache.pages[fresh.page].kind, PageKind::StableShadow);
        assert!(cache.texels(fresh).iter().all(|&p| p == 1));

        // Dropping the atlas releases its weak epoch so begin_frame() resets immediately.
        drop(atlas_b);
        cache.begin_frame();
        assert!(cache.pages[fresh.page].images.is_empty());
        assert!(cache.stable_shadows.is_empty());

        // Filling all MAX_STABLE_SHADOW_PAGES overflows safely to PageKind::Frame
        // mid-frame without disturbing existing StableShadow entries, then resets
        // on the next begin_frame().
        let body_a = atlas_a.get(&body_key).unwrap();
        let stable_part = UnitShadowPart {
            entry: body_a,
            point: [128 - 4, 128 - 4],
            posed: false,
        };
        let keep = cache
            .render_unit_shadow(&atlas_a, &shadow_key, [0, 0], [stable_part])
            .expect("repopulate stable shadow");
        assert_eq!(cache.pages[keep.page].kind, PageKind::StableShadow);
        // Fill remaining capacity across MAX_STABLE_SHADOW_PAGES so the next
        // distinct stable shadow triggers bounded overflow.
        let mut filler = VxlSprite {
            palette_indices: vec![1; 512 * 512],
            depth: Vec::new(),
            width: 512,
            height: 512,
            offset_x: 0.0,
            offset_y: 0.0,
            hd: None,
        };
        while place_sprite_bounded(
            &mut cache.pages,
            &filler,
            None,
            PageKind::StableShadow,
            MAX_STABLE_SHADOW_PAGES,
        )
        .is_some()
        {}
        // Fill any leftover narrow strips on existing StableShadow pages.
        filler.width = 16;
        filler.height = 16;
        filler.palette_indices.truncate(256);
        while place_sprite_bounded(
            &mut cache.pages,
            &filler,
            None,
            PageKind::StableShadow,
            MAX_STABLE_SHADOW_PAGES,
        )
        .is_some()
        {}
        let shifted_part = UnitShadowPart {
            entry: body_a,
            point: [128 - 3, 128 - 4],
            posed: false,
        };
        let overflowed = cache
            .render_unit_shadow(&atlas_a, &shadow_key, [0, 0], [shifted_part])
            .expect("overflow falls back to frame page mid-frame");
        assert_eq!(cache.pages[overflowed.page].kind, PageKind::Frame);
        assert!(cache.stable_shadows_overflowed);
        assert_eq!(cache.texels(keep), expected_texels);

        cache.begin_frame();
        assert!(!cache.stable_shadows_overflowed);
        assert!(cache.stable_shadows.is_empty());
        assert!(cache.pages[keep.page].images.is_empty());
    }
}
