//! The pictures of VERA's own command-bar buttons ([`crate::ui::sidebar::command_bar::VERA_COMMANDS`]).
//!
//! gamemd has no art for them, and the game ships no retail-derived file, so
//! each is drawn at load time on the side's own Button00.SHP: its ring and
//! pressed glow stay as they are, the bar inside the ring is cleared and a
//! glyph is drawn crisp at 1x in the stock ramps of that side's SIDEBAR.PAL.
//! The Allied bar (SIDEC01) puts its buttons on a black ground; the Soviet
//! one (SIDEC02, also Yuri's) carries the bar's texture in every button and a
//! palette of its own, so the two take their own glyph colours and places.

use crate::assets::shp_file::ShpFile;

/// Which side's Button00 the glyphs are drawn on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum GlyphSide {
    Allied,
    Soviet,
}

/// The button for VERA command `command` (11 zoom reset, 12 attack-move
/// mode, 13 deselect, 14 attack-move on buildings): `button00` with its
/// frames redrawn, or `None` for another command or art that is not the
/// stock two-frame button.
pub(super) fn button(button00: &ShpFile, side: GlyphSide, command: usize) -> Option<ShpFile> {
    if !(11..=14).contains(&command) || button00.frames.len() < 2 {
        return None;
    }
    let (w, h) = (usize::from(button00.width), usize::from(button00.height));
    if w < 40 || h < 27 {
        return None;
    }
    let frames = button00
        .frames
        .iter()
        .take(2)
        .enumerate()
        .map(|(frame, source)| {
            let mut canvas = Canvas::from_frame(source, w, h);
            match (side, command) {
                (GlyphSide::Allied, 11) => allied::zoom(&mut canvas, frame),
                (GlyphSide::Allied, 12) => allied::attack_move(&mut canvas, frame),
                (GlyphSide::Allied, 14) => allied::attack_buildings(&mut canvas, frame),
                (GlyphSide::Allied, _) => allied::deselect(&mut canvas, frame),
                (GlyphSide::Soviet, 11) => soviet::zoom(&mut canvas, frame),
                (GlyphSide::Soviet, 12) => soviet::attack_move(&mut canvas, frame),
                (GlyphSide::Soviet, 14) => soviet::attack_buildings(&mut canvas, frame),
                (GlyphSide::Soviet, _) => soviet::deselect(&mut canvas, frame),
            }
            crate::assets::shp_file::ShpFrame {
                frame_x: 0,
                frame_y: 0,
                frame_width: w as u16,
                frame_height: h as u16,
                format: source.format,
                radar_color: source.radar_color,
                pixels: canvas.px,
            }
        })
        .collect();
    Some(ShpFile {
        width: button00.width,
        height: button00.height,
        frames,
    })
}

/// One frame on the whole button's canvas, in palette indices.
struct Canvas {
    px: Vec<u8>,
    w: i32,
    h: i32,
}

impl Canvas {
    fn from_frame(frame: &crate::assets::shp_file::ShpFrame, w: usize, h: usize) -> Self {
        let mut px = vec![0; w * h];
        let (fx, fy) = (usize::from(frame.frame_x), usize::from(frame.frame_y));
        let fw = usize::from(frame.frame_width);
        for (row, line) in frame.pixels.chunks(fw.max(1)).enumerate() {
            let y = fy + row;
            if y >= h {
                break;
            }
            for (col, &index) in line.iter().enumerate() {
                let x = fx + col;
                if x < w {
                    px[y * w + x] = index;
                }
            }
        }
        Self {
            px,
            w: w as i32,
            h: h as i32,
        }
    }

    fn get(&self, x: i32, y: i32) -> u8 {
        if (0..self.w).contains(&x) && (0..self.h).contains(&y) {
            self.px[(y * self.w + x) as usize]
        } else {
            0
        }
    }

    fn put(&mut self, x: i32, y: i32, index: u8) {
        if (0..self.w).contains(&x) && (0..self.h).contains(&y) {
            self.px[(y * self.w + x) as usize] = index;
        }
    }

    /// `art`'s `#` cells at `(x, y)` in `body`, each with `shadow` to its
    /// right and below where no cell is; the cells, row by row.
    fn glyph(&mut self, art: &[&str], (x, y): (i32, i32), body: u8, shadow: u8) -> Vec<(i32, i32)> {
        let cells: Vec<(i32, i32)> = art
            .iter()
            .enumerate()
            .flat_map(|(row, line)| {
                line.bytes()
                    .enumerate()
                    .filter(|&(_, byte)| byte == b'#')
                    .map(move |(col, _)| (x + col as i32, y + row as i32))
            })
            .collect();
        for &(cx, cy) in &cells {
            for (sx, sy) in [(cx + 1, cy), (cx, cy + 1)] {
                if !cells.contains(&(sx, sy)) {
                    self.put(sx, sy, shadow);
                }
            }
        }
        for &(cx, cy) in &cells {
            self.put(cx, cy, body);
        }
        cells
    }
}

/// A factory, its chimney at the left: what the
/// attack-move buildings button shows inside the attack-move ticks.
const FACTORY: [&str; 7] = [
    "#......", "#......", "#.#..#.", "####.##", "#######", "#.##.##", "#######",
];

/// SIDEC01's buttons: blue ramps on black (index 254).
mod allied {
    use super::Canvas;

    const RING_CX: i32 = 26;
    const RING_CY: i32 = 16;
    /// The black the Allied buttons stand on.
    const GROUND: u8 = 254;

    /// The stroke ramps: frame 0 blue with a navy shadow and a light cap, as
    /// the bars inside Button00-02; pressed, the stock lilac-white remap.
    struct Ramp {
        body: u8,
        shadow: u8,
        cap: u8,
    }

    const fn ramp(frame: usize) -> Ramp {
        if frame == 0 {
            Ramp {
                body: 98,
                shadow: 190,
                cap: 28,
            }
        } else {
            Ramp {
                body: 9,
                shadow: 103,
                cap: 9,
            }
        }
    }

    /// Clear the bar Button00 shows inside its ring, keeping the ring's lip
    /// and the pressed frame's graded interior (each row its own grey).
    fn blank_bar(c: &mut Canvas, frame: usize) {
        for y in 12..20 {
            let fill = if frame == 0 { GROUND } else { c.get(22, y) };
            for x in 24..28 {
                c.put(x, y, fill);
            }
        }
    }

    /// "1:1" in the ring, as the pips of Button00-02, with a magnifier's
    /// handle at the lower right in the ring's own ramp.
    pub(super) fn zoom(c: &mut Canvas, frame: usize) {
        blank_bar(c, frame);
        let (stem, shadow, cap, dot) = if frame == 0 {
            (17, 190, 23, 17)
        } else {
            (14, 84, 4, 4)
        };
        let (x, y) = (RING_CX - 5, RING_CY - 3);
        for dx in [0, 6] {
            for yy in 1..6 {
                c.put(x + dx + 1, y + yy, stem);
                c.put(x + dx + 2, y + yy, shadow);
            }
            c.put(x + dx, y + 2, stem);
            c.put(x + dx + 1, y, cap);
            c.put(x + dx, y + 5, stem);
            c.put(x + dx + 2, y + 5, stem);
        }
        c.put(x + 4, y + 2, dot);
        c.put(x + 4, y + 4, dot);
        let (core, outer, light) = if frame == 0 {
            (105, 190, 34)
        } else {
            (14, 84, 4)
        };
        if frame == 1 {
            // The pressed glow around the handle.
            const OUTER_GLOW: [(i32, i32); 11] = [
                (36, 21),
                (37, 21),
                (38, 22),
                (39, 23),
                (39, 24),
                (38, 25),
                (37, 25),
                (36, 25),
                (35, 24),
                (36, 20),
                (35, 25),
            ];
            const INNER_GLOW: [(i32, i32); 6] =
                [(36, 22), (37, 23), (38, 24), (37, 24), (36, 23), (35, 23)];
            for (hx, hy) in OUTER_GLOW {
                if c.get(hx, hy) == GROUND {
                    c.put(hx, hy, 209);
                }
            }
            for (hx, hy) in INNER_GLOW {
                if c.get(hx, hy) == GROUND {
                    c.put(hx, hy, 201);
                }
            }
        }
        for i in 0..4 {
            c.put(34 + i, 20 + i, core);
            c.put(33 + i, 21 + i, outer);
            c.put(35 + i, 20 + i, outer);
        }
        c.put(34, 20, light);
        c.put(38, 24, outer);
    }

    /// An arrow across the lens and four crosshair ticks on the ring.
    pub(super) fn attack_move(c: &mut Canvas, frame: usize) {
        blank_bar(c, frame);
        let (cx, cy) = (RING_CX, RING_CY - 1);
        let (core, under, shadow, cap) = if frame == 0 {
            (255, 98, 228, 28)
        } else {
            (255, 14, 84, 4)
        };
        for xx in cx - 4..cx + 2 {
            c.put(xx, cy, core);
            c.put(xx, cy + 1, under);
            c.put(xx, cy + 2, shadow);
        }
        for i in 0..3 {
            for yy in cy - 2 + i..cy + 3 - i {
                c.put(cx + 2 + i, yy, under);
            }
            c.put(cx + 2 + i, cy, core);
            c.put(cx + 2 + i, cy + 3 - i, shadow);
        }
        c.put(cx + 2, cy - 2, cap);
        c.put(cx + 3, cy - 1, cap);
        ticks(c, frame);
    }

    /// The attack-move ticks: four crosshair ticks on the ring.
    fn ticks(c: &mut Canvas, frame: usize) {
        let (cx, cy) = (RING_CX, RING_CY - 1);
        let (body, navy, tip) = if frame == 0 {
            (98, 228, 28)
        } else {
            (14, 84, 4)
        };
        let mut tick = |cells: [(i32, i32); 2], shadows: [(i32, i32); 2], tip_at: (i32, i32)| {
            if frame == 1 {
                for (hx, hy) in cells.into_iter().chain(shadows) {
                    for (ox, oy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                        if c.get(hx + ox, hy + oy) == GROUND {
                            c.put(hx + ox, hy + oy, 201);
                        }
                    }
                }
            }
            for (hx, hy) in shadows {
                c.put(hx, hy, navy);
            }
            for (hx, hy) in cells {
                c.put(hx, hy, body);
            }
            c.put(tip_at.0, tip_at.1, tip);
        };
        tick([(cx, 7), (cx, 8)], [(cx + 1, 7), (cx + 1, 8)], (cx, 7));
        tick([(cx, 24), (cx, 25)], [(cx + 1, 24), (cx + 1, 25)], (cx, 25));
        tick(
            [(14, cy + 1), (15, cy + 1)],
            [(14, cy + 2), (15, cy + 2)],
            (14, cy + 1),
        );
        tick(
            [(37, cy + 1), (38, cy + 1)],
            [(37, cy + 2), (38, cy + 2)],
            (38, cy + 1),
        );
    }

    /// A factory in the lens, inside the
    /// attack-move ticks: attack-movers and standing units take every enemy
    /// building.
    pub(super) fn attack_buildings(c: &mut Canvas, frame: usize) {
        blank_bar(c, frame);
        let (cx, cy) = (RING_CX, RING_CY - 1);
        let (body, shadow) = if frame == 0 { (98, 228) } else { (14, 84) };
        let cells = c.glyph(&super::FACTORY, (cx - 3, cy - 3), body, shadow);
        // The roof line and the chimney's top in the arrow's white core.
        for &(x, y) in &cells {
            if !cells.contains(&(x, y - 1)) {
                c.put(x, y, 255);
            }
        }
        ticks(c, frame);
    }

    /// A solid X in the lens, its shadow to the right.
    pub(super) fn deselect(c: &mut Canvas, frame: usize) {
        let r = ramp(frame);
        blank_bar(c, frame);
        let (cx, cy) = (RING_CX, RING_CY - 1);
        for i in -3..4 {
            c.put(cx + i, cy + i, r.body);
            c.put(cx - i, cy + i, r.body);
        }
        for i in -3..4 {
            for (xx, yy) in [(cx + i + 1, cy + i), (cx - i + 1, cy + i)] {
                if c.get(xx, yy) != r.body {
                    c.put(xx, yy, r.shadow);
                }
            }
        }
        c.put(cx - 3, cy - 3, r.cap);
        c.put(cx + 3, cy - 3, r.cap);
    }
}

/// SIDEC02's buttons: the bar's texture in every button and a small gold
/// oval; the glyphs take the stock "I" bar's gold ramp.
mod soviet {
    use super::Canvas;
    use std::collections::HashSet;

    /// The oval's centre.
    const CX: i32 = 25;
    const CY: i32 = 18;

    /// Frame 0: dark stem with its shadow; pressed: white with a grey one.
    struct Ramp {
        body: u8,
        shadow: u8,
        cap: u8,
    }

    const fn ramp(frame: usize) -> Ramp {
        if frame == 0 {
            Ramp {
                body: 0x15,
                shadow: 0x84,
                cap: 0x23,
            }
        } else {
            Ramp {
                body: 0x02,
                shadow: 0x32,
                cap: 0x04,
            }
        }
    }

    /// Clear the "I" bar inside the oval: each row copies its texture.
    fn blank_bar(c: &mut Canvas) {
        for y in 13..24 {
            let texture = c.get(22, y);
            for x in 24..28 {
                c.put(x, y, texture);
            }
        }
    }

    /// A magnifier: a 7x7 lens ring with a handle to the lower right, its
    /// shadow below each cell.
    pub(super) fn zoom(c: &mut Canvas, frame: usize) {
        blank_bar(c);
        let r = ramp(frame);
        let (lx, ly) = (CX - 1, CY - 2);
        const RING: [(i32, i32); 16] = [
            (-3, -1),
            (-3, 0),
            (-3, 1),
            (3, -1),
            (3, 0),
            (3, 1),
            (-1, -3),
            (0, -3),
            (1, -3),
            (-1, 3),
            (0, 3),
            (1, 3),
            (-2, -2),
            (2, -2),
            (-2, 2),
            (2, 2),
        ];
        let mut cells: HashSet<(i32, i32)> =
            RING.iter().map(|&(dx, dy)| (lx + dx, ly + dy)).collect();
        for i in 0..2 {
            cells.insert((lx + 3 + i, ly + 3 + i));
            cells.insert((lx + 4 + i, ly + 3 + i));
        }
        let mut sorted: Vec<(i32, i32)> = cells.iter().copied().collect();
        sorted.sort_unstable();
        for &(xx, yy) in &sorted {
            if !cells.contains(&(xx, yy + 1)) {
                c.put(xx, yy + 1, r.shadow);
            }
        }
        for &(xx, yy) in &sorted {
            c.put(xx, yy, r.body);
        }
        c.put(lx - 2, ly - 2, r.cap);
        c.put(lx - 1, ly - 3, r.cap);
    }

    /// An arrow across the lens, with the attack-move ticks.
    pub(super) fn attack_move(c: &mut Canvas, frame: usize) {
        blank_bar(c);
        let r = ramp(frame);
        let cy = CY - 1;
        for xx in CX - 4..CX + 2 {
            c.put(xx, cy, r.body);
            c.put(xx, cy + 1, r.shadow);
        }
        for i in 0..3 {
            for yy in cy - 2 + i..cy + 3 - i {
                c.put(CX + 2 + i, yy, r.body);
            }
            c.put(CX + 2 + i, cy + 3 - i, r.shadow);
        }
        c.put(CX + 2, cy - 2, r.cap);
        c.put(CX + 3, cy - 1, r.cap);
        ticks(c, frame);
    }

    /// The attack-move ticks: four on the oval's axes in the ring's gold,
    /// each with a dark row under it.
    fn ticks(c: &mut Canvas, frame: usize) {
        let cy = CY - 1;
        let (gold, dark) = if frame == 0 {
            (0x15, 0x59)
        } else {
            (0x04, 0x2d)
        };
        for (tx, ty) in [(CX, 9), (CX, 25)] {
            c.put(tx, ty, gold);
            c.put(tx, ty + 1, gold);
            c.put(tx + 1, ty + 1, dark);
        }
        for (tx, ty) in [(14, cy + 1), (35, cy + 1)] {
            c.put(tx, ty, gold);
            c.put(tx + 1, ty, gold);
            c.put(tx, ty + 1, dark);
            c.put(tx + 1, ty + 1, dark);
        }
    }

    /// A factory in the lens, inside the
    /// attack-move ticks: attack-movers and standing units take every enemy
    /// building.
    pub(super) fn attack_buildings(c: &mut Canvas, frame: usize) {
        blank_bar(c);
        let r = ramp(frame);
        let cy = CY - 1;
        let cells = c.glyph(&super::FACTORY, (CX - 3, cy - 3), r.body, r.shadow);
        // The chimney's top in the cap.
        if let Some(&(x, y)) = cells.first() {
            c.put(x, y, r.cap);
        }
        ticks(c, frame);
    }

    /// A 1-pixel X across the lens, its shadow one pixel to the right.
    pub(super) fn deselect(c: &mut Canvas, frame: usize) {
        blank_bar(c);
        let r = ramp(frame);
        let cy = CY - 1;
        let cells: HashSet<(i32, i32)> = (-3..4)
            .flat_map(|i| [(CX + i, cy + i), (CX - i, cy + i)])
            .collect();
        let mut sorted: Vec<(i32, i32)> = cells.iter().copied().collect();
        sorted.sort_unstable();
        for &(xx, yy) in &sorted {
            if !cells.contains(&(xx + 1, yy)) {
                c.put(xx + 1, yy, r.shadow);
            }
        }
        for &(xx, yy) in &sorted {
            c.put(xx, yy, r.body);
        }
        c.put(CX - 3, cy - 3, r.cap);
        c.put(CX + 3, cy - 3, r.cap);
    }
}

#[cfg(all(test, tests_render_s_z))]
mod tests {
    use super::*;
    use crate::assets::shp_file::ShpFrame;

    fn plain_button(fill: [u8; 2]) -> ShpFile {
        ShpFile {
            width: 52,
            height: 32,
            frames: fill
                .into_iter()
                .map(|index| ShpFrame {
                    frame_x: 0,
                    frame_y: 0,
                    frame_width: 52,
                    frame_height: 32,
                    format: 0,
                    radar_color: [0; 3],
                    pixels: vec![index; 52 * 32],
                })
                .collect(),
        }
    }

    #[test]
    fn each_vera_command_gets_both_frames_with_a_glyph_on_the_base() {
        let base = plain_button([254, 7]);
        for side in [GlyphSide::Allied, GlyphSide::Soviet] {
            for command in 11..=14 {
                let drawn = button(&base, side, command).expect("a button");
                assert_eq!(drawn.frames.len(), 2);
                for (frame, source) in drawn.frames.iter().zip(&base.frames) {
                    assert_eq!(frame.pixels.len(), 52 * 32);
                    assert_ne!(frame.pixels, source.pixels, "{side:?} {command}");
                    // The corners keep the base: the ring and its ground stay.
                    assert_eq!(frame.pixels[0], source.pixels[0]);
                    assert_eq!(frame.pixels[52 * 32 - 1], source.pixels[0]);
                }
            }
        }
        assert!(button(&base, GlyphSide::Allied, 10).is_none());
        assert!(button(&plain_button([0, 0]), GlyphSide::Allied, 15).is_none());
    }

    #[test]
    fn a_smaller_or_one_frame_button_gets_no_glyph() {
        let mut small = plain_button([254, 254]);
        small.width = 20;
        assert!(button(&small, GlyphSide::Allied, 11).is_none());
        let mut single = plain_button([254, 254]);
        single.frames.truncate(1);
        assert!(button(&single, GlyphSide::Soviet, 12).is_none());
    }
}
