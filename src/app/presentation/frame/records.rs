// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! One immutable picture's ordered records, culling bounds and lookups.
//! Only the last reader can recycle the buffers for a later capture.

use super::{Capture, ObjectRecord, PresentationFrame};
use crate::map::entities::EntityCategory;

/// A draw can find and cull an object without bringing its pose,
/// appearance or status into cache. The workers write these entries in
/// the same order as the records.
#[derive(Clone, Copy, Debug, Default)]
struct RecordBounds {
    id: u64,
    span: crate::app::presentation::display_members::ScreenSpan,
    structure: bool,
    line_source: bool,
    /// Keyboard digit, or outside 0..10 for an ungrouped record.
    digit: u8,
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    upgraded: bool,
}

#[derive(Debug, Default)]
pub(super) struct Records {
    objects: Vec<ObjectRecord>,
    entries: Vec<RecordBounds>,
    structures: Vec<usize>,
    line_sources: Vec<usize>,
    control_groups: [Vec<u64>; 10],
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    upgraded: Vec<usize>,
    base: u64,
    shift: u32,
    starts: Vec<u32>,
}

impl Records {
    pub(super) fn capture(mut self, at: &Capture<'_>) -> Self {
        let digit = at.sim.projected_control_digit();
        (self.objects, self.entries) =
            at.sim
                .entities()
                .par_map((self.objects, self.entries), |id, entity, hot| {
                    let record = ObjectRecord::capture(entity, hot, at);
                    let entry = RecordBounds {
                        id,
                        span: crate::app::presentation::display_members::screen_span_of(&record),
                        digit: digit(entity).unwrap_or(u8::MAX),
                        structure: record.category() == EntityCategory::Structure,
                        line_source: record.may_draw_a_line(),
                        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
                        upgraded: record.details.is_stored()
                            && record.details.upgrades != [0; crate::sim::crates::UPGRADE_KINDS],
                    };
                    (record, entry)
                });
        self.reindex();
        self
    }

    /// Each bucket covers slightly more than the mean gap between IDs.
    /// Empty ranges cost one index even for sparse saves.
    fn reindex(&mut self) {
        self.base = 0;
        self.shift = 0;
        self.starts.clear();
        self.structures.clear();
        self.line_sources.clear();
        for group in &mut self.control_groups {
            group.clear();
        }
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        self.upgraded.clear();

        let entries = &self.entries;
        let (Some(first), Some(last)) = (entries.first(), entries.last()) else {
            return;
        };
        debug_assert!(entries.is_sorted_by(|a, b| a.id < b.id));
        self.base = first.id;
        let width = last.id - self.base;
        let gap = width / entries.len() as u64;
        self.shift = (u64::BITS - gap.leading_zeros()).min(u64::BITS - 1);
        self.starts.reserve((width >> self.shift) as usize + 2);
        for (slot, entry) in entries.iter().enumerate() {
            let bucket = ((entry.id - self.base) >> self.shift) as usize;
            self.starts.resize(bucket + 1, slot as u32);
            if let Some(group) = self.control_groups.get_mut(usize::from(entry.digit)) {
                group.push(entry.id);
            }
            if entry.structure {
                self.structures.push(slot);
            }
            if entry.line_source {
                self.line_sources.push(slot);
            }
            #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
            if entry.upgraded {
                self.upgraded.push(slot);
            }
        }
        self.starts.push(entries.len() as u32);
    }

    fn slot(&self, id: u64) -> Option<usize> {
        let bucket = usize::try_from(id.checked_sub(self.base)? >> self.shift).ok()?;
        let start = *self.starts.get(bucket)? as usize;
        let end = *self.starts.get(bucket + 1)? as usize;
        let at = self.entries[start..end]
            .binary_search_by_key(&id, |entry| entry.id)
            .ok()?;
        Some(start + at)
    }

    fn at_slots<'a>(
        &'a self,
        slots: &'a [usize],
    ) -> impl ExactSizeIterator<Item = &'a ObjectRecord> {
        slots.iter().map(|&slot| &self.objects[slot])
    }
}

impl PresentationFrame {
    pub fn object(&self, id: u64) -> Option<&ObjectRecord> {
        self.storage
            .records
            .slot(id)
            .and_then(|slot| self.record_at(slot))
    }

    /// Record `id`'s slot and screen span, without reading the record.
    pub(crate) fn slot_and_span(
        &self,
        id: u64,
    ) -> Option<(usize, crate::app::presentation::display_members::ScreenSpan)> {
        let slot = self.storage.records.slot(id)?;
        Some((slot, self.storage.records.entries[slot].span))
    }

    /// The record in `slot` ([`Self::slot_and_span`]).
    pub(crate) fn record_at(&self, slot: usize) -> Option<&ObjectRecord> {
        self.storage.records.objects.get(slot)
    }

    /// Each control group's members at capture, with the queued assignments
    /// (`Simulation::projected_control_groups`).
    pub(crate) fn control_groups(&self) -> &[Vec<u64>; 10] {
        &self.storage.records.control_groups
    }

    pub(crate) fn contains(&self, id: u64) -> bool {
        self.object(id).is_some()
    }

    /// Every record, in stable-id order.
    pub fn objects(&self) -> impl ExactSizeIterator<Item = &ObjectRecord> {
        self.storage.records.objects.iter()
    }

    /// Every building's record, in stable-id order: the [`Self::objects`]
    /// whose category is Structure, found without reading the others.
    pub fn structures(&self) -> impl ExactSizeIterator<Item = &ObjectRecord> {
        let records = &self.storage.records;
        records.at_slots(&records.structures)
    }

    /// Every unit with upgrade symbols, including those outside the camera.
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub(crate) fn upgraded(&self) -> impl ExactSizeIterator<Item = &ObjectRecord> {
        let records = &self.storage.records;
        records.at_slots(&records.upgraded)
    }

    /// The records that can draw a tactical line, in stable-id order: the
    /// [`Self::objects`] the line passes visit, without reading the others.
    pub(crate) fn line_sources(&self) -> impl ExactSizeIterator<Item = &ObjectRecord> {
        let records = &self.storage.records;
        records.at_slots(&records.line_sources)
    }
}

#[cfg(all(test, tests_app_presentation))]
mod tests {
    use super::super::Simulation;
    use super::*;
    /// A record is found by its stable id and a missing id is not.
    #[test]
    fn a_frame_finds_records_by_id() {
        use crate::map::entities::EntityCategory;
        use crate::sim::{combat::Health, game_entity::GameEntity};

        let mut sim = Simulation::new();
        let owner = sim.intern("Americans");
        let tank = sim.intern("MTNK");
        for id in [3, 5, 7, 20] {
            sim.entities_mut_for_test()
                .insert_pair(GameEntity::new_at_frame_zero_for_test(
                    id,
                    10 + id as u16,
                    10,
                    0,
                    0,
                    owner,
                    Health::new(100),
                    tank,
                    EntityCategory::Unit,
                    0,
                    5,
                    false,
                ));
        }
        sim.entities_mut_for_test().remove(5).unwrap();
        let sprite =
            crate::sim::animation::Animation::new(crate::sim::animation::SequenceKind::Attack);
        sim.entities_mut_for_test()
            .set_animation_for_test(7, Some(sprite));
        let rules = crate::rules::ruleset::RuleSet::empty_for_test();
        let frame = PresentationFrame::of_test(&sim, rules);
        assert!(frame.objects().map(ObjectRecord::stable_id).eq([3, 7, 20]));
        assert!(frame.object(5).is_none());
        for id in [3, 7, 20] {
            let record = frame.object(id).expect("captured");
            assert_eq!(record.stable_id(), id);
            assert_eq!(record.animation, (id == 7).then_some(sprite));
            let point = sim.navigation_target_coordinate(
                crate::sim::components::NavTargetRef::object(id),
                None,
                rules,
            );
            assert_eq!(
                record.radar.navigation_cell_words,
                point.ok().map(|p| ((p.x / 256) as i16, (p.y / 256) as i16))
            );
            assert_eq!(record.hud.center(), record.hud.location);
            assert!(!record.details.is_stored());
            assert!(!record.has_deploy_anim());
            assert_eq!(record.building_construction_control(), [0; 3]);
            assert!(record.details.drawn_cargo.is_none());
            assert!(record.phobos_attach_effects().is_empty());
            assert!(record.shield(rules).is_none());
        }
        assert!(frame.object(8).is_none() && frame.object(21).is_none());

        let frame = std::sync::Arc::new(frame);
        let records = frame.storage.records.objects.as_ptr();
        let bounds = frame.storage.records.entries.as_ptr();
        let starts = frame.storage.records.starts.as_ptr();
        assert!(frame.clone().retire().records.objects.is_empty());
        assert_eq!(frame.object(7).unwrap().animation, Some(sprite));
        let recycled = frame.retire().records;
        assert_eq!(recycled.objects.as_ptr(), records);
        assert_eq!(recycled.entries.as_ptr(), bounds);
        assert_eq!(recycled.starts.as_ptr(), starts);
    }

    /// The slot index answers as a search of every id does: for ids in a dense
    /// run and far apart, and for ids before, between and past them.
    #[test]
    fn the_slot_index_answers_as_a_search_of_every_id() {
        let ids = [5, 6, 7, 8, 300, 301, 4_000, 1_000_000];
        let build = |ids: &[u64]| {
            let mut records = Records {
                entries: ids
                    .iter()
                    .map(|&id| RecordBounds {
                        id,
                        digit: u8::MAX,
                        ..Default::default()
                    })
                    .collect(),
                ..Default::default()
            };
            records.reindex();
            records
        };
        let index = build(&ids);
        for id in [
            0, 4, 5, 8, 9, 300, 302, 4_000, 999_999, 1_000_000, 1_000_001,
        ] {
            assert_eq!(index.slot(id), ids.binary_search(&id).ok(), "id {id}");
        }
        assert_eq!(index.slot(u64::MAX), None);
        assert_eq!(build(&[]).slot(5), None);
        assert_eq!(build(&[9]).slot(9), Some(0));
        let sparse = build(&[1, 2, u64::MAX]);
        assert_eq!(sparse.slot(0), None);
        assert_eq!(sparse.slot(u64::MAX - 1), None);
        assert_eq!(sparse.slot(u64::MAX), Some(2));
    }

    #[test]
    fn recycling_clears_all_old_memberships_even_for_an_empty_picture() {
        let mut records = Records::default();
        records.entries.push(RecordBounds {
            id: 21,
            structure: true,
            line_source: true,
            digit: 8,
            #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
            upgraded: true,
            ..Default::default()
        });
        records.reindex();
        assert_eq!(records.slot(21), Some(0));
        assert_eq!(records.control_groups[8], [21]);
        let group = records.control_groups[8].as_ptr();
        let starts = records.starts.as_ptr();
        let buildings = records.structures.as_ptr();
        records.entries.clear();
        records.reindex();
        assert!(records.structures.is_empty() && records.line_sources.is_empty());
        assert!(records.control_groups.iter().all(Vec::is_empty));
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        assert!(records.upgraded.is_empty());
        assert_eq!(records.slot(21), None);

        records.entries.push(RecordBounds {
            id: 400,
            digit: 8,
            structure: true,
            ..Default::default()
        });
        records.reindex();
        assert_eq!(records.slot(400), Some(0));
        assert_eq!(records.slot(21), None);
        assert_eq!(records.control_groups[8], [400]);
        assert_eq!(records.control_groups[8].as_ptr(), group);
        assert_eq!(records.starts.as_ptr(), starts);
        assert_eq!(records.structures.as_ptr(), buildings);
    }
}
