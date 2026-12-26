//! VERA's HD art: what an SHP frame's HD picture becomes on its HD page.
//!
//! VERA-only presentation (docs/en/hd-art.md). An SHP frame's outline is a
//! staircase of whole pixels, and which of its pixels take the owner's colour
//! is as coarse. A picture of twice its size keeps neither: [`compose`] gives
//! every texel of it its own palette index and its own cover, both worked out
//! from the 1x frame, so any pack gains by it.
//!
//! - The outline ([`smooth_cover`]) is the smoothest line that still has the
//!   middle of every 1x pixel on its own side: a slope drawn in steps becomes
//!   a slope, and a mast one pixel wide stays a mast. Texels it runs through
//!   are partly covered.
//! - A texel beside a border between the owner's colour and other colours
//!   belongs to whichever its picture shows there. In a palette without the
//!   owner's colours (ANIM.PAL's 16 to 31 are colours like its others) there
//!   is no such border ([`Reference::owned`]).
//!
//! `sprite_source.wgsl` `shp_hd_texel` reads the result.

/// Clear 1x pixels put round a frame while its outline is smoothed, so a
/// sprite that fills its rectangle has an outside there too.
const PAD: usize = 3;

/// Smoothing rounds. More straighten longer steps; past this many the change
/// is under a tenth of a texel on the retail art.
const ROUNDS: usize = 14;

/// How far on its own side of the outline each 1x pixel's middle is kept, of
/// the field's 0.5 far from it.
const KEEP: f32 = 0.06;

/// The least slope of the smoothed field taken for an edge's, so flat places
/// (a lone pixel's middle) divide by something.
const LEAST_SLOPE: f32 = 0.02;

/// The palette indices that take the owner's colour, in a palette whose entries
/// there are the owner's ramp ([`Reference::owned`]).
pub(super) const HOUSE: std::ops::Range<u8> = 16..32;

/// How much closer to the owner's ramp a picture's colour must be before a
/// texel of another colour joins the owner's, and the other way round.
const JOIN_HOUSE: f32 = 25.0;
const LEAVE_HOUSE: f32 = 10.0;

/// The most of the reference ramp's hue a texel beside the owner's colour may
/// have beyond its own palette colour: an upscaler bleeds the reference's red
/// over the border, and a blue player's units would keep it.
const BLEED: f32 = 24.0;

/// How far, in texels, the picture of a texel past the frame's 1x pixels is
/// looked for: the smooth outline runs at most one past them, and filtering
/// reaches one more.
const REACH: i32 = 3;

/// One SHP frame on its HD page, a plane of twice its size each.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HdFrame {
    /// Palette index of each texel; 0 where nothing is near.
    pub indices: Vec<u8>,
    /// RGBA of each texel. Alpha is its cover. The colour is the picture's as
    /// it differs from the reference palette at the texel's index: for the
    /// owner's colours the ratio of its brightest channel to the reference's,
    /// over 2.5; otherwise the difference, halved around 128.
    pub texels: Vec<u8>,
}

impl HdFrame {
    /// The frame of `size` 1x pixels as it goes up to its page: its index
    /// plane, then its colours, each with a clear texel round it.
    pub fn pack(&self, size: [u32; 2]) -> Vec<u8> {
        let mut packed = with_border(&self.indices, size, 1);
        packed.append(&mut with_border(&self.texels, size, 4));
        packed
    }
}

/// A shadow frame (`indices`, `size` 1x pixels) as it goes up to its page: the
/// cover of its smooth outline alone, with a clear texel round it.
pub fn pack_shadow(indices: &[u8], size: [u32; 2]) -> Vec<u8> {
    let mask: Vec<bool> = indices.iter().map(|&index| index != 0).collect();
    with_border(
        &smooth_cover(&mask, size.map(|side| side as usize)),
        size,
        1,
    )
}

/// `plane`, twice `size` with `bytes` a texel, and a clear texel round it:
/// filtering reads that far, and another frame may have lain there.
fn with_border(plane: &[u8], size: [u32; 2], bytes: usize) -> Vec<u8> {
    let [width, height] = size.map(|side| 2 * side as usize);
    let across = (width + 2) * bytes;
    let mut bordered = vec![0u8; across * (height + 2)];
    if width > 0 {
        let rows = plane.chunks_exact(width * bytes);
        for (row, out) in rows.zip(bordered.chunks_exact_mut(across).skip(1)) {
            out[bytes..bytes + row.len()].copy_from_slice(row);
        }
    }
    bordered
}

/// `field` (`width` across) averaged with its neighbours, 1-2-1 both ways;
/// past the sides it repeats.
fn soften(field: &mut [f32], scratch: &mut [f32], width: usize) {
    for (row, out) in field
        .chunks_exact(width)
        .zip(scratch.chunks_exact_mut(width))
    {
        out[0] = 0.25 * (3.0 * row[0] + row[1]);
        out[width - 1] = 0.25 * (row[width - 2] + 3.0 * row[width - 1]);
        for (at, three) in row.windows(3).enumerate() {
            out[at + 1] = 0.25 * (three[0] + 2.0 * three[1] + three[2]);
        }
    }
    let height = field.len() / width;
    for (y, out) in field.chunks_exact_mut(width).enumerate() {
        let row = |y: usize| &scratch[y * width..(y + 1) * width];
        let (above, here, below) = (
            row(y.saturating_sub(1)),
            row(y),
            row((y + 1).min(height - 1)),
        );
        for (x, texel) in out.iter_mut().enumerate() {
            *texel = 0.25 * (above[x] + 2.0 * here[x] + below[x]);
        }
    }
}

/// How much of each 2x texel the smooth outline of `mask` (`size` 1x pixels,
/// true where the frame has one) covers, 0 to 255.
pub fn smooth_cover(mask: &[bool], [width, height]: [usize; 2]) -> Vec<u8> {
    let mut cover = vec![0u8; width * height * 4];
    if width == 0 || height == 0 || mask.len() != width * height {
        return cover;
    }
    let (across, down) = (width + 2 * PAD, height + 2 * PAD);
    let mut side = vec![-1.0f32; across * down];
    for y in 0..height {
        for x in 0..width {
            if mask[y * width + x] {
                side[(y + PAD) * across + x + PAD] = 1.0;
            }
        }
    }
    let fine = across * 2;
    let mut field: Vec<f32> = (0..fine * down * 2)
        .map(|at| 0.5 * side[(at / fine / 2) * across + (at % fine) / 2])
        .collect();
    let mut scratch = vec![0.0f32; field.len()];
    for _ in 0..ROUNDS {
        soften(&mut field, &mut scratch, fine);
        for y in 0..down {
            let (top, bottom) = field[2 * y * fine..(2 * y + 2) * fine].split_at_mut(fine);
            for ((own, upper), lower) in side[y * across..(y + 1) * across]
                .iter()
                .zip(top.chunks_exact_mut(2))
                .zip(bottom.chunks_exact_mut(2))
            {
                let middle = 0.25 * (upper[0] + upper[1] + lower[0] + lower[1]);
                let push = own * (KEEP - middle * own).max(0.0);
                for texel in upper.iter_mut().chain(lower) {
                    *texel += push;
                }
            }
        }
    }
    soften(&mut field, &mut scratch, fine);
    for y in 0..height * 2 {
        for x in 0..width * 2 {
            let at = (y + 2 * PAD) * fine + x + 2 * PAD;
            let slope = f32::hypot(
                field[at + 1] - field[at - 1],
                field[at + fine] - field[at - fine],
            ) * 0.5;
            let part = field[at] / slope.max(LEAST_SLOPE) + 0.5;
            cover[y * width * 2 + x] = (part.clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    }
    keep_sides(&mut cover, mask, width);
    cover
}

/// Give every pixel of `mask` at least half of its four texels' `cover`, and
/// every other one less than half, so the frame cut at half a cover at 1x is
/// the 1x frame. The outline is nearly always there by itself.
fn keep_sides(cover: &mut [u8], mask: &[bool], width: usize) {
    const HALF: u32 = 2 * 255;
    for (at, &on) in mask.iter().enumerate() {
        let corner = (at / width) * width * 4 + (at % width) * 2;
        let four = [
            corner,
            corner + 1,
            corner + width * 2,
            corner + width * 2 + 1,
        ];
        let sum: u32 = four.iter().map(|&texel| u32::from(cover[texel])).sum();
        if on && sum <= HALF {
            let room = 4 * 255 - sum;
            for texel in four {
                let free = 255 - u32::from(cover[texel]);
                cover[texel] += (free * (HALF + 4 - sum)).div_ceil(room).min(free) as u8;
            }
        } else if !on && sum >= HALF {
            for texel in four {
                cover[texel] = (u32::from(cover[texel]) * (HALF - 4) / sum) as u8;
            }
        }
    }
}

pub(super) fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    (0..3).map(|c| (a[c] - b[c]).powi(2)).sum::<f32>().sqrt()
}

/// The pack's reference palette, as the composition asks for it.
struct Reference<'a> {
    rgba: &'a [u8],
    /// The hue of the owner's ramp: the way its brightest entry leaves grey.
    hue: [f32; 3],
    /// Whether [`HOUSE`] is the owner's ramp: each entry darker than the last.
    owned: bool,
    /// The index a texel of each index goes up with: its own, but for those of
    /// [`HOUSE`] in a palette without the ramp the closest other colour, since
    /// the shader takes them for the owner's.
    stand_ins: [u8; 256],
}

impl<'a> Reference<'a> {
    fn new(rgba: &'a [u8]) -> Self {
        let mut reference = Self {
            rgba,
            hue: [0.0; 3],
            owned: true,
            stand_ins: std::array::from_fn(|index| index as u8),
        };
        reference.owned = HOUSE
            .zip(HOUSE.skip(1))
            .all(|(a, b)| reference.peak(a) > reference.peak(b));
        if !reference.owned {
            for index in HOUSE {
                let colour = reference.colour(index);
                let far = |other: &u8| distance(colour, reference.colour(*other));
                let closest = (1..=255)
                    .filter(|other| !HOUSE.contains(other))
                    .min_by(|a, b| far(a).total_cmp(&far(b)));
                reference.stand_ins[usize::from(index)] = closest.unwrap_or(index);
            }
        }
        let bright = reference.colour(HOUSE.start);
        let grey = bright.iter().sum::<f32>() / 3.0;
        let away = bright.map(|c| c - grey);
        let length = distance(away, [0.0; 3]).max(1.0);
        reference.hue = away.map(|c| c / length);
        reference
    }

    fn colour(&self, index: u8) -> [f32; 3] {
        let at = usize::from(index) * 4;
        std::array::from_fn(|c| f32::from(self.rgba[at + c]))
    }

    fn peak(&self, index: u8) -> f32 {
        self.colour(index).into_iter().fold(5.1, f32::max)
    }

    /// How far `colour` is from the owner's ramp, taken as a line through its
    /// entries.
    fn from_ramp(&self, colour: [f32; 3]) -> f32 {
        HOUSE
            .zip(HOUSE.skip(1))
            .map(|(a, b)| {
                let (a, b) = (self.colour(a), self.colour(b));
                let along: [f32; 3] = std::array::from_fn(|c| b[c] - a[c]);
                let length = along.iter().map(|v| v * v).sum::<f32>().max(1.0);
                let t = ((0..3).map(|c| (colour[c] - a[c]) * along[c]).sum::<f32>() / length)
                    .clamp(0.0, 1.0);
                distance(colour, std::array::from_fn(|c| a[c] + t * along[c]))
            })
            .fold(f32::MAX, f32::min)
    }
}

/// The colour [`HdFrame::texels`] holds for `colour` at a texel of `index`.
fn stored(index: u8, colour: [f32; 3], reference: &Reference) -> [u8; 3] {
    if HOUSE.contains(&index) {
        let peak = colour.into_iter().fold(0.0, f32::max);
        let ratio = (peak / reference.peak(index)).clamp(0.0, 2.5);
        return [(ratio / 2.5 * 255.0).round() as u8; 3];
    }
    let own = reference.colour(index);
    std::array::from_fn(|c| {
        (128.0 + (colour[c] - own[c]) / 2.0)
            .round()
            .clamp(0.0, 255.0) as u8
    })
}

/// One frame's planes while they are put together.
struct Frame<'a> {
    indices: &'a [u8],
    size: [i32; 2],
    art: Option<&'a [u8]>,
    reference: Reference<'a>,
}

impl Frame<'_> {
    /// The 1x index at `x`, `y`; 0 outside the frame.
    fn index(&self, x: i32, y: i32) -> u8 {
        let [width, height] = self.size;
        if (0..width).contains(&x) && (0..height).contains(&y) {
            self.indices[(y * width + x) as usize]
        } else {
            0
        }
    }

    /// The nearest texel to `x`, `y` on a 1x pixel of the frame, itself among
    /// them; None when none is within [`REACH`].
    fn nearest(&self, x: i32, y: i32) -> Option<[i32; 2]> {
        let on_frame = |x: i32, y: i32| self.index(x.div_euclid(2), y.div_euclid(2)) != 0;
        if on_frame(x, y) {
            return Some([x, y]);
        }
        let mut best = None;
        for dy in -REACH..=REACH {
            for dx in -REACH..=REACH {
                let far = dx * dx + dy * dy;
                if best.is_none_or(|(least, _)| far < least) && on_frame(x + dx, y + dy) {
                    best = Some((far, [x + dx, y + dy]));
                }
            }
        }
        best.map(|(_, at)| at)
    }

    /// The index and colour of the texel `x`, `y`, which lies on the frame.
    fn texel(&self, x: i32, y: i32) -> (u8, [f32; 3]) {
        let (px, py) = (x / 2, y / 2);
        let own = self.index(px, py);
        let at = ((y * self.size[0] * 2 + x) * 4) as usize;
        let mut colour = self.reference.colour(own);
        let Some(&[r, g, b, _]) = self
            .art
            .and_then(|art| art[at..].first_chunk::<4>())
            .filter(|texel| texel[3] >= 128)
        else {
            return (own, colour);
        };
        colour = super::hd_art::debug_tint([r, g, b], super::hd_art::SHP_DEBUG).map(f32::from);
        // The 1x pixels this texel touches: a border between the owner's
        // colour and others may run through its own pixel on that side.
        let (sx, sy) = ((x & 1) * 2 - 1, (y & 1) * 2 - 1);
        let beside = [
            self.index(px + sx, py),
            self.index(px, py + sy),
            self.index(px + sx, py + sy),
        ];
        let at_house = HOUSE.contains(&own);
        if !self.reference.owned
            || !beside
                .iter()
                .any(|&index| index != 0 && HOUSE.contains(&index) != at_house)
        {
            return (own, colour);
        }
        let closest = |house: bool| {
            [own, beside[0], beside[1], beside[2]]
                .into_iter()
                .filter(|&index| index != 0 && HOUSE.contains(&index) == house)
                .map(|index| (distance(colour, self.reference.colour(index)), index))
                .min_by(|a, b| a.0.total_cmp(&b.0))
        };
        let (Some((_, house)), Some((other_far, other))) = (closest(true), closest(false)) else {
            return (own, colour);
        };
        let ramp_far = self.reference.from_ramp(colour);
        let takes_house = if at_house {
            other_far + LEAVE_HOUSE >= ramp_far
        } else {
            ramp_far + JOIN_HOUSE < other_far
        };
        if takes_house {
            return (if at_house { own } else { house }, colour);
        }
        let index = if at_house { other } else { own };
        let entry = self.reference.colour(index);
        let bleed = (0..3)
            .map(|c| (colour[c] - entry[c]) * self.reference.hue[c])
            .sum::<f32>()
            - BLEED;
        if bleed > 0.0 {
            for c in 0..3 {
                colour[c] = (colour[c] - bleed * self.reference.hue[c]).clamp(0.0, 255.0);
            }
        }
        (index, colour)
    }
}

/// `indices` (`size`, a frame's 1x palette indices) and `art` (its pack
/// picture, twice `size`, RGB in the pack's `reference` palette, alpha for
/// coverage) as the frame's HD page holds them. A picture that leaves part of
/// the frame uncovered, or none of the right size, shows the 1x colours there.
pub fn compose(indices: &[u8], size: [u32; 2], art: Option<&[u8]>, reference: &[u8]) -> HdFrame {
    let [width, height] = size.map(|side| side as usize);
    let texels = width * height * 4;
    let mut frame = HdFrame {
        indices: vec![0; texels],
        texels: vec![0; texels * 4],
    };
    if texels == 0 || indices.len() * 4 != texels || reference.len() < 1024 {
        return frame;
    }
    let mask: Vec<bool> = indices.iter().map(|&index| index != 0).collect();
    let cover = smooth_cover(&mask, [width, height]);
    let source = Frame {
        indices,
        size: [width as i32, height as i32],
        art: art.filter(|art| art.len() == texels * 4),
        reference: Reference::new(reference),
    };
    let across = width * 2;
    // Filtering a covered texel's neighbour lights it by its own index.
    let near_cover = |x: usize, y: usize| {
        (y.saturating_sub(1)..(y + 2).min(height * 2)).any(|y| {
            cover[y * across + x.saturating_sub(1)..y * across + (x + 2).min(across)]
                .iter()
                .any(|&cover| cover != 0)
        })
    };
    for y in 0..height * 2 {
        for x in 0..across {
            if !near_cover(x, y) {
                continue;
            }
            let Some([nx, ny]) = source.nearest(x as i32, y as i32) else {
                continue;
            };
            let (index, colour) = source.texel(nx, ny);
            let index = source.reference.stand_ins[usize::from(index)];
            let at = y * across + x;
            let [r, g, b] = stored(index, colour, &source.reference);
            frame.indices[at] = index;
            frame.texels[at * 4..at * 4 + 4].copy_from_slice(&[r, g, b, cover[at]]);
        }
    }
    frame
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;

    /// Index 5 a blue, 20 a red of the owner's ramp (index 16 the brightest),
    /// 7 a red of its own.
    fn reference() -> Vec<u8> {
        let mut reference = vec![0u8; 1024];
        reference[5 * 4..5 * 4 + 4].copy_from_slice(&[40, 80, 120, 255]);
        reference[7 * 4..7 * 4 + 4].copy_from_slice(&[180, 60, 50, 255]);
        for step in 0..16u8 {
            let at = (16 + usize::from(step)) * 4;
            reference[at..at + 4].copy_from_slice(&[250 - step * 15, 0, 0, 255]);
        }
        reference
    }

    /// A picture `size` 1x pixels large whose 2x texel `x`, `y` is `at(x, y)`.
    fn picture(size: [u32; 2], at: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
        (0..size[1] * 2)
            .flat_map(|y| (0..size[0] * 2).map(move |x| (x, y)))
            .flat_map(|(x, y)| at(x, y))
            .collect()
    }

    /// Each 1x pixel's mean cover over its four texels.
    fn means(cover: &[u8], width: usize) -> Vec<f32> {
        (0..cover.len() / 4)
            .map(|at| {
                let corner = (at / width) * width * 4 + (at % width) * 2;
                [
                    corner,
                    corner + 1,
                    corner + width * 2,
                    corner + width * 2 + 1,
                ]
                .iter()
                .map(|&texel| f32::from(cover[texel]) / 255.0)
                .sum::<f32>()
                    / 4.0
            })
            .collect()
    }

    /// Whatever the 1x silhouette, at 1x half a cover cuts out the same one:
    /// the sprite neither loses a mast one pixel wide nor grows.
    #[test]
    fn the_smooth_outline_keeps_every_1x_pixel_on_its_side() {
        let (width, height) = (31, 23);
        let mut seed = 0x2545_f491u32;
        let mut noise = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed
        };
        let slope: Vec<bool> = (0..width * height)
            .map(|at| 3 * (at % width) > 4 * (at / width))
            .collect();
        let masts: Vec<bool> = (0..width * height)
            .map(|at| at % width % 5 == 2 || at / width == 11 || at % (width + 1) == 0)
            .collect();
        let specks: Vec<bool> = (0..width * height).map(|_| noise() % 3 == 0).collect();
        for mask in [slope, masts, specks, vec![true; width * height]] {
            let cover = smooth_cover(&mask, [width, height]);
            for (at, (&on, mean)) in mask.iter().zip(means(&cover, width)).enumerate() {
                assert_eq!(on, mean >= 0.5, "pixel {at}: mean cover {mean}");
            }
        }
    }

    /// A slope drawn in steps becomes one: along its middle the outline keeps
    /// within a third of a texel of the straight line it steps along.
    #[test]
    fn a_stepped_slope_becomes_straight() {
        let side = 40;
        // Two across, one down.
        let mask: Vec<bool> = (0..side * side)
            .map(|at| at % side < 2 * (at / side))
            .collect();
        let cover = smooth_cover(&mask, [side, side]);
        let edges: Vec<f32> = (12..28)
            .map(|y| {
                let row = &cover[y * side * 2..(y + 1) * side * 2];
                row.iter().map(|&cover| f32::from(cover) / 255.0).sum()
            })
            .collect();
        for pair in edges.windows(2) {
            assert!((pair[1] - pair[0] - 2.0).abs() < 0.4, "{edges:?}");
        }
    }

    /// A texel whose picture shows the reference's own colour stores no
    /// difference (128, or a ratio of 1 for the owner's colours), one whose
    /// picture leaves it uncovered the same, and one outside the frame stays
    /// clear.
    #[test]
    fn a_picture_like_the_reference_stores_no_difference() {
        let (reference, size) = (reference(), [6, 20]);
        let indices: Vec<u8> = (0..120)
            .map(|at| match at % 6 {
                0 => 0,
                1..=3 => 5,
                _ => 20,
            })
            .collect();
        let like = picture(size, |x, _| {
            let index = usize::from(indices[(x / 2) as usize]);
            reference[index * 4..index * 4 + 4].try_into().unwrap()
        });
        let bare = picture(size, |_, _| [9, 9, 9, 0]);
        for art in [Some(like.as_slice()), Some(bare.as_slice()), None] {
            let frame = compose(&indices, size, art, &reference);
            // A middle row, clear of the rounded corners.
            for x in 0..12usize {
                let at = 20 * 12 + x;
                let texel = &frame.texels[at * 4..at * 4 + 4];
                match x {
                    0 => assert_eq!(texel[3], 0),
                    1 => assert!(texel[3] < 3, "just past the edge: {texel:?}"),
                    2 => assert!(texel[3] > 252, "just inside it: {texel:?}"),
                    3..=7 => {
                        assert_eq!((frame.indices[at], texel), (5, &[128, 128, 128, 255][..]));
                    }
                    8..=10 => {
                        assert_eq!((frame.indices[at], texel), (20, &[102, 102, 102, 255][..]));
                    }
                    _ => assert_eq!((frame.indices[at], &texel[..3]), (20, &[102; 3][..])),
                }
            }
        }
    }

    /// Where the owner's colour meets another, each texel takes the side its
    /// picture shows; elsewhere the 1x index decides, whatever the picture.
    #[test]
    fn a_house_border_follows_the_picture() {
        let (reference, size) = (reference(), [6, 4]);
        // Three columns blue, three the owner's.
        let indices: Vec<u8> = (0..24).map(|at| if at % 6 < 3 { 5 } else { 20 }).collect();
        // The picture's border lies one texel further right.
        let art = picture(size, |x, _| {
            if x < 7 {
                [40, 80, 120, 255]
            } else {
                [190, 0, 0, 255]
            }
        });
        let frame = compose(&indices, size, Some(&art), &reference);
        let row = &frame.indices[3 * 12..4 * 12];
        assert_eq!(row, [5, 5, 5, 5, 5, 5, 5, 20, 20, 20, 20, 20]);
        // A red of the unit's own away from any border stays its own.
        let own = compose(&[7; 24], size, Some(&vec![200; 384]), &reference);
        assert!(own.indices.iter().all(|&index| index == 7));
    }

    /// In a palette whose 16 to 31 are colours like the others (an effect's),
    /// they are no owner's: such a texel goes up with the closest other index,
    /// still in its picture's colour, or its own where no picture covers it.
    #[test]
    fn a_palette_without_the_owners_ramp_keeps_its_colours() {
        let (mut reference, size) = (reference(), [4, 4]);
        reference[20 * 4..20 * 4 + 4].copy_from_slice(&[60, 90, 130, 255]);
        reference[16 * 4..16 * 4 + 4].copy_from_slice(&[200, 210, 90, 255]);
        reference[31 * 4..31 * 4 + 4].copy_from_slice(&[255, 255, 255, 255]);
        let art = picture(size, |x, _| if x < 4 { [90, 70, 110, 255] } else { [0; 4] });
        let frame = compose(&[20; 16], size, Some(&art), &reference);
        for (at, &index) in frame.indices.iter().enumerate() {
            assert_eq!(index, 5);
            let shown: [i32; 3] = std::array::from_fn(|c| {
                i32::from(reference[5 * 4 + c]) + 2 * (i32::from(frame.texels[at * 4 + c]) - 128)
            });
            let own = if at % 8 < 4 {
                [90, 70, 110]
            } else {
                [60, 90, 130]
            };
            assert_eq!(shown, own, "texel {at}");
        }
    }

    /// A shadow frame has no picture: it is its smooth mask.
    #[test]
    fn a_mask_needs_no_picture() {
        let size = [8, 8];
        let indices: Vec<u8> = (0..64).map(|at| u8::from(at % 8 > at / 8)).collect();
        let frame = compose(&indices, size, None, &reference());
        let mask: Vec<bool> = indices.iter().map(|&index| index != 0).collect();
        let cover = smooth_cover(&mask, [8, 8]);
        for (at, &cover) in cover.iter().enumerate() {
            assert_eq!(frame.texels[at * 4 + 3], cover);
            assert!(cover == 0 || frame.indices[at] == 1);
        }
    }

    /// A frame goes up with a clear texel round each plane, a shadow as its
    /// cover alone.
    #[test]
    fn a_packed_frame_has_a_clear_rim() {
        let size = [5, 3];
        let indices: Vec<u8> = (0..15).map(|at| u8::from(at % 4 != 0)).collect();
        let frame = compose(&indices, size, None, &reference());
        let (packed, shadow) = (frame.pack(size), pack_shadow(&indices, size));
        let texels = 12 * 8;
        assert_eq!((packed.len(), shadow.len()), (texels * 5, texels));
        for y in 0..8 {
            for x in 0..12 {
                let at = y * 12 + x;
                let inside = (1..11).contains(&x) && (1..7).contains(&y);
                let (index, colour) = if inside {
                    let from = (y - 1) * 10 + x - 1;
                    (frame.indices[from], &frame.texels[from * 4..from * 4 + 4])
                } else {
                    (0, &[0; 4][..])
                };
                assert_eq!(packed[at], index);
                assert_eq!(&packed[texels + at * 4..texels + at * 4 + 4], colour);
                assert_eq!(shadow[at], colour[3]);
            }
        }
    }
}
