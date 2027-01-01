//! Decimal cells in map text. Keep the original three X digits for
//! ordinary cells, even when the same map needs wider columns elsewhere.
//! A marked map writes a leading 1 and four digits per axis (1YYYYXXXX)
//! for X >= 1000. These keys stay unique, numeric and in file order.

use crate::map::cell_index::MAX_CELL_SIDE;
use crate::rules::ini_parser::IniFile;

pub(super) const FORMAT_KEY: &str = "VeraCellFormat";
pub(super) const WIDE_VERSION: i32 = 1;
const RADIX: i32 = 1000;
const WIDE_RADIX: i32 = 10_000;
const PREFIX: i32 = WIDE_RADIX * WIDE_RADIX;

pub(super) fn needs_wide(x: u16, y: u16) -> bool {
    (RADIX as u16..MAX_CELL_SIDE).contains(&x) && y < MAX_CELL_SIDE
}

pub(super) fn encode(x: u16, y: u16) -> i32 {
    let (base, stride) = if needs_wide(x, y) {
        (PREFIX, WIDE_RADIX)
    } else {
        (0, RADIX)
    };
    base + i32::from(y) * stride + i32::from(x)
}

#[derive(Clone, Copy)]
pub(super) enum CellText {
    Decimal,
    Wide,
}

impl CellText {
    pub(super) fn from_ini(ini: &IniFile) -> Self {
        if ini.section_or_empty("Map").read_int(FORMAT_KEY, 0) == WIDE_VERSION {
            Self::Wide
        } else {
            Self::Decimal
        }
    }

    pub(super) fn decode(self, value: i32) -> Option<(u16, u16)> {
        if matches!(self, Self::Wide) && (PREFIX..2 * PREFIX).contains(&value) {
            let digits = value - PREFIX;
            let (x, y) = ((digits % WIDE_RADIX) as u16, (digits / WIDE_RADIX) as u16);
            return needs_wide(x, y).then_some((x, y));
        }
        // Retain signed division and word narrowing for legacy input.
        Some(((value % RADIX) as u16, (value / RADIX) as u16))
    }
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;
    use crate::map::overlay::parse_terrain_objects;
    use crate::map::waypoints::parse_waypoints;

    #[test]
    fn legacy_cells_keep_signed_and_old_format_reading_without_a_marker() {
        let legacy = IniFile::from_str(
            "[Waypoints]\n0=105101000\n1=-1001\n[Terrain]\n105101000=TREE01\n-1001=TREE02\n",
        );
        let waypoints = parse_waypoints(&legacy);
        let terrain = parse_terrain_objects(&legacy, 4);
        for (index, cell) in [(0, (0, 105101u32 as u16)), (1, (u16::MAX, u16::MAX))] {
            let w = waypoints[&index];
            let t = &terrain[index as usize];
            assert_eq!((w.rx, w.ry), cell);
            assert_eq!((t.rx, t.ry), cell);
        }
        let old = IniFile::from_str(
            "[Map]\nVeraCellFormat=1\n[Waypoints]\n0=130\n[Terrain]\n130=TREE01\n",
        );
        let t = &parse_terrain_objects(&old, 3)[0];
        assert_eq!((t.rx, t.ry), (2, 1));
        assert_eq!(parse_waypoints(&old)[&0].rx, 130);
    }

    #[test]
    fn extended_values_have_one_spelling_and_stay_in_bounds() {
        for value in [105100999, 105101024, 110241000, 199999999] {
            assert_eq!(CellText::Wide.decode(value), None);
        }
        for x in 1000..MAX_CELL_SIDE {
            for y in 0..MAX_CELL_SIDE {
                assert_eq!(CellText::Wide.decode(encode(x, y)), Some((x, y)));
            }
        }
    }
}
