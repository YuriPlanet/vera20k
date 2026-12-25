// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Cut the two large campaign buttons down to the emblems for the online
//! sidebar. Only the mask is fixed. The installed SHP and palette supply
//! every colour, and the campaign menu keeps its original buttons.

use super::{
    AssetManager, ChromePiece, load_palette, mod_art_candidates, shp_file_piece, solid_piece,
};

type Point = (f64, f64);

// Contours in frame-zero canvas coordinates. The four inner contours leave
// the gaps between the eagle and the triangle open.
#[rustfmt::skip]
const ALLIED: &[&[Point]] = &[
    &[
        (20.7, 24.7), (70.6, 35.6), (62.8, 24.2), (197.1, 24.2), (189.1, 35.6),
        (238.3, 24.9), (236.9, 34.6), (232.8, 40.4), (228.1, 44.1), (225.6, 49.0),
        (220.0, 52.1), (219.0, 55.9), (212.0, 59.6), (209.3, 62.8), (199.8, 65.9),
        (196.4, 69.1), (183.0, 70.5), (178.1, 72.4), (171.1, 72.5), (168.1, 74.3),
        (161.5, 72.4), (129.8, 118.4), (97.3, 72.3), (90.1, 75.3), (85.0, 73.1),
        (81.6, 73.5), (76.1, 70.9), (62.7, 69.0), (59.6, 66.1), (49.7, 64.1),
        (46.8, 60.8), (39.5, 57.9), (36.1, 54.3), (31.0, 50.6), (28.0, 46.2),
        (24.0, 42.5), (21.2, 34.5),
    ],
    &[
        (71.8, 29.5), (121.7, 29.5), (117.5, 34.6), (114.5, 45.0), (78.2, 37.1),
    ],
    &[
        (139.7, 30.1), (187.9, 29.4), (181.8, 37.5), (146.1, 45.2), (143.5, 49.5),
        (134.3, 39.5), (138.7, 35.4),
    ],
    &[
        (102.1, 70.5), (113.3, 64.6), (120.3, 76.6), (112.7, 82.6),
    ],
    &[
        (146.9, 66.2), (157.1, 71.3), (147.0, 85.9), (139.3, 77.6),
    ],
];

#[rustfmt::skip]
const SOVIET: &[&[Point]] = &[
    &[
        (65.6, 53.3), (90.9, 50.2), (94.6, 43.9), (99.6, 37.1), (100.6, 29.8),
        (103.4, 29.1), (108.2, 32.5), (120.2, 32.0), (128.0, 21.6), (130.0, 21.6),
        (139.2, 32.1), (149.1, 34.3), (152.1, 29.1), (158.6, 29.7), (160.3, 36.6),
        (166.6, 49.8), (191.1, 51.2), (190.7, 57.5), (177.8, 66.7), (180.1, 73.8),
        (176.9, 71.3), (170.1, 69.8), (165.2, 72.0), (159.2, 79.2), (165.4, 84.1),
        (167.5, 89.1), (173.6, 112.7), (172.3, 114.6), (144.5, 103.4), (136.7, 109.5),
        (129.2, 111.5), (117.0, 103.9), (87.3, 115.3), (86.4, 112.2), (92.7, 89.1),
        (97.5, 85.8), (96.9, 82.2), (91.1, 77.5), (86.2, 71.2), (80.5, 68.5),
        (65.7, 57.4),
    ],
];

const SOURCE_W: usize = 260;
const SOURCE_H: usize = 136;
const WIDTH: usize = 144;
const HEIGHT: usize = 112;

pub(super) fn load(assets: &AssetManager, file: &str, slot: usize) -> Option<ChromePiece> {
    let name = if crate::util::ra2_launch::enabled() {
        "FSSCRN.PAL"
    } else {
        crate::render::main_menu_shell_chrome::CAMPAIGN_ART_PALETTES[slot]
    };
    let palette = load_palette(assets, name)?;
    let button = shp_file_piece(assets, file, &format!("{file}#0"), &palette, 0)?;
    // A mod can use the same canvas for different artwork.
    if assets.mod_selected() && mod_art_candidates(assets, file).next().is_some() {
        return Some(button);
    }
    Some(preview(button, slot))
}

/// Coverage at each source pixel. Fill the spans between crossings in
/// pairs so the same pass also cuts the holes out of the Allied emblem.
fn coverage(contours: &[&[Point]]) -> Vec<u8> {
    const GRID: usize = 4;
    let mut mask = vec![0u8; SOURCE_W * SOURCE_H];
    let mut crossings = Vec::new();
    for row in 0..SOURCE_H * GRID {
        let y = (row as f64 + 0.5) / GRID as f64;
        crossings.clear();
        for &path in contours {
            let mut previous = path[path.len() - 1];
            for &(x1, y1) in path {
                let (x0, y0) = previous;
                if (y0 > y) != (y1 > y) {
                    crossings.push(x1 + (x0 - x1) * (y - y1) / (y0 - y1));
                }
                previous = (x1, y1);
            }
        }
        crossings.sort_unstable_by(f64::total_cmp);
        let column = |x: f64| (x * GRID as f64 - 0.5).ceil() as usize;
        for span in crossings.chunks_exact(2) {
            for x in column(span[0])..column(span[1]) {
                mask[row / GRID * SOURCE_W + x / GRID] += 1;
            }
        }
    }
    for value in &mut mask {
        *value = ((*value as usize * 255 + GRID * GRID / 2) / (GRID * GRID)) as u8;
    }
    mask
}

/// Filter once while packing the atlas. The two symbols have very different
/// proportions, so centre each on its own artwork inside the same monitor.
pub(super) fn preview(button: ChromePiece, slot: usize) -> ChromePiece {
    if (button.width, button.height) != (SOURCE_W as u32, SOURCE_H as u32) {
        return button;
    }
    let (contours, cx, cy, scale) = match slot {
        0 => (ALLIED, 129.6, 70.8, 0.601),
        1 => (SOVIET, 128.8, 68.4, 0.98),
        _ => return button,
    };
    let mask = coverage(contours);
    let mut out = solid_piece(&button.label, WIDTH as u32, HEIGHT as u32, [0, 0, 0, 255]);
    const SAMPLES: usize = 6;
    const WEIGHT: u32 = 255 * (SAMPLES * SAMPLES) as u32;
    let samples = |n: usize, size: usize, centre: f64| -> [usize; SAMPLES] {
        std::array::from_fn(|i| {
            let offset = n as f64 - size as f64 / 2.0 + (i as f64 + 0.5) / SAMPLES as f64;
            (centre + offset / scale).floor() as usize
        })
    };
    let columns: [_; WIDTH] = std::array::from_fn(|x| samples(x, WIDTH, cx));
    for y in 0..HEIGHT {
        let rows = samples(y, HEIGHT, cy);
        for (x, cols) in columns.iter().enumerate() {
            let mut rgb = [0u32; 3];
            for sy in rows {
                if sy >= SOURCE_H {
                    continue;
                }
                for &sx in cols {
                    let index = sy * SOURCE_W + sx;
                    if mask[index] == 0 || button.rgba[index * 4 + 3] == 0 {
                        continue;
                    }
                    for (channel, value) in rgb.iter_mut().enumerate() {
                        *value +=
                            u32::from(button.rgba[index * 4 + channel]) * u32::from(mask[index]);
                    }
                }
            }
            let dest = (y * WIDTH + x) * 4;
            out.rgba[dest..dest + 3]
                .copy_from_slice(&rgb.map(|v| ((v + WEIGHT / 2) / WEIGHT) as u8));
        }
    }
    out
}
