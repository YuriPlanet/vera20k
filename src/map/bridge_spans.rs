//! Explicit elevated spans. A crossing shares horizontal coordinates only.
//! The legacy OverlayPack and ground surface remain independent of this index.
use crate::map::bridge_facts::{BridgeFlagStamp, BridgeStampSlot};
use crate::map::map_file::MapHeader;
use crate::rules::ini_parser::{IniFile, IniSection};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub type Point = (u16, u16);
pub const DECK_LEVELS: std::ops::RangeInclusive<i16> = 4..=127;

/// Map-authored identity, stable across damage, repair and reordering.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct SpanId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Section {
    pub span: SpanId,
    pub ordinal: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Condition {
    Damaged,
    Missing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Span {
    /// Inclusive centers of the first and last suspended rows, in increasing order.
    pub start: Point,
    pub end: Point,
    pub level: i16,
    pub wood: bool,
}

impl Span {
    pub fn along_x(self) -> bool {
        self.start.1 == self.end.1
    }

    pub fn direction(self) -> u8 {
        if self.along_x() { 0 } else { 6 }
    }

    pub fn overlay(self) -> u16 {
        match (self.wood, self.along_x()) {
            (false, true) => 24,
            (false, false) => 25,
            (true, true) => 237,
            (true, false) => 238,
        }
    }

    pub fn last(self) -> u16 {
        if self.along_x() {
            self.end.0 - self.start.0
        } else {
            self.end.1 - self.start.1
        }
    }

    pub fn anchor(self, ordinal: u16) -> Point {
        if self.along_x() {
            (self.start.0 + ordinal, self.start.1)
        } else {
            (self.start.0, self.start.1 + ordinal)
        }
    }

    pub fn lanes(self, ordinal: u16) -> impl Iterator<Item = (BridgeStampSlot, Point)> {
        BridgeFlagStamp::new(self.anchor(ordinal), self.direction(), true)
            .slots()
            .into_iter()
            .flatten()
            .filter_map(|(slot, p)| {
                if matches!(slot, BridgeStampSlot::Forward3 | BridgeStampSlot::ExtraDir6) {
                    return None;
                }
                let (x, y) = p?;
                Some((slot, (x as u16, y as u16)))
            })
    }

    pub fn approach(self, far: bool) -> Point {
        let (x, y) = if far { self.end } else { self.start };
        let delta = if far { 1 } else { -1 };
        if self.along_x() {
            (x.wrapping_add_signed(delta), y)
        } else {
            (x, y.wrapping_add_signed(delta))
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Hut {
    pub span: SpanId,
    pub far: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SpanState {
    spans: BTreeMap<SpanId, Span>,
    huts: BTreeMap<Point, Hut>,
    changes: BTreeMap<Section, Condition>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Deck {
    pub section: Section,
    pub slot: BridgeStampSlot,
    pub level: i16,
}

#[derive(Clone, Debug)]
pub struct BridgeSpans {
    state: SpanState,
    index: std::sync::Arc<SpanIndex>,
}

/// The footprint is fixed even when a section breaks. Share it between
/// terrain copies and rebuild it from the authored spans when loading a save.
#[derive(Debug, Default)]
struct SpanIndex {
    // Only the four structural lanes. The native helper's extra visits
    // must never stamp another deck's cells or change ground OverlayData.
    cells: BTreeMap<Point, Vec<Deck>>,
    origin: Point,
    words_per_row: usize,
    nearby: Vec<u64>,
}

impl SpanIndex {
    fn new(cells: BTreeMap<Point, Vec<Deck>>) -> Self {
        let Some(&first) = cells.keys().next() else {
            return Self::default();
        };
        let (mut lo, mut hi) = (first, first);
        for &(x, y) in cells.keys() {
            lo = (lo.0.min(x), lo.1.min(y));
            hi = (hi.0.max(x), hi.1.max(y));
        }
        // Invert the movement query once. Each lane marks all possible
        // centres of a 5x5 neighbourhood containing it, including gaps.
        let words_per_row = (usize::from(hi.0 - lo.0) + 5).div_ceil(64);
        let rows = usize::from(hi.1 - lo.1) + 5;
        let mut nearby = vec![0; words_per_row * rows];
        for &(x, y) in cells.keys() {
            let x = usize::from(x - lo.0);
            let y = usize::from(y - lo.1);
            for row in y..y + 5 {
                for col in x..x + 5 {
                    nearby[row * words_per_row + col / 64] |= 1u64 << (col % 64);
                }
            }
        }
        Self {
            cells,
            origin: (lo.0.wrapping_sub(2), lo.1.wrapping_sub(2)),
            words_per_row,
            nearby,
        }
    }
}

fn number<T: std::str::FromStr>(text: &str) -> Result<T, String> {
    text.trim()
        .parse()
        .map_err(|_| format!("invalid bridge value {text:?}"))
}

// Validate the entire authored row, including empty fields and trailing data.
// A fixed-size copy or the native list tokenizer could hide malformed fields.
fn bridge_rows(section: &IniSection) -> impl Iterator<Item = (&str, &str)> {
    section
        .keys()
        .map(move |key| (key, section.read_name(key, usize::MAX).unwrap_or_default()))
}

/// The result for a step touching an explicit span. Even a missing row
/// participates in the topology so a unit cannot walk into the gap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Ground,
    Deck(i16),
    Blocked,
}

impl BridgeSpans {
    /// The suspended lanes connect to a bank only along the span axis.
    /// Requiring the same span through a crossing also rules out jumping
    /// sideways between adjacent parallel bridges at equal elevation.
    pub fn step(&self, src: Point, dst: Point, height: i16, ground: [i16; 2]) -> Option<Step> {
        if self.column(src).is_empty() && self.column(dst).is_empty() {
            return None;
        }
        let at_end = |d: Deck, p: Point| {
            let span = self.state.spans[&d.section.span];
            let axis = |q: Point| if span.along_x() { q.0 } else { q.1 };
            (d.section.ordinal == 0 && axis(p) == axis(span.approach(false)))
                || (d.section.ordinal == span.last() && axis(p) == axis(span.approach(true)))
        };
        if let Some(from) = self.at_level(src, height) {
            if self
                .deck(dst, from.section.span)
                .is_some_and(|d| d.slot != BridgeStampSlot::Forward2)
            {
                return Some(Step::Deck(height));
            }
            return Some(if at_end(from, dst) && ground[1] == height {
                Step::Ground
            } else {
                Step::Blocked
            });
        }
        if let Some(to) = self.at_level(dst, height)
            && to.slot != BridgeStampSlot::Forward2
            && ground[0] == height
            && at_end(to, src)
        {
            return Some(Step::Deck(height));
        }
        Some(if height != ground[0] || height.abs_diff(ground[1]) > 1 {
            Step::Blocked
        } else {
            Step::Ground
        })
    }

    /// Ground contacts reachable along this deck, without walking through a
    /// missing row or borrowing another span's structural flags at a crossing.
    pub fn banks(&self, deck: Deck) -> impl Iterator<Item = Point> + '_ {
        let section = deck.section;
        let span = self.state.spans[&section.span];
        let nearer_end = section.ordinal > span.last() / 2;
        [nearer_end, !nearer_end]
            .into_iter()
            .filter_map(move |far| {
                let edge = if far { span.last() } else { 0 };
                self.connected(section, edge).then(|| span.approach(far))
            })
    }

    pub fn connected(&self, section: Section, ordinal: u16) -> bool {
        let start = Section {
            ordinal: section.ordinal.min(ordinal),
            ..section
        };
        let end = Section {
            ordinal: section.ordinal.max(ordinal),
            ..section
        };
        !self
            .state
            .changes
            .range(start..=end)
            .any(|(_, state)| *state == Condition::Missing)
    }

    pub fn level_at_z(&self, p: Point, z: i32) -> Option<i16> {
        self.decks(p)
            .find(|d| i32::from(d.level) * crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS == z)
            .map(|d| d.level)
    }

    pub fn parse(ini: &IniFile, header: &MapHeader) -> Result<Option<Self>, String> {
        let Some(rows) = ini.section("VERABridgeSpans") else {
            if ini.section("VERABridgeHuts").is_some()
                || ini.section("VERABridgeSections").is_some()
            {
                return Err("missing [VERABridgeSpans]".into());
            }
            return Ok(None);
        };
        let mut state = SpanState::default();
        for (key, row) in bridge_rows(rows) {
            let id = SpanId(number(key)?);
            let fields: Vec<_> = row.split(',').map(str::trim).collect();
            let [material, axis, x, y, ex, ey, z] = fields.as_slice() else {
                return Err(format!("invalid [VERABridgeSpans] row {key}"));
            };
            let span = Span {
                start: (number(x)?, number(y)?),
                end: (number(ex)?, number(ey)?),
                level: number(z)?,
                wood: material.eq_ignore_ascii_case("Wood"),
            };
            if (!span.wood && !material.eq_ignore_ascii_case("Concrete"))
                || !axis.eq_ignore_ascii_case(if span.along_x() { "X" } else { "Y" })
                || state.spans.insert(id, span).is_some()
            {
                return Err(format!("bad material, axis or duplicate bridge {key}"));
            }
        }
        for (key, row) in bridge_rows(ini.section_or_empty("VERABridgeHuts")) {
            let fields: Vec<_> = row.split(',').map(str::trim).collect();
            let [x, y, id, end] = fields.as_slice() else {
                return Err(format!("invalid bridge hut {key}"));
            };
            let far = end.eq_ignore_ascii_case("End");
            let hut = Hut {
                span: SpanId(number(id)?),
                far,
            };
            if (!far && !end.eq_ignore_ascii_case("Start"))
                || state.huts.insert((number(x)?, number(y)?), hut).is_some()
            {
                return Err(format!("bad endpoint or duplicate bridge hut {key}"));
            }
        }
        for (key, row) in bridge_rows(ini.section_or_empty("VERABridgeSections")) {
            let (id, ord) = key
                .split_once('.')
                .ok_or_else(|| format!("invalid section {key}"))?;
            let section = Section {
                span: SpanId(number(id)?),
                ordinal: number(ord)?,
            };
            let condition = if row.trim().eq_ignore_ascii_case("Missing") {
                Condition::Missing
            } else if row.trim().eq_ignore_ascii_case("Damaged") {
                Condition::Damaged
            } else {
                return Err(format!("invalid section condition {row}"));
            };
            if state.changes.insert(section, condition).is_some() {
                return Err(format!("duplicate section {key}"));
            }
        }
        let side = header.cell_grid().side();
        Self::build(state, |(x, y)| {
            x < side
                && y < side
                && crate::map::playfield::size_diamond_contains(
                    header.width as i32,
                    header.height as i32,
                    (x as i16, y as i16),
                )
        })
        .map(Some)
    }

    pub(crate) fn build(state: SpanState, valid: impl Fn(Point) -> bool) -> Result<Self, String> {
        let mut cells = BTreeMap::<Point, Vec<Deck>>::new();
        let mut total = 0usize;
        for (&id, &span) in &state.spans {
            let ((x, y), (ex, ey)) = (span.start, span.end);
            if !((x == ex && y < ey) || (y == ey && x < ex))
                || !DECK_LEVELS.contains(&span.level)
                || !valid(span.start)
                || !valid(span.end)
                || !valid(span.approach(false))
                || !valid(span.approach(true))
            {
                return Err(format!(
                    "invalid endpoints or elevation for bridge {}",
                    id.0
                ));
            }
            total += usize::from(span.last()) + 1;
            if total > 65536 {
                return Err("too many elevated bridge sections".into());
            }
            for ordinal in 0..=span.last() {
                let section = Section { span: id, ordinal };
                for (slot, point) in span.lanes(ordinal) {
                    if !valid(point) {
                        return Err(format!("off-map bridge lane {point:?}"));
                    }
                    let column = cells.entry(point).or_default();
                    if column
                        .iter()
                        .any(|other| other.level.abs_diff(span.level) < 4)
                    {
                        return Err(format!("insufficient deck clearance at {point:?}"));
                    }
                    column.push(Deck {
                        section,
                        slot,
                        level: span.level,
                    });
                }
            }
        }
        for col in cells.values_mut() {
            col.sort_unstable_by_key(|d| d.level)
        }
        for (&point, hut) in &state.huts {
            let span = state
                .spans
                .get(&hut.span)
                .ok_or_else(|| format!("unknown bridge at hut {point:?}"))?;
            let bank = span.approach(hut.far);
            if !valid(point) || point.0.abs_diff(bank.0).max(point.1.abs_diff(bank.1)) > 16 {
                return Err(format!("bridge hut outside its approach at {point:?}"));
            }
        }
        for section in state.changes.keys() {
            if !state
                .spans
                .get(&section.span)
                .is_some_and(|s| section.ordinal <= s.last())
            {
                return Err(format!("unknown bridge section {section:?}"));
            }
        }
        Ok(Self {
            state,
            index: SpanIndex::new(cells).into(),
        })
    }

    pub(super) fn validate_map(
        &self,
        overlays: &[crate::map::overlay::OverlayEntry],
        cells: &[crate::map::map_file::MapCell],
        fill_level: i8,
    ) -> Result<(), String> {
        for entry in overlays {
            let Some((_, dir)) =
                crate::map::bridge_facts::high_bridge_stamp_for_overlay(entry.overlay_id)
            else {
                if crate::rules::overlay_types::is_bridge_overlay_index(entry.overlay_id)
                    && !self.column((entry.rx, entry.ry)).is_empty()
                {
                    return Err(format!(
                        "native low bridge overlaps explicit span at ({},{})",
                        entry.rx, entry.ry
                    ));
                }
                continue;
            };
            let stamp = BridgeFlagStamp::new((entry.rx, entry.ry), dir, true);
            for (_, p) in stamp.slots().into_iter().flatten() {
                if let Some((x, y)) = p
                    && !self.column((x as u16, y as u16)).is_empty()
                {
                    return Err(format!(
                        "native high bridge overlaps explicit span near ({x},{y})"
                    ));
                }
            }
        }
        // Fill sets the initial ground level. When the pack repeats a
        // coordinate, the last record replaces the preceding ones.
        let mut ground: BTreeMap<_, _> = self.cells().map(|p| (p, fill_level)).collect();
        for cell in cells {
            if let Some(level) = ground.get_mut(&(cell.rx, cell.ry)) {
                *level = cell.z as i8;
            }
        }
        for (p, level) in ground {
            if self.column(p)[0].level <= i16::from(level) {
                return Err(format!("bridge intersects terrain at {p:?}"));
            }
        }
        Ok(())
    }

    pub fn changes(&self) -> &BTreeMap<Section, Condition> {
        &self.state.changes
    }

    pub fn restore_changes(&mut self, changes: &BTreeMap<Section, Condition>) -> bool {
        if changes
            .keys()
            .any(|s| self.span(s.span).is_none_or(|span| s.ordinal > span.last()))
        {
            return false;
        }
        self.state.changes.clone_from(changes);
        true
    }

    pub fn state(&self) -> &SpanState {
        &self.state
    }
    pub fn spans(&self) -> impl Iterator<Item = (SpanId, Span)> + '_ {
        self.state.spans.iter().map(|(&id, &s)| (id, s))
    }
    pub fn span(&self, id: SpanId) -> Option<Span> {
        self.state.spans.get(&id).copied()
    }
    pub fn hut(&self, p: Point) -> Option<Hut> {
        self.state.huts.get(&p).copied()
    }
    pub fn cells(&self) -> impl Iterator<Item = Point> + '_ {
        self.index.cells.keys().copied()
    }
    pub fn column(&self, p: Point) -> &[Deck] {
        self.index
            .cells
            .get(&p)
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    /// Does movement need per-deck reservations within two cells of this point?
    /// Use the same wrapping coordinates as the movement neighbourhood.
    #[inline]
    pub fn within_two_cells(&self, (x, y): Point) -> bool {
        let index = &self.index;
        let col = usize::from(x.wrapping_sub(index.origin.0));
        let row = usize::from(y.wrapping_sub(index.origin.1));
        col / 64 < index.words_per_row
            && index
                .nearby
                .get(row * index.words_per_row + col / 64)
                .is_some_and(|word| word & (1u64 << (col % 64)) != 0)
    }

    pub fn decks(&self, p: Point) -> impl DoubleEndedIterator<Item = Deck> + '_ {
        self.column(p)
            .iter()
            .copied()
            .filter(|d| self.standing(d.section))
    }
    pub fn deck(&self, p: Point, span: SpanId) -> Option<Deck> {
        self.decks(p).find(|d| d.section.span == span)
    }
    pub fn at_level(&self, p: Point, level: i16) -> Option<Deck> {
        self.decks(p).find(|d| d.level == level)
    }
    pub fn walkable_deck(&self, p: Point, level: i16) -> Option<Deck> {
        self.at_level(p, level)
            .filter(|deck| deck.slot != BridgeStampSlot::Forward2)
    }
    pub fn below(&self, p: Point, level: i16) -> Option<Deck> {
        self.decks(p).rev().find(|d| d.level < level)
    }
    pub fn standing(&self, section: Section) -> bool {
        self.state.changes.get(&section) != Some(&Condition::Missing)
    }
    pub fn broken(&self, id: SpanId) -> bool {
        self.state
            .changes
            .range(
                Section {
                    span: id,
                    ordinal: 0,
                }..=Section {
                    span: id,
                    ordinal: u16::MAX,
                },
            )
            .any(|(_, state)| *state == Condition::Missing)
    }

    /// Raw OverlayData for both the body and the shadow. The native driver
    /// updates the next row with phase A and the previous row with phase B
    /// (advance_body_at_anchor / apply_ramp_transition). Derive those edges
    /// from this span only, so a repair or save restore needs no extra state.
    pub fn frame(&self, section: Section) -> Option<u8> {
        use Condition::{Damaged, Missing};
        let span = self.span(section.span)?;
        let current = self.state.changes.get(&section).copied();
        if section.ordinal > span.last() || current == Some(Missing) {
            return None;
        }
        let pick = |x, y| if span.along_x() { x } else { y };
        if self.state.changes.is_empty() {
            return Some(pick(0, 9));
        }
        let condition = |ordinal| {
            self.state
                .changes
                .get(&Section { ordinal, ..section })
                .copied()
        };
        let before = section.ordinal.checked_sub(1).and_then(condition);
        let after = section.ordinal.checked_add(1).and_then(condition);
        // A gap takes precedence over a crack. There is no double-ended
        // stump frame. Keep an isolated standing row visible as damaged.
        Some(match (before, after) {
            (Some(Missing), Some(Missing)) => pick(6, 15),
            (Some(Missing), _) => pick(7, 17),
            (_, Some(Missing)) => pick(8, 16),
            _ if current == Some(Damaged) => pick(6, 15),
            (Some(Damaged), Some(Damaged)) => pick(6, 15),
            (Some(Damaged), _) => pick(4, 14),
            (_, Some(Damaged)) => pick(5, 13),
            _ => pick(0, 9),
        })
    }

    pub fn damage(&mut self, section: Section, collapse: bool) -> bool {
        if self.frame(section).is_none() {
            return false;
        }
        let broken = collapse || self.state.changes.contains_key(&section);
        self.state.changes.insert(
            section,
            if broken {
                Condition::Missing
            } else {
                Condition::Damaged
            },
        );
        broken
    }
    pub fn repair(&mut self, id: SpanId) -> bool {
        let count = self.state.changes.len();
        self.state.changes.retain(|s, _| s.span != id);
        self.state.changes.len() != count
    }
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;
    use crate::map::{
        map_file::parse_header,
        resolved_terrain::{SharedCellDummy, test_flat_cell, test_grid},
    };

    const CROSS: &str = "[Map]
Size=0,0,32,32
[VERABridgeSpans]
27=Wood,Y,32,21,32,43,8
12=Concrete,X,21,32,43,32,4
35=Concrete,X,21,32,43,32,12
[VERABridgeHuts]
0=20,29,12,Start
1=35,44,27,End
";
    fn parse(raw: &str) -> Result<BridgeSpans, String> {
        let ini = IniFile::from_str(raw);
        BridgeSpans::parse(&ini, &parse_header(&ini).unwrap()).map(Option::unwrap)
    }

    #[test]
    fn empty_bridge_sections_leave_ordinary_navigation_enabled() {
        let read = |sections: &str| {
            let ini = IniFile::from_str(&format!("[Map]\nSize=0,0,32,32\n{sections}"));
            BridgeSpans::parse(&ini, &parse_header(&ini).unwrap())
        };
        for sections in [
            "[VERABridgeSpans]\n; last span deleted",
            "[VERABridgeHuts]\n[VERABridgeSections]",
            "[VERABridgeSpans]\n[VERABridgeHuts]\n[VERABridgeSections]",
        ] {
            assert!(read(sections).unwrap().is_none(), "{sections}");
        }
        assert!(read("[VERABridgeHuts]\n0=20,29,12,Start").is_err());
        assert!(read("[VERABridgeSpans]\n[VERABridgeSections]\n12.1=Missing").is_err());
    }

    #[test]
    fn bridge_rows_preserve_empty_fields_and_validate_long_values() {
        let padding = " ".repeat(150);
        let rows = format!("{CROSS}[VERABridgeSections]\n12.11=Damaged");
        let spaced = rows.replace("21,32,43", &format!("21,{padding}32,43"));
        assert_eq!(
            parse(&spaced).unwrap().state(),
            parse(&rows).unwrap().state()
        );
        for (value, invalid) in [
            ("Wood,Y", "Wood,,Y"),
            ("12,Start", "12,,Start"),
            ("Damaged", "Damaged,Missing"),
        ] {
            assert!(parse(&rows.replace(value, invalid)).is_err(), "{invalid}");
        }
        assert!(parse(&format!("{rows}{padding}extra")).is_err());
    }

    #[test]
    fn crossing_keeps_all_rows_independent_through_repair_and_save() {
        let mut grid = test_grid(64, 64, test_flat_cell);
        let spans = parse(CROSS).unwrap();
        assert_eq!(
            spans
                .cells()
                .filter(|&p| spans.column(p).len() == 3)
                .count(),
            16
        );
        let p = (32, 32);
        // The fourth structural lane has no native entry flag.
        assert_eq!(
            spans.step((31, 31), (31, 30), 4, [0, 0]),
            Some(Step::Blocked)
        );
        let mid = spans.at_level(p, 8).unwrap().section;
        assert_eq!(spans.hut((35, 44)).unwrap().span, mid.span);
        grid.install_bridge_spans(spans);
        let original = grid.clone();
        assert!(!grid.damage_span_section(mid, false));
        assert_eq!(grid.bridge_spans().unwrap().frame(mid), Some(15));
        assert!(grid.damage_span_section(mid, false));
        assert_eq!(grid.deck_at_level(p, 8), None);
        assert_eq!(original.deck_at_level(p, 8), Some(8));
        let mut restored = grid
            .capture_saved_template()
            .unwrap()
            .restore_values(SharedCellDummy::fresh())
            .unwrap();
        let s = restored.bridge_spans().unwrap();
        assert_eq!(s.below(p, 12).unwrap().level, 4);
        assert!(s.broken(mid.span));
        assert_eq!(s.frame(Section { ordinal: 10, ..mid }), Some(16));
        assert_eq!(s.frame(Section { ordinal: 12, ..mid }), Some(17));
        assert!(!restored.repair_span(SpanId(12)));
        assert!(restored.repair_span(mid.span));
        assert_eq!(
            restored.bridge_spans().unwrap().state(),
            original.bridge_spans().unwrap().state()
        );
    }

    #[test]
    fn movement_near_a_span_matches_the_full_neighbourhood_scan() {
        let compare = |spans: &BridgeSpans, (x, y): Point| {
            let scanned = (-2..=2).any(|dx| {
                (-2..=2).any(|dy| {
                    !spans
                        .column((x.wrapping_add_signed(dx), y.wrapping_add_signed(dy)))
                        .is_empty()
                })
            });
            assert_eq!(spans.within_two_cells((x, y)), scanned, "at ({x}, {y})");
        };
        let spans = parse(CROSS).unwrap();
        for x in 0..64 {
            for y in 0..64 {
                compare(&spans, (x, y));
            }
        }
        // The first row of this long span is missing. It still requires
        // ordered movement, even two cells before its bank at the map edge.
        let id = SpanId(1);
        let mut state = SpanState::default();
        state.spans.insert(
            id,
            Span {
                start: (1, 5),
                end: (128, 5),
                level: 4,
                wood: false,
            },
        );
        state.changes.insert(
            Section {
                span: id,
                ordinal: 0,
            },
            Condition::Missing,
        );
        let mut spans = BridgeSpans::build(state, |(x, y)| x < 160 && y < 16).unwrap();
        assert!(spans.within_two_cells((u16::MAX, 5)));
        for x in (0..160).chain([u16::MAX - 1, u16::MAX]) {
            for y in 0..16 {
                compare(&spans, (x, y));
            }
        }
        assert!(spans.repair(id));
        assert!(spans.within_two_cells((u16::MAX, 5)));
        let empty = BridgeSpans::build(SpanState::default(), |_| true).unwrap();
        compare(&empty, (0, 0));
    }

    #[test]
    fn section_art_follows_each_side_of_a_gap_and_resets_on_repair() {
        for (id, intact, cracked, broken) in
            [(12, 0, [5, 6, 4], [8, 7]), (27, 9, [13, 15, 14], [16, 17])]
        {
            let mut spans = parse(CROSS).unwrap();
            let row = |ordinal| Section {
                span: SpanId(id),
                ordinal,
            };
            let frames = |spans: &BridgeSpans| [10, 11, 12].map(|i| spans.frame(row(i)));
            assert!(!spans.damage(row(11), false));
            assert_eq!(frames(&spans), cracked.map(Some));
            assert!(spans.damage(row(11), false));
            assert_eq!(frames(&spans), [Some(broken[0]), None, Some(broken[1])]);
            // An extra hit beside the gap must not replace the torn edge.
            assert!(!spans.damage(row(10), false));
            assert_eq!(spans.frame(row(10)), Some(broken[0]));
            assert!(spans.damage(row(10), false));
            assert_eq!(spans.frame(row(9)), Some(broken[0]));
            assert_eq!(frames(&spans), [None, None, Some(broken[1])]);
            assert_eq!(
                spans.frame(Section {
                    span: SpanId(35),
                    ordinal: 11
                }),
                Some(0)
            );
            assert!(spans.repair(SpanId(id)));
            assert_eq!(frames(&spans), [Some(intact); 3]);
        }
    }

    #[test]
    fn authored_gaps_at_banks_do_not_wrap_or_hide_a_standing_island() {
        let spans = parse(&format!(
            "{CROSS}[VERABridgeSections]
12.0=Missing
12.2=Missing
12.22=Missing
"
        ))
        .unwrap();
        let frame = |ordinal| {
            spans.frame(Section {
                span: SpanId(12),
                ordinal,
            })
        };
        assert_eq!(frame(0), None);
        assert_eq!(frame(1), Some(6));
        assert_eq!(frame(3), Some(7));
        assert_eq!(frame(21), Some(8));
        assert_eq!(frame(22), None);
        assert_eq!(frame(23), None);
    }

    #[test]
    fn visible_bridge_levels_pick_the_same_cell_and_leave_ground_overlays_free() {
        use crate::map::terrain::{
            TacticalInverseContext, TacticalInverseResult, iso_to_screen,
            screen_to_cell_tactical_inverse,
        };
        let mut grid = test_grid(64, 64, test_flat_cell);
        let spans = parse(CROSS).unwrap();
        let validate = |overlay_id| {
            spans.validate_map(
                &[crate::map::overlay::OverlayEntry {
                    rx: 32,
                    ry: 32,
                    overlay_id,
                    frame: 0,
                }],
                &[],
                0,
            )
        };
        assert!(validate(102).is_ok());
        for bridge in [24, 74, 212, 238] {
            assert!(validate(bridge).is_err());
        }
        grid.install_bridge_spans(spans);
        for z in [4, 8, 12] {
            let (x, y) = iso_to_screen(32, 32, z);
            let ctx = TacticalInverseContext {
                cells: Some(&grid),
                viewport_offset_x: 0.,
                viewport_offset_y: 0.,
            };
            assert_eq!(
                screen_to_cell_tactical_inverse(x + 30., y + 15., ctx),
                TacticalInverseResult::Cell { rx: 32., ry: 32. },
                "deck {z}"
            );
            let hit = crate::map::terrain::tactical_deck_hit(
                grid.bridge_spans().unwrap(),
                (32, 32),
                (x + 30.75, y + 15.5),
            )
            .unwrap();
            assert_eq!(hit.0.level, i16::from(z));
        }
    }

    #[test]
    fn authored_bridge_map_loads_with_level_banks_and_bound_repair_huts() {
        use crate::map::{map_file::MapFile, resolved_terrain::ResolvedTerrainGrid};
        let map = MapFile::from_bytes(crate::test_fixture::bytes(
            "tests/maps/multilevel-high-bridges.map",
        ))
        .unwrap();
        assert!(map.overlays.is_empty());
        let grid = ResolvedTerrainGrid::build(&map, None, None, None, None, false, 0);
        let spans = grid.bridge_spans().unwrap();
        assert_eq!(spans.spans().count(), 2);
        assert_eq!(spans.column((32, 32)).len(), 2);
        assert_eq!(spans.decks((32, 32)).next().unwrap().level, 12);
        assert!(spans.broken(SpanId(12)));
        assert!(!spans.broken(SpanId(27)));
        let left = spans.at_level((31, 32), 4).unwrap();
        let right = spans.at_level((33, 32), 4).unwrap();
        assert_eq!(spans.banks(left).collect::<Vec<_>>(), [(20, 32)]);
        assert_eq!(spans.banks(right).collect::<Vec<_>>(), [(44, 32)]);
        assert!(!spans.connected(left.section, right.section.ordinal));
        assert_eq!(
            spans.banks(spans.at_level((32, 32), 12).unwrap()).count(),
            2
        );
        for (id, span) in spans.spans() {
            for far in [false, true] {
                let (x, y) = span.approach(far);
                assert_eq!(grid.cell(x, y).unwrap().level, span.level as u8);
                assert!(map.entities.iter().any(|e| {
                    let p = (e.cell_x, e.cell_y);
                    e.type_id == "CABHUT"
                        && spans.hut(p) == Some(Hut { span: id, far })
                        && grid.cell(p.0, p.1).unwrap().level == span.level as u8
                }));
            }
        }
    }

    #[test]
    fn clearance_uses_fill_and_the_last_record_at_each_cell() {
        let spans = parse(CROSS).unwrap();
        assert!(spans.validate_map(&[], &[], 4).is_err());
        assert!(spans.validate_map(&[], &[], 3).is_ok());
        let cell = |z| crate::map::map_file::MapCell {
            rx: 32,
            ry: 32,
            tile_index: 0,
            sub_tile: 0,
            z,
            legacy_ice_byte: 0,
        };
        assert!(spans.validate_map(&[], &[cell(0), cell(4)], 0).is_err());
        assert!(spans.validate_map(&[], &[cell(4), cell(0)], 0).is_ok());
    }

    #[test]
    fn invalid_layouts_are_rejected_before_stamping() {
        for bad in ["43,32,6", "43,32,128", "19,32,4", "43,33,4", "65535,32,4"] {
            assert!(parse(&CROSS.replace("43,32,4", bad)).is_err(), "{bad}");
        }
        assert!(parse(&CROSS.replace("27,End", "91,End")).is_err());
        assert!(parse(&format!("{CROSS}[VERABridgeSections]\n12.23=Missing")).is_err());
    }
}
