//! GAME.FNT's Latin letters as outlines, for the text VERA's HD art draws
//! larger than native ([`super::smooth`]).
//!
//! Followed along its pixels, a letter nine of them tall gets wavy slopes and
//! uneven bows. `letters.tsv` has a drawing for each stroke of the Latin
//! letters, figures, signs and accents instead: the same places, weight and
//! proportions, its slopes straight and its bows round. A stroke is a run of
//! pixels that touch, and finds its drawing by its own pixels: an accented
//! letter takes its letter's and its accent's, a Cyrillic letter that looks
//! like a Latin one that one's, and a font a mod changed keeps what the mod
//! drew.

use std::collections::HashSet;

/// The drawings; the head of the file says how they are written.
const LETTERS: &str = include_str!("letters.tsv");
/// Straight segments a rounded corner is drawn with.
const ROUND_STEPS: u8 = 8;

/// The outline drawn for `stroke`, its pixels `(column, row)` with rows down,
/// as segments `[x0, y0, x1, y1]` with y up from row 0's top edge. `None` for a
/// stroke without a drawing.
pub(super) fn drawn(stroke: &HashSet<(i32, i32)>) -> Option<Vec<[f32; 4]>> {
    let (columns, rows) = (stroke.iter().map(|p| p.0), stroke.iter().map(|p| p.1));
    let (left, top) = (columns.clone().min()?, rows.clone().min()?);
    let (width, height) = (columns.max()? - left + 1, rows.max()? - top + 1);
    let pixels: Vec<u8> = (top..top + height)
        .flat_map(|y| (left..left + width).map(move |x| (x, y)))
        .map(|pixel| u8::from(stroke.contains(&pixel)))
        .collect();
    let hash = crate::render::hd_art::frame_hash(width as u32, height as u32, &pixels);
    let outline = LETTERS.lines().find_map(|line| {
        let mut fields = line.splitn(3, '\t');
        (u64::from_str_radix(fields.next()?, 16) == Ok(hash)).then(|| fields.nth(1))?
    })?;
    let mut segments = Vec::new();
    for contour in outline.split('|') {
        let points = points(&corners(contour)?);
        for (at, &[x0, y0]) in points.iter().enumerate() {
            let [x1, y1] = points[(at + 1) % points.len()];
            let place = |x: f32, y: f32| [x + left as f32, -(y + top as f32)];
            let ([x0, y0], [x1, y1]) = (place(x0, y0), place(x1, y1));
            segments.push([x0, y0, x1, y1]);
        }
    }
    Some(segments)
}

/// A contour's corners: `x`, `y`, and how far along the side before it and the
/// side after it each is rounded.
fn corners(contour: &str) -> Option<Vec<[f32; 4]>> {
    contour
        .split(' ')
        .map(|corner| {
            let numbers: Option<Vec<f32>> = corner.split(',').map(|n| n.parse().ok()).collect();
            match numbers?[..] {
                [x, y] => Some([x, y, 0.0, 0.0]),
                [x, y, both] => Some([x, y, both, both]),
                [x, y, before, after] => Some([x, y, before, after]),
                _ => None,
            }
        })
        .collect()
}

/// The outline through `corners`, each rounded one as points along its curve.
fn points(corners: &[[f32; 4]]) -> Vec<[f32; 2]> {
    let mut points = Vec::with_capacity(corners.len() * 4);
    for (at, &[x, y, before, after]) in corners.iter().enumerate() {
        if before == 0.0 && after == 0.0 {
            points.push([x, y]);
            continue;
        }
        let towards = |other: usize| {
            let [to_x, to_y, ..] = corners[other % corners.len()];
            let length = (to_x - x).hypot(to_y - y);
            [(to_x - x) / length, (to_y - y) / length]
        };
        let (back, on) = (towards(at + corners.len() - 1), towards(at + 1));
        let along = |[way_x, way_y]: [f32; 2], far: f32| [x + way_x * far, y + way_y * far];
        // The cubic nearest to a circle's arc between two sides `turn` apart.
        let turn =
            std::f32::consts::PI - (back[0] * on[0] + back[1] * on[1]).clamp(-1.0, 1.0).acos();
        let pull = 1.0 - 4.0 / 3.0 * (turn / 4.0).tan() / (turn / 2.0).tan();
        let curve = [
            along(back, before),
            along(back, before * pull),
            along(on, after * pull),
            along(on, after),
        ];
        points.extend((0..=ROUND_STEPS).map(|step| {
            let t = f32::from(step) / f32::from(ROUND_STEPS);
            let u = 1.0 - t;
            let share = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
            std::array::from_fn(|axis| (0..4).map(|n| share[n] * curve[n][axis]).sum())
        }));
    }
    points
}

#[cfg(all(test, tests_render_s_z))]
mod tests {
    use super::*;

    /// Every line reads: a hash of its own, a letter, and contours that keep
    /// within the 24 by 16 pixels GAME.FNT has for one.
    #[test]
    fn every_drawing_reads() {
        let mut hashes = HashSet::new();
        for line in LETTERS.lines().filter(|line| !line.starts_with("# ")) {
            let fields: Vec<&str> = line.splitn(3, '\t').collect();
            let [hash, letter, outline] = fields[..] else {
                panic!("three fields: {line}");
            };
            assert!(
                hashes.insert(u64::from_str_radix(hash, 16).expect(line)),
                "{line}"
            );
            assert_eq!(letter.chars().count(), 1, "{line}");
            for contour in outline.split('|') {
                let corners = corners(contour).expect(line);
                assert!(corners.len() >= 3, "{line}");
                for [x, y] in points(&corners) {
                    assert!(
                        (0.0..=24.0).contains(&x) && (0.0..=16.0).contains(&y),
                        "{line}"
                    );
                }
            }
        }
        assert!(hashes.len() > 100);
    }

    /// A rounded corner of two equal sides is a quarter of a circle.
    #[test]
    fn a_rounded_corner_is_an_arc() {
        let square = corners("0,0,2 6,0 6,6 0,6").expect("corners");
        for [x, y] in &points(&square)[..=usize::from(ROUND_STEPS)] {
            assert!(((x - 2.0).hypot(y - 2.0) - 2.0).abs() < 0.002, "{x}, {y}");
        }
    }
}
