//! Cached sidebar and command bar artwork. At native size add a small
//! amount of local contrast. When enlarged, blend bicubic interpolation
//! with xBR before sharpening. Each piece is processed in isolation so
//! neighbours in the atlas cannot bleed into the result.
//!
//! Keep the original silhouettes and the letters painted into the cameos.
//! Live text, masks, clocks and radar are drawn separately.
//!
//! With HD art on (`render::hd_switch`), a matching picture in the pack's
//! `sidebar` folder replaces the filtered piece. The filename is `<hash>.png`
//! with `hd_art::frame_hash` of the piece's original size and RGBA. Resample
//! the pack's 4x picture to the draw scale. Missing pictures keep the pack's
//! original 40% xBR fallback. `VERA20K_HD_DUMP_SIDEBAR=<folder>`
//! writes each piece the pack lacks as `<hash>.rgba` (u16 width, u16 height,
//! RGBA) for an offline upscaler.

use crate::assets::pal_file::Palette;
use crate::render::batch::{BatchRenderer, BatchTexture, SpriteInstance};
use crate::render::gpu::GpuContext;
use crate::render::xbr;

/// An atlas image kept on the CPU, with its pieces' rectangles.
pub struct SmoothSource {
    rgba: Vec<u8>,
    size: [u32; 2],
    /// `[x, y, width, height]` of each piece in `rgba`.
    pieces: Vec<[u32; 4]>,
    /// Only the cameo sheet has a mask. Even an unlabelled cameo is
    /// painted artwork and uses the softer of the two edge treatments.
    cameo_names: Option<Vec<bool>>,
}

impl SmoothSource {
    pub fn new(rgba: Vec<u8>, size: [u32; 2], pieces: Vec<[u32; 4]>) -> Self {
        assert_eq!(rgba.len(), size[0] as usize * size[1] as usize * 4);
        dump_pieces(&rgba, size[0] as usize, &pieces);
        Self {
            rgba,
            size,
            pieces,
            cameo_names: None,
        }
    }

    /// Mark this as the cameo sheet and keep its lettering as sharp blocks.
    pub fn with_cameo_names(mut self, sharp: Vec<bool>) -> Self {
        assert_eq!(sharp.len() * 4, self.rgba.len());
        self.cameo_names = Some(sharp);
        self
    }

    /// The image at `scale` times its size, each piece scaled alone and laid
    /// at `scale` times its place, so the copy keeps the image's normalized
    /// layout. Stock art at 1x only gets local contrast. For larger scales,
    /// use the largest supported factor (2 to 4) and repeat pixels for the
    /// rest. Return None without a usable factor. Always restore name pixels
    /// from the original, including over HD pictures.
    pub fn upscale(&self, scale: u32, hd_art: bool) -> Option<Vec<u8>> {
        let filter = if hd_art {
            ArtFilter::HdPack
        } else if self.cameo_names.is_some() {
            ArtFilter::Cameo
        } else {
            ArtFilter::Frame
        };
        let factor = match scale {
            0 => return None,
            1 if !hd_art => 1,
            _ => (2..=4).rev().find(|factor| scale % factor == 0)? as usize,
        };
        let (scale, block) = (scale as usize, (scale / factor as u32) as usize);
        let stride = self.size[0] as usize;
        let row = stride * scale;
        let mut out = vec![0; row * self.size[1] as usize * scale * 4];
        let scaled_pieces = scale_pieces(&self.rgba, stride, &self.pieces, factor, filter);
        for (&piece, scaled) in self.pieces.iter().zip(scaled_pieces) {
            let [x, y, width, _] = piece.map(|value| value as usize);
            let Some(scaled) = scaled else {
                continue;
            };
            for (line, pixels) in scaled.chunks_exact(width * factor * 4).enumerate() {
                for repeat in 0..block {
                    let start = ((y * scale + line * block + repeat) * row + x * scale) * 4;
                    let target = &mut out[start..][..pixels.len() * block];
                    if block == 1 {
                        target.copy_from_slice(pixels);
                        continue;
                    }
                    for (pixel, run) in pixels
                        .chunks_exact(4)
                        .zip(target.chunks_exact_mut(4 * block))
                    {
                        for dst in run.chunks_exact_mut(4) {
                            dst.copy_from_slice(pixel);
                        }
                    }
                }
            }
        }
        let Some(sharp) = &self.cameo_names else {
            return Some(out);
        };
        for (index, _) in sharp.iter().enumerate().filter(|(_, sharp)| **sharp) {
            let [x, y] = [index % stride, index / stride];
            let pixel = &self.rgba[index * 4..][..4];
            for line in y * scale..(y + 1) * scale {
                let start = (line * row + x * scale) * 4;
                for dst in out[start..][..scale * 4].chunks_exact_mut(4) {
                    dst.copy_from_slice(pixel);
                }
            }
        }
        Some(out)
    }
}

/// The name font's palette indices from its top row down; the second row
/// uses 1 or 4.
const NAME_FONT: [u8; 6] = [255, 1, 4, 34, 72, 80];
/// The widest stroke of the name font, in pixels.
const NAME_STROKE: usize = 5;

/// The pixels of the name baked into a cameo, which the smooth copy keeps:
/// xBR would round its 5-pixel letters into blobs. `indices` is the cameo's
/// canvas, `width` x `height` palette indices; one flag per pixel.
///
/// Westwood drew every retail cameo's name in one font, a white-to-grey ramp
/// of [`NAME_FONT`] indices with a near-black shadow right of each stroke, in
/// the canvas's bottom rows (36-40 and 42-46 of 48). There, every run of 1 to
/// [`NAME_STROKE`] font pixels that ends in a near-black pixel is a stroke.
/// The strokes and shadows, grown by a pixel so that no xBR blend of the
/// letters shows around them, stay sharp. 173 of the 175 retail cameos have a
/// name in this font.
pub fn cameo_name_pixels(
    indices: &[u8],
    width: usize,
    height: usize,
    palette: &Palette,
) -> Vec<bool> {
    assert_eq!(indices.len(), width * height);
    let near_black = |index: u8| {
        let color = palette.color(index);
        index != 0 && color.r.max(color.g).max(color.b) <= 32
    };
    let mut strokes = vec![false; indices.len()];
    for y in height.saturating_sub(12)..height.saturating_sub(1) {
        let row = &indices[y * width..][..width];
        let mut x = 0;
        while x < width {
            let start = x;
            while x < width && NAME_FONT.contains(&row[x]) {
                x += 1;
            }
            if x == start {
                x += 1;
            } else if x < width && x - start <= NAME_STROKE && near_black(row[x]) {
                strokes[y * width + start..=y * width + x].fill(true);
            }
        }
    }
    let mut sharp = vec![false; indices.len()];
    for (index, _) in strokes.iter().enumerate().filter(|(_, stroke)| **stroke) {
        let [x, y] = [index % width, index / width];
        for line in y.saturating_sub(1)..=(y + 1).min(height - 1) {
            sharp[line * width + x.saturating_sub(1)..=line * width + (x + 1).min(width - 1)]
                .fill(true);
        }
    }
    sharp
}

#[derive(Clone, Copy)]
enum ArtFilter {
    Frame,
    Cameo,
    HdPack,
}

/// [`scale_piece`] of each of `pieces`, in order: split among a few threads
/// where the build has them, since with HD art on each piece opens and
/// resamples a pack picture, and the sidebar's copies have hundreds.
fn scale_pieces(
    rgba: &[u8],
    stride: usize,
    pieces: &[[u32; 4]],
    factor: usize,
    filter: ArtFilter,
) -> Vec<Option<Vec<u8>>> {
    let scale = |part: &[[u32; 4]]| -> Vec<Option<Vec<u8>>> {
        part.iter()
            .map(|&piece| scale_piece(rgba, stride, piece, factor, filter))
            .collect()
    };
    #[cfg(not(target_arch = "wasm32"))]
    {
        let threads = std::thread::available_parallelism()
            .map_or(1, std::num::NonZeroUsize::get)
            .clamp(1, 8);
        if threads > 1 && pieces.len() >= 2 * threads {
            let per = pieces.len().div_ceil(threads);
            return std::thread::scope(|scope| {
                let parts: Vec<_> = pieces
                    .chunks(per)
                    .map(|part| scope.spawn(move || scale(part)))
                    .collect();
                parts
                    .into_iter()
                    // A chunk that panicked panics here too: an empty chunk
                    // would shift every later piece onto the wrong rectangle.
                    .flat_map(|part| {
                        part.join()
                            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
                    })
                    .collect()
            });
        }
    }
    scale(pieces)
}

/// Work in the piece's own colour space. The batch uses nearest sampling
/// on the finished texture, with no filter cost in the draw pass.
fn scale_piece(
    rgba: &[u8],
    stride: usize,
    piece: [u32; 4],
    factor: usize,
    filter: ArtFilter,
) -> Option<Vec<u8>> {
    let [_, _, width, height] = piece.map(|value| value as usize);
    if width == 0 || height == 0 {
        return None;
    }
    let pixels = piece_pixels(rgba, stride, piece);
    if factor == 1 {
        let mut result = pixels.clone();
        sharpen(&pixels, &mut result, width, 0.64);
        return Some(result);
    }
    // xBR follows clean outlines well. The painted pictures need more of
    // the cubic sample to retain fine texture and slightly more contrast.
    let (edge_weight, gain) = match filter {
        ArtFilter::Frame => (0.78, 0.33),
        ArtFilter::Cameo => (0.46, 0.59),
        ArtFilter::HdPack => {
            return Some(
                hd_picture(&pixels, width, height, factor)
                    .unwrap_or_else(|| hd_fallback(&pixels, width, height, factor)),
            );
        }
    };
    let image = image::RgbaImage::from_raw(width as u32, height as u32, pixels)?;
    let mut blended = image::imageops::resize(
        &image,
        (width * factor) as u32,
        (height * factor) as u32,
        image::imageops::FilterType::CatmullRom,
    )
    .into_raw();
    let mut result = xbr::scale(image.as_raw(), width, height, factor);
    for (sample, &edge) in blended.iter_mut().zip(&result) {
        let value = f32::from(*sample);
        *sample = (value + (f32::from(edge) - value) * edge_weight).round() as u8;
    }
    // Reuse xBR's allocation, whose alpha already matches each source pixel.
    sharpen(&blended, &mut result, width * factor, gain);
    Some(result)
}

/// Restore fine detail without bright fringes. Apply the same luminance
/// change to all three channels, fading it at high-contrast boundaries.
/// A transparent or missing neighbour contributes the centre colour.
fn sharpen(src: &[u8], dst: &mut [u8], width: usize, gain: f32) {
    let stride = width * 4;
    let luma = |i: usize| {
        f32::from(src[i]) * 0.25 + f32::from(src[i + 1]) * 0.625 + f32::from(src[i + 2]) * 0.125
    };
    for (index, out) in dst.chunks_exact_mut(4).enumerate() {
        let i = index * 4;
        if src[i + 3] == 0 {
            out[..3].copy_from_slice(&src[i..i + 3]);
            continue;
        }
        let mid = luma(i);
        let mut lo = mid;
        let mut hi = mid;
        let mut sum = 0.0;
        let x = index % width;
        let neighbours = [
            i.checked_sub(stride),
            (x > 0).then(|| i - 4),
            (x + 1 < width).then_some(i + 4),
            (i + stride < src.len()).then_some(i + stride),
        ];
        for neighbour in neighbours {
            let value = neighbour.filter(|&j| src[j + 3] != 0).map_or(mid, luma);
            lo = lo.min(value);
            hi = hi.max(value);
            sum += value;
        }
        let range = hi - lo;
        let margin = (range * 0.10).min(9.0);
        let boost = (mid - sum * 0.25) * gain / (1.0 + range * 0.006);
        let delta = boost
            .clamp(lo - margin - mid, hi + margin - mid)
            .clamp(-19.0, 19.0);
        for c in 0..3 {
            out[c] = (f32::from(src[i + c]) + delta).round() as u8;
        }
    }
}

fn hd_fallback(pixels: &[u8], width: usize, height: usize, factor: usize) -> Vec<u8> {
    let mut scaled = xbr::scale(pixels, width, height, factor);
    let row = width * factor;
    for (index, pixel) in scaled.chunks_exact_mut(4).enumerate() {
        let [column, line] = [index % row / factor, index / row / factor];
        let source = &pixels[(line * width + column) * 4..][..3];
        for (channel, &own) in pixel.iter_mut().zip(source) {
            let mixed = u16::from(own) * 6 + u16::from(*channel) * 4;
            *channel = ((mixed + 5) / 10) as u8;
        }
    }
    scaled
}

fn piece_pixels(rgba: &[u8], stride: usize, piece: [u32; 4]) -> Vec<u8> {
    let [x, y, width, height] = piece.map(|value| value as usize);
    let mut pixels = Vec::with_capacity(width * height * 4);
    for row in y..y + height {
        pixels.extend_from_slice(&rgba[(row * stride + x) * 4..][..width * 4]);
    }
    pixels
}

/// The HD art picture of a piece at `factor`: the pack's 4x picture,
/// resampled, alpha kept as the piece's own (blocks), or None.
fn hd_picture(pixels: &[u8], width: usize, height: usize, factor: usize) -> Option<Vec<u8>> {
    let hash = crate::render::hd_art::frame_hash(width as u32, height as u32, pixels);
    let path = crate::render::hd_art::pack_subdir("sidebar")?.join(format!("{hash:016x}.png"));
    let size = [width as u32 * 4, height as u32 * 4];
    let picture = image::RgbaImage::from_raw(
        size[0],
        size[1],
        crate::render::hd_loader::read_picture(&path, size)?,
    )?;
    let picture = if factor == 4 {
        picture
    } else {
        image::imageops::resize(
            &picture,
            (width * factor) as u32,
            (height * factor) as u32,
            image::imageops::FilterType::Lanczos3,
        )
    };
    let mut out = picture.into_raw();
    let row = width * factor;
    for (index, pixel) in out.chunks_exact_mut(4).enumerate() {
        let [column, line] = [index % row / factor, index / row / factor];
        pixel[3] = pixels[(line * width + column) * 4 + 3];
    }
    Some(out)
}

/// `VERA20K_HD_DUMP_SIDEBAR`: write each piece the pack lacks.
fn dump_pieces(rgba: &[u8], stride: usize, pieces: &[[u32; 4]]) {
    let Some(dump) = std::env::var_os("VERA20K_HD_DUMP_SIDEBAR").map(std::path::PathBuf::from)
    else {
        return;
    };
    let pack = crate::render::hd_art::pack_subdir("sidebar");
    let _ = std::fs::create_dir_all(&dump);
    for &piece in pieces {
        let [width, height] = [piece[2], piece[3]];
        if width == 0 || height == 0 {
            continue;
        }
        let pixels = piece_pixels(rgba, stride, piece);
        let name = format!(
            "{:016x}",
            crate::render::hd_art::frame_hash(width, height, &pixels)
        );
        if pack.as_ref().is_some_and(|pack| {
            crate::render::hd_loader::resolve(&pack.join(format!("{name}.png"))).is_some()
        }) {
            continue;
        }
        let mut bytes = Vec::with_capacity(4 + pixels.len());
        bytes.extend_from_slice(&(width as u16).to_le_bytes());
        bytes.extend_from_slice(&(height as u16).to_le_bytes());
        bytes.extend_from_slice(&pixels);
        let _ = std::fs::write(dump.join(format!("{name}.rgba")), bytes);
    }
}

/// A [`SmoothSource`] scaled for the sidebar's draw scale.
pub struct SmoothCopy {
    scale: u32,
    /// Whether it was made with the HD art pictures ([`follow_scale`]'s
    /// `hd_art`): switching them on or off makes it again.
    hd: bool,
    /// None when the copy would not fit a texture or xBR has no factor of
    /// the scale: the sidebar then draws the source's own pixels.
    texture: Option<BatchTexture>,
}

impl SmoothCopy {
    pub fn texture(&self) -> Option<&BatchTexture> {
        self.texture.as_ref()
    }
}

/// Keep `copy` at `scale`: build it when the scale or the HD pictures' state
/// changes, drop it for None. `hd_art` is whether HD art is on this frame
/// (`app::state::hd_art_on`): the copy then takes the pack's pictures.
pub fn follow_scale(
    copy: &mut Option<SmoothCopy>,
    source: &SmoothSource,
    scale: Option<u32>,
    hd_art: bool,
    gpu: &GpuContext,
    batch: &BatchRenderer,
) {
    let Some(scale) = scale else {
        *copy = None;
        return;
    };
    if copy
        .as_ref()
        .is_some_and(|copy| copy.scale == scale && copy.hd == hd_art)
    {
        return;
    }
    let [width, height] = source.size.map(|value| value.saturating_mul(scale));
    let limit = gpu.device().limits().max_texture_dimension_2d;
    let texture = if width > limit || height > limit {
        log::warn!("Smooth sidebar: a {width}x{height} copy exceeds the {limit} px texture limit");
        None
    } else {
        let started = crate::util::time::Instant::now();
        let texture = source
            .upscale(scale, hd_art)
            .map(|rgba| batch.create_texture(gpu, &rgba, width, height));
        match texture {
            Some(_) => log::info!(
                "Smooth sidebar: {width}x{height} copy at {scale}x in {} ms",
                started.elapsed().as_millis()
            ),
            None => {
                log::info!("Smooth sidebar: xBR has no factor of {scale}x; keeping the pixels")
            }
        }
        texture
    };
    *copy = Some(SmoothCopy {
        scale,
        hd: hd_art,
        texture,
    });
}

/// The pieces of a chrome atlas that the sidebar's surfaces draw, packed on
/// their own: with the pause menu's backgrounds a scaled copy of the atlas
/// would be too tall for a texture.
pub struct SidebarPieces {
    source: SmoothSource,
    atlas_size: [f32; 2],
    /// Each piece's rectangle in the atlas, by its index in the source.
    in_atlas: Vec<[u32; 4]>,
    /// Each piece's first atlas row, rising, with its index.
    rows: Vec<(u32, usize)>,
}

impl SidebarPieces {
    /// Pack `pieces`, `[x, y, width, height]` rectangles of the atlas `rgba`
    /// laid on shelves (`sidebar_chrome::plan_chrome_shelves`: those that
    /// share a row start on the same one), with `padding` clear pixels between
    /// them.
    pub fn gather(
        rgba: &[u8],
        atlas_size: [u32; 2],
        pieces: &[[u32; 4]],
        padding: u32,
        max_dim: u32,
    ) -> Self {
        let sizes: Vec<[u32; 2]> = pieces.iter().map(|&[_, _, w, h]| [w, h]).collect();
        let plan = crate::render::atlas_growth::plan_initial_shelves(
            &sizes,
            crate::render::atlas_growth::InitialShelfPolicy {
                padding,
                max_dim,
                split_pages: false,
            },
        );
        let size = [plan.width, plan.single_page_height()];
        let mut packed = vec![0; size[0] as usize * size[1] as usize * 4];
        let mut placed = Vec::with_capacity(plan.placements.len());
        let mut in_atlas = Vec::with_capacity(plan.placements.len());
        let mut rows = Vec::with_capacity(plan.placements.len());
        for placement in &plan.placements {
            let [x, y, width, height] = pieces[placement.index];
            let [px, py] = placement.origin;
            for line in 0..height as usize {
                let from = ((y as usize + line) * atlas_size[0] as usize + x as usize) * 4;
                let to = ((py as usize + line) * size[0] as usize + px as usize) * 4;
                let len = width as usize * 4;
                packed[to..to + len].copy_from_slice(&rgba[from..from + len]);
            }
            rows.push((y, placed.len()));
            placed.push([px, py, width, height]);
            in_atlas.push(pieces[placement.index]);
        }
        rows.sort_unstable();
        Self {
            source: SmoothSource::new(packed, size, placed),
            atlas_size: atlas_size.map(|value| value as f32),
            in_atlas,
            rows,
        }
    }

    pub fn source(&self) -> &SmoothSource {
        &self.source
    }

    /// Point `instances`, drawn from the atlas, at the same pixels of a copy
    /// of these pieces. False, leaving them unchanged, when one draws a piece
    /// that is not here.
    pub fn retarget(&self, instances: &mut [SpriteInstance]) -> bool {
        let Some(targets) = instances
            .iter()
            .map(|instance| self.retargeted(instance))
            .collect::<Option<Vec<_>>>()
        else {
            return false;
        };
        for (instance, (uv_origin, uv_size)) in instances.iter_mut().zip(targets) {
            instance.uv_origin = uv_origin;
            instance.uv_size = uv_size;
        }
        true
    }

    fn retargeted(&self, instance: &SpriteInstance) -> Option<([f32; 2], [f32; 2])> {
        let [atlas_width, atlas_height] = self.atlas_size;
        let [width, height] = self.source.size.map(|value| value as f32);
        // The atlas texels the instance spans; its middle names the piece.
        let origin = [
            instance.uv_origin[0] * atlas_width,
            instance.uv_origin[1] * atlas_height,
        ];
        let size = [
            instance.uv_size[0] * atlas_width,
            instance.uv_size[1] * atlas_height,
        ];
        let middle = [origin[0] + size[0] / 2.0, origin[1] + size[1] / 2.0];
        let after = self
            .rows
            .partition_point(|&(row, _)| row as f32 <= middle[1]);
        // The pieces of one shelf start on one row, side by side.
        let started = &self.rows[..after];
        let shelf_row = started.last()?.0;
        let index = started
            .iter()
            .rev()
            .take_while(|(row, _)| *row == shelf_row)
            .map(|&(_, index)| index)
            .find(|&index| {
                let [x, y, width, height] = self.in_atlas[index].map(|value| value as f32);
                (x..x + width).contains(&middle[0]) && (y..y + height).contains(&middle[1])
            })?;
        let [ax, ay, _, _] = self.in_atlas[index].map(|value| value as f32);
        let [px, py, _, _] = self.source.pieces[index].map(|value| value as f32);
        Some((
            [
                (px + origin[0] - ax) / width,
                (py + origin[1] - ay) / height,
            ],
            [size[0] / width, size[1] / height],
        ))
    }
}

#[cfg(all(test, tests_render_s_z))]
#[path = "sidebar_smoothing_tests.rs"]
mod tests;
