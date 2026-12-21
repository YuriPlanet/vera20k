//! Native MapClass playfield bounds and membership arithmetic.
//!
//! This is map-owned because both map preview/generation and deterministic sim
//! consume the same normalized `Size`/`LocalSize` fields. It depends only on
//! parsed map data and fixed packed-cell conventions, never on sim state.

use crate::map::cell_index::packed_cell_coord;
use crate::map::map_file::MapHeader;
use crate::map::resolved_terrain::NativeAllocatedCellCursor;

/// The five final MapClass fields consumed by the isometric playfield query.
///
/// gamemd-derived: active YR `MapClass::Set_Clipped_LocalSize @ 0x00567230`
/// establishes these fields, and `MapClass::IsCellInPlayfield @ 0x00578460`
/// consumes them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PlayfieldBounds {
    /// Signed `[Map] Size=` width (`MapClass + 0xF4`).
    pub base: i32,
    /// Final normalized `[Map] LocalSize=` left (`MapClass + 0xFC`).
    pub off_fc: i32,
    /// Final normalized `[Map] LocalSize=` top (`MapClass + 0x100`).
    pub off_100: i32,
    /// Final normalized `[Map] LocalSize=` width (`MapClass + 0x104`).
    pub off_104: i32,
    /// Final normalized `[Map] LocalSize=` height (`MapClass + 0x108`).
    pub off_108: i32,
}

impl PlayfieldBounds {
    /// Construct the live MapClass playfield fields from the raw map header.
    ///
    /// `MapHeader` preserves signed INI values in `u32` bit patterns. This
    /// reproduces signed `ClipRect @ 0x00421B60` followed by
    /// `MapClass::Set_Clipped_LocalSize @ 0x00567230`, including wrapping
    /// arithmetic for malformed headers and no post-cap saturation.
    pub fn from_map_header(header: &MapHeader) -> Self {
        Self::from_raw_local_size(
            header.width as i32,
            header.height as i32,
            [
                header.local_left as i32,
                header.local_top as i32,
                header.local_width as i32,
                header.local_height as i32,
            ],
        )
    }

    /// Normalize one raw LocalSize writer against the immutable map Size.
    ///
    /// In addition to the load path above, active YR trigger action 0x28 writes
    /// four new signed dwords and calls the same normalization immediately
    /// (`TriggerAction__Execute @ 0x006DD8B0` -> `FUN_006E21E0`). Keeping this
    /// here prevents trigger runtime from copying MapClass's clip/margin math.
    pub fn from_raw_local_size(
        size_width: i32,
        size_height: i32,
        raw_local_size: [i32; 4],
    ) -> Self {
        let [clipped_left, clipped_top, clipped_width, clipped_height] =
            crate::util::rect::clip_rect([0, 0, size_width, size_height], raw_local_size);

        let left = clipped_left.max(2);
        let top = clipped_top.max(2);
        let width_cap = size_width.wrapping_sub(left).wrapping_sub(2);
        let height_cap = size_height.wrapping_sub(top).wrapping_sub(6);

        Self {
            base: size_width,
            off_fc: left,
            off_100: top,
            off_104: clipped_width.min(width_cap),
            off_108: clipped_height.min(height_cap),
        }
    }

    /// Construct from already-normalized final fields.
    ///
    /// RMG establishes synthetic LocalSize `(2,5,genW,genH)` and immediately
    /// runs `0x00567230`; those values are stable under its clip/margin rules.
    /// This seam exists for that post-normalization RMG state, not raw headers,
    /// and for the explicit rect `MapClass::IsCellInViewRegion @ 0x00578640`
    /// tests in LocalSize's place.
    pub const fn from_normalized_local_size(
        map_width: i32,
        left: i32,
        top: i32,
        width: i32,
        height: i32,
    ) -> Self {
        Self {
            base: map_width,
            off_fc: left,
            off_100: top,
            off_104: width,
            off_108: height,
        }
    }

    /// Mode-zero `MapClass::IsCellInPlayfield @ 0x00578460`.
    ///
    /// This is pure geometry: it does not perform a CellClass lookup and uses
    /// `h = 0`. Every add/subtract/double is explicit wrapping i32 arithmetic,
    /// matching the x86 instructions and signed branches.
    #[inline]
    pub const fn contains_geometry_packed(self, x: i32, y: i32) -> bool {
        let (x, y) = packed_cell_coord(x, y);
        self.contains_with_height(x, y, 0)
    }

    /// Mode-one `MapClass::IsCellInPlayfield @ 0x00578460` after its caller
    /// supplies the selected CellClass's signed level and unsigned slope byte.
    /// `MapClass::IsCellInViewRegion @ 0x00578640` with checkLevel set is the
    /// same arithmetic over a caller's rect and the same `Size` width.
    #[inline]
    pub const fn contains_height_aware_packed(self, x: i32, y: i32, level: i8, slope: u8) -> bool {
        let (x, y) = packed_cell_coord(x, y);
        let height = self.slope_adjusted_height(x.wrapping_add(y), level, slope);
        self.contains_with_height(x, y, height)
    }

    /// Shared signed-level/slope adjustment in Map578460 and Map586E50.
    /// The clamp retains full i32 coordinates after correcting the side edges;
    /// the membership query supplies its packed-cell sum instead.
    #[inline]
    pub const fn slope_adjusted_height(self, sum: i32, level: i8, slope: u8) -> i32 {
        let mut height = level as i32;
        let slope_threshold = self
            .base
            .wrapping_add(4)
            .wrapping_add(self.off_100.wrapping_mul(2))
            .wrapping_add(height);
        if slope != 0 && sum < slope_threshold {
            height = height.wrapping_add(1);
        }
        height
    }

    #[inline]
    const fn contains_with_height(self, x: i32, y: i32, height: i32) -> bool {
        let sum = x.wrapping_add(y);
        let difference = x.wrapping_sub(y);
        let low = self
            .base
            .wrapping_add(self.off_100.wrapping_mul(2))
            .wrapping_add(height);
        let high = self
            .base
            .wrapping_add(2)
            .wrapping_add(self.off_108.wrapping_add(self.off_100).wrapping_mul(2))
            .wrapping_add(height);
        let right = self
            .off_104
            .wrapping_add(self.off_fc)
            .wrapping_mul(2)
            .wrapping_sub(self.base);
        let left = self.base.wrapping_sub(self.off_fc.wrapping_mul(2));

        low < sum && sum <= high && difference < right && difference.wrapping_neg() < left
    }
}

/// The allocated Size diamond (`MapClass::In_Bounds @ 0x00568300`).
///
/// A scenario's cells are exactly the ones `In_Bounds` admits:
/// `MapClass::Clear @ 0x00565B00` deletes every cell and nulls its slot
/// (`Clear_Scene @ 0x006851F0` calls it at 0x00685318, and `Full_Init` calls
/// `Clear_Scene` at 0x00686B65), then `MapClass::Resize @ 0x00565C10`
/// allocates a cell for each coordinate that passes the same test
/// (0x00566379..0x005663AD).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SizeDiamond {
    near: i32,
    far: i32,
}

impl SizeDiamond {
    pub(super) const fn from_size(width: i32, height: i32) -> Self {
        Self {
            near: width,
            far: width.wrapping_add(height.wrapping_mul(2)),
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) const fn from_bounds(near: i32, far: i32) -> Self {
        Self { near, far }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) const fn bounds(self) -> (i32, i32) {
        (self.near, self.far)
    }

    pub(super) const fn contains(self, x: i32, y: i32) -> bool {
        let sum = x + y;
        self.near < sum && x - y < self.near && y - x < self.near && sum <= self.far
    }

    /// The allocated cells in the order of the allocated-cell walk
    /// (`CellIterator_Init @ 0x00578350` / `Next @ 0x00578290`,
    /// [`NativeAllocatedCellCursor`]): rows of rising `x + y` from `W + 1`,
    /// each with rising `x`. `Next` returns null at the first coordinate
    /// outside the diamond, which ends the walk: past the far diagonal
    /// `x + y == W + 2H`, or at (2, 1) when `W` is 1, before the diagonal's
    /// other cells.
    pub(super) fn allocated_cells(self) -> AllocatedCellWalk {
        AllocatedCellWalk {
            cursor: NativeAllocatedCellCursor::reset(self.near),
            diamond: self,
        }
    }
}

/// [`SizeDiamond::allocated_cells`].
#[derive(Debug, Clone)]
pub struct AllocatedCellWalk {
    cursor: NativeAllocatedCellCursor,
    diamond: SizeDiamond,
}

impl Iterator for AllocatedCellWalk {
    type Item = (i32, i32);

    fn next(&mut self) -> Option<(i32, i32)> {
        let (x, y) = self.cursor.take_coord(self.diamond.near);
        self.diamond.contains(x, y).then_some((x, y))
    }
}

/// Live `MapClass::In_Bounds @ 0x00568300` widens signed cell words. Their
/// sum and differences fit i32 even at the packed coordinate limits.
pub const fn size_diamond_contains(width: i32, height: i32, cell: (i16, i16)) -> bool {
    SizeDiamond::from_size(width, height).contains(cell.0 as i32, cell.1 as i32)
}

/// `MapClass @ 0x00565660`, the inverse of [`local_to_packed_cell`]: a
/// cell's LocalSize-relative coordinate. With `w` the `Size=` width
/// (`+0xF4`), X is `(x - y + (w & 1)) >> 1` (arithmetic shift) plus `w / 2`
/// (toward zero) less the LocalSize left (`+0xFC`), Y is `y - w + x` less
/// the LocalSize top (`+0x100`), each kept as a signed 16-bit word.
pub const fn cell_to_local_packed(bounds: PlayfieldBounds, cell: (i16, i16)) -> (i16, i16) {
    let (x, y) = cell_to_local_point(bounds, cell);
    (x as i16, y as i16)
}

/// Map565520 writes the same projection to a Point with two 32-bit fields.
/// The edge selector compares those full values even for distant waypoints.
pub const fn cell_to_local_point(bounds: PlayfieldBounds, cell: (i16, i16)) -> (i32, i32) {
    let x = cell.0 as i32;
    let y = cell.1 as i32;
    let local_x = (x.wrapping_sub(y).wrapping_add(bounds.base & 1) >> 1)
        .wrapping_add(bounds.base / 2)
        .wrapping_sub(bounds.off_fc);
    let local_y = y
        .wrapping_sub(bounds.base)
        .wrapping_add(x)
        .wrapping_sub(bounds.off_100);
    (local_x, local_y)
}

/// Convert one LocalSize-relative coordinate through active
/// `MapClass::LocalToCell @ 0x005654A0`.
///
/// All arithmetic wraps as signed i32, both results truncate through the
/// packed signed-i16 cell ABI, and the half-row terms use arithmetic shifts.
pub const fn local_to_packed_cell(
    bounds: PlayfieldBounds,
    local_u: i32,
    local_v: i32,
) -> (i32, i32) {
    let q = local_u.wrapping_add(bounds.off_fc);
    let r = local_v.wrapping_add(bounds.off_100);
    let rx = q.wrapping_add(r.wrapping_add(1) >> 1);
    let ry = bounds.base.wrapping_add(r >> 1).wrapping_sub(q);
    (rx as i16 as i32, ry as i16 as i32)
}

/// `MapClass @ 0x00586AC0`: the LocalSize edge cell Fly's `Stop_Moving`
/// (`0x004CD06B`, `inset` set) and the ChemLauncher trigger action bring a
/// cell to. The cell's LocalSize-relative coordinate is formed as
/// [`cell_to_local_packed`] forms it, kept in 32 bits. When X lies strictly
/// nearer its half-span (`+0x104 / 2`) than Y does to its own (`+0x108 /
/// 2`, both halves toward zero), X is set to the edge on its side: `inset`
/// below the half, else the span less `inset`; otherwise Y is. The result
/// goes back through [`local_to_packed_cell`].
pub const fn playfield_edge_cell(
    bounds: PlayfieldBounds,
    cell: (i16, i16),
    inset: bool,
) -> (i16, i16) {
    let (mut local_x, mut local_y) = cell_to_local_point(bounds, cell);
    let half_x = bounds.off_104 / 2;
    let half_y = bounds.off_108 / 2;
    let inset = inset as i32;
    if local_x.wrapping_sub(half_x).wrapping_abs() < local_y.wrapping_sub(half_y).wrapping_abs() {
        local_x = if local_x < half_x {
            inset
        } else {
            bounds.off_104.wrapping_sub(inset)
        };
    } else {
        local_y = if local_y < half_y {
            inset
        } else {
            bounds.off_108.wrapping_sub(inset)
        };
    }
    let (x, y) = local_to_packed_cell(bounds, local_x, local_y);
    (x as i16, y as i16)
}

/// Packed corner coordinates for `MapClass::IsRectInPlayfield @ 0x00578390`.
/// Far-edge math wraps as i32 before each component truncates to signed i16;
/// zero and negative spans are intentionally not validated.
pub const fn rect_playfield_corners(x: i32, y: i32, width: i32, height: i32) -> [(i32, i32); 4] {
    let (near_x, near_y) = packed_cell_coord(x, y);
    let far_x = x.wrapping_add(width).wrapping_sub(1) as i16 as i32;
    let far_y = y.wrapping_add(height).wrapping_sub(1) as i16 as i32;
    [
        (near_x, near_y),
        (far_x, near_y),
        (near_x, far_y),
        (far_x, far_y),
    ]
}

/// Signed lepton component conversion used by the forced-height-aware wrapper
/// `MapClass::IsCoordInPlayfield @ 0x005785F0`.
pub const fn lepton_to_packed_cell_component(value: i32) -> i32 {
    (value / 256) as i16 as i32
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;

    fn header(size: (i32, i32), local: [i32; 4]) -> MapHeader {
        MapHeader {
            theater: "TEMPERATE".to_string(),
            fill: "Clear".to_string(),
            level: 0,
            width: size.0 as u32,
            height: size.1 as u32,
            local_left: local[0] as u32,
            local_top: local[1] as u32,
            local_width: local[2] as u32,
            local_height: local[3] as u32,
        }
    }

    #[test]
    fn playfield_bounds_from_map_header_matches_native_clipping_and_margins() {
        assert_eq!(
            PlayfieldBounds::from_map_header(&header((80, 80), [-5, -6, 100, 100])),
            PlayfieldBounds {
                base: 80,
                off_fc: 2,
                off_100: 2,
                off_104: 76,
                off_108: 72,
            }
        );
        assert_eq!(
            PlayfieldBounds::from_map_header(&header((0, 0), [0; 4])),
            PlayfieldBounds {
                base: 0,
                off_fc: 2,
                off_100: 2,
                off_104: -4,
                off_108: -8,
            }
        );
    }

    #[test]
    fn playfield_predicate_wraps_i32_like_gamemd() {
        let bounds = PlayfieldBounds {
            base: i32::MIN,
            off_fc: i32::MIN + 1,
            off_100: i32::MIN,
            off_104: i16::MIN.into(),
            off_108: i16::MIN.into(),
        };

        // This fixture crosses every bound-derived overflow site. The expected
        // verdict is the ordered wrapping-i32 formula from 0x005784AA..0x00578523.
        assert!(bounds.contains_geometry_packed(i16::MIN.into(), i16::MIN.into()));
        assert!(!bounds.contains_height_aware_packed(i16::MIN.into(), i16::MIN.into(), -128, 1,));
    }

    /// `0x00586AC0` run natively over four Size/LocalSize rectangles, cells
    /// in and around each and both insets: `tools/spatial_oracle/fly_stop`'s
    /// edge rows `[width, left, top, span x, span y, x, y, inset, x', y']`.
    #[test]
    fn playfield_edge_cell_matches_native_rows() {
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/fly_stop.json",
        ))
        .unwrap();
        let rows = corpus["edge"].as_array().unwrap();
        assert_eq!(rows.len(), 1352);
        for row in rows {
            let v: Vec<i32> = row
                .as_array()
                .unwrap()
                .iter()
                .map(|value| value.as_i64().unwrap() as i32)
                .collect();
            let bounds = PlayfieldBounds::from_normalized_local_size(v[0], v[1], v[2], v[3], v[4]);
            assert_eq!(
                playfield_edge_cell(bounds, (v[5] as i16, v[6] as i16), v[7] != 0),
                (v[8] as i16, v[9] as i16),
                "{row}"
            );
        }
    }

    #[test]
    fn playfield_bounds_are_asymmetric_exactly_where_the_test_is() {
        // Only the x+y upper bound is inclusive; the other three are strict.
        // Each assertion below sits one cell either side of a boundary.
        let field = PlayfieldBounds::from_map_header(&header((20, 20), [2, 5, 10, 8]));
        // sum bounds: (20 + 10, 20 + 10 + 16 + 2] = (30, 48]
        assert!(
            !field.contains_geometry_packed(15, 15),
            "sum 30 is excluded at the low end"
        );
        assert!(
            field.contains_geometry_packed(16, 15),
            "sum 31 is the first admitted"
        );
        assert!(
            field.contains_geometry_packed(24, 24),
            "sum 48 is admitted -- inclusive"
        );
        assert!(
            !field.contains_geometry_packed(25, 24),
            "sum 49 is past the inclusive top"
        );
        // diff bounds: (2*2 - 20, 2*2 - 20 + 20) = (-16, 4)
        let on_sum = |diff: i32| {
            // Pick a cell with sum 40 (inside) and the requested difference.
            let x = (40 + diff) / 2;
            let y = 40 - x;
            (x, y)
        };
        let (x, y) = on_sum(-16);
        assert!(
            !field.contains_geometry_packed(x, y),
            "diff -16 is excluded, strict"
        );
        let (x, y) = on_sum(-14);
        assert!(field.contains_geometry_packed(x, y), "diff -14 is inside");
        let (x, y) = on_sum(2);
        assert!(field.contains_geometry_packed(x, y), "diff 2 is inside");
        let (x, y) = on_sum(4);
        assert!(
            !field.contains_geometry_packed(x, y),
            "diff 4 is excluded, strict"
        );
    }

    #[test]
    fn raising_a_cell_shifts_the_band_rather_than_widening_it() {
        // Elevation moves both x+y bounds by the same amount: a raised cell
        // gains room at the far edge and loses exactly as much at the near
        // one. Widening instead of shifting would quietly enlarge the
        // playfield for every plateau on the map.
        let field = PlayfieldBounds::from_map_header(&header((20, 20), [2, 5, 10, 8]));
        // sum band at level 0 is (30, 48]; at level 1 it is (31, 49].
        assert!(
            field.contains_height_aware_packed(16, 15, 0, 0),
            "sum 31, flat"
        );
        assert!(
            !field.contains_height_aware_packed(16, 15, 1, 0),
            "sum 31 lost when raised"
        );
        assert!(
            !field.contains_height_aware_packed(25, 24, 0, 0),
            "sum 49, flat"
        );
        assert!(
            field.contains_height_aware_packed(25, 24, 1, 0),
            "sum 49 gained when raised"
        );
    }

    #[test]
    fn a_sloped_cell_near_the_near_edge_counts_one_step_higher() {
        // The ramp's upper lip already reads as the next level up, but only
        // close to the near edge — far from it the slope byte changes nothing.
        let field = PlayfieldBounds::from_map_header(&header((20, 20), [2, 5, 10, 8]));
        // sum 31 is inside when flat, and pushed out by the slope bump.
        assert!(
            field.contains_height_aware_packed(16, 15, 0, 0),
            "flat, admitted"
        );
        assert!(
            !field.contains_height_aware_packed(16, 15, 0, 1),
            "sloped, bumped out"
        );
        // sum 40 is far from the near edge, so the bump does not apply.
        assert_eq!(
            field.contains_height_aware_packed(20, 20, 0, 0),
            field.contains_height_aware_packed(20, 20, 0, 1),
            "slope is irrelevant away from the near edge"
        );
        // The sharp case: sum 49 sits one past the far bound. If the bump were
        // applied regardless of position it would drag the far bound out to 49
        // and admit this cell. It must stay excluded — the probe is what keeps
        // the bump local to the near edge.
        assert!(
            !field.contains_height_aware_packed(25, 24, 0, 1),
            "a sloped cell past the far bound is not rescued by the bump"
        );
    }

    #[test]
    fn elevation_never_moves_the_diff_bounds() {
        // Only x+y shifts. A cell outside on the diff axis stays outside no
        // matter how high it is.
        let field = PlayfieldBounds::from_map_header(&header((20, 20), [2, 5, 10, 8]));
        // diff 4 is excluded (strict upper bound), sum 40 is well inside.
        let (x, y) = (22, 18);
        assert_eq!(x - y, 4, "the fixture really is on diff 4");
        for level in 0..6i8 {
            assert!(
                !field.contains_height_aware_packed(x, y, level, 0),
                "still out at level {level}"
            );
        }
    }

    #[test]
    fn normalized_predicate_ignores_full_map_height_after_bounds_are_stable() {
        // Full map height participates in LocalSize normalization, but once the
        // authored LocalSize is stable only the full map width enters 0x00578460.
        let short = PlayfieldBounds::from_map_header(&header((20, 20), [2, 5, 10, 8]));
        let mut tall_header = header((20, 20), [2, 5, 10, 8]);
        tall_header.height = 500;
        assert_eq!(PlayfieldBounds::from_map_header(&tall_header), short);
    }

    #[test]
    fn colossal_orders_cover_the_playable_edge_without_changing_retail_tokens() {
        use super::{PlayfieldBounds, size_diamond_contains};
        use vera20k_sim_command::sim::command::{
            ArchiveRecord, CELL_TARGET_KIND, CommandRecord, EXTENDED_CELL_TARGET_KIND_V1,
            MegaMissionTarget,
        };

        let field = PlayfieldBounds::from_raw_local_size(504, 512, [2, 5, 500, 500]);
        let cell = |x, y| MegaMissionTarget::Cell { x, y };
        assert_eq!(cell(999, 510).order_token(), Ok((510999, CELL_TARGET_KIND)));
        assert_eq!(
            MegaMissionTarget::from_order_token(511000, CELL_TARGET_KIND),
            Some(cell(0, 511))
        );
        let wide = EXTENDED_CELL_TARGET_KIND_V1;
        assert_eq!(
            cell(1000, 510).order_token(),
            Ok(((510 << 16) | 1000, wide))
        );
        for (level, expected) in [(0, 72), (4, 110), (8, 156)] {
            let mut covered = 0;
            for x in 1000..1024 {
                for y in 1..1024 {
                    if size_diamond_contains(504, 512, (x, y))
                        && field.contains_height_aware_packed(x.into(), y.into(), level, 0)
                    {
                        let (value, kind) = cell(x, y).order_token().unwrap();
                        assert_eq!(kind, wide);
                        assert_eq!(
                            MegaMissionTarget::from_order_token(value, kind),
                            Some(cell(x, y))
                        );
                        covered += 1;
                    }
                }
            }
            assert_eq!(covered, expected);
        }
        for (x, y) in [(999, 510), (1000, 0), (1024, 510), (1000, -1), (1000, 1024)] {
            let value = (i32::from(y) << 16) | i32::from(x);
            assert_eq!(MegaMissionTarget::from_order_token(value, wide), None);
            if x >= 1000 {
                assert!(cell(x, y).order_token().is_err());
            }
        }
        let mut record = CommandRecord::encode(0, 0, 0, &[]).unwrap();
        let rally = ArchiveRecord {
            house_id: 1,
            frame: 1,
            entity_id: 7,
            target: cell(1000, 510),
        };
        rally.write_into(&mut record).unwrap();
        assert_eq!(ArchiveRecord::decode(&record), Some(rally));
    }
}
