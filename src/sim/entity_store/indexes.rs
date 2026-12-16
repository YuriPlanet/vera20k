// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Secondary indexes are derived from live records. Inserting a record
//! adds all memberships, and replacement removes the old memberships first.
//! No index here contributes to a save or a state hash.

use std::collections::BTreeSet;

use super::chunked_ids::ChunkedIdVec;
use super::{
    AirMembershipAuthority, AnimHolderAuthority, EntityCategory, EntityStore, GameEntity,
    InternedId, OwnerChangeAuthority,
};
use crate::util::lookup_hash::LookupMap;

#[derive(Clone, Debug, Default)]
pub(super) struct Indexes {
    owned: LookupMap<(InternedId, EntityCategory), Vec<u64>>,
    techno_registry: ChunkedIdVec,
    infantry_registry: ChunkedIdVec,
    foot_registry: ChunkedIdVec,
    building_registry: ChunkedIdVec,
    /// Bucket, enter order and stable ID in tracker query order.
    airborne: BTreeSet<(u16, u64, u64)>,
    /// An animation can be cleared before it expires. Its expiry may visit
    /// an extra holder, but must never miss a field that still names it.
    anim_holders: BTreeSet<(u64, u64)>,
}

impl Indexes {
    pub(super) fn add(&mut self, id: u64, entity: &GameEntity) {
        self.list_owned(id, (entity.owner(), entity.category()));
        self.airborne.extend(airborne_entry(entity));
        self.anim_holders
            .extend(entity.held_anims().map(|anim| (anim, id)));
        self.techno_registry.insert_sorted(id);
        if entity.category().is_foot() {
            self.foot_registry.insert_sorted(id);
        } else {
            self.building_registry.insert_sorted(id);
        }
        if entity.category() == EntityCategory::Infantry {
            self.infantry_registry.insert_sorted(id);
        }
    }

    pub(super) fn remove(&mut self, id: u64, entity: &GameEntity) {
        self.unlist_owned(id, (entity.owner(), entity.category()));
        if let Some(entry) = airborne_entry(entity) {
            self.airborne.remove(&entry);
        }
        for anim in entity.held_anims() {
            self.anim_holders.remove(&(anim, id));
        }
        self.techno_registry.remove(id);
        if entity.category().is_foot() {
            self.foot_registry.remove(id);
        } else {
            self.building_registry.remove(id);
        }
        if entity.category() == EntityCategory::Infantry {
            self.infantry_registry.remove(id);
        }
    }

    /// Put `id` on the `key` owner's list, in order. Ids mostly arrive
    /// ascending, so this mostly appends.
    fn list_owned(&mut self, id: u64, key: (InternedId, EntityCategory)) {
        let ids = self.owned.entry(key).or_default();
        if let Err(index) = ids.binary_search(&id) {
            ids.insert(index, id);
        }
    }

    /// Take `id` off the `key` owner's list.
    fn unlist_owned(&mut self, id: u64, key: (InternedId, EntityCategory)) {
        if let Some(ids) = self.owned.get_mut(&key)
            && let Ok(index) = ids.binary_search(&id)
        {
            ids.remove(index);
        }
    }
}

impl EntityStore {
    /// Action14's full Techno array, independent of Logic and Display order.
    /// Read length/slot afresh after callbacks; append/removal is visible.
    pub(crate) fn techno_registry_at(&self, index: usize) -> Option<u64> {
        self.cols.indexes.techno_registry.get(index)
    }
    pub(crate) fn techno_registry_len(&self) -> usize {
        self.cols.indexes.techno_registry.len()
    }

    /// Unit IDs in construction order, skipping holes.
    pub(crate) fn unit_registry_ids(&self) -> impl Iterator<Item = u64> + '_ {
        let cols = &self.cols;
        cols.slots.live_indices().filter_map(|i| {
            (cols.categories[i] == EntityCategory::Unit).then_some(cols.slots.ids()[i])
        })
    }

    pub fn building_registry_at(&self, index: usize) -> Option<u64> {
        self.cols.indexes.building_registry.get(index)
    }
    pub fn building_registry_len(&self) -> usize {
        self.cols.indexes.building_registry.len()
    }

    pub fn foot_registry_at(&self, index: usize) -> Option<u64> {
        self.cols.indexes.foot_registry.get(index)
    }

    pub fn foot_registry_len(&self) -> usize {
        self.cols.indexes.foot_registry.len()
    }

    /// Read afresh after a callback, including dead or limbo rows until
    /// removal shifts their successors left.
    pub(crate) fn infantry_registry_at(&self, index: usize) -> Option<u64> {
        self.cols.indexes.infantry_registry.get(index)
    }

    pub(crate) fn infantry_registry_len(&self) -> usize {
        self.cols.indexes.infantry_registry.len()
    }

    pub(in crate::sim) fn hold_parachute_animation(
        &mut self,
        holder: u64,
        anim: u64,
    ) -> Option<()> {
        self.write_held_anim(holder, |entity, authority| {
            entity.hold_parachute_animation(anim, authority)
        })
    }

    pub(in crate::sim) fn hold_emp_sparkle(&mut self, holder: u64, anim: u64) -> Option<()> {
        self.write_held_anim(holder, |entity, authority| {
            entity.hold_emp_sparkle(anim, authority)
        })
    }

    /// Return the Anim replaced at `index`, if the effect held one.
    pub(in crate::sim) fn hold_attached_effect_anim(
        &mut self,
        holder: u64,
        index: usize,
        anim: u64,
    ) -> Option<u64> {
        self.write_held_anim(holder, |entity, authority| {
            entity.hold_attached_effect_anim(index, anim, authority)
        })
        .flatten()
    }

    pub(in crate::sim) fn begin_parasite_grapple(
        &mut self,
        holder: u64,
        anim: Option<u64>,
    ) -> Option<()> {
        self.write_held_anim(holder, |entity, authority| {
            entity
                .parasite_if_stored_mut()?
                .begin_grapple(anim, authority)
        })
        .flatten()
    }

    /// Store an Anim in one of `holder`'s fields [`GameEntity::held_anims`]
    /// names through `write`, that field's own write, then note every Anim
    /// the holder holds for [`Self::take_anim_holders`]. The only route to
    /// such a store: those writes take an [`AnimHolderAuthority`], which
    /// only this module makes. Clearing a field needs no note. `None` when
    /// `holder` is not stored.
    fn write_held_anim<R>(
        &mut self,
        holder: u64,
        write: impl FnOnce(&mut GameEntity, AnimHolderAuthority) -> R,
    ) -> Option<R> {
        let slot = self.slot(holder)?;
        self.blocker_changes.mark(slot);
        self.touched.note(holder, self.cols.slots.len());
        self.wake_slot(slot);
        let entity = self.cols.entities[slot].as_mut()?;
        // A held Anim is one of the names the pointer-expiry index reads.
        let _ = entity.note_names();
        let written = write(entity, AnimHolderAuthority::issue());
        self.cols
            .indexes
            .anim_holders
            .extend(entity.held_anims().map(|anim| (anim, holder)));
        Some(written)
    }

    /// The stored entities that may hold `anim` in a field
    /// [`GameEntity::held_anims`] names, ascending, leaving none noted for
    /// it: the caller, `Simulation::notify_anim_pointer_expired`, clears
    /// every such field naming it. Debug builds check that every stored
    /// entity holding it is among them (the live-read check).
    pub(crate) fn take_anim_holders(&mut self, anim: u64) -> Vec<u64> {
        let mut holders: Vec<u64> = self
            .cols
            .indexes
            .anim_holders
            .range((anim, 0)..=(anim, u64::MAX))
            .map(|&(_, holder)| holder)
            .collect();
        // An Anim nothing holds leaves the index as it is.
        holders.retain(|&holder| {
            self.cols.indexes.anim_holders.remove(&(anim, holder));
            self.contains(holder)
        });
        debug_assert!(
            !crate::sim::live_read_check_enabled()
                || self
                    .par_select(|_, entity| entity.held_anims().any(|held| held == anim))
                    .iter()
                    .all(|holder| holders.binary_search(holder).is_ok()),
            "an entity holds Anim {anim} without a noted pair"
        );
        holders
    }

    /// Move an entity to a new owner. It does NOT touch the houses' tracking
    /// or lists; `Simulation::change_owner`, the only production caller,
    /// moves them.
    /// No-op if the entity is absent or already owned by `new_owner`.
    pub fn change_owner(&mut self, stable_id: u64, new_owner: InternedId) {
        self.touched.note(stable_id, self.len());
        if let Some(idx) = self.slot(stable_id) {
            self.blocker_changes.mark(idx);
            self.wake_slot(idx);
            if let Some(e) = self.cols.entities[idx].as_mut()
                && e.owner() != new_owner
            {
                let (old_owner, category) = (e.owner(), e.category());
                e.set_owner_from_store(new_owner, OwnerChangeAuthority::issue());
                self.cols.owners[idx] = new_owner;
                self.cols
                    .indexes
                    .unlist_owned(stable_id, (old_owner, category));
                self.cols
                    .indexes
                    .list_owned(stable_id, (new_owner, category));
                self.looks.note(stable_id, self.cols.slots.len());
                self.owner_changes = self.owner_changes.wrapping_add(1);
            }
        }
    }

    /// The stored ids of `owner`'s objects of `category`, ascending: the ids
    /// a walk of every entity in stable_id order keeps for that owner and
    /// category, without loading the others. Debug builds check them against
    /// that walk (the live-read check).
    pub fn owned_ids(&self, owner: InternedId, category: EntityCategory) -> &[u64] {
        let ids = self
            .cols
            .indexes
            .owned
            .get(&(owner, category))
            .map_or(&[][..], Vec::as_slice);
        debug_assert!(
            !crate::sim::live_read_check_enabled()
                || ids.iter().copied().eq(self
                    .stored()
                    .filter(|(_, entity)| entity.owner() == owner && entity.category() == category)
                    .map(|(id, _)| id)),
            "the owned index disagrees with the entities of {owner:?}'s {category:?}"
        );
        ids
    }

    /// Write `stable_id`'s AircraftTracker membership, its bucket (`None`:
    /// not tracked) and enter order, and the airborne set with it. The
    /// tracker's Add, Remove and Update (`Simulation::aircraft_tracker_add`
    /// and its siblings) are the only callers. No-op if the entity is absent.
    pub(crate) fn set_air_membership(
        &mut self,
        stable_id: u64,
        bucket: Option<u16>,
        enter_order: u64,
    ) {
        let Some(idx) = self.slot(stable_id) else {
            return;
        };
        self.blocker_changes.mark(idx);
        self.touched.note(stable_id, self.cols.slots.len());
        self.wake_slot(idx);
        let Some(entity) = self.cols.entities[idx].as_mut() else {
            return;
        };
        if let Some(entry) = airborne_entry(entity) {
            self.cols.indexes.airborne.remove(&entry);
        }
        entity.set_air_membership_from_store(bucket, enter_order, AirMembershipAuthority::issue());
        if let Some(bucket) = bucket {
            self.cols
                .indexes
                .airborne
                .insert((bucket, enter_order, stable_id));
        }
    }

    /// The ids the AircraftTracker holds, in no order a caller may rely on.
    pub(crate) fn airborne_ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.cols.indexes.airborne.iter().map(|&(_, _, id)| id)
    }

    /// The stored entities the AircraftTracker holds, by enter order and,
    /// for the ties only fixtures make, stable_id.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn airborne(&self) -> impl Iterator<Item = &GameEntity> {
        let mut entries: Vec<(u64, u64)> = self
            .cols
            .indexes
            .airborne
            .iter()
            .map(|&(_, order, id)| (order, id))
            .collect();
        entries.sort_unstable();
        entries.into_iter().filter_map(|(_, id)| self.get(id))
    }

    /// AircraftTracker412B40/4137A0's copy, in retained per-bucket entry
    /// order. Shared by GreatestThreat6F91D3 and area damage4892D8. Current
    /// object coordinates do not relocate entries; FootAir owns that update.
    /// Repeated query buckets deliberately copy their vectors again. Each
    /// bucket's entries come from the airborne set, which debug builds check
    /// against a walk of every entity on every call (the live-read check).
    /// The ids are read as the caller takes them, from the store it borrows,
    /// so the copy needs no list of its own.
    pub(crate) fn airborne_in_query_order(
        &self,
        center_cell: &crate::sim::cell_rect::CellRef<'_>,
        radius_cells: i32,
        map_extent: (u16, u16),
    ) -> impl Iterator<Item = u64> + use<'_> {
        //412B6E calls Cell vt+48;413A30 truncates the returned XYZ's
        // X/Y toward zero and packs16. Read the resolved live Cell rather
        // than its lookup argument: aliases and the shared Dummy can differ.
        let point = center_cell
            .center_coordinate()
            .expect("admitted Cell ground coordinate");
        let center = (
            crate::util::lepton::lepton_to_cell_packed(point.x) as u16,
            crate::util::lepton::lepton_to_cell_packed(point.y) as u16,
        );
        let airborne = &self.cols.indexes.airborne;
        debug_assert!(
            !crate::sim::live_read_check_enabled() || *airborne == self.walk_airborne(),
            "the airborne set disagrees with the entities"
        );
        crate::sim::occupancy::air_spatial_query_bucket_order(
            center.0,
            center.1,
            radius_cells,
            map_extent.0,
            map_extent.1,
        )
        .flat_map(move |bucket| {
            airborne
                .range((bucket, 0, 0)..=(bucket, u64::MAX, u64::MAX))
                .map(|&(_, _, id)| id)
        })
    }

    /// `(bucket, enter order, stable_id)` of every stored entity the tracker
    /// holds.
    fn walk_airborne(&self) -> BTreeSet<(u16, u64, u64)> {
        self.values().filter_map(airborne_entry).collect()
    }
}

/// `entity`'s entry in the airborne set, if the AircraftTracker holds it.
fn airborne_entry(entity: &GameEntity) -> Option<(u16, u64, u64)> {
    entity
        .air_spatial_bucket()
        .map(|bucket| (bucket, entity.air_spatial_enter_order(), entity.stable_id()))
}
