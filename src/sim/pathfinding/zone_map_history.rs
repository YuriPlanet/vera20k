// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The navigation owner publishes one digest for the retained rows and graph.
//! A local repair can invalidate millions of entries. Workers read independent
//! ranges of the live rows and return one word each, without copying the map.
//! Range lengths and order belong to the hash format and never depend on the
//! thread count or the machine's native word size.

use super::{ZoneGrid, ZoneHierarchy, ZoneId};
use crate::sim::parallel;
use crate::util::state_hasher::{StateHasher, hash_records};
use std::hash::{Hash, Hasher};

pub(super) const CELLS: usize = 16_384;

enum Region<'a> {
    Ids(&'a [ZoneId]),
    Redirect(&'a [Option<(u16, u16)>]),
    Graph(&'a ZoneHierarchy),
}

impl Region<'_> {
    fn digest(&self) -> u64 {
        let mut h = StateHasher::new();
        match self {
            Self::Ids(ids) => hash_records(ids, &mut h, |id| id.to_le_bytes()),
            Self::Redirect(cells) => hash_records(cells, &mut h, |&cell| {
                let Some((x, y)) = cell else { return [0; 5] };
                let [a, b] = x.to_le_bytes();
                let [c, d] = y.to_le_bytes();
                [1, a, b, c, d]
            }),
            Self::Graph(graph) => graph.fold_history_hash(&mut h),
        }
        h.finish()
    }
}

impl ZoneGrid {
    /// Never keep a cache initialization lock while the pool can run
    /// another reader. Concurrent readers compute the same immutable value.
    pub(super) fn history_digest(&self) -> u64 {
        if let Some(&word) = self.navigation_history_hash.get() {
            return word;
        }
        let word = self.compute_navigation_history_hash();
        let _ = self.navigation_history_hash.set(word);
        word
    }

    pub(super) fn compute_navigation_history_hash(&self) -> u64 {
        self.digest_regions(self.base_topology.zone_ids.len() >= CELLS)
    }

    pub(super) fn digest_regions(&self, pooled: bool) -> u64 {
        let base = &self.base_topology;
        let mut header = StateHasher::new();
        base.native_bridge_source_size.hash(&mut header);
        self.native_bridge_source_size.hash(&mut header);
        (self.bridge_records.len() as u64).hash(&mut header);
        for bridge in &self.bridge_records {
            bridge.hash(&mut header);
        }
        header.write(base.movement_classes.canonical().as_ref());
        header.write(base.levels.canonical().as_ref());
        // Keep the hierarchy in flight while other workers take the rows.
        // Each row's length in the header fixes its region boundaries.
        let mut parts = vec![Region::Graph(&self.hierarchy)];
        (base.zone_ids.len() as u64).hash(&mut header);
        parts.extend(base.zone_ids.chunks(CELLS).map(Region::Ids));
        for row in &base.raw_zone_ids_by_row {
            (row.len() as u64).hash(&mut header);
            parts.extend(row.chunks(CELLS).map(Region::Ids));
        }
        (self.maps.len() as u64).hash(&mut header);
        // Hash the same ordered rows regardless of which movement types
        // were queried. Fill missing rows in parallel on large maps.
        if pooled && self.maps.values().any(|row| row.get().is_none()) {
            parallel::map(super::MovementZone::all_ground(), |&movement| {
                let _ = self.map_for(movement);
            });
        }
        for movement in self.maps.keys() {
            let map = self.map_for(*movement).expect("known movement row");
            (movement.matrix_row().expect("concrete movement row") as u32).hash(&mut header);
            map.width.hash(&mut header);
            map.height.hash(&mut header);
            (map.zone_ids.len() as u64).hash(&mut header);
            parts.extend(map.zone_ids.chunks(CELLS).map(Region::Ids));
            map.bridge_redirect.is_some().hash(&mut header);
            if let Some(redirect) = &map.bridge_redirect {
                (redirect.len() as u64).hash(&mut header);
                parts.extend(redirect.chunks(CELLS).map(Region::Redirect));
            }
        }
        if pooled {
            for word in parallel::map(&parts, Region::digest) {
                word.hash(&mut header);
            }
        } else {
            for part in parts {
                part.digest().hash(&mut header);
            }
        }
        header.finish()
    }
}
