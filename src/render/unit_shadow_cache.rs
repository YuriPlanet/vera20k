//! Retained shadow stencil payloads within the existing unit atlas pages.
//!
//! Native 706BD0/707280 retains the first composed-body mask for a cache key.
//! This bounded owner keeps that history across frames and first-use draws,
//! until the shared pool's flush ([`crate::render::voxel_image_cache`])
//! frees it.

use super::{
    AtlasWrite, Coverage, MaskStamp, PendingTexels, UnitAtlas, UnitSpriteEntry, UnitSpriteKey,
};

/// The exact visible body's indexed source and placement in Unit's 256-square
/// composite. Frame-local sources belong to VxlPoseFrameCache.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UnitShadowPart {
    pub entry: UnitSpriteEntry,
    pub point: [i32; 2],
    pub posed: bool,
}

/// The native mask and the four coverage bits at each point of the unit
/// surface. Only a shadow with an HD stencil needs the second plane.
pub struct ShadowBody {
    native: Vec<u8>,
    subpixels: Option<Vec<u8>>,
    native_pose: bool,
}

impl ShadowBody {
    fn new(hd: bool) -> Self {
        Self {
            native: vec![0; 256 * 256],
            subpixels: hd.then(|| vec![0; 256 * 256]),
            native_pose: false,
        }
    }

    pub(super) fn stamp(
        &mut self,
        pixels: &[u8],
        coverage: Option<&Coverage>,
        size: [u32; 2],
        point: [i32; 2],
    ) {
        let [width, height] = size;
        composite_mask_part(&mut self.native, pixels, width, height, point);
        if let Some(subpixels) = &mut self.subpixels {
            stamp_coverage(subpixels, pixels, coverage, width, height, point);
        }
    }

    pub(in crate::render) fn needs_coverage(&self) -> bool {
        self.subpixels.is_some()
    }

    pub(in crate::render) fn stamp_pose(
        &mut self,
        pixels: &[u8],
        hd: Option<&[u8]>,
        size: [u32; 2],
        point: [i32; 2],
    ) {
        let mask = hd
            .filter(|samples| self.subpixels.is_some() && samples.len() == 4 * pixels.len())
            .map(|samples| Coverage::new(samples, size[0]));
        self.native_pose |= self.needs_coverage() && mask.is_none();
        self.stamp(pixels, mask.as_ref(), size, point);
    }
}

impl UnitAtlas {
    /// [`Self::prepare_native_shadow_with`] stamping atlas parts at their
    /// anchor offsets.
    #[cfg(test)]
    pub fn prepare_native_shadow(
        &self,
        key: &UnitSpriteKey,
        flushes: u32,
        parts: impl IntoIterator<Item = (UnitSpriteEntry, [f32; 2])>,
    ) -> bool {
        self.prepare_native_shadow_with(key, flushes, |body| {
            let mut any = false;
            for (part, offset) in parts {
                any = true;
                let point = [
                    128 + part.offset_x as i32 + offset[0] as i32,
                    128 + part.offset_y as i32 + offset[1] as i32,
                ];
                if !self.stamp_shadow_part(body, &part, point) {
                    return false;
                }
            }
            any
        })
    }

    /// Fill only on the first supported request since the image cache's
    /// `flushes`-th flush. `stamp` composes the exact parts and anchor
    /// offsets of this Unit's visible body draw. A pose seen only at native
    /// resolution can supply a finer mask on the first close view. That
    /// refresh leaves the native mask and its accounting intact. A fill reaches the
    /// template's page at the next [`Self::upload`].
    pub fn prepare_native_shadow_with(
        &self,
        key: &UnitSpriteKey,
        flushes: u32,
        stamp: impl FnOnce(&mut ShadowBody) -> bool,
    ) -> bool {
        let cached = self
            .picture(key)
            .and_then(|p| p.mask)
            .filter(|m| m.flushes == flushes);
        if let Some(mask) = cached
            && !(self.hd_voxels && mask.refresh_hd)
        {
            return true;
        }
        let mut native_pose = false;
        let Some(sprite) = self.masked_shadow(key, [0, 0], true, |body| {
            let stamped = stamp(body);
            native_pose = body.native_pose;
            stamped
        }) else {
            return cached.is_some();
        };
        let mut resident = self.resident.borrow_mut();
        let Some(&index) = resident.entries.get(key) else {
            return false;
        };
        let picture = &mut resident.pictures[index];
        let native_write = if let Some(mask) = cached {
            picture.mask = Some(MaskStamp {
                refresh_hd: false,
                ..mask
            });
            None
        } else {
            let entry = picture.entry;
            let pool_bytes = crate::render::voxel_image_cache::sprite_pool_bytes(
                &sprite.palette_indices,
                entry.pixel_size.map(|side| side as u32),
                [entry.offset_x, entry.offset_y],
                None,
            );
            picture.mask = Some(MaskStamp {
                refresh_hd: native_pose && !self.hd_voxels,
                flushes,
                pool_bytes,
            });
            Some(AtlasWrite::Shadow(sprite.palette_indices))
        };
        if let Some(hd) = sprite.hd {
            let pixels = std::sync::Arc::unwrap_or_clone(hd).palette_indices;
            if picture.pending_hd.replace(pixels).is_none() {
                resident.hd_uploads.push(index);
            }
        }
        if let Some(write) = native_write {
            resident.uploads.push(PendingTexels { index, write });
        }
        true
    }

    /// The pool bytes `key`'s shadow image takes: its composed mask when one
    /// was retained, else its template.
    pub fn shadow_pool_bytes(&self, key: &UnitSpriteKey) -> Option<u32> {
        let picture = self.picture(key)?;
        picture.source.map(|_| {
            picture
                .mask
                .map_or(picture.pool_bytes, |mask| mask.pool_bytes)
        })
    }

    /// Sample an indexed atlas source through its owning cache. Placement is
    /// supplied by the body's actual draw pieces, including gun pivot offsets.
    pub fn stamp_shadow_part(
        &self,
        body: &mut ShadowBody,
        part: &UnitSpriteEntry,
        point: [i32; 2],
    ) -> bool {
        let resident = self.resident.borrow();
        let Some(source) = resident.rendered_by_place(part) else {
            return false;
        };
        body.stamp(
            &source.pixels,
            source.coverage.as_ref(),
            source.entry.pixel_size.map(|v| v as u32),
            point,
        );
        true
    }

    /// The unmodified template remains authoritative even after a retained
    /// mask has been uploaded. Positive low flight requests a fresh mask and
    /// places this result on the existing frame-local pose pages.
    pub fn masked_shadow(
        &self,
        key: &UnitSpriteKey,
        body_offset: [i32; 2],
        hd: bool,
        stamp: impl FnOnce(&mut ShadowBody) -> bool,
    ) -> Option<super::vxl_raster::VxlSprite> {
        self.get(key).filter(|e| e.native_draw_bounds.is_some())?;
        // Copied out, so `stamp` may draw the body parts it asks for.
        let (mut pixels, has_hd, width, height, offset, center) = {
            let resident = self.resident.borrow();
            let template = resident.rendered_by_key(key)?;
            (
                template.pixels.clone(),
                hd && template.coverage.is_some(),
                template.entry.pixel_size[0] as u32,
                template.entry.pixel_size[1] as u32,
                [template.entry.offset_x, template.entry.offset_y],
                template.shadow_center,
            )
        };
        let mut body = ShadowBody::new(has_hd);
        if !stamp(&mut body) {
            return None;
        }
        let sample_offset = if body_offset == [0, 0] {
            [0, 0]
        } else {
            super::vxl_raster::shadow::body_sample_offset(center?, body_offset)?
        };
        let hd = if let Some(mask) = &body.subpixels {
            let resident = self.resident.borrow();
            let template = resident.rendered_by_key(key)?.coverage.as_ref()?;
            let samples = template.masked(width, |x, y| {
                let x = 128 + offset[0] as i32 + sample_offset[0] + x;
                let y = 128 + offset[1] as i32 + sample_offset[1] + y;
                if (0..256).contains(&x) && (0..256).contains(&y) {
                    mask[(y * 256 + x) as usize]
                } else {
                    0
                }
            });
            Some(std::sync::Arc::new(super::vxl_raster::VxlHd {
                palette_indices: samples,
                depth: Vec::new(),
            }))
        } else {
            None
        };
        super::vxl_raster::shadow::mask_body(
            &mut pixels,
            width,
            offset.map(|v| v as i32),
            &body.native,
            sample_offset,
        )?;
        Some(super::vxl_raster::VxlSprite {
            palette_indices: pixels,
            depth: Vec::new(),
            width,
            height,
            offset_x: offset[0],
            offset_y: offset[1],
            hd,
        })
    }
}

/// Compose a live body mask over a caller-rendered shadow template. Used by
/// Phobos `JumpjetTilt=` shadows, whose rotated stencil is frame-local rather
/// than resident in the atlas.
pub(in crate::render) fn masked_shadow_sprite(
    template: super::vxl_raster::VxlSprite,
    center: Option<[f32; 2]>,
    body_offset: [i32; 2],
    hd: bool,
    stamp: impl FnOnce(&mut ShadowBody) -> bool,
) -> Option<super::vxl_raster::VxlSprite> {
    let super::vxl_raster::VxlSprite {
        palette_indices: mut pixels,
        width,
        height,
        offset_x,
        offset_y,
        hd: template_hd,
        ..
    } = template;
    let offset = [offset_x, offset_y];
    let template_coverage = template_hd
        .as_ref()
        .map(|hd| Coverage::new(&hd.palette_indices, width));
    let mut body = ShadowBody::new(hd && template_hd.is_some());
    if !stamp(&mut body) {
        return None;
    }
    let sample_offset = if body_offset == [0, 0] {
        [0, 0]
    } else {
        super::vxl_raster::shadow::body_sample_offset(center?, body_offset)?
    };
    let hd = if let Some(mask) = &body.subpixels {
        let template = template_coverage.as_ref()?;
        let samples = template.masked(width, |x, y| {
            let x = 128 + offset[0] as i32 + sample_offset[0] + x;
            let y = 128 + offset[1] as i32 + sample_offset[1] + y;
            if (0..256).contains(&x) && (0..256).contains(&y) {
                mask[(y * 256 + x) as usize]
            } else {
                0
            }
        });
        Some(std::sync::Arc::new(super::vxl_raster::VxlHd {
            palette_indices: samples,
            depth: Vec::new(),
        }))
    } else {
        None
    };
    super::vxl_raster::shadow::mask_body(
        &mut pixels,
        width,
        offset.map(|v| v as i32),
        &body.native,
        sample_offset,
    )?;
    Some(super::vxl_raster::VxlSprite {
        palette_indices: pixels,
        depth: Vec::new(),
        width,
        height,
        offset_x,
        offset_y,
        hd,
    })
}

/// 4914C0 inner indexed copy skips zero source; later parts overwrite only
/// nonzero pixels. For the shadow query the composed nonzero domain suffices.
pub fn composite_mask_part(
    body: &mut [u8],
    source: &[u8],
    width: u32,
    height: u32,
    point: [i32; 2],
) {
    stamp_mask(body, width, height, point, |i| u8::from(source[i] != 0));
}

fn stamp_coverage(
    body: &mut [u8],
    pixels: &[u8],
    hd: Option<&Coverage>,
    width: u32,
    height: u32,
    point: [i32; 2],
) {
    // A native-only part masks all four samples wherever it is opaque.
    stamp_mask(body, width, height, point, |i| match hd {
        Some(coverage) => coverage.mask(i),
        None if pixels[i] != 0 => 15,
        None => 0,
    });
}

fn stamp_mask(
    body: &mut [u8],
    width: u32,
    height: u32,
    point: [i32; 2],
    sample: impl Fn(usize) -> u8,
) {
    for y in 0..height {
        let dy = point[1] + y as i32;
        if !(0..256).contains(&dy) {
            continue;
        }
        for x in 0..width {
            let dx = point[0] + x as i32;
            if !(0..256).contains(&dx) {
                continue;
            }
            body[(dy * 256 + dx) as usize] |= sample((y * width + x) as usize);
        }
    }
}

#[cfg(all(test, tests_render_s_z))]
#[path = "unit_shadow_tests.rs"]
mod tests;
