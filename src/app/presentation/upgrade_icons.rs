//! VERA's upgrade symbols: small pixel icons for the upgrade crates an
//! object holds (`sim::crates::UpgradeKind`; the Upgrade Crate Limit and
//! Extra Upgrade Crates options add levels and kinds): a row under each
//! upgraded unit the local player sees, and the gained icons rising over a
//! unit for a moment when it gains one. Drawn as solid quads in the status
//! label material, so no art is needed. `[VERA] UpgradeSymbols=` turns them
//! off.
//!
//! The gain pop-up is presentation only: [`UpgradeGains::note`] compares
//! each object's counts with the ones it saw at the last simulation frame.

use crate::render::batch::SpriteInstance;
use crate::sim::crates::{UPGRADE_KINDS, UpgradeKind};
use std::collections::HashMap;

/// Icon size in pixels, without the one-pixel outline.
const ICON: usize = 7;
/// How long a gain pop-up shows, in milliseconds.
const POPUP_MS: u64 = 1600;
/// How far a pop-up rises over its life, in pixels.
const POPUP_RISE: f32 = 16.0;

/// One icon: rows of palette letters, `.` empty.
struct Icon {
    rows: [&'static str; ICON],
    palette: &'static [(u8, [f32; 3])],
}

const fn rgb(r: u8, g: u8, b: u8) -> [f32; 3] {
    [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0]
}

const ARMOR: Icon = Icon {
    rows: [
        "BBBBBBB", "BWAAAAB", "BWAAAAB", "BAAAAAB", ".BAAAB.", "..BAB..", "...B...",
    ],
    palette: &[
        (b'B', rgb(90, 120, 170)),
        (b'A', rgb(150, 185, 235)),
        (b'W', rgb(235, 245, 255)),
    ],
};

const FIREPOWER: Icon = Icon {
    rows: [
        "...R...", "..RR...", "..RYR..", ".RYYR..", ".RYWYR.", "RYWWWYR", ".RYYYR.",
    ],
    palette: &[
        (b'R', rgb(225, 50, 20)),
        (b'Y', rgb(255, 170, 30)),
        (b'W', rgb(255, 245, 160)),
    ],
};

const SPEED: Icon = Icon {
    rows: [
        "C..C...", ".C..C..", "..C..C.", "...C..C", "..C..C.", ".C..C..", "C..C...",
    ],
    palette: &[(b'C', rgb(80, 230, 255))],
};

const RANGE: Icon = Icon {
    rows: [
        "..GGG..", ".G.W.G.", "G..W..G", "GWW.WWG", "G..W..G", ".G.W.G.", "..GGG..",
    ],
    palette: &[(b'G', rgb(150, 240, 110)), (b'W', rgb(240, 255, 230))],
};

const RATE_OF_FIRE: Icon = Icon {
    rows: [
        ".W.W.W.", ".Y.Y.Y.", ".Y.Y.Y.", ".O.O.O.", ".O.O.O.", ".O.O.O.", ".D.D.D.",
    ],
    palette: &[
        (b'W', rgb(255, 250, 200)),
        (b'Y', rgb(255, 215, 60)),
        (b'O', rgb(220, 150, 40)),
        (b'D', rgb(150, 95, 30)),
    ],
};

const HP: Icon = Icon {
    rows: [
        ".RR.RR.", "RPRRRRR", "RRRRRRR", "RRRRRRR", ".RRRRR.", "..RRR..", "...R...",
    ],
    palette: &[(b'R', rgb(230, 30, 50)), (b'P', rgb(255, 170, 180))],
};

const HEALING: Icon = Icon {
    rows: [
        "..GGG..", "..GWG..", "GGGWGGG", "GWWWWWG", "GGGWGGG", "..GWG..", "..GGG..",
    ],
    palette: &[(b'G', rgb(40, 190, 70)), (b'W', rgb(220, 255, 220))],
};

fn icon(kind: UpgradeKind) -> &'static Icon {
    match kind {
        UpgradeKind::Armor => &ARMOR,
        UpgradeKind::Firepower => &FIREPOWER,
        UpgradeKind::Speed => &SPEED,
        UpgradeKind::Range => &RANGE,
        UpgradeKind::RateOfFire => &RATE_OF_FIRE,
        UpgradeKind::Hp => &HP,
        UpgradeKind::Healing => &HEALING,
    }
}

/// 3x5 digits for a level above one.
const DIGITS: [[&str; 5]; 10] = [
    ["###", "#.#", "#.#", "#.#", "###"],
    [".#.", "##.", ".#.", ".#.", "###"],
    ["###", "..#", "###", "#..", "###"],
    ["###", "..#", "###", "..#", "###"],
    ["#.#", "#.#", "###", "..#", "..#"],
    ["###", "#..", "###", "..#", "###"],
    ["###", "#..", "###", "#.#", "###"],
    ["###", "..#", "..#", ".#.", ".#."],
    ["###", "#.#", "###", "#.#", "###"],
    ["###", "#.#", "###", "..#", "###"],
];

/// A pixel grid with its colours, before the outline.
#[derive(Clone)]
struct Glyph {
    width: usize,
    height: usize,
    pixels: Vec<Option<[f32; 3]>>,
    /// Its quads, made once ([`Self::runs_of`]): x, y and length in outline
    /// pixels, and the colour.
    runs: Vec<(isize, isize, usize, [f32; 3])>,
}

/// The icons' glyphs, made once.
static ICON_GLYPHS: std::sync::LazyLock<Vec<Glyph>> =
    std::sync::LazyLock::new(|| UpgradeKind::ALL.into_iter().map(Glyph::of_icon).collect());

fn icon_glyph(kind: UpgradeKind) -> &'static Glyph {
    &ICON_GLYPHS[kind as usize]
}

impl Glyph {
    fn of_icon(kind: UpgradeKind) -> Self {
        let icon = icon(kind);
        let mut pixels = Vec::with_capacity(ICON * ICON);
        for row in icon.rows {
            for byte in row.bytes() {
                pixels.push(
                    icon.palette
                        .iter()
                        .find(|(letter, _)| *letter == byte)
                        .map(|(_, colour)| *colour),
                );
            }
        }
        Self::with_runs(ICON, ICON, pixels)
    }

    fn of_number(n: u16) -> Self {
        let text = n.to_string();
        let width = text.len() * 4 - 1;
        let mut pixels = vec![None; width * 5];
        for (i, digit) in text.bytes().enumerate() {
            for (y, row) in DIGITS[usize::from(digit - b'0')].iter().enumerate() {
                for (x, byte) in row.bytes().enumerate() {
                    if byte == b'#' {
                        pixels[y * width + i * 4 + x] = Some([1.0, 1.0, 1.0]);
                    }
                }
            }
        }
        Self::with_runs(width, 5, pixels)
    }

    fn at(&self, x: isize, y: isize) -> Option<[f32; 3]> {
        if x < 0 || y < 0 || x as usize >= self.width || y as usize >= self.height {
            return None;
        }
        self.pixels[y as usize * self.width + x as usize]
    }

    /// Width and height with the outline.
    fn outer(&self) -> (f32, f32) {
        ((self.width + 2) as f32, (self.height + 2) as f32)
    }

    fn with_runs(width: usize, height: usize, pixels: Vec<Option<[f32; 3]>>) -> Self {
        let mut glyph = Self {
            width,
            height,
            pixels,
            runs: Vec::new(),
        };
        glyph.runs = glyph.runs_of();
        glyph
    }

    /// The glyph's horizontal runs of one colour in outline pixels (its
    /// pixels moved one right and down): a black outline around every
    /// coloured pixel, then the pixels.
    fn runs_of(&self) -> Vec<(isize, isize, usize, [f32; 3])> {
        let (w, h) = (self.width as isize, self.height as isize);
        let outline = |x: isize, y: isize| {
            self.at(x, y).is_none()
                && (-1..=1).any(|dy| (-1..=1).any(|dx| self.at(x + dx, y + dy).is_some()))
        };
        let mut runs = Vec::new();
        for y in -1..=h {
            let mut x = -1;
            while x <= w {
                if !outline(x, y) {
                    x += 1;
                    continue;
                }
                let start = x;
                while x <= w && outline(x, y) {
                    x += 1;
                }
                runs.push((start + 1, y + 1, (x - start) as usize, [0.0; 3]));
            }
        }
        for y in 0..h {
            let mut x = 0;
            while x < w {
                let Some(colour) = self.at(x, y) else {
                    x += 1;
                    continue;
                };
                let start = x;
                while x < w && self.at(x, y) == Some(colour) {
                    x += 1;
                }
                runs.push((start + 1, y + 1, (x - start) as usize, colour));
            }
        }
        runs
    }

    /// Quads for the glyph with its top-left outline corner at `origin`,
    /// `scale` pixels per pixel.
    fn push(&self, out: &mut Quads, origin: [f32; 2], scale: f32, alpha: f32) {
        for &(x, y, run, colour) in &self.runs {
            out.quad(origin, scale, (x, y), run, colour, alpha);
        }
    }
}

/// Quads in world pixels, clipped to the tactical view.
struct Quads {
    out: Vec<SpriteInstance>,
    /// The tactical view in world pixels: x, y, right, bottom.
    clip: [f32; 4],
}

impl Quads {
    fn quad(
        &mut self,
        origin: [f32; 2],
        scale: f32,
        (x, y): (isize, isize),
        run: usize,
        tint: [f32; 3],
        alpha: f32,
    ) {
        let left = origin[0] + x as f32 * scale;
        let top = origin[1] + y as f32 * scale;
        let right = (left + run as f32 * scale).min(self.clip[2]);
        let bottom = (top + scale).min(self.clip[3]);
        let (left, top) = (left.max(self.clip[0]), top.max(self.clip[1]));
        if right <= left || bottom <= top {
            return;
        }
        self.out.push(SpriteInstance {
            position: [left, top],
            size: [right - left, bottom - top],
            uv_origin: [0.0, 0.0],
            uv_size: [1.0, 1.0],
            tint,
            alpha,
            ..Default::default()
        });
    }
}

/// The glyphs of a row: each kind's icon, a level above one as a number
/// after it.
fn row_glyphs(
    kinds: impl Iterator<Item = (UpgradeKind, u16)>,
) -> Vec<std::borrow::Cow<'static, Glyph>> {
    let mut glyphs = Vec::new();
    for (kind, level) in kinds {
        glyphs.push(std::borrow::Cow::Borrowed(icon_glyph(kind)));
        if level > 1 {
            glyphs.push(std::borrow::Cow::Owned(Glyph::of_number(level)));
        }
    }
    glyphs
}

/// Lays `glyphs` out centred on `center_x` with their top at `top`, bottoms
/// aligned, and returns the quads.
fn layout(
    glyphs: &[std::borrow::Cow<'static, Glyph>],
    center_x: f32,
    top: f32,
    scale: f32,
    alpha: f32,
    quads: &mut Quads,
) {
    let width: f32 = glyphs.iter().map(|g| g.outer().0 * scale).sum();
    let height = glyphs.iter().map(|g| g.outer().1).fold(0.0, f32::max) * scale;
    let mut x = (center_x - width / 2.0).round();
    for glyph in glyphs {
        let (w, h) = glyph.outer();
        glyph.push(quads, [x, top.round() + height - h * scale], scale, alpha);
        x += w * scale;
    }
}

/// The row of an object's upgrade symbols under it and, while `popup` (its
/// [`UpgradeGains::popup`]) shows, the gained icons over it. `screen` is the
/// object's `GetCoords` point in world pixels; `clip` the tactical view in
/// world pixels (x, y, width, height).
pub(crate) fn object_instances(
    levels: [u16; UPGRADE_KINDS],
    popup: Option<(u64, u8)>,
    screen: [f32; 2],
    clip: [f32; 4],
    wall_ms: u64,
) -> Vec<SpriteInstance> {
    let mut quads = Quads {
        out: Vec::new(),
        clip: [clip[0], clip[1], clip[0] + clip[2], clip[1] + clip[3]],
    };
    let glyphs = row_glyphs(
        UpgradeKind::ALL
            .into_iter()
            .map(|kind| (kind, levels[kind as usize]))
            .filter(|(_, level)| *level > 0),
    );
    if !glyphs.is_empty() {
        layout(&glyphs, screen[0], screen[1] + 8.0, 1.0, 1.0, &mut quads);
    }
    if let Some((started, mask)) = popup {
        let age = wall_ms.saturating_sub(started) as f32 / POPUP_MS as f32;
        let alpha = if age < 0.6 { 1.0 } else { (1.0 - age) / 0.4 };
        let glyphs: Vec<std::borrow::Cow<'static, Glyph>> = UpgradeKind::ALL
            .into_iter()
            .filter(|k| mask & (1 << *k as u8) != 0)
            .map(|kind| std::borrow::Cow::Borrowed(icon_glyph(kind)))
            .collect();
        layout(
            &glyphs,
            screen[0],
            screen[1] - 46.0 - POPUP_RISE * age,
            2.0,
            alpha.clamp(0.0, 1.0),
            &mut quads,
        );
    }
    quads.out
}

/// The counts seen per object at the last simulation frame, and the gain
/// pop-ups running: presentation state the match presentation owns.
#[derive(Debug, Default)]
pub(crate) struct UpgradeGains {
    frame: Option<u32>,
    levels: HashMap<u64, [u16; UPGRADE_KINDS]>,
    popups: HashMap<u64, (u64, u8)>,
}

impl UpgradeGains {
    /// Compares every object's counts with the last simulation frame's and
    /// starts a pop-up for each object that gained a kind while its symbols
    /// show (the third value), so a gain made out of sight never pops up. A
    /// new match, a load or a jump of the frame only takes the counts in.
    /// `objects` are the presentation frame's records.
    pub(crate) fn note(
        &mut self,
        frame: u32,
        objects: impl Iterator<Item = (u64, [u16; UPGRADE_KINDS], bool)>,
        wall_ms: u64,
    ) {
        if self.frame == Some(frame) {
            return;
        }
        let fresh = self
            .frame
            .is_none_or(|last| frame < last || frame > last.saturating_add(300));
        self.frame = Some(frame);
        if fresh {
            self.popups.clear();
            self.levels.clear();
        }
        self.popups
            .retain(|_, (started, _)| wall_ms.saturating_sub(*started) < POPUP_MS);
        let mut shown = Vec::new();
        let seen: HashMap<u64, [u16; UPGRADE_KINDS]> = objects
            .filter(|(_, levels, _)| *levels != [0; UPGRADE_KINDS])
            .inspect(|(id, _, visible)| {
                if *visible {
                    shown.push(*id);
                }
            })
            .map(|(id, levels, _)| (id, levels))
            .collect();
        if !fresh {
            for id in shown {
                let levels = seen[&id];
                let before = self.levels.get(&id).copied().unwrap_or_default();
                let mask = (0..UPGRADE_KINDS)
                    .filter(|&kind| levels[kind] > before[kind])
                    .fold(0_u8, |mask, kind| mask | (1 << kind));
                if mask != 0 {
                    self.popups.insert(id, (wall_ms, mask));
                }
            }
        }
        // An object out of the frame (a passenger, say) keeps its last
        // counts, so coming back out is no gain.
        self.levels.extend(seen);
    }

    /// `id`'s running pop-up: when it started and the kinds gained.
    pub(crate) fn popup(&self, id: u64, wall_ms: u64) -> Option<(u64, u8)> {
        self.popups
            .get(&id)
            .copied()
            .filter(|(started, _)| wall_ms.saturating_sub(*started) < POPUP_MS)
    }
}

#[cfg(all(test, tests_app_presentation))]
mod tests {
    use super::*;

    #[test]
    fn every_icon_row_is_seven_wide_and_uses_its_palette() {
        for kind in UpgradeKind::ALL {
            let icon = icon(kind);
            for row in icon.rows {
                assert_eq!(row.len(), ICON, "{kind:?}");
                for byte in row.bytes() {
                    assert!(
                        byte == b'.' || icon.palette.iter().any(|(l, _)| *l == byte),
                        "{kind:?} {}",
                        byte as char
                    );
                }
            }
        }
    }

    #[test]
    fn a_level_above_one_follows_its_icon_as_a_number() {
        let glyphs = row_glyphs([(UpgradeKind::Armor, 1), (UpgradeKind::Range, 12)].into_iter());
        assert_eq!(glyphs.len(), 3);
        assert_eq!(glyphs[2].width, 7);
        let mut quads = Quads {
            out: Vec::new(),
            clip: [0.0, 0.0, 1000.0, 1000.0],
        };
        layout(&glyphs, 100.0, 50.0, 1.0, 1.0, &mut quads);
        let left = quads
            .out
            .iter()
            .map(|q| q.position[0])
            .fold(f32::MAX, f32::min);
        let right = quads
            .out
            .iter()
            .map(|q| q.position[0] + q.size[0])
            .fold(0.0, f32::max);
        // 9 + 9 + 9 pixels with outlines, centred on 100.
        assert_eq!((left, right), (87.0, 114.0));
    }

    #[test]
    fn quads_outside_the_tactical_view_are_cut() {
        let mut quads = Quads {
            out: Vec::new(),
            clip: [0.0, 0.0, 10.0, 10.0],
        };
        icon_glyph(UpgradeKind::Hp).push(&mut quads, [5.0, 5.0], 1.0, 1.0);
        assert!(
            quads
                .out
                .iter()
                .all(|q| q.position[0] + q.size[0] <= 10.0 && q.position[1] + q.size[1] <= 10.0)
        );
    }

    /// A gain starts a pop-up of the gained kinds only; the first frame
    /// seen, and an object coming back with the counts it left with, start
    /// none.
    #[test]
    fn a_gain_pops_up_its_kinds_and_a_fresh_match_does_not() {
        let mut gains = UpgradeGains::default();
        let mut levels = [0; UPGRADE_KINDS];
        levels[UpgradeKind::Armor as usize] = 1;
        gains.note(10, [(7, levels, true)].into_iter(), 1000);
        assert_eq!(gains.popup(7, 1000), None);
        levels[UpgradeKind::Range as usize] = 1;
        // Out of sight, a gain is taken in without a pop-up.
        let mut hidden = levels;
        hidden[UpgradeKind::Hp as usize] = 1;
        gains.note(
            11,
            [(7, levels, true), (8, hidden, false)].into_iter(),
            1100,
        );
        assert_eq!(gains.popup(8, 1100), None);
        assert_eq!(
            gains.popup(7, 1200),
            Some((1100, 1 << UpgradeKind::Range as u8))
        );
        assert_eq!(gains.popup(7, 1100 + POPUP_MS), None);
        gains.note(12, std::iter::empty(), 1200);
        gains.note(13, [(7, levels, true)].into_iter(), 1300);
        assert_eq!(
            gains.popup(7, 1300),
            Some((1100, 1 << UpgradeKind::Range as u8))
        );
    }
}
