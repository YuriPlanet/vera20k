//! Native selected-section VXL ground shadow geometry.
//!
//! Original 753F90 submits four bottom-face corners; 756860 walks the span
//! start table in 8.8 coordinates and writes TWO horizontal stencil pixels.
//! This is separate from the opaque VXL encoded-Z painter and from final
//! destination darkening. The 256-square composed Unit surface masks the
//! first cache fill; the resulting stencil is then retained by its owner.

use super::{HvaFile, Vec3, VxlFile, VxlRenderParams, VxlSprite};
use crate::util::native_affine::{ftol, load, matrix_product, store, transform_point};
use crate::util::native_x87::X87Chop53 as Fpu;

pub fn supported(vxl: &VxlFile, params: &VxlRenderParams) -> bool {
    raster_gate(params) && params.frame == 0 && !vxl.limbs.is_empty()
}

/// One VXL section whose stencil belongs to a shadow.
///
/// `ShadowIndex=` draws one section at HVA frame 0; Phobos `ShadowIndices=`
/// lists several, each at its own `ShadowIndices.Frame=` entry, and
/// `ShadowIndex.Frame=` moves the single section's frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShadowSection {
    /// The section (VXL limb) index the stencil samples.
    pub index: i32,
    /// The HVA frame, or `None` for the frame the shadow is baked for: the
    /// body's frame where its cache key carries one (an aircraft's), and frame
    /// zero for a unit's, which is what the native shadow sampled.
    /// `ShadowIndices.Frame=-1`, the Phobos default, is `None`.
    pub frame: Option<u32>,
}

impl ShadowSection {
    /// The stock single-section shadow: `index` at HVA frame 0, which is what
    /// the native shadow draw always sampled before Phobos moved the frame.
    pub fn single(index: i32) -> Self {
        Self {
            index,
            frame: Some(0),
        }
    }
}

#[cfg(all(test, tests_render_voxel))]
#[path = "vxl_shadow_tests.rs"]
mod tests;

/// Native clear visibility buffer and crop. ShadowIndex selects one section
/// at HVA frame zero; ConsideredAircraft selects the original half-size viewer.
pub fn render(
    vxl: &VxlFile,
    hva: Option<&HvaFile>,
    params: &VxlRenderParams,
    shadow_index: i32,
    considered_aircraft: bool,
) -> Option<VxlSprite> {
    if !supported(vxl, params) {
        return None;
    }
    render_sections(
        vxl,
        hva,
        params,
        &[ShadowSection::single(shadow_index)],
        if considered_aircraft { 0.5 } else { 1.0 },
    )
}

/// Phobos `ShadowIndices=`: every listed section's stencil at its own frame,
/// composed into one sprite over the union of their crops. `scale` replaces
/// the native half viewer the way `AirShadowBaseScale=` does.
pub fn render_sections(
    vxl: &VxlFile,
    hva: Option<&HvaFile>,
    params: &VxlRenderParams,
    sections: &[ShadowSection],
    scale: f32,
) -> Option<VxlSprite> {
    render_sections_with_hd(vxl, hva, params, sections, scale, false)
}

/// Keep the native image and optionally project a second stencil for close views.
pub fn render_sections_with_hd(
    vxl: &VxlFile,
    hva: Option<&HvaFile>,
    params: &VxlRenderParams,
    sections: &[ShadowSection],
    scale: f32,
    hd: bool,
) -> Option<VxlSprite> {
    render_sections_with_hd_tilt(vxl, hva, params, sections, scale, hd, None)
}

/// Phobos `JumpjetTilt=` shadow hook (`Hooks.MatrixOp.cpp:690-790`): rotates
/// the shadow matrix by the raw computed `[sideways, forwards]` radians, without
/// the body hook's `DirStruct` quantisation. The hook only enters this branch
/// while native tilt is below 0.005; the caller supplies that computed angle.
pub fn render_sections_with_hd_tilt(
    vxl: &VxlFile,
    hva: Option<&HvaFile>,
    params: &VxlRenderParams,
    sections: &[ShadowSection],
    scale: f32,
    hd: bool,
    tilt: Option<[f32; 2]>,
) -> Option<VxlSprite> {
    if !raster_gate(params) {
        return None;
    }
    let mut composed: Option<VxlSprite> = None;
    for section in sections {
        // A mod's `ShadowIndices=` may name a section the VXL does not have.
        // Outside data must not erase the shadows it does have, so an entry
        // that cannot be drawn is skipped.
        let Some(matrix) = draw_matrix(
            vxl,
            hva,
            params,
            section.index,
            section.frame.or(Some(params.frame)),
            tilt,
        ) else {
            continue;
        };
        let Some(raster) = prepare_matrix(vxl, matrix, section.index, scale) else {
            continue;
        };
        let Some(sprite) = rasterize(vxl, &raster, hd) else {
            continue;
        };
        composed = Some(match composed {
            None => sprite,
            Some(current) => compose(current, sprite),
        });
    }
    composed
}

/// What the stencil rasteriser needs from the draw state, shared by
/// [`supported`] and [`render_sections`] so the two gates cannot drift apart.
fn raster_gate(params: &VxlRenderParams) -> bool {
    params.scale == 1.0
        && crate::util::voxel_slope::row_slope(params.slope_type) < 17
        && params.slope_blend.is_none()
}

/// Union of two stencil sprites, in the 256-buffer coordinates their offsets
/// measure, keeping one opaque byte per marked pixel.
fn compose(mut left: VxlSprite, right: VxlSprite) -> VxlSprite {
    let [lx, ly] = [left.offset_x as i32, left.offset_y as i32];
    let [rx, ry] = [right.offset_x as i32, right.offset_y as i32];
    let x = lx.min(rx);
    let y = ly.min(ry);
    // Two small crops can be arbitrarily far apart in a modded HVA.
    // Reject a combined stencil outside the original buffer before allocating.
    let extent = |a: i32, size_a: u32, b: i32, size_b: u32| {
        let end = (i64::from(a) + i64::from(size_a)).max(i64::from(b) + i64::from(size_b));
        let size = end - i64::from(a.min(b));
        (1..=256).contains(&size).then_some(size as u32)
    };
    let (Some(width), Some(height)) = (
        extent(lx, left.width, rx, right.width),
        extent(ly, left.height, ry, right.height),
    ) else {
        return left;
    };
    let mut pixels = vec![0u8; (width * height) as usize];
    let mut hd = (left.hd.is_some() && right.hd.is_some()).then(|| vec![0; 4 * pixels.len()]);
    for (sprite, ox, oy) in [(&left, lx, ly), (&right, rx, ry)] {
        if let (Some(dst), Some(src)) = (&mut hd, &sprite.hd) {
            for (row, line) in src
                .palette_indices
                .chunks_exact(2 * sprite.width as usize)
                .enumerate()
            {
                let at = (2 * (oy - y) as usize + row) * 2 * width as usize + 2 * (ox - x) as usize;
                for (out, &bit) in dst[at..].iter_mut().zip(line) {
                    *out |= bit;
                }
            }
        }
        for row in 0..sprite.height as i32 {
            for column in 0..sprite.width as i32 {
                let source = (row as usize) * (sprite.width as usize) + column as usize;
                if sprite.palette_indices[source] == 0 {
                    continue;
                }
                let target =
                    ((oy - y + row) as usize) * (width as usize) + (ox - x + column) as usize;
                pixels[target] = 1;
            }
        }
    }
    left.hd = hd.map(hd_stencil);
    left.palette_indices = pixels;
    left.width = width;
    left.height = height;
    left.offset_x = x as f32;
    left.offset_y = y as f32;
    left
}

fn draw_matrix(
    vxl: &VxlFile,
    hva: Option<&HvaFile>,
    params: &VxlRenderParams,
    shadow_index: i32,
    frame: Option<u32>,
    tilt: Option<[f32; 2]>,
) -> Option<super::Mat4> {
    let limb_index = usize::try_from(shadow_index).ok()?;
    vxl.limbs.get(limb_index)?;
    let mut draw = super::voxel_draw_rotation_for_state(
        params.slope_type,
        None,
        super::voxel_facing_step(params.facing),
    );
    if let Some([sideways, forwards]) = tilt
        && (f64::from(sideways.abs()) >= 0.005 || f64::from(forwards.abs()) >= 0.005)
    {
        let (sin, cos) = crate::util::voxel_pose::voxel_table_rotation(sideways);
        draw = crate::util::native_affine::rotate_x(draw, sin, cos);
        let (sin, cos) = crate::util::voxel_pose::voxel_table_rotation(forwards);
        draw = crate::util::native_affine::rotate_y(draw, sin, cos);
    }
    if let Some(hva) = hva {
        let mut raw = *hva.get_transform(frame.unwrap_or(0), limb_index as u32)?;
        // The native HVA loader scales every section's translation by the
        // first VXL tailer's scale (5BD730), even for a different ShadowIndex.
        let scale = vxl.limbs.first()?.scale;
        for column in [3, 7, 11] {
            raw[column] = store(Fpu::mul(load(raw[column])?, load(scale)?))?;
        }
        matrix_product(draw, super::hva_to_mat4(&raw, 1.0))
    } else {
        Some(draw)
    }
}

/// Fractional center retained by 754510 for 756860's body-surface queries.
pub fn center(
    vxl: &VxlFile,
    hva: Option<&HvaFile>,
    params: &VxlRenderParams,
    index: i32,
    scale: f32,
) -> Option<[f32; 2]> {
    center_with_tilt(vxl, hva, params, index, scale, None)
}

/// [`center`] under the same optional raw shadow tilt as
/// [`render_sections_with_hd_tilt`].
pub fn center_with_tilt(
    vxl: &VxlFile,
    hva: Option<&HvaFile>,
    params: &VxlRenderParams,
    index: i32,
    scale: f32,
    tilt: Option<[f32; 2]>,
) -> Option<[f32; 2]> {
    if !supported(vxl, params) {
        return None;
    }
    let matrix = draw_matrix(vxl, hva, params, index, None, tilt)?;
    let limb = vxl.limbs.get(usize::try_from(index).ok()?)?;
    let (_, lo, hi) = projected_quad(matrix, limb.bounds, scale)?;
    center_of_bounds(lo, hi)
}

fn center_of_bounds(lo: Vec3, hi: Vec3) -> Option<[f32; 2]> {
    let mut center = [0.; 2];
    for axis in 0..2 {
        center[axis] = store(Fpu::mul(
            Fpu::add(load(lo[axis])?, load(hi[axis])?),
            load(0.5)?,
        ))?;
    }
    Some(center)
}

///7568ED..756905 adds the caller's integer offset BEFORE ftol. Truncation
/// across zero is not translation-invariant (e.g. center -0.5, offset 1).
pub fn body_sample_offset(center: [f32; 2], offset: [i32; 2]) -> Option<[i32; 2]> {
    let mut result = [0; 2];
    for axis in 0..2 {
        let c = load(center[axis])?;
        result[axis] = ftol(Fpu::add(c, Fpu::load_i32(offset[axis])))?.wrapping_sub(ftol(c)?);
    }
    Some(result)
}

/// 756860's raster of one section's stencil before its stores: the 8.8
/// origin and column steps, and the crop.
#[derive(Debug, Clone)]
pub struct StencilRaster {
    pub limb: usize,
    pub origin: [u16; 2],
    pub step_x: [u16; 2],
    pub step_y: [u16; 2],
    pub rect: [i32; 6],
}

/// The stencil raster of a selected VXL section at a supplied matrix, with a
/// crop the 256-square buffer holds.
/// `VoxelAnimClass::DrawIt` passes 753F90 the bounce body's drawing matrix
/// directly, with the identity viewer and no HVA (`0x00749CE8`).
pub fn prepare_matrix(
    vxl: &VxlFile,
    matrix: super::Mat4,
    shadow_index: i32,
    scale: f32,
) -> Option<StencilRaster> {
    let limb_index = usize::try_from(shadow_index).ok()?;
    let limb = vxl.limbs.get(limb_index)?;
    let nx = usize::from(limb.size_x);
    let ny = usize::from(limb.size_y);
    if nx == 0 || ny == 0 {
        return None;
    }
    let (corners, lo, hi) = projected_quad(matrix, limb.bounds, scale)?;
    let center = center_of_bounds(lo, hi)?;
    let mut rect = [0i32; 6];
    let mut origin = [0u16; 2];
    let mut step_x = [0u16; 2];
    let mut step_y = [0u16; 2];
    for axis in 0..2 {
        let extent = ftol(Fpu::sub(load(hi[axis])?, load(lo[axis])?))?;
        rect[axis + 4] = extent.checked_add(8)?;
        rect[axis + 2] = 124 - extent / 2;
        rect[axis] = ftol(load(center[axis])?)?.checked_sub(rect[axis + 4] / 2)?;
        origin[axis] = ftol(Fpu::mul(
            Fpu::sub(
                Fpu::add(load(corners[2][axis])?, load(128.0)?),
                load(center[axis])?,
            ),
            load(256.0)?,
        ))? as u16;
        step_x[axis] = ftol(Fpu::mul(
            Fpu::div(
                Fpu::sub(load(corners[1][axis])?, load(corners[2][axis])?),
                Fpu::load_i32(nx as i32),
            )
            .ok()?,
            load(256.0)?,
        ))? as u16;
        step_y[axis] = ftol(Fpu::mul(
            Fpu::div(
                Fpu::sub(load(corners[3][axis])?, load(corners[2][axis])?),
                Fpu::load_i32(ny as i32),
            )
            .ok()?,
            load(256.0)?,
        ))? as u16;
    }
    limb.native_spans.as_ref()?;
    let [_, _, x, y, w, h] = rect;
    if x < 0 || y < 0 || w <= 0 || h <= 0 || x + w > 256 || y + h > 256 {
        return None;
    }
    Some(StencilRaster {
        limb: limb_index,
        origin,
        step_x,
        step_y,
        rect,
    })
}

/// The columns 756860 marks, those whose start offset is not -1, as
/// `x | y << 8` in its order. None when an offset cannot be read, which
/// fails its raster.
pub fn stencil_columns(limb: &super::VxlLimb) -> Option<Vec<u32>> {
    let spans = limb.native_spans.as_ref()?;
    let nx = usize::from(limb.size_x);
    let mut columns = Vec::new();
    for y in 0..usize::from(limb.size_y) {
        for x in 0..nx {
            let p = spans
                .start_offset
                .checked_add((y * nx + x).checked_mul(4)?)?;
            let start = i32::from_le_bytes(spans.body.get(p..p + 4)?.try_into().ok()?);
            if start != -1 {
                columns.push(x as u32 | (y as u32) << 8);
            }
        }
    }
    Some(columns)
}

/// The visibility-map byte 756860 marks first for `column` (`x | y << 8`):
/// the high bytes of its separately wrapped 8.8 Y and X words.
pub fn stencil_address(raster: &StencilRaster, column: u32) -> u16 {
    address(stencil_position(raster, column))
}

fn address([word_x, word_y]: [u16; 2]) -> u16 {
    (word_x >> 8) | (word_y & 0xff00)
}

fn stencil_position(raster: &StencilRaster, column: u32) -> [u16; 2] {
    let (x, y) = ((column & 0xff) as u16, (column >> 8) as u16);
    std::array::from_fn(|axis| {
        raster.origin[axis]
            .wrapping_add(raster.step_y[axis].wrapping_mul(y))
            .wrapping_add(raster.step_x[axis].wrapping_mul(x))
    })
}

fn hd_stencil(palette_indices: Vec<u8>) -> std::sync::Arc<super::VxlHd> {
    std::sync::Arc::new(super::VxlHd {
        palette_indices,
        depth: Vec::new(),
    })
}

/// Close narrow gaps between adjacent projected columns, retaining the
/// unfiltered outer contour. The stencil crop has a four-pixel margin.
fn close_stencil(mut pixels: Vec<u8>, width: usize) -> std::sync::Arc<super::VxlHd> {
    let mut scratch = vec![0; pixels.len()];
    for expand in [true, false] {
        for stride in [1, width] {
            for row in 1..pixels.len() / width - 1 {
                for i in row * width + 1..(row + 1) * width - 1 {
                    let [a, b, c] = [pixels[i - stride], pixels[i], pixels[i + stride]];
                    scratch[i] = if expand { a | b | c } else { a & b & c };
                }
            }
            std::mem::swap(&mut scratch, &mut pixels);
        }
    }
    hd_stencil(pixels)
}

/// `raster`'s stencil: two adjacent bytes at each marked column. None when
/// a column's offset cannot be read or its second byte falls past the
/// buffer.
pub fn render_raster(vxl: &VxlFile, raster: &StencilRaster) -> Option<VxlSprite> {
    rasterize(vxl, raster, false)
}

fn rasterize(vxl: &VxlFile, raster: &StencilRaster, high_resolution: bool) -> Option<VxlSprite> {
    if !super::crop_fits(raster.rect) {
        return None;
    }
    let [ox, oy, x, y, w, h] = raster.rect;
    let mut hd = high_resolution.then(|| vec![0u8; (4 * w * h) as usize]);
    let mut pixels = vec![0; (w * h) as usize];
    for column in stencil_columns(vxl.limbs.get(raster.limb)?)? {
        let [wx, wy] = stencil_position(raster, column);
        let address = address([wx, wy]);
        // Keep one fractional bit on each axis. Each two-by-one shadow
        // mark occupies four by two samples in the doubled crop.
        if let Some(mask) = &mut hd {
            let sx = i32::from(wx >> 7) - 2 * x;
            let sy = i32::from(wy >> 7) - 2 * y;
            let left = sx.clamp(0, 2 * w);
            let right = (sx + 4).clamp(left, 2 * w);
            for row in sy.max(0)..(sy + 2).min(2 * h) {
                let at = row * 2 * w;
                mask[(at + left) as usize..(at + right) as usize].fill(1);
            }
        }
        // The adjacent byte can cross into the next row. Overflow of the
        // source surface still rejects the stencil even outside the crop.
        for at in [address, address.checked_add(1)?] {
            if let Some(i) = super::native::crop_index(raster.rect, at) {
                pixels[i] = 1;
            }
        }
    }
    Some(VxlSprite {
        palette_indices: pixels,
        depth: Vec::new(),
        width: w as u32,
        height: h as u32,
        offset_x: ox as f32,
        offset_y: oy as f32,
        hd: hd.map(|pixels| close_stencil(pixels, 2 * w as usize)),
    })
}

/// [`prepare_matrix`]'s stencil, rasterized.
pub fn render_matrix(
    vxl: &VxlFile,
    matrix: super::Mat4,
    shadow_index: i32,
    scale: f32,
) -> Option<VxlSprite> {
    render_raster(vxl, &prepare_matrix(vxl, matrix, shadow_index, scale)?)
}

/// [`render_matrix`] as an image for the GPU raster.
pub fn matrix_image(
    vxl: &VxlFile,
    matrix: super::Mat4,
    shadow_index: i32,
    scale: f32,
) -> Option<super::VoxelImage<'_>> {
    let raster = prepare_matrix(vxl, matrix, shadow_index, scale)?;
    Some(super::VoxelImage::Stencil { vxl, raster })
}

fn projected_quad(
    matrix: super::Mat4,
    bounds: [f32; 6],
    scale: f32,
) -> Option<([Vec3; 4], Vec3, Vec3)> {
    let [lx, ly, lz, hx, hy, _hz] = bounds;
    let mut corners = [Vec3::ZERO; 4];
    let mut lo = Vec3::splat(10000.0);
    let mut hi = Vec3::splat(-10000.0);
    // 754C00's original startup light transformation stores 0x403ffff1 at
    // 887420. The rounded decimal 3.0 changes fixed-point column boundaries.
    let light_x = f32::from_bits(0x403f_fff1);
    // Phobos `AirShadowBaseScale=` and `HeightShadowScaling=` submit the same
    // multiplication with their own factor; 1.0 keeps native bits.
    let scale = (scale != 1.0).then(|| load(scale)).flatten();
    for (i, point) in [
        Vec3::new(hx, hy, lz),
        Vec3::new(hx, ly, lz),
        Vec3::new(lx, ly, lz),
        Vec3::new(lx, hy, lz),
    ]
    .into_iter()
    .enumerate()
    {
        let mut p = transform_point(matrix, point)?;
        p.y = -p.y;
        p.z = 0.0;
        //707319..70732C scales the viewer. 753F90 applies its light
        //translation afterward; the light itself is not halved. Executed
        //half-viewer controls in aircraft_shadow.json catch this ordering.
        if let Some(scale) = scale {
            p.x = store(Fpu::mul(load(p.x)?, scale))?;
            p.y = store(Fpu::mul(load(p.y)?, scale))?;
        }
        p.x = store(Fpu::add(load(p.x)?, load(light_x)?))?;
        for axis in 0..2 {
            if p[axis] < lo[axis] {
                lo[axis] = p[axis];
            }
            if p[axis] > hi[axis] {
                hi[axis] = p[axis];
            }
        }
        corners[i] = p;
    }
    Some((corners, lo, hi))
}

/// 756860 truncates the fractional center plus the native caller displacement.
/// `body_offset` here is the effective difference from `body_sample_offset`,
/// not that raw displacement. For the native 754510 crop,
/// crop_origin + trunc(center) == 128 + output_offset.
/// Thus the exact sample for each cropped stencil byte uses this shared
/// Unit-surface coordinate, including the second horizontal pixel.
pub fn mask_body(
    pixels: &mut [u8],
    width: u32,
    offset: [i32; 2],
    body: &[u8],
    body_offset: [i32; 2],
) -> Option<()> {
    if body.len() != 65536 || width == 0 {
        return None;
    }
    for (i, pixel) in pixels.iter_mut().enumerate() {
        if *pixel == 0 {
            continue;
        }
        let x = 128 + offset[0] + (i % width as usize) as i32 + body_offset[0];
        let y = 128 + offset[1] + (i / width as usize) as i32 + body_offset[1];
        // Native BSurface::GetPixel returns zero outside the surface.
        if (0..256).contains(&x) && (0..256).contains(&y) && body[(y * 256 + x) as usize] != 0 {
            *pixel = 0;
        }
    }
    Some(())
}
