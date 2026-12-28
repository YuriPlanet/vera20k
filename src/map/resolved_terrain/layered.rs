use super::*;
use crate::map::bridge_facts::*;
use crate::map::bridge_spans::{BridgeSpans, Point, Section, SpanId};

impl ResolvedTerrainGrid {
    pub fn bridge_spans(&self) -> Option<&BridgeSpans> {
        self.bridge_spans.as_deref()
    }

    pub fn install_bridge_spans(&mut self, spans: BridgeSpans) {
        self.bridge_spans = Some(Arc::new(spans));
        self.refresh_bridge_spans();
    }

    /// Retain the actual support at a crossing while traversing it. A
    /// coordinate-only legacy query sees the topmost standing deck.
    #[inline]
    pub fn deck_at_level(&self, p: Point, level: i16) -> Option<i16> {
        if let Some(spans) = self.bridge_spans()
            && !spans.column(p).is_empty()
        {
            return spans.at_level(p, level).map(|d| d.level);
        }
        self.corrected_high_bridge_deck_level(p)
    }

    /// Single-height readers need a projection, never a second owner of
    /// bridge damage or an OverlayGrid write on the ground beneath the deck.
    pub(crate) fn refresh_bridge_spans(&mut self) {
        let Some(spans) = self.bridge_spans.clone() else {
            return;
        };
        self.refresh_span_cells(spans.cells());
    }

    fn refresh_span_cells(&mut self, points: impl Iterator<Item = Point>) {
        let Some(spans) = self.bridge_spans.clone() else {
            return;
        };
        for (x, y) in points {
            let Some(index) = self.index(x, y) else {
                continue;
            };
            let mut facts = BridgeCellFacts {
                raw_flags: self.cells[index].bridge_facts.raw_flags
                    & !(RETAINED_CELLCLASS_BRIDGE_FLAG_MASK
                        | BRIDGE_FLAG_TRANSITION
                        | BRIDGE_FLAG_EXTRA_SIDE),
                ..Default::default()
            };
            let deck = spans.decks((x, y)).next_back();
            if let Some(deck) = deck {
                let span = spans.span(deck.section.span).expect("validated span");
                let anchor = span.anchor(deck.section.ordinal);
                let (family, direction) = high_bridge_stamp_for_overlay(span.overlay()).unwrap();
                apply_bridge_fact_slot(
                    &mut facts,
                    deck.slot,
                    BridgeAnchorRelation {
                        anchor,
                        slot: deck.slot,
                        family,
                        direction,
                    },
                    true,
                );
                if deck.slot != BridgeStampSlot::Anchor {
                    facts.native_anchor =
                        self.index(anchor.0, anchor.1).map(NativeCellIdentity::Real);
                }
                facts.fixed_deck_level = Some(deck.level);
                self.level_span.widen((deck.level - 4) as u8);
            }
            let cell = &mut self.cells[index];
            cell.bridge_facts = facts;
            cell.bridge_walkable = deck.is_some();
            cell.has_bridge_deck = deck.is_some();
            cell.bridge_transition = facts.has_transition_flag();
            cell.bridge_deck_level = deck.map_or(cell.level, |d| d.level as u8);
        }
        self.cells.refresh_hot();
    }

    pub fn restore_span_changes(
        &mut self,
        changes: &std::collections::BTreeMap<Section, crate::map::bridge_spans::Condition>,
    ) -> bool {
        let Some(spans) = &mut self.bridge_spans else {
            return changes.is_empty();
        };
        if !Arc::make_mut(spans).restore_changes(changes) {
            return false;
        }
        self.refresh_bridge_spans();
        true
    }

    pub fn damage_span_section(&mut self, section: Section, collapse: bool) -> bool {
        let Some(spans) = self.bridge_spans.as_mut() else {
            return false;
        };
        let Some(span) = spans.span(section.span) else {
            return false;
        };
        let broken = Arc::make_mut(spans).damage(section, collapse);
        if broken {
            self.refresh_span_cells(span.lanes(section.ordinal).map(|(_, p)| p));
        }
        broken
    }

    pub fn repair_span(&mut self, id: SpanId) -> bool {
        let Some(spans) = self.bridge_spans.as_mut() else {
            return false;
        };
        let Some(span) = spans.span(id) else {
            return false;
        };
        let changed = Arc::make_mut(spans).repair(id);
        if changed {
            self.refresh_span_cells(
                (0..=span.last()).flat_map(|ord| span.lanes(ord).map(|(_, p)| p)),
            );
        }
        changed
    }
}
