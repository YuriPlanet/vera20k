//! Building foundation name table used by the original game.
//!
//! `Foundation=` is not a free-form `WxH` parser in gamemd.exe. INI values are
//! resolved through this fixed, case-insensitive table; unknown values fall back
//! to table entry 0 (`1x1`).

/// Resolved BuildingType foundation. The stock name is an input token, not a
/// free-form size. Ares owns declared dimensions, occupied cells and exit cells
/// independently; one resolved value follows the type into its existing cache.
/// Only a Rules read the Ares way installs `Custom` or `InvalidCustom`.
/// Every object's record copies its type's foundation, so the rare custom
/// shape sits behind a pointer and a stock one stays two bytes plus a tag.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Foundation {
    Stock(u8),
    Custom(Box<CustomFoundation>),
    /// A configuration the current 16-bit consumer interface cannot admit.
    /// Retained only until the process-registry validation rejects the load.
    InvalidCustom,
}

/// A stock foundation hashes as its table id alone, as it did while it was
/// the only variant, so a stock game's configuration hash is unchanged.
impl std::hash::Hash for Foundation {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        match self {
            Self::Stock(id) => id.hash(state),
            Self::Custom(custom) => {
                std::mem::discriminant(self).hash(state);
                custom.hash(state);
            }
            Self::InvalidCustom => std::mem::discriminant(self).hash(state),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct CustomFoundation {
    width: i32,
    height: i32,
    cells: Vec<(i16, i16)>,
    outline: Vec<(i16, i16)>,
}

impl Default for Foundation {
    fn default() -> Self {
        Self::Stock(DEFAULT_FOUNDATION_ID)
    }
}

impl From<&str> for Foundation {
    fn from(value: &str) -> Self {
        Self::Stock(foundation_id(value))
    }
}

impl From<String> for Foundation {
    fn from(value: String) -> Self {
        Self::from(value.as_str())
    }
}

impl std::fmt::Display for Foundation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

impl PartialEq<&str> for Foundation {
    fn eq(&self, other: &&str) -> bool {
        self.name() == *other
    }
}

impl Foundation {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Stock(id) => FOUNDATION_TABLE[usize::from(*id)].name,
            Self::Custom(_) => "Custom",
            Self::InvalidCustom => "Custom",
        }
    }

    pub fn selector(&self) -> u8 {
        match self {
            Self::Stock(id) => *id,
            Self::Custom(_) => 127,
            Self::InvalidCustom => 127,
        }
    }

    pub fn valid(&self) -> bool {
        match self {
            Self::Stock(id) => usize::from(*id) < FOUNDATION_TABLE.len(),
            Self::Custom(custom) => {
                u16::try_from(custom.width).is_ok()
                    && u16::try_from(custom.height).is_ok()
                    && custom.width.checked_mul(custom.height).is_some()
                    && custom.outline.len() >= 11
                    && custom.outline.last() == Some(&(0x7fff, 0x7fff))
                    && custom.cells.windows(2).all(|pair| pair[0] < pair[1])
                    && !custom.cells.contains(&(0x7fff, 0x7fff))
            }
            Self::InvalidCustom => false,
        }
    }

    pub fn dimensions(&self) -> (u16, u16) {
        match self {
            Self::Stock(id) => {
                let def = &FOUNDATION_TABLE[usize::from(*id)];
                (def.width, def.height)
            }
            Self::Custom(custom) => (
                u16::try_from(custom.width).expect("validated custom foundation width"),
                u16::try_from(custom.height).expect("validated custom foundation height"),
            ),
            Self::InvalidCustom => unreachable!("invalid foundation rejected before projection"),
        }
    }

    // `dimensions` answers BuildingTypeClass::GetFoundationWidth @ 0x0045EC90
    // for a custom foundation too: Ares 3.0 10015310 (hook 0x45EC90) returns
    // its CustomWidth, as 100152D0 (hook 0x45ECA0) its CustomHeight below.
    pub fn dimensions_leptons(&self) -> [i32; 2] {
        let (width, height) = self.dimensions();
        [i32::from(width) << 8, i32::from(height) << 8]
    }

    ///45ECA0 / installed Ares100152D0: the extra row is queried only when
    /// both the caller and Bib request it. Geometry itself excludes the bib.
    pub fn height_with_bib(&self, include_bib: bool, bib: bool) -> i32 {
        i32::from(self.dimensions().1) + i32::from(include_bib && bib)
    }

    /// Type+DFC, returned by45EC20, read in place: a stock rectangle row by
    /// row, the refinery's special list, or a custom foundation's cells in
    /// the executed Ares 1000DF78 sort/unique order (X first, then Y).
    pub fn cell_offsets(&self) -> impl Iterator<Item = (i16, i16)> + '_ {
        let (rectangle, listed): (Option<(u16, u16)>, &[(i16, i16)]) = match self {
            Self::Stock(id) => {
                let def = &FOUNDATION_TABLE[usize::from(*id)];
                if def.id == REFINERY_FOUNDATION_ID {
                    (None, &REFINERY_CELL_OFFSETS)
                } else {
                    (Some((def.width, def.height)), &[])
                }
            }
            Self::Custom(custom) => (None, &custom.cells),
            Self::InvalidCustom => unreachable!("invalid foundation rejected before projection"),
        };
        rectangle
            .into_iter()
            .flat_map(|(width, height)| {
                (0..height).flat_map(move |dy| (0..width).map(move |dx| (dx as i16, dy as i16)))
            })
            .chain(listed.iter().copied())
    }

    /// What a cursor `index` pairs into this type's occupy list reads, `None`
    /// for a `(0x7FFF, 0x7FFF)` terminator. A stock list is one row of a
    /// single constant table (`0x0089C900`, filled once at startup by
    /// `0x0045B1C0`; [`OCCUPY_ROW_PAIRS`]): the cells, the terminator, `(0, 0)`
    /// for the rest of the row, then the next foundation's row. Only a caller
    /// that steps over the terminator, as the original's survivors do, sees
    /// more than [`Self::cell_offsets`].
    ///
    /// Behind a custom foundation's own list, and behind the last row, there
    /// is no table to read, so VERA answers `None` there.
    pub fn occupy_table_entry(&self, index: usize) -> Option<(i16, i16)> {
        let Self::Stock(id) = self else {
            return self.cell_offsets().nth(index);
        };
        let row = FOUNDATION_TABLE.get(usize::from(*id) + index / OCCUPY_ROW_PAIRS)?;
        let column = index % OCCUPY_ROW_PAIRS;
        let cells = Self::Stock(row.id);
        cells
            .cell_offsets()
            .nth(column)
            .or_else(|| (column > cells.cell_offsets().count()).then_some((0, 0)))
    }

    /// Whether [`Self::cell_offsets`] yields `offset`, without walking it: a
    /// stock rectangle by its bounds, the refinery's eight-entry list, and a
    /// custom list by binary search over its sorted, unique cells.
    pub fn contains_cell_offset(&self, offset: (i16, i16)) -> bool {
        match self {
            Self::Stock(id) => {
                let def = &FOUNDATION_TABLE[usize::from(*id)];
                if def.id == REFINERY_FOUNDATION_ID {
                    REFINERY_CELL_OFFSETS.contains(&offset)
                } else {
                    let (dx, dy) = offset;
                    (0..i32::from(def.width)).contains(&i32::from(dx))
                        && (0..i32::from(def.height)).contains(&i32::from(dy))
                }
            }
            Self::Custom(custom) => custom.cells.binary_search(&offset).is_ok(),
            Self::InvalidCustom => unreachable!("invalid foundation rejected before projection"),
        }
    }

    pub fn custom_outline(&self) -> Option<&[(i16, i16)]> {
        match self {
            Self::Custom(custom) => Some(&custom.outline),
            _ => None,
        }
    }

    ///4A94F0 / Ares10011980 and6D50FB: cursor bounds come from the actual
    /// terminated cell list, independently of declared width/height.
    pub fn cell_bounds(&self) -> (i16, i16, i16, i16) {
        self.cell_offsets()
            .fold(None, |bounds, (x, y)| {
                let (min_x, min_y, max_x, max_y) = bounds.unwrap_or((512, 512, -512, -512));
                Some((min_x.min(x), min_y.min(y), max_x.max(x), max_y.max(y)))
            })
            .unwrap_or((0, 0, 0, 0))
    }

    pub fn placement_origin_at_cursor(&self, cursor: (u16, u16)) -> (u16, u16) {
        let (min_x, min_y, max_x, max_y) = self.cell_bounds();
        let offset = |min: i16, max: i16| {
            //4A94F0 returns the span only;4A8C9E does not compensate for a
            // nonzero minimum. DEC/NEG are word stores, then signed /2.
            let span = (i32::from(max) - i32::from(min) + 1).max(1) as i16;
            span.wrapping_sub(1).wrapping_neg() / 2
        };
        (
            cursor.0.wrapping_add_signed(offset(min_x, max_x)),
            cursor.1.wrapping_add_signed(offset(min_y, max_y)),
        )
    }

    /// The original ART dual-read precedes the Ares suffix. Once a custom
    /// foundation is installed, that suffix reinstalls the same geometry on
    /// every pass; the intervening stock selector is no longer consumed.
    pub(crate) fn read_stock_pass(
        &mut self,
        image: &str,
        type_id: &str,
        mut read: impl FnMut(&str, u8) -> u8,
    ) {
        match self {
            Self::Stock(id) => *id = read_building_foundation(*id, image, type_id, &mut read),
            _ => {}
        }
    }

    /// BuildingType ReadINI suffix464A49/464A56 ->1000DD40. Fixed ART
    /// [effective Image], once per extension; never a layered RULES key.
    /// Native execution: tools/rules_oracle/ares_foundation.json. Its caller
    /// runs it only for a Rules read the Ares way.
    pub(crate) fn read_custom_pass(&mut self, art: &crate::rules::ini_parser::IniSection) {
        let _ares = crate::rules::ares_switch::ares_reads();
        if matches!(self, Self::Custom(_) | Self::InvalidCustom)
            || !art
                .read_string("Foundation", "", 0x800)
                .eq_ignore_ascii_case("Custom")
        {
            return;
        }
        let width = art.read_int("Foundation.X", 0);
        let height = art.read_int("Foundation.Y", 0);
        let outline_len = art.read_int("FoundationOutline.Length", 0).max(10);
        // The world uses 16-bit foundation dimensions. Reject unsupported
        // resource sizes at loading, rather than changing native values. Ares
        // itself would require a contiguous outline allocation; cap that input
        // before a hostile resource can request multi-GB memory/work here.
        if u16::try_from(width).is_err()
            || u16::try_from(height).is_err()
            || width.checked_mul(height).is_none()
            || outline_len > 1_048_576
        {
            *self = Self::InvalidCustom;
            return;
        }
        let mut cells = Vec::new();
        // Invalid dimensions remain invalid state until registry validation
        // rejects the resource; no positive clamp or integer truncation.
        if u16::try_from(width).is_ok() && u16::try_from(height).is_ok() {
            for i in 0..width.checked_mul(height).unwrap_or(0) {
                let key = format!("Foundation.{i}");
                let Some([x, y]) = art.read_int_fields_present(&key, 0x800, [0, 0]) else {
                    break;
                };
                cells.push((x as i16, y as i16));
            }
        }
        cells.sort_unstable();
        cells.dedup();
        cells.truncate(
            cells
                .iter()
                .position(|&p| p == (0x7fff, 0x7fff))
                .unwrap_or(cells.len()),
        );
        let mut outline = Vec::new();
        for i in 0..outline_len {
            let key = format!("FoundationOutline.{i}");
            let pair = art
                .read_int_fields_present(&key, 0x800, [0, 0])
                .map_or((0x7fff, 0x7fff), |[x, y]| (x as i16, y as i16));
            outline.push(pair);
        }
        outline.push((0x7fff, 0x7fff));
        *self = Self::Custom(Box::new(CustomFoundation {
            width,
            height,
            cells,
            outline,
        }));
    }
}

// Shared with the engine's tests of custom foundations, which build it with
// `test-support`.
#[cfg(any(test, feature = "test-support"))]
#[path = "foundation_custom_tests.rs"]
pub mod custom_tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FoundationDef {
    pub id: u8,
    pub name: &'static str,
    pub width: u16,
    pub height: u16,
}

pub const DEFAULT_FOUNDATION_ID: u8 = 0;

pub const FOUNDATION_TABLE: [FoundationDef; 22] = [
    FoundationDef {
        id: 0,
        name: "1x1",
        width: 1,
        height: 1,
    },
    FoundationDef {
        id: 1,
        name: "2x1",
        width: 2,
        height: 1,
    },
    FoundationDef {
        id: 2,
        name: "1x2",
        width: 1,
        height: 2,
    },
    FoundationDef {
        id: 3,
        name: "2x2",
        width: 2,
        height: 2,
    },
    FoundationDef {
        id: 4,
        name: "2x3",
        width: 2,
        height: 3,
    },
    FoundationDef {
        id: 5,
        name: "3x2",
        width: 3,
        height: 2,
    },
    FoundationDef {
        id: 6,
        name: "3x3",
        width: 3,
        height: 3,
    },
    FoundationDef {
        id: 7,
        name: "3x5",
        width: 3,
        height: 5,
    },
    FoundationDef {
        id: 8,
        name: "4x2",
        width: 4,
        height: 2,
    },
    FoundationDef {
        id: 9,
        name: "3x3Refinery",
        width: 3,
        height: 3,
    },
    FoundationDef {
        id: 10,
        name: "1x3",
        width: 1,
        height: 3,
    },
    FoundationDef {
        id: 11,
        name: "3x1",
        width: 3,
        height: 1,
    },
    FoundationDef {
        id: 12,
        name: "4x3",
        width: 4,
        height: 3,
    },
    FoundationDef {
        id: 13,
        name: "1x4",
        width: 1,
        height: 4,
    },
    FoundationDef {
        id: 14,
        name: "1x5",
        width: 1,
        height: 5,
    },
    FoundationDef {
        id: 15,
        name: "2x6",
        width: 2,
        height: 6,
    },
    FoundationDef {
        id: 16,
        name: "2x5",
        width: 2,
        height: 5,
    },
    FoundationDef {
        id: 17,
        name: "5x3",
        width: 5,
        height: 3,
    },
    FoundationDef {
        id: 18,
        name: "4x4",
        width: 4,
        height: 4,
    },
    FoundationDef {
        id: 19,
        name: "3x4",
        width: 3,
        height: 4,
    },
    FoundationDef {
        id: 20,
        name: "6x4",
        width: 6,
        height: 4,
    },
    FoundationDef {
        id: 21,
        name: "0x0",
        width: 0,
        height: 0,
    },
];

pub fn foundation_def(value: &str) -> &'static FoundationDef {
    FOUNDATION_TABLE
        .iter()
        .find(|def| def.name.eq_ignore_ascii_case(value))
        .unwrap_or(&FOUNDATION_TABLE[DEFAULT_FOUNDATION_ID as usize])
}

/// Original ReadFoundation474DA0: ReadString528A10 at char[32], using
/// the current table name as default, then a case-insensitive fixed-table scan.
/// A present invalid (including empty) name resolves0. The string reader owns
/// the byte cap and CRT trim; repeating Unicode trim here changes native inputs.
/// Executable comparisons: spatial_oracle/engineer_bridge_cursor_caller.json.
pub fn read_foundation(section: &crate::rules::ini_parser::IniSection, current: u8) -> u8 {
    foundation_id(&section.read_string(
        "Foundation",
        FOUNDATION_TABLE[usize::from(current)].name,
        0x20,
    ))
}

/// BuildingType461225..46125D reads ART by effective RULES Image and then
/// stored type ID. Both reads receive the current value; the second result
/// replaces the first only when nonzero. The rules pass processor owns this
/// field; asset metadata installation cannot repeat a native ReadINI pass.
pub(crate) fn read_building_foundation(
    current: u8,
    image: &str,
    type_id: &str,
    mut read: impl FnMut(&str, u8) -> u8,
) -> u8 {
    let first = read(image, current);
    let second = read(type_id, first);
    if second == DEFAULT_FOUNDATION_ID {
        first
    } else {
        second
    }
}

pub fn foundation_id(value: &str) -> u8 {
    foundation_def(value).id
}

pub fn foundation_name(value: &str) -> &'static str {
    foundation_def(value).name
}

pub fn foundation_dimensions(value: &str) -> (u16, u16) {
    Foundation::from(value).dimensions()
}

/// Shared foundation-table span in world leptons. BuildingType Dimension2
/// @0x00464AF0 and XY-only consumers of cached type facts use this conversion.
pub fn foundation_dimensions_leptons(value: &str) -> [i32; 2] {
    Foundation::from(value).dimensions_leptons()
}

/// Manual cursor Cell -> foundation origin, in packed 16-bit map coordinates.
/// SetActive4A8C99..4A8CDA obtains list bounds from4A94F0, decrements and
/// negates each signed short, then divides toward zero. The fixed table's
/// bounds match these dimensions; the empty list has native minimum1.
/// Thus4wide means offset-1, not-2. LeftUp4ABA16 and UpdateCenter4A91B0
/// both add that offset with word wrapping. Simulation PLACE already carries
/// an origin and must not apply this cursor conversion again.
/// Native controls: tools/spatial_oracle/placement_render.json centering.
pub fn placement_origin_at_cursor(value: &str, cursor: (u16, u16)) -> (u16, u16) {
    Foundation::from(value).placement_origin_at_cursor(cursor)
}

/// Pairs in one row of the original's occupy table, whose rows
/// `0x0046152C..0x00461541` finds `0x78` bytes apart
/// ([`Foundation::occupy_table_entry`]).
const OCCUPY_ROW_PAIRS: usize = 30;

/// `3x3Refinery`'s table id.
const REFINERY_FOUNDATION_ID: u8 = 9;

/// `3x3Refinery`'s native list, which deliberately omits `(2, 1)`.
const REFINERY_CELL_OFFSETS: [(i16, i16); 8] = [
    (0, 0),
    (1, 0),
    (2, 0),
    (0, 1),
    (1, 1),
    (0, 2),
    (1, 2),
    (2, 2),
];

/// Exact sentinel-list contents for one native foundation, without the final
/// `(0x7FFF, 0x7FFF)` terminator ([`Foundation::cell_offsets`]).
///
/// All table entries are row-major rectangles except `3x3Refinery`, whose
/// native list deliberately omits `(2, 1)`. `0x0` has no cell offsets.
pub fn foundation_cell_offsets(value: &str) -> Vec<(i16, i16)> {
    Foundation::from(value).cell_offsets().collect()
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use super::*;

    #[test]
    fn stock_way_has_no_custom_foundation_extension() {
        use crate::rules::ini_parser::IniFile;
        use crate::rules::native_processing::RulesLayerStack;
        let rules = IniFile::from_str("[BuildingTypes]\n0=TEST\n[TEST]\nImage=ART\n");
        let art = IniFile::from_str(
            "[ART]\nFoundation=Custom\nFoundation.X=2\n\
            Foundation.Y=4\nFoundation.0=0,0\n",
        );
        let processed = RulesLayerStack::new(rules)
            .process_with_fixed_art(&art)
            .unwrap();
        let rules = crate::rules::ruleset::RuleSet::from_processed_rules(&processed).unwrap();
        assert_eq!(
            rules.object("TEST").unwrap().foundation,
            Foundation::default()
        );
    }

    /// The membership search relies on the reader keeping a custom list
    /// sorted and unique, whatever order the art lists its cells in.
    #[test]
    fn custom_cells_are_found_whatever_order_the_art_lists_them_in() {
        use crate::rules::ini_parser::IniFile;
        let art = IniFile::from_str(
            "[ART]\nFoundation=Custom\nFoundation.X=3\nFoundation.Y=2\n\
            Foundation.0=2,1\nFoundation.1=0,0\nFoundation.2=1,0\nFoundation.3=0,0\n",
        );
        let mut foundation = Foundation::default();
        foundation.read_custom_pass(art.section_or_empty("ART"));
        let listed = [(0, 0), (1, 0), (2, 1)];
        assert_eq!(foundation.cell_offsets().collect::<Vec<_>>(), listed);
        // Nothing is known to follow a custom list.
        assert_eq!(foundation.occupy_table_entry(2), Some((2, 1)));
        assert!((3..100).all(|index| foundation.occupy_table_entry(index).is_none()));
        for dx in -1..4 {
            for dy in -1..3 {
                assert_eq!(
                    foundation.contains_cell_offset((dx, dy)),
                    listed.contains(&(dx, dy)),
                    "({dx}, {dy})"
                );
            }
        }
    }

    /// The original's constant table read past a terminator: `(0, 0)` to the
    /// end of the 30-pair row, then the next foundation's row.
    #[test]
    fn occupy_table_entries_continue_past_a_terminator_into_the_next_row() {
        let read = |foundation: &str, indices: std::ops::Range<usize>| {
            let foundation = Foundation::from(foundation);
            indices
                .map(|index| foundation.occupy_table_entry(index))
                .collect::<Vec<_>>()
        };
        let two_by_two = [(0, 0), (1, 0), (0, 1), (1, 1)].map(Some);
        let two_by_three = [(0, 0), (1, 0), (0, 1), (1, 1), (0, 2), (1, 2)].map(Some);
        assert_eq!(read("2x2", 0..4), two_by_two);
        assert_eq!(read("2x2", 4..5), [None]);
        assert_eq!(read("2x2", 5..30), [Some((0, 0)); 25]);
        assert_eq!(read("2x2", 30..36), two_by_three);
        assert_eq!(read("2x2", 36..37), [None]);
        assert_eq!(read("2x2", 37..60), [Some((0, 0)); 23]);
        // The refinery's row is its own eight-cell list, not a rectangle.
        assert_eq!(read("3x3Refinery", 7..9), [Some((2, 2)), None]);
        // The last row is `0x0`'s: a terminator, then zeros, then no table.
        assert_eq!(read("0x0", 0..2), [None, Some((0, 0))]);
        assert_eq!(read("0x0", 29..32), [Some((0, 0)), None, None]);
    }

    #[test]
    fn manual_cursor_origins_match_original_foundation_bounds_and_word_wrap() {
        let packet: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/placement_render.json",
        ))
        .unwrap();
        let centering = &packet["centering"];
        let controls = centering["controls"].as_array().unwrap();
        let edges = centering["edge_controls"].as_array().unwrap();
        assert_eq!(controls.len(), FOUNDATION_TABLE.len());
        assert_eq!(edges.len(), 5);
        for row in controls.iter().chain(edges) {
            let selector = row["input"]["selector"].as_u64().unwrap();
            let named = controls
                .iter()
                .find(|control| control["input"]["selector"].as_u64() == Some(selector))
                .unwrap();
            let name = named["input"]["name"].as_str().unwrap();
            assert_eq!(u64::from(foundation_id(name)), selector);
            let packed = |value: &serde_json::Value| {
                (
                    value[0].as_i64().unwrap() as u16,
                    value[1].as_i64().unwrap() as u16,
                )
            };
            assert_eq!(
                placement_origin_at_cursor(name, packed(&row["input"]["center"])),
                packed(&row["output"]["marker_origin"]),
                "native selector {selector}, cursor {}",
                row["input"]["center"],
            );
            if let Some(bounds) = row["output"].get("bounds") {
                let def = foundation_def(name);
                assert_eq!((def.width.max(1), def.height.max(1)), packed(bounds));
            }
        }
    }

    #[test]
    fn fixed_table_is_case_insensitive() {
        assert_eq!(foundation_id("3x3refinery"), 9);
        assert_eq!(foundation_dimensions("3x3Refinery"), (3, 3));
    }

    #[test]
    fn unknown_values_fall_back_to_1x1() {
        assert_eq!(foundation_id("7x7"), 0);
        assert_eq!(foundation_dimensions("custom"), (1, 1));
    }

    #[test]
    fn gsi_04_05_hidden_foundation_offsets_match_native_special_lists() {
        assert_eq!(
            foundation_cell_offsets("3x3Refinery"),
            vec![
                (0, 0),
                (1, 0),
                (2, 0),
                (0, 1),
                (1, 1),
                (0, 2),
                (1, 2),
                (2, 2),
            ]
        );
        assert!(foundation_cell_offsets("0x0").is_empty());
        assert_eq!(
            foundation_cell_offsets("2x2"),
            vec![(0, 0), (1, 0), (0, 1), (1, 1)]
        );
    }
}
