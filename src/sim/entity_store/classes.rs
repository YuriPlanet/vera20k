// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The category column doubles as the class registries. A tag occupies one
//! byte per row, including a vacant tag until compaction. Prefix counts let
//! a callback look up a fresh ordinal without copying or shifting ID lists.

use super::{EntityCategory, EntityStore};
use vera20k_sim_storage::sim::slots::Placement;

const PAGE: usize = 128;
const _: () = assert!(size_of::<Option<EntityCategory>>() == 1);

#[derive(Clone, Copy, Debug)]
enum Class {
    All,
    Foot,
    Infantry,
    Building,
}

impl Class {
    fn accepts(self, tag: EntityCategory) -> bool {
        match self {
            Self::All => true,
            Self::Foot => tag.is_foot(),
            Self::Infantry => tag == EntityCategory::Infantry,
            Self::Building => tag == EntityCategory::Structure,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Counts {
    all: u32,
    infantry: u32,
    buildings: u32,
}

impl Counts {
    fn len(self, class: Class) -> usize {
        let n = match class {
            Class::All => self.all,
            Class::Foot => self.all - self.buildings,
            Class::Infantry => self.infantry,
            Class::Building => self.buildings,
        };
        n as usize
    }

    fn add(&mut self, tag: EntityCategory) {
        self.all += 1;
        self.infantry += u32::from(tag == EntityCategory::Infantry);
        self.buildings += u32::from(tag == EntityCategory::Structure);
    }

    fn remove(&mut self, tag: EntityCategory) {
        self.all -= 1;
        self.infantry -= u32::from(tag == EntityCategory::Infantry);
        self.buildings -= u32::from(tag == EntityCategory::Structure);
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Classes {
    tags: Vec<Option<EntityCategory>>,
    /// Each entry includes its own page and every preceding page.
    ends: Vec<Counts>,
}

impl Classes {
    pub(super) fn reserve(&mut self, rows: usize) {
        self.tags.reserve(rows);
        self.ends.reserve(rows.div_ceil(PAGE));
    }

    pub(super) fn tags(&self) -> &[Option<EntityCategory>] {
        &self.tags
    }

    #[inline]
    pub(super) fn live(&self, index: usize) -> EntityCategory {
        self.tags[index].expect("live rows have a category")
    }

    pub(super) fn write(&mut self, edit: Placement, tag: EntityCategory) {
        let index = edit.index();
        if edit.reuses_row() {
            self.update(index, Some(tag));
        } else if index == self.tags.len() {
            if index.is_multiple_of(PAGE) {
                self.ends.push(self.total());
            }
            self.tags.push(None);
            self.update(index, Some(tag));
        } else {
            edit.write(&mut self.tags, Some(tag));
            self.recount();
        }
    }

    pub(super) fn remove(&mut self, index: usize) {
        self.update(index, None);
    }

    fn update(&mut self, index: usize, tag: Option<EntityCategory>) {
        let old = std::mem::replace(&mut self.tags[index], tag);
        if old != tag {
            for counts in &mut self.ends[index / PAGE..] {
                if let Some(old) = old {
                    counts.remove(old);
                }
                if let Some(tag) = tag {
                    counts.add(tag);
                }
            }
        }
    }

    pub(super) fn compact(&mut self) {
        self.tags.retain(Option::is_some);
        self.recount();
    }

    fn recount(&mut self) {
        self.ends.clear();
        let mut counts = Counts::default();
        for page in self.tags.chunks(PAGE) {
            for &tag in page.iter().flatten() {
                counts.add(tag);
            }
            self.ends.push(counts);
        }
    }

    fn total(&self) -> Counts {
        self.ends.last().copied().unwrap_or_default()
    }

    /// Callbacks can append or remove a row before the next ordinal.
    /// Search the current prefix counts, then at most one page of tags.
    fn select(&self, class: Class, ordinal: usize) -> Option<usize> {
        let total = self.total().len(class);
        if ordinal >= total {
            return None;
        }
        if total == self.tags.len() {
            return Some(ordinal);
        }
        let page = self.ends.partition_point(|c| c.len(class) <= ordinal);
        let before = if page == 0 {
            0
        } else {
            self.ends[page - 1].len(class)
        };
        let start = page * PAGE;
        self.tags[start..]
            .iter()
            .take(PAGE)
            .enumerate()
            .filter(|(_, tag)| tag.is_some_and(|c| class.accepts(c)))
            .nth(ordinal - before)
            .map(|(i, _)| start + i)
    }
}

impl EntityStore {
    fn registry_at(&self, class: Class, index: usize) -> Option<u64> {
        let row = self.cols.classes.select(class, index)?;
        Some(self.cols.slots.ids()[row])
    }

    /// Raw Techno-array walk in class-array order, matching the native
    /// `0xA8EC78` vector (`items 0xA8EC7C`, count `0xA8EC88`). An object is
    /// erased only by its physical destructor (`0x006F461C..0x006F463B`),
    /// not by `ObjectClass::UnInit @ 0x005F65F0`, so this walk can name a
    /// half-dead pending-delete row; callers that need live objects must ask
    /// [`Self::get_if_object_alive`], while native array scans such as
    /// Action36 (`0x006E0B60`) intentionally keep [`Self::get`].
    pub(crate) fn techno_registry_at(&self, index: usize) -> Option<u64> {
        self.registry_at(Class::All, index)
    }

    pub(crate) fn techno_registry_len(&self) -> usize {
        self.len()
    }

    pub fn building_registry_at(&self, index: usize) -> Option<u64> {
        self.registry_at(Class::Building, index)
    }

    pub fn building_registry_len(&self) -> usize {
        self.cols.classes.total().len(Class::Building)
    }

    pub fn foot_registry_at(&self, index: usize) -> Option<u64> {
        self.registry_at(Class::Foot, index)
    }

    pub fn foot_registry_len(&self) -> usize {
        self.cols.classes.total().len(Class::Foot)
    }

    pub(crate) fn infantry_registry_at(&self, index: usize) -> Option<u64> {
        self.registry_at(Class::Infantry, index)
    }

    pub(crate) fn infantry_registry_len(&self) -> usize {
        self.cols.classes.total().len(Class::Infantry)
    }

    /// Read-only walks can filter the column directly in construction order.
    pub(crate) fn ids_of_categories(&self, keep: impl Fn(EntityCategory) -> bool) -> Vec<u64> {
        self.check_attached();
        self.cols
            .slots
            .ids()
            .iter()
            .zip(self.cols.classes.tags())
            .filter_map(|(&id, tag)| tag.is_some_and(&keep).then_some(id))
            .collect()
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use vera20k_sim_storage::sim::slots::Slots;

    #[test]
    fn every_ordinal_matches_an_ordered_map_after_shifts_holes_and_replacements() {
        use EntityCategory::{Aircraft, Infantry, Structure, Unit};
        let mut rows = Slots::default();
        let mut classes = Classes::default();
        let mut model = BTreeMap::new();
        let check = |rows: &Slots, classes: &Classes, model: &BTreeMap<u64, EntityCategory>| {
            for class in [Class::All, Class::Foot, Class::Building, Class::Infantry] {
                let mut n = 0;
                for (&id, &tag) in model {
                    if class.accepts(tag) {
                        let row = classes.select(class, n).unwrap();
                        assert_eq!((rows.ids()[row], classes.live(row)), (id, tag));
                        n += 1;
                    }
                }
                assert_eq!(classes.total().len(class), n);
                assert_eq!(classes.select(class, n), None);
                assert_eq!(classes.select(class, usize::MAX), None);
            }
        };
        check(&rows, &classes, &model);
        for parity in [0, 1] {
            for id in (parity..1500).step_by(2) {
                let tag = [Infantry, Unit, Structure, Aircraft][id as usize % 4];
                model.insert(id, tag);
                classes.write(rows.place(id), tag);
            }
            check(&rows, &classes, &model);
        }
        // Include a completely empty page, and removals at both ends.
        for id in (0..1500).step_by(3).chain(128..256).chain([1499]) {
            if let Some(i) = rows.remove(id) {
                classes.remove(i);
                model.remove(&id);
            }
        }
        check(&rows, &classes, &model);
        for id in [0, 3, 60, 127, 128, 255, 256, 511, 2048, u64::MAX] {
            let tag = Structure;
            model.insert(id, tag);
            classes.write(rows.place(id), tag);
        }
        check(&rows, &classes, &model);
        rows.compact(|_, _| {});
        classes.compact();
        check(&rows, &classes, &model);
        assert_eq!(classes.tags().len(), rows.len());
    }
}
