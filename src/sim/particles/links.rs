// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! External object references held by shared particle systems.
//!
//! Only the owner and target cross this boundary. A particle belongs to
//! exactly one system until detached. It can participate in a global
//! expiry broadcast only after its body has left that system. Tracking
//! every child here would revisit a whole cloud on every local edit.

use super::{ParticleSystem, ParticleSystemStore};
use crate::util::lookup_hash::LookupSet;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Default)]
pub(super) struct SystemLinks {
    /// Ascending (object, system). Owner and target may be the same object.
    pairs: BTreeSet<(u64, u64)>,
    /// None before the first read, after bulk writes and on restore.
    pending: Option<LookupSet<u64>>,
}

impl Clone for SystemLinks {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl SystemLinks {
    fn forget(&mut self, id: u64, old: &ParticleSystem) {
        for object in old.named_objects().into_iter().flatten() {
            self.pairs.remove(&(object, id));
        }
    }

    /// The first writer withdraws the published links. Further mutations
    /// before the next broadcast coalesce into the same pending entry.
    pub(super) fn changing(&mut self, id: u64, old: Option<&ParticleSystem>) {
        if let Some(dirty) = &mut self.pending
            && dirty.insert(id)
            && let Some(old) = old
        {
            self.forget(id, old);
        }
    }

    pub(super) fn removed(&mut self, id: u64, old: &ParticleSystem) {
        if let Some(dirty) = &mut self.pending
            && !dirty.remove(&id)
        {
            self.forget(id, old);
        }
    }

    fn publish(&mut self, systems: &BTreeMap<u64, ParticleSystem>) {
        let pairs = &mut self.pairs;
        let mut register = |id, system: &ParticleSystem| {
            for object in system.named_objects().into_iter().flatten() {
                pairs.insert((object, id));
            }
        };
        match &mut self.pending {
            None => {
                for (&id, system) in systems {
                    register(id, system);
                }
                self.pending = Some(LookupSet::default());
            }
            Some(dirty) if !dirty.is_empty() => {
                // Publication order is immaterial. Observers read only the
                // finished, sorted range for the expiring object.
                for id in dirty.drain() {
                    if let Some(system) = systems.get(&id) {
                        register(id, system);
                    }
                }
            }
            _ => {}
        }
    }
}

impl ParticleSystemStore {
    pub(crate) fn external_listeners(&mut self, object: u64) -> impl Iterator<Item = u64> + '_ {
        self.links.publish(&self.systems);
        self.links
            .pairs
            .range((object, 0)..=(object, u64::MAX))
            .map(|&(_, system)| system)
    }
}
