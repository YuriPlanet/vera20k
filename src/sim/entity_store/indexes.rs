// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Secondary indexes are derived from live records. Inserting a record
//! adds all memberships, and replacement removes the old memberships first.
//! No index here contributes to a save or a state hash.

use std::collections::BTreeSet;

use super::{
    AirMembershipAuthority, AnimHolderAuthority, EntityCategory, EntityStore, GameEntity,
    InternedId, OwnerChangeAuthority,
};
use crate::util::lookup_hash::LookupMap;

/// In-place type conversion applies only to mobile actors. A building keeps
/// its type until removal or replacement, so both lists have the same writers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum OwnedList {
    Category(EntityCategory),
    Building(InternedId),
}

fn owned_lists(entity: &GameEntity) -> impl Iterator<Item = (InternedId, OwnedList)> {
    let owner = entity.owner();
    let category = entity.category();
    std::iter::once((owner, OwnedList::Category(category))).chain(
        (category.is_structure())
            .then(|| (owner, OwnedList::Building(entity.type_ref()))),
    )
}

#[derive(Clone, Debug, Default)]
pub(super) struct Indexes {
    owned: LookupMap<(InternedId, OwnedList), Vec<u64>>,
    /// Bucket, enter order and stable ID in tracker query order.
    airborne: BTreeSet<(u16, u64, u64)>,
    /// An animation can be cleared before it expires. Its expiry may visit
    /// an extra holder, but must never miss a field that still names it.
    anim_holders: BTreeSet<(u64, u64)>,
}

impl Indexes {
    pub(super) fn add(
        &mut self,
        id: u64,
        entity: &GameEntity,
        foot_air: crate::sim::game_entity::foot_air_state::FootAirState,
        grapple_anim: Option<u64>,
    ) {
        self.list_owned(id, entity);
        self.airborne.extend(airborne_entry(foot_air, id));
        self.anim_holders
            .extend(entity.held_anims_except_parasite().map(|anim| (anim, id)));
        if let Some(anim) = grapple_anim {
            self.anim_holders.insert((anim, id));
        }
    }

    pub(super) fn remove(
        &mut self,
        id: u64,
        entity: &GameEntity,
        foot_air: crate::sim::game_entity::foot_air_state::FootAirState,
        grapple_anim: Option<u64>,
    ) {
        self.unlist_owned(id, entity);
        if let Some(entry) = airborne_entry(foot_air, id) {
            self.airborne.remove(&entry);
        }
        for anim in entity.held_anims_except_parasite() {
            self.anim_holders.remove(&(anim, id));
        }
        if let Some(anim) = grapple_anim {
            self.anim_holders.remove(&(anim, id));
        }
    }

    pub(super) fn note_anim_holders(
        &mut self,
        holder: u64,
        held_anims: impl IntoIterator<Item = u64>,
        grapple_anim: Option<u64>,
    ) {
        self.anim_holders
            .extend(held_anims.into_iter().map(|anim| (anim, holder)));
        if let Some(anim) = grapple_anim {
            self.anim_holders.insert((anim, holder));
        }
    }

    /// IDs mostly arrive in ascending order, so this usually appends.
    fn list_owned(&mut self, id: u64, entity: &GameEntity) {
        for key in owned_lists(entity) {
            let ids = self.owned.entry(key).or_default();
            if let Err(index) = ids.binary_search(&id) {
                ids.insert(index, id);
            }
        }
    }

    fn unlist_owned(&mut self, id: u64, entity: &GameEntity) {
        for key in owned_lists(entity) {
            if let Some(ids) = self.owned.get_mut(&key)
                && let Ok(index) = ids.binary_search(&id)
            {
                ids.remove(index);
                if ids.is_empty() {
                    self.owned.remove(&key);
                }
            }
        }
    }
}

impl EntityStore {
    pub fn hold_parachute_animation(&mut self, holder: u64, anim: u64) -> Option<()> {
        self.write_held_anim(holder, |entity, authority| {
            entity.hold_parachute_animation(anim, authority)
        })
    }

    pub fn hold_emp_sparkle(&mut self, holder: u64, anim: u64) -> Option<()> {
        self.write_held_anim(holder, |entity, authority| {
            entity.hold_emp_sparkle(anim, authority)
        })
    }

    /// Return the Anim replaced at `index`, if the effect held one.
    pub fn hold_attached_effect_anim(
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
        self.cols.rest.wake(slot);
        let entity = self.cols.entities[slot].as_mut()?;
        // A held Anim is one of the names the pointer-expiry index reads.
        let _ = entity.note_names();
        let written = write(entity, AnimHolderAuthority::issue());
        self.cols
            .indexes
            .anim_holders
            .extend(entity.held_anims_except_parasite().map(|anim| (anim, holder)));
        Some(written)
    }

    /// The stored entities that may hold `anim` in a field
    /// [`GameEntity::held_anims`] names, ascending, leaving none noted for
    /// it: the caller, `Simulation::notify_anim_pointer_expired`, clears
    /// every such field naming it. Debug builds check that every stored
    /// entity holding it is among them (the live-read check).
    pub fn take_anim_holders(&mut self, anim: u64) -> Vec<u64> {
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
                || (self
                    .par_select(|_, entity| {
                        entity.held_anims_except_parasite().any(|held| held == anim)
                    })
                    .iter()
                    .all(|holder| holders.binary_search(holder).is_ok())
                    && self
                        .cols
                        .parasite
                        .iter()
                        .zip(self.cols.slots.ids())
                        .filter_map(|(parasite, &id)| {
                            parasite
                                .class()
                                .and_then(|class| class.grapple_anim())
                                .filter(|&held| held == anim)
                                .map(|_| id)
                        })
                        .all(|holder| holders.binary_search(&holder).is_ok())),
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
            self.cols.rest.wake(idx);
            if let Some(e) = self.cols.entities[idx].as_mut()
                && e.owner() != new_owner
            {
                self.cols.indexes.unlist_owned(stable_id, e);
                e.set_owner_from_store(new_owner, OwnerChangeAuthority::issue());
                self.cols.owners[idx] = new_owner;
                self.cols.indexes.list_owned(stable_id, e);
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
            .get(&(owner, OwnedList::Category(category)))
            .map_or(&[][..], Vec::as_slice);
        debug_assert!(
            !crate::sim::live_read_check_enabled()
                || ids.iter().copied().eq(self
                    .iter_sorted()
                    .filter(|(_, entity)| entity.owner() == owner && entity.category() == category)
                    .map(|(id, _)| id)),
            "the owned index disagrees with the entities of {owner:?}'s {category:?}"
        );
        ids
    }

    /// Buildings of a single type in stable ID order. Membership includes
    /// every stored building, leaving placement and mission checks to callers.
    pub fn owned_building_ids(&self, owner: InternedId, kind: InternedId) -> &[u64] {
        let ids = self
            .cols
            .indexes
            .owned
            .get(&(owner, OwnedList::Building(kind)))
            .map_or(&[][..], Vec::as_slice);
        debug_assert!(
            !crate::sim::live_read_check_enabled()
                || ids.iter().copied().eq(self
                    .iter_sorted()
                    .filter(|(_, entity)| {
                        entity.owner() == owner
                            && entity.category().is_structure()
                            && entity.type_ref() == kind
                    })
                    .map(|(id, _)| id)),
            "building index disagrees with the entities of {owner:?} for {kind:?}"
        );
        ids
    }

    /// Write `stable_id`'s AircraftTracker membership, its bucket (`None`:
    /// not tracked) and enter order, and the airborne set with it. The
    /// tracker's Add, Remove and Update (`Simulation::aircraft_tracker_add`
    /// and its siblings) are the only callers. No-op if the entity is absent.
    pub fn set_air_membership(&mut self, stable_id: u64, bucket: Option<u16>, enter_order: u64) {
        let Some(idx) = self.slot(stable_id) else {
            return;
        };
        // The old airborne entry comes from the column row before the
        // write; a quiet write (unstored, `None` bucket, enter order
        // equal to the stable id) changes neither the row nor the set.
        self.remove_airborne_entry(stable_id, idx);
        if !self.set_air_membership_from_store(
            stable_id,
            bucket,
            enter_order,
            AirMembershipAuthority::issue(),
        ) {
            return;
        }
        self.insert_airborne_entry(stable_id, bucket, enter_order);
    }

    /// Drop `stable_id`'s airborne entry, if its current foot-air row
    /// names one. Used before a column write that replaces the row.
    pub(super) fn remove_airborne_entry(&mut self, stable_id: u64, slot: usize) {
        let foot_air = self.cols.foot_air[slot]
            .as_deref()
            .copied()
            .unwrap_or_else(|| {
                crate::sim::game_entity::foot_air_state::FootAirState::new(stable_id)
            });
        if let Some(entry) = airborne_entry(foot_air, stable_id) {
            self.cols.indexes.airborne.remove(&entry);
        }
    }

    /// Insert `stable_id`'s airborne entry for a written bucket.
    pub(super) fn insert_airborne_entry(
        &mut self,
        stable_id: u64,
        bucket: Option<u16>,
        enter_order: u64,
    ) {
        if let Some(bucket) = bucket {
            self.cols
                .indexes
                .airborne
                .insert((bucket, enter_order, stable_id));
        }
    }

    /// The ids the AircraftTracker holds, in no order a caller may rely on.
    pub fn airborne_ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.cols.indexes.airborne.iter().map(|&(_, _, id)| id)
    }

    /// The stored entities the AircraftTracker holds, by enter order and,
    /// for the ties only fixtures make, stable_id.
    #[cfg(any(test, feature = "test-support"))]
    pub fn airborne(&self) -> impl Iterator<Item = &GameEntity> {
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
    /// so the copy needs no list of its own. With `phobos` the buckets are
    /// [`phobos_air_query_bucket_order`](crate::sim::occupancy_buckets::phobos_air_query_bucket_order)'s.
    pub fn airborne_in_query_order(
        &self,
        center_cell: &crate::sim::sim_geo::CellRef<'_>,
        radius_cells: i32,
        map_extent: (u16, u16),
        phobos: bool,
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
        let stock = (!phobos).then(|| {
            crate::sim::occupancy_buckets::air_spatial_query_bucket_order(
                center.0,
                center.1,
                radius_cells,
                map_extent.0,
                map_extent.1,
            )
        });
        let patched = phobos.then(|| {
            crate::sim::occupancy_buckets::phobos_air_query_bucket_order(
                (point.x >> 8, point.y >> 8),
                radius_cells,
                map_extent.0,
                map_extent.1,
            )
        });
        let buckets = stock.into_iter().flatten();
        let buckets = buckets.chain(patched.into_iter().flatten());
        // No aircraft in the air, no bucket to read.
        let buckets = buckets.take_while(|_| !airborne.is_empty());
        buckets.flat_map(move |bucket| {
            airborne
                .range((bucket, 0, 0)..=(bucket, u64::MAX, u64::MAX))
                .map(|&(_, _, id)| id)
        })
    }

    /// `(bucket, enter order, stable_id)` of every stored entity the tracker
    /// holds.
    fn walk_airborne(&self) -> BTreeSet<(u16, u64, u64)> {
        self.cols
            .slots
            .live_indices()
            .filter_map(|index| {
                let id = self.cols.slots.ids()[index];
                let foot_air = self.cols.foot_air[index]
                    .as_deref()
                    .copied()
                    .unwrap_or_else(|| {
                        crate::sim::game_entity::foot_air_state::FootAirState::new(id)
                    });
                airborne_entry(foot_air, id)
            })
            .collect()
    }
}

/// `foot_air`'s entry in the airborne set, if the AircraftTracker holds it.
fn airborne_entry(
    foot_air: crate::sim::game_entity::foot_air_state::FootAirState,
    id: u64,
) -> Option<(u16, u64, u64)> {
    foot_air
        .air_spatial_bucket()
        .map(|bucket| (bucket, foot_air.air_spatial_enter_order(), id))
}
