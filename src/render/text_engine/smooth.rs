//! Glyphs with smooth outlines, for text drawn larger than native while VERA's
//! HD art draws the interface.
//!
//! GAME.FNT's letters are pixels, 16 rows of them. Its Latin ones have
//! drawings ([`super::letters`]). For the others [`outline`] follows the edge
//! of a letter's pixels and draws what they stand for: a staircase becomes the
//! slope it steps along, a corner cut by one pixel a curve, and a stroke's end
//! or a corner whose sides are both two pixels or longer stays a corner.
//! Letters keep their size, weight and place, so a line of text does. The
//! bundled fonts' letters (Thai, Arabic) have outlines of their own. [`filled`]
//! then covers each window pixel by how much of it lies inside.

use std::collections::{BTreeMap, HashSet};

use super::pixels::inside;
use super::{RasterGlyph, letters};

/// A side of a staircase or of a rounded corner: at most this much of it goes
/// into the slope or the curve, in native pixels.
const REACH: f32 = 1.5;
/// The same for a side between two steps of one staircase, up to twice this
/// long: the slope runs through its middle.
const SLOPE_REACH: f32 = 3.0;
/// How far a curve bends from the straight line across its corner towards the
/// corner.
const BEND: f32 = 0.5;
/// Straight segments a curve is drawn with.
const CURVE_STEPS: u8 = 5;
/// Both sides of a corner this long, in native pixels: a corner of the letter.
const CORNER: i32 = 2;
/// Lines through each pixel row that [`filled`] measures the letter on.
const LINES: usize = 8;
/// How high above the baseline the flat tops of small Latin letters and of
/// capitals are, in native pixels.
const TOPS: [f32; 2] = [7.0, 9.0];

/// The smooth outline of a GAME.FNT glyph's `lit` pixels, `(column, row)` with
/// rows down from the baseline, as segments `[x0, y0, x1, y1]` with y up from
/// it: each stroke's drawing, or else its followed edge.
pub(super) fn letter(lit: &HashSet<(i32, i32)>) -> Vec<[f32; 4]> {
    let mut segments = Vec::new();
    for stroke in strokes(lit) {
        let drawn = letters::drawn(&stroke).or_else(|| {
            // A tail below the baseline (a cedilla, an ogonek) hangs from a
            // letter with a drawing of its own.
            let (tail, letter): (HashSet<_>, HashSet<_>) =
                stroke.iter().partition(|(_, row)| *row >= 0);
            let mut drawn = letters::drawn(&letter).filter(|_| !tail.is_empty())?;
            drawn.extend(outline(&tail));
            Some(drawn)
        });
        segments.extend(drawn.unwrap_or_else(|| outline(&stroke)));
    }
    segments
}

/// `lit` as its strokes: pixels that touch, at a corner too.
fn strokes(lit: &HashSet<(i32, i32)>) -> Vec<HashSet<(i32, i32)>> {
    let mut left = lit.clone();
    let mut strokes = Vec::new();
    while let Some(&start) = left.iter().min() {
        left.remove(&start);
        let (mut stroke, mut open) = (HashSet::from([start]), vec![start]);
        while let Some((x, y)) = open.pop() {
            for near in (-1..=1).flat_map(|dx| (-1..=1).map(move |dy| (x + dx, y + dy))) {
                if left.remove(&near) {
                    stroke.insert(near);
                    open.push(near);
                }
            }
        }
        strokes.push(stroke);
    }
    strokes
}

/// Move the flat tops of a Latin letter's `segments` (native pixels, y up from
/// the baseline) to whole window pixels, `scale` of them to a native one, where
/// its foot already stands: they draw as sharp as that. What lies between is
/// stretched evenly, by at most half a window pixel.
pub(super) fn sharpen_tops(segments: &mut [[f32; 4]], scale: f32) {
    let flat = |top: f32| {
        segments
            .iter()
            .any(|&[x0, y0, x1, y1]| y0 == top && y1 == top && x1 - x0 >= 1.0)
    };
    let mut places = vec![[0.0, 0.0]];
    let tops = TOPS.into_iter().filter(|&top| flat(top));
    places.extend(tops.map(|top| [top, (top * scale).round() / scale]));
    let place = |y: f32| {
        let above = places.partition_point(|&[from, _]| from < y);
        match (above.checked_sub(1).map(|at| places[at]), places.get(above)) {
            (Some([a, to_a]), Some([b, to_b])) => to_a + (y - a) * (to_b - to_a) / (b - a),
            (Some([last, to]), None) => y + to - last,
            (None, _) => y,
        }
    };
    for segment in segments {
        (segment[1], segment[3]) = (place(segment[1]), place(segment[3]));
    }
}

/// The edge of the `lit` pixels, `(column, row)` with rows down, followed
/// smoothly: segments `[x0, y0, x1, y1]` with y up from row 0's top edge.
fn outline(lit: &HashSet<(i32, i32)>) -> Vec<[f32; 4]> {
    let mut segments = Vec::new();
    for corners in contours(lit) {
        let points = rounded(&corners);
        for (at, &[x0, y0]) in points.iter().enumerate() {
            let [x1, y1] = points[(at + 1) % points.len()];
            segments.push([x0, -y0, x1, -y1]);
        }
    }
    segments
}

/// The edges of `lit` as closed paths over pixel corners, only the corners
/// they turn at, each with the pixels on the right of its way. Pixels that
/// meet at a corner are one stroke.
fn contours(lit: &HashSet<(i32, i32)>) -> Vec<Vec<[i32; 2]>> {
    // Each edge between a lit pixel and one that is not, from its start.
    let mut edges: BTreeMap<[i32; 2], Vec<[i32; 2]>> = BTreeMap::new();
    for &(x, y) in lit {
        let dark = |dx: i32, dy: i32| !lit.contains(&(x + dx, y + dy));
        for (open, from, to) in [
            (dark(0, -1), [x, y], [x + 1, y]),
            (dark(1, 0), [x + 1, y], [x + 1, y + 1]),
            (dark(0, 1), [x + 1, y + 1], [x, y + 1]),
            (dark(-1, 0), [x, y + 1], [x, y]),
        ] {
            if open {
                edges.entry(from).or_default().push(to);
            }
        }
    }
    let mut contours = Vec::new();
    while let Some(start) = edges.keys().next().copied() {
        let (mut path, mut at, mut way) = (Vec::new(), start, [0, 0]);
        while let Some(ends) = edges.get_mut(&at) {
            // Where two pixels meet at a corner, on round both: the left turn.
            let left = [at[0] + way[1], at[1] - way[0]];
            let next = ends.iter().position(|end| *end == left).unwrap_or(0);
            let end = ends.swap_remove(next);
            if ends.is_empty() {
                edges.remove(&at);
            }
            let on = [end[0] - at[0], end[1] - at[1]];
            if on != way {
                path.push(at);
            }
            (at, way) = (end, on);
        }
        // The start turned nothing if the path comes back the way it left.
        if let [first, second, ..] = path[..]
            && way == [second[0] - first[0], second[1] - first[1]].map(i32::signum)
        {
            path.remove(0);
        }
        contours.push(path);
    }
    contours
}

/// The points of the smooth outline through a contour's `corners`.
fn rounded(corners: &[[i32; 2]]) -> Vec<[f32; 2]> {
    let count = corners.len();
    let side = |at: usize| -> [i32; 2] {
        let (from, to) = (corners[at % count], corners[(at + 1) % count]);
        [to[0] - from[0], to[1] - from[1]]
    };
    let length = |side: [i32; 2]| side[0].abs() + side[1].abs();
    // Which way the contour turns at a corner.
    let turn = |at: usize| {
        let (before, after) = (side(at + count - 1), side(at));
        (before[0] * after[1] - before[1] * after[0]).signum()
    };
    // A side one pixel long, both its corners turning one way, between two
    // longer ones: a stroke's end, which is square.
    let end = |at: usize| {
        let at = at % count;
        length(side(at)) == 1
            && turn(at) == turn((at + 1) % count)
            && length(side(at + count - 1)).min(length(side(at + 1))) >= CORNER
    };
    // Whether the side after corner `at` lies between two steps of a staircase.
    let sloping = |at: usize| {
        let at = at % count;
        turn(at) != turn((at + 1) % count)
            && length(side(at + count - 1)).max(length(side(at + 1))) == 1
            && length(side(at)) as f32 <= 2.0 * SLOPE_REACH
    };
    let mut points = Vec::with_capacity(count * 2);
    for (at, corner) in corners.iter().enumerate() {
        let corner = corner.map(|v| v as f32);
        let (before, after) = (side(at + count - 1), side(at));
        let square = count == 4 || end(at) || end(at + count - 1);
        if square || length(before).min(length(after)) >= CORNER {
            points.push(corner);
            continue;
        }
        let along = |side: [i32; 2], way: f32, sloping: bool| -> [f32; 2] {
            let whole = length(side) as f32;
            let reach = if sloping { SLOPE_REACH } else { REACH };
            let part = way * (whole / 2.0).min(reach) / whole;
            std::array::from_fn(|axis| corner[axis] + side[axis] as f32 * part)
        };
        let from = along(before, -1.0, sloping(at + count - 1));
        let to = along(after, 1.0, sloping(at));
        let here = turn(at);
        // Steps turn one way and back: a slope runs through their middles.
        if turn(at + count - 1) != here && turn(at + 1) != here {
            points.extend([from, to]);
            continue;
        }
        let bend: [f32; 2] = std::array::from_fn(|axis| {
            (from[axis] + to[axis]) / 2.0 * (1.0 - BEND) + corner[axis] * BEND
        });
        points.extend((0..=CURVE_STEPS).map(|step| {
            let t = f32::from(step) / f32::from(CURVE_STEPS);
            let u = 1.0 - t;
            std::array::from_fn(|axis| {
                u * u * from[axis] + 2.0 * u * t * bend[axis] + t * t * to[axis]
            })
        }));
    }
    points
}

/// `segments` in native pixels, y up, `width` times as wide, their pen `phase`
/// right of and below a pixel's corner, as window pixels, y down: `scale` to a
/// native one, the corner `subpixel` right of the anchor the glyph hangs from.
pub(super) fn scaled(
    segments: Vec<[f32; 4]>,
    width: f32,
    phase: [f32; 2],
    scale: f32,
    subpixel: f32,
) -> Vec<[f32; 4]> {
    let x = |x: f32| (x * width + phase[0]) * scale + subpixel;
    let y = |y: f32| (phase[1] - y) * scale;
    segments
        .into_iter()
        .map(|[x0, y0, x1, y1]| [x(x0), y(y0), x(x1), y(y1)])
        .collect()
}

/// How much of each window pixel lies inside `segments` (window pixels, y
/// down). None without any.
pub(super) fn filled(segments: &[[f32; 4]]) -> Option<RasterGlyph> {
    let bounds = |axis: usize| {
        let ends = segments.iter().flat_map(|s| [s[axis], s[axis + 2]]);
        ends.fold((f32::MAX, f32::MIN), |(low, high), v| {
            (low.min(v), high.max(v))
        })
    };
    let ((left, right), (top, bottom)) = (bounds(0), bounds(1));
    if left >= right || top >= bottom {
        return None;
    }
    let (left, top) = (left.floor(), top.floor());
    let (width, height) = (
        (right.ceil() - left) as usize,
        (bottom.ceil() - top) as usize,
    );
    let mut cover = vec![0.0f32; width * height];
    for (row, pixels) in cover.chunks_exact_mut(width).enumerate() {
        for line in 0..LINES {
            let y = top + row as f32 + (line as f32 + 0.5) / LINES as f32;
            for [start, end] in inside(segments, y, true) {
                let (start, end) = (start - left, end - left);
                for x in start.floor() as usize..(end.ceil() as usize).min(width) {
                    let part = end.min(x as f32 + 1.0) - start.max(x as f32);
                    pixels[x] += part / LINES as f32;
                }
            }
        }
    }
    Some(RasterGlyph {
        size: [width as u32, height as u32],
        offset: [left as i32, top as i32],
        alpha: cover
            .iter()
            .map(|a| (a.clamp(0.0, 1.0) * 255.0).round() as u8)
            .collect(),
    })
}

#[cfg(all(test, tests_render_s_z))]
mod tests {
    use super::*;

    fn lit(rows: &[&str]) -> HashSet<(i32, i32)> {
        rows.iter()
            .enumerate()
            .flat_map(|(y, row)| {
                row.bytes()
                    .enumerate()
                    .filter(|(_, pixel)| *pixel == b'#')
                    .map(move |(x, _)| (x as i32, y as i32))
            })
            .collect()
    }

    fn drawn(rows: &[&str], scale: f32) -> RasterGlyph {
        filled(&scaled(letter(&lit(rows)), 1.0, [0.0; 2], scale, 0.0)).expect("pixels")
    }

    /// A box with sides of two pixels and more keeps its corners: at a whole
    /// scale it is the blocks it was, hole included.
    #[test]
    fn a_letter_of_straight_strokes_keeps_its_corners() {
        let rows = ["######", "######", "##..##", "##..##", "######", "######"];
        let glyph = drawn(&rows, 3.0);
        assert_eq!((glyph.size, glyph.offset), ([18, 18], [0, 0]));
        for (at, &alpha) in glyph.alpha.iter().enumerate() {
            let (x, y) = (at % 18 / 3, at / 18 / 3);
            let on = rows[y].as_bytes()[x] == b'#';
            assert_eq!(alpha, if on { 255 } else { 0 }, "{x}, {y}");
        }
    }

    /// A stroke one pixel thick ends square, however long it is.
    #[test]
    fn a_thin_stroke_ends_square() {
        let rows = ["#######", "...#...", "...#...", "...#..."];
        let glyph = drawn(&rows, 4.0);
        for (at, &alpha) in glyph.alpha.iter().enumerate() {
            let (x, y) = (at % 28 / 4, at / 28 / 4);
            let on = rows[y].as_bytes()[x] == b'#';
            assert_eq!(alpha, if on { 255 } else { 0 }, "{x}, {y}");
        }
    }

    /// GAME.FNT's V has a drawing: its sides run straight, where its pixels
    /// step twice in nine rows, and stay within half a pixel of them.
    #[test]
    fn a_drawn_letter_has_straight_sides() {
        let rows = [
            "##...##", "##...##", ".##.##.", ".##.##.", ".##.##.", ".##.##.", ".##.##.", "..###..",
            "..###..",
        ];
        let glyph = drawn(&rows, 8.0);
        assert_eq!((glyph.size, glyph.offset), ([56, 72], [0, 0]));
        let left: Vec<f32> = (0..72)
            .map(|y| {
                let row = &glyph.alpha[y * 56..(y + 1) * 56];
                row.iter()
                    .take_while(|&&a| a < 255)
                    .map(|&a| 1.0 - f32::from(a) / 255.0)
                    .sum()
            })
            .collect();
        let step = (left[71] - left[0]) / 71.0;
        for (y, at) in left.iter().enumerate() {
            assert!(
                (at - left[0] - step * y as f32).abs() < 0.2,
                "{y}: {left:?}"
            );
        }
        assert!((step - 2.25 / 9.0).abs() < 0.01, "{step}");
    }

    /// A letter with a tail is the letter's drawing with the tail below it.
    #[test]
    fn a_tail_leaves_the_letter_its_drawing() {
        let letter = [
            ".####.", "##..##", "##..##", "##....", "##....", "##....", "##..##", "##..##",
            ".####.",
        ];
        let above = |rows: &[&str]| -> HashSet<(i32, i32)> {
            lit(rows).into_iter().map(|(x, y)| (x, y - 9)).collect()
        };
        let drawing = super::letter(&above(&letter));
        assert_eq!(Some(&drawing), letters::drawn(&above(&letter)).as_ref());
        let mut cedilla = letter.to_vec();
        cedilla.extend(["..###.", "....#.", "..###."]);
        let whole = super::letter(&above(&cedilla));
        assert_eq!(whole[..drawing.len()], drawing);
        assert!(whole.len() > drawing.len());
    }

    /// At a fractional scale a capital's top and foot both lie on whole window
    /// pixels; its middle bar and a small letter's own top follow.
    #[test]
    fn flat_tops_go_to_whole_window_pixels() {
        let mut capital = vec![
            [0.0, 9.0, 5.0, 9.0],
            [0.0, 4.5, 2.0, 4.5],
            [5.0, 0.0, 0.0, -3.0],
        ];
        sharpen_tops(&mut capital, 1.8);
        let [top, middle, foot] = [capital[0][1], capital[1][1], capital[2][3]].map(|y| y * 1.8);
        assert!((top - 16.0).abs() < 1e-4 && (middle - 8.0).abs() < 1e-4);
        assert_eq!(foot, -3.0 * 1.8);
        let mut small = vec![
            [0.0, 9.0, 2.0, 9.0],
            [2.0, 7.0, 4.0, 7.0],
            [0.0, 10.0, 0.0, 8.0],
        ];
        sharpen_tops(&mut small, 1.8);
        assert!((small[1][1] * 1.8 - 13.0).abs() < 1e-4);
        assert!((small[2][1] - small[0][1] - 1.0).abs() < 1e-4);
    }

    /// Each letter, figure and sign of retail GAME.FNT's ASCII and Latin-1 has
    /// a drawing for every stroke that is not a plain box, but for a few signs,
    /// and it covers the pixels it stands for: the same weight, and no pixel
    /// that lies inside a stroke left out.
    #[test]
    #[ignore = "requires RA2_DIR with installed retail RA2/YR assets"]
    fn retail_letters_cover_the_pixels_they_are_drawn_for() {
        use crate::assets::asset_manager::{AssetManager, MediaArchiveMode};
        let dir = std::env::var("RA2_DIR").expect("RA2_DIR");
        let mut assets =
            AssetManager::new(std::path::Path::new(&dir), MediaArchiveMode::STOCK_DIGITAL)
                .expect("AssetManager");
        assets.load_all_disk_mixes().ok();
        for name in ["local.mix", "localmd.mix", "cache.mix", "cachemd.mix"] {
            assets.load_nested(name).ok();
        }
        let font = assets.get("GAME.FNT").expect("GAME.FNT");
        let font = crate::assets::fnt_file::FntFile::from_bytes(&font).expect("a font");
        let mut undrawn = String::new();
        for code in (0x21..0x7F).chain(0xA1..0x100) {
            let letter = char::from(code as u8);
            let glyph = font.glyph(code).expect("a glyph");
            let lit: HashSet<(i32, i32)> = (0..font.bitmap_rows * glyph.width)
                .filter(|&at| glyph.rgba[at as usize * 4 + 3] != 0)
                .map(|at| ((at % glyph.width) as i32, (at / glyph.width) as i32 - 13))
                .collect();
            let boxed =
                |stroke: &HashSet<(i32, i32)>| contours(stroke).iter().all(|c| c.len() == 4);
            if strokes(&lit).iter().any(|stroke| {
                let above = stroke.iter().filter(|(_, row)| *row < 0).copied().collect();
                !boxed(stroke) && [stroke, &above].map(letters::drawn) == [None, None]
            }) {
                undrawn.push(letter);
                continue;
            }
            let Some(drawn) = filled(&scaled(super::letter(&lit), 1.0, [0.0; 2], 1.0, 0.0)) else {
                continue;
            };
            let cover = |(x, y): (i32, i32)| {
                let (x, y) = (x - drawn.offset[0], y - drawn.offset[1]);
                let inside = (0..drawn.size[0] as i32).contains(&x) && y >= 0;
                let at = (y * drawn.size[0] as i32 + x) as usize;
                let alpha = inside.then(|| drawn.alpha.get(at)).flatten();
                alpha.map_or(0.0, |&a| f32::from(a) / 255.0)
            };
            let weight = drawn
                .alpha
                .iter()
                .map(|&a| f32::from(a) / 255.0)
                .sum::<f32>();
            let pixels = lit.len() as f32;
            assert!(
                (weight - pixels).abs() <= (0.2 * pixels).max(2.5),
                "{letter}: weighs {weight} for {pixels} pixels"
            );
            for &(x, y) in &lit {
                let near = (-1..=1).flat_map(|dx| (-1..=1).map(move |dy| (x + dx, y + dy)));
                if near.into_iter().all(|pixel| lit.contains(&pixel)) {
                    assert!(cover((x, y)) > 0.9, "{letter}: {x}, {y}");
                }
            }
        }
        assert_eq!(undrawn, "¤¬¼½¾");
    }

    /// Steps of a pixel become a slope: across its middle the edge runs
    /// evenly, a window pixel a line, with no step left.
    #[test]
    fn a_staircase_becomes_a_slope() {
        let rows: Vec<String> = (0..12)
            .map(|y| format!("{}{}", "#".repeat(y + 1), ".".repeat(12 - y)))
            .collect();
        let rows: Vec<&str> = rows.iter().map(String::as_str).collect();
        let glyph = drawn(&rows, 4.0);
        let width = glyph.size[0] as usize;
        let edges: Vec<f32> = (16..32)
            .map(|y| {
                let row = &glyph.alpha[y * width..(y + 1) * width];
                row.iter().map(|&a| f32::from(a) / 255.0).sum()
            })
            .collect();
        for pair in edges.windows(2) {
            assert!((pair[1] - pair[0] - 1.0).abs() < 0.05, "{edges:?}");
        }
    }

    /// A diagonal of single pixels, which only touch at corners, stays one
    /// unbroken stroke of the area it had.
    #[test]
    fn a_diagonal_of_single_pixels_stays_whole() {
        let rows = ["#....", ".#...", "..#..", "...#.", "....#"];
        assert_eq!(contours(&lit(&rows)).len(), 1);
        let glyph = drawn(&rows, 6.0);
        let width = glyph.size[0] as usize;
        for y in 3..27 {
            let row = &glyph.alpha[y * width..(y + 1) * width];
            assert!(row.iter().any(|&a| a > 200), "row {y}");
        }
        let area: f32 = glyph.alpha.iter().map(|&a| f32::from(a) / 255.0).sum();
        assert!((area / 36.0 - 5.0).abs() < 0.8, "{}", area / 36.0);
    }
}
