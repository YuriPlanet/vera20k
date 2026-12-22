// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Each source retains one ordered row of viewers in the same paged
//! index used by team membership. A single viewer fits in the row.

use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};

use serde::ser::SerializeMap;
use serde::{Deserialize, Serialize};

use super::SightSource;
use crate::sim::intern::InternedId;

use crate::sim::paged_index::PagedIndex;
use smallvec::SmallVec;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SightSourceSlot {
    viewer: InternedId,
    source: SightSource,
    /// Derived runtime flag: whether `(id, viewer)` may currently have an entry
    /// in `FogState::sight_admissions`. Never saved or hashed.
    has_admission: bool,
}

type Viewers = SmallVec<[SightSourceSlot; 1]>;

#[derive(Debug, Clone, Default)]
pub(super) struct SightSourceTable {
    rows: PagedIndex<Viewers>,
    len: usize,
}

impl SightSourceTable {
    pub(super) fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.len
    }

    pub(super) fn clear(&mut self) {
        self.rows.clear();
        self.len = 0;
    }

    #[inline]
    fn row(&self, id: u64) -> &[SightSourceSlot] {
        self.rows.get(&id).map_or(&[], Viewers::as_slice)
    }

    #[inline]
    fn slot(&self, id: u64, viewer: InternedId) -> Option<&SightSourceSlot> {
        self.row(id).iter().find(|slot| slot.viewer == viewer)
    }

    #[inline]
    fn update_viewer<R>(
        &mut self,
        id: u64,
        viewer: InternedId,
        edit: impl FnOnce(&mut SightSourceSlot) -> R,
    ) -> Option<R> {
        self.rows.update(id, |row| {
            row.iter_mut().find(|slot| slot.viewer == viewer).map(edit)
        })?
    }

    #[inline]
    pub(super) fn get(&self, id: u64, viewer: InternedId) -> Option<SightSource> {
        self.slot(id, viewer).map(|slot| slot.source)
    }

    #[inline]
    pub(super) fn has_admission(&self, id: u64, viewer: InternedId) -> bool {
        self.slot(id, viewer).is_some_and(|slot| slot.has_admission)
    }

    pub(super) fn set_has_admission(&mut self, id: u64, viewer: InternedId, has: bool) -> bool {
        self.update_viewer(id, viewer, |slot| slot.has_admission = has)
            .is_some()
    }

    /// Count a new entry once, whether loaded, revealed or moved.
    fn publish(
        &mut self,
        id: u64,
        viewer: InternedId,
        source: SightSource,
        replace_latched: bool,
    ) -> bool {
        let new = SightSourceSlot {
            viewer,
            source,
            has_admission: false,
        };
        self.rows
            .update(id, |row| {
                match row.binary_search_by_key(&viewer, |slot| slot.viewer) {
                    Ok(i) if !replace_latched && row[i].source.latched => return false,
                    Ok(i) => row[i].source = source,
                    Err(i) => {
                        row.insert(i, new);
                        self.len += 1;
                    }
                }
                true
            })
            .unwrap_or_else(|| {
                self.rows.insert(id, Viewers::from_buf([new]));
                self.len += 1;
                true
            })
    }

    pub(super) fn retain_if_unlatched(
        &mut self,
        id: u64,
        viewer: InternedId,
        source: SightSource,
    ) -> bool {
        self.publish(id, viewer, source, false)
    }

    pub(super) fn clear_latch(&mut self, id: u64, viewer: InternedId) -> Option<SightSource> {
        self.update_viewer(id, viewer, |slot| {
            std::mem::take(&mut slot.source.latched).then_some(slot.source)
        })?
    }

    /// Replacing the source alone is safe only when no map needs a
    /// release. A previous client may still hold this particular source.
    pub(super) fn refresh_unadmitted(
        &mut self,
        id: u64,
        clients: &[InternedId],
        owner: InternedId,
        geometry: impl FnOnce() -> super::SightGeometry,
    ) -> bool {
        if self.row(id).iter().any(|slot| {
            slot.has_admission
                || (slot.source.latched && slot.source.owner != owner)
                || !clients.contains(&slot.viewer)
        }) {
            return false;
        }
        if !clients.is_empty() {
            let mut source = SightSource::from(geometry());
            source.owner = owner;
            for &viewer in clients {
                self.publish(id, viewer, source, true);
            }
        }
        true
    }

    pub(super) fn viewers(&self, id: u64) -> impl Iterator<Item = InternedId> + '_ {
        self.row(id).iter().map(|slot| slot.viewer)
    }

    pub(super) fn remove_source(&mut self, id: u64) -> bool {
        let Some(row) = self.rows.remove(&id) else {
            return false;
        };
        self.len -= row.len();
        row.iter().any(|slot| slot.has_admission)
    }

    fn ordered(&self) -> impl Iterator<Item = ((u64, InternedId), SightSource)> + '_ {
        self.rows
            .ordered()
            .flat_map(|(id, row)| row.iter().map(move |slot| ((id, slot.viewer), slot.source)))
    }
}

impl Hash for SightSourceTable {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.len.hash(state);
        for (key, source) in self.ordered() {
            key.hash(state);
            source.hash(state);
        }
    }
}

impl Serialize for SightSourceTable {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.len))?;
        for (key, source) in self.ordered() {
            map.serialize_entry(&key, &source)?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for SightSourceTable {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = BTreeMap::<(u64, InternedId), SightSource>::deserialize(deserializer)?;
        let mut table = Self::default();
        for ((id, viewer), source) in raw {
            table.publish(id, viewer, source, true);
        }
        Ok(table)
    }
}

#[cfg(all(test, tests_sim_world))]
mod tests {
    use super::*;

    fn source(owner: u32, rx: u16, ry: u16, radius: i32, latched: bool) -> SightSource {
        SightSource {
            latched,
            owner: InternedId::from_index(owner),
            origin: (rx, ry, 0),
            radius,
        }
    }

    #[test]
    fn roundtrip_and_hash_match_btreemap_across_pages_and_high_ids() {
        let mut table = SightSourceTable::default();
        let mut map = BTreeMap::new();
        let high = 1u64 << 24;
        let samples = [
            (high + 9, 2, source(1, 10, 11, 5, true)),
            (1, 3, source(1, 2, 3, 6, true)),
            (1, 1, source(1, 2, 3, 6, false)),
            (64, 1, source(2, 4, 5, 7, true)),
            (63, 4, source(3, 6, 7, 8, true)),
            (u64::MAX, 0, source(4, 8, 9, 4, true)),
        ];
        for (id, viewer_idx, src) in samples {
            let viewer = InternedId::from_index(viewer_idx);
            table.publish(id, viewer, src, true);
            map.insert((id, viewer), src);
        }
        assert_eq!(table.len(), map.len());
        assert_eq!(
            table.viewers(1).collect::<Vec<_>>(),
            vec![InternedId::from_index(1), InternedId::from_index(3)]
        );
        let map_bytes = crate::util::save_codec::serialize(&map).unwrap();
        let table_bytes = crate::util::save_codec::serialize(&table).unwrap();
        assert_eq!(table_bytes, map_bytes);
        let restored: SightSourceTable =
            crate::util::save_codec::deserialize(&table_bytes).unwrap();
        assert_eq!(restored.len(), map.len());
        for (&(id, viewer), &src) in &map {
            assert_eq!(restored.get(id, viewer), Some(src));
        }
        let mut h1 = crate::util::state_hasher::StateHasher::new();
        let mut h2 = crate::util::state_hasher::StateHasher::new();
        table.hash(&mut h1);
        map.hash(&mut h2);
        assert_eq!(h1.finish(), h2.finish());

        table.remove_source(1);
        map.retain(|&(id, _), _| id != 1);
        assert_eq!(table.len(), map.len());
        assert!(table.viewers(1).next().is_none());
    }

    #[test]
    fn unadmitted_fast_refresh_matches_clear_and_retain_and_respects_gates() {
        let owner_a = InternedId::from_index(10);
        let owner_b = InternedId::from_index(11);
        let viewers = [InternedId::from_index(1), InternedId::from_index(2)];

        let mut fast = super::super::FogState::new(32, 32);
        let mut slow = super::super::FogState::new(32, 32);

        for (step, (x, y, radius)) in [(5, 6, 4), (6, 6, 4), (7, 7, 6)].into_iter().enumerate() {
            let geom = super::super::SightGeometry {
                owner: owner_a,
                origin: (x, y, 0),
                radius,
            };
            assert!(fast.refresh_unadmitted_sight(42, &viewers, owner_a, || geom));

            for &viewer in &viewers {
                slow.clear_source_sight_latch(42, viewer);
                assert!(slow.retain_source_sight(42, viewer, owner_a, geom));
            }

            let mut hf = crate::util::state_hasher::StateHasher::new();
            let mut hs = crate::util::state_hasher::StateHasher::new();
            fast.hash_sight(&mut hf);
            slow.hash_sight(&mut hs);
            assert_eq!(hf.finish(), hs.finish(), "step {step}");
        }

        // Changing owner on a latched source must fall back to the full release path.
        assert!(!fast.refresh_unadmitted_sight(42, &viewers, owner_b, || unreachable!()));

        // Retaining an admission marks `has_admission`, forcing full release.
        let admission = super::super::SightAdmission {
            latched: true,
            owner: owner_a,
            origin: (7, 7, 0),
            radius: 6,
            cells: vec![(7, 7)],
        };
        fast.retain_sight_admission(42, viewers[0], admission, false);
        assert!(!fast.refresh_unadmitted_sight(42, &viewers, owner_a, || unreachable!()));
        assert!(fast.abandon_sight_admission(42, viewers[0]).is_some());
        assert!(fast.refresh_unadmitted_sight(42, &viewers, owner_a, || {
            super::super::SightGeometry {
                owner: owner_a,
                origin: (8, 8, 0),
                radius: 6,
            }
        }));
    }

    #[test]
    fn only_a_source_held_by_a_departed_viewer_needs_a_release() {
        let owner = InternedId::from_index(1);
        let ally = InternedId::from_index(2);
        let mut fog = super::super::FogState::new(32, 32);
        let geometry = |x| super::super::SightGeometry {
            owner,
            origin: (x, 5, 0),
            radius: 3,
        };
        assert!(fog.refresh_unadmitted_sight(1, &[], owner, || unreachable!()));
        assert!(fog.refresh_unadmitted_sight(1, &[owner, ally], owner, || geometry(7)));
        assert!(fog.refresh_unadmitted_sight(2, &[owner], owner, || geometry(8)));
        let bytes = crate::util::save_codec::serialize(&fog).unwrap();
        let mut loaded: super::super::FogState =
            crate::util::save_codec::deserialize(&bytes).unwrap();
        assert!(!loaded.refresh_unadmitted_sight(1, &[owner], owner, || unreachable!()));
        assert!(!loaded.refresh_unadmitted_sight(1, &[], owner, || unreachable!()));
        assert_eq!(loaded.source_sight(1, owner), fog.source_sight(1, owner));
        assert_eq!(loaded.source_sight(1, ally), fog.source_sight(1, ally));
        assert!(loaded.refresh_unadmitted_sight(2, &[owner], owner, || geometry(9)));
        assert_ne!(loaded.source_sight(2, owner), fog.source_sight(2, owner));
        assert!(loaded.source_sight(2, ally).is_none());
        loaded.journal();
        assert!(!loaded.refresh_unadmitted_sight(2, &[owner], owner, || unreachable!()));
    }
}
