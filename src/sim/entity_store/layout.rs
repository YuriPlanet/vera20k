// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Row lifecycle. Loading and construction apply one placement to every
//! column, including the indexes readers need before the next tick.

use std::collections::BTreeMap;

use super::{Columns, EntityStore, GameEntity, HotRow};
use crate::sim::anim_class::damage_fire_state::DamageFires;
use crate::sim::combat::BerserkState;
use crate::sim::rocking::rocking_state::RockingState;
use crate::sim::game_entity::voxel_recoil_state::VoxelRecoil;
use crate::sim::game_entity_state::{GameEntityWire, GameEntityWireRef};
use crate::util::sparse::Sparse;

/// Complete authoritative native row moved out of an EntityStore without
/// serialization, clone, UnInit, or a constructor.
pub struct SpatialRow {
    entity: GameEntity,
    hot: HotRow,
    damage_fires: Sparse<DamageFires>,
    voxel_recoil: Option<Box<VoxelRecoil>>,
    rocking: Option<Box<RockingState>>,
    berserk: BerserkState,
}

impl SpatialRow {
    /// Stable native actor id this complete row belongs to. Fields stay private
    /// so callers can only move a row back through EntityStore::insert_spatial_row
    /// or the checked row-transfer entry points.
    pub fn actor_id(&self) -> u64 {
        self.entity.stable_id()
    }

    /// Assemble one opaque row from the six authoritative row columns. Used by
    /// the checked native row transfer take; no column is cloned or defaulted.
    pub(super) fn from_parts(
        entity: GameEntity,
        hot: HotRow,
        damage_fires: Sparse<DamageFires>,
        voxel_recoil: Option<Box<VoxelRecoil>>,
        rocking: Option<Box<RockingState>>,
        berserk: BerserkState,
    ) -> Self {
        Self { entity, hot, damage_fires, voxel_recoil, rocking, berserk }
    }

    /// Destructure the row by move for checked insertion. Every part is the
    /// original stored value; nothing is copied, serialized or reconstructed.
    pub(super) fn into_parts(
        self,
    ) -> (
        GameEntity,
        HotRow,
        Sparse<DamageFires>,
        Option<Box<VoxelRecoil>>,
        Option<Box<RockingState>>,
        BerserkState,
    ) {
        (
            self.entity,
            self.hot,
            self.damage_fires,
            self.voxel_recoil,
            self.rocking,
            self.berserk,
        )
    }
}

impl Columns {
    fn reserve(&mut self, additional: usize) {
        self.slots.reserve(additional);
        self.entities.reserve(additional);
        self.owners.reserve(additional);
        self.classes.reserve(additional);
        self.rest.reserve(additional);
        self.hot.reserve(additional);
        self.damage_fires.reserve(additional);
        self.voxel_recoil.reserve(additional);
        self.rocking.reserve(additional);
        self.berserk.reserve(additional);
    }

    /// The map key is authoritative for ordering even while loading a save
    /// that has yet to pass identity validation.
    fn put(
        &mut self,
        id: u64,
        entity: GameEntity,
        hot: HotRow,
        damage_fires: Sparse<crate::sim::anim_class::damage_fire_state::DamageFires>,
        voxel_recoil: Option<Box<VoxelRecoil>>,
        rocking: Option<Box<crate::sim::rocking::rocking_state::RockingState>>,
        berserk: BerserkState,
    ) -> (usize, bool) {
        let region = self.regional_storage.map_or((0, 0), |config|
            config.region(entity.position.rx(), entity.position.ry()));
        self.put_in_region(id, entity, hot, damage_fires, voxel_recoil, rocking, berserk, region)
    }

    /// Place a row at an explicit physical region. Ordinary insertion derives
    /// the region from the actor's current cell; checked owner migration passes
    /// the destination owner so the stored physical owner is the transfer
    /// decision, not a silently re-derived position.
    pub(super) fn put_in_region(
        &mut self,
        id: u64,
        entity: GameEntity,
        hot: HotRow,
        damage_fires: Sparse<crate::sim::anim_class::damage_fire_state::DamageFires>,
        voxel_recoil: Option<Box<VoxelRecoil>>,
        rocking: Option<Box<crate::sim::rocking::rocking_state::RockingState>>,
        berserk: BerserkState,
        region: super::RegionKey,
    ) -> (usize, bool) {
        let edit = self.slots.place(id);
        let i = edit.index();
        let mut changed_owner = false;
        if edit.reuses_row()
            && let Some(old) = &self.entities[i]
        {
            changed_owner = old.owner() != entity.owner();
            self.indexes.remove(id, old);
        }
        self.indexes.add(id, &entity);
        edit.write(&mut self.owners, entity.owner());
        self.classes.write(edit, entity.category());
        self.rest.write(edit);
        self.hot.write(edit, region, hot);
        self.entities.write(edit, region, Some(entity));
        edit.write(&mut self.damage_fires, damage_fires);
        edit.write(&mut self.voxel_recoil, voxel_recoil);
        edit.write(&mut self.rocking, rocking);
        edit.write(&mut self.berserk, berserk);
        (i, changed_owner)
    }
}

impl EntityStore {
    /// Insert or replace a constructed actor. The pointer-expiry index reads
    /// all its names, including any written before it entered this store.
    pub fn insert_with_hot(&mut self, entity: GameEntity, hot: HotRow) -> u64 {
        self.insert_with_hot_and_voxel_recoil(entity, hot, None)
    }

    /// Insert or replace a constructed actor together with its staged
    /// voxel recoil, installed with the same row placement as every other
    /// column. Used only by `store_spawned_limbo`; presence is
    /// construction-only, so no other caller may set it.
    pub fn insert_with_hot_and_voxel_recoil(
        &mut self,
        mut entity: GameEntity,
        hot: HotRow,
        voxel_recoil: Option<Box<VoxelRecoil>>,
    ) -> u64 {
        let id = entity.stable_id();
        let _ = entity.note_names();
        let stored = self.len();
        self.touched.note(id, stored);
        self.looks.note(id, stored);
        self.retire_regional_addresses();
        let (index, changed_owner) = self.cols.put(
            id,
            entity,
            hot,
            Sparse::EMPTY,
            voxel_recoil,
            None,
            BerserkState::CALM,
        );
        if changed_owner {
            self.owner_changes = self.owner_changes.wrapping_add(1);
        }
        self.blocker_changes.mark(index);
        id
    }

    /// Insert one complete native row (including every authoritative column)
    /// without reconstructing or defaulting any of U's new columns.
    /// Insert one complete native row produced by EntityStore::into_spatial_rows.
    /// This is the only cross-crate reconstruction entry; callers cannot build
    /// or mutate SpatialRow fields directly.
    pub fn insert_spatial_row(&mut self, row: SpatialRow) -> u64 {
        let SpatialRow { mut entity, hot, damage_fires, voxel_recoil, rocking, berserk } = row;
        let id = entity.stable_id();
        let _ = entity.note_names();
        let stored = self.len();
        self.touched.note(id, stored);
        self.looks.note(id, stored);
        self.retire_regional_addresses();
        let (index, changed_owner) = self.cols.put(id, entity, hot, damage_fires, voxel_recoil, rocking, berserk);
        if changed_owner {
            self.owner_changes = self.owner_changes.wrapping_add(1);
        }
        self.blocker_changes.mark(index);
        id
    }

    /// Install real persistent actor/hot storage at a quiescent frame
    /// boundary. The existing global slot ABI and all derived cache indices
    /// are preserved; no owner/house/lifecycle semantics change.
    pub fn enable_regional_storage(&mut self,tile_side:u16,parallel:bool)->bool {
        use super::regional_column::StorageConfig;
        assert!((8..=512).contains(&tile_side));
        let config=StorageConfig{tile_side,parallel};
        if let Some(old)=self.cols.regional_storage {
            assert_eq!(old,config,"cannot change regional policy within a live world");
            return false;
        }
        assert!(self.spatial_rows_extractable(),"regional transition inside native pass");
        let keys:Vec<_>=self.cols.entities.iter().map(|row|
            row.as_ref().map_or((0,0),|actor|
                config.region(actor.position.rx(),actor.position.ry()))).collect();
        self.cols.entities.regionalize(&keys);
        self.cols.hot.regionalize(&keys);
        self.cols.regional_storage=Some(config);
        self.retire_regional_addresses();
        true
    }

    pub fn regional_storage_config(&self) -> Option<(u16, bool)> {
        self.cols.regional_storage.map(|config| (config.tile_side, config.parallel))
    }

    pub fn regional_storage_enabled(&self)->bool {self.cols.regional_storage.is_some()}

    pub fn regional_write_evidence(&self)->super::RegionalWriteEvidence {
        self.cols.regional_writes
    }

    pub fn regional_motion_write_evidence(&self)->super::RegionalWriteEvidence {
        self.cols.regional_motion_writes
    }

    /// Physical owner, not current position. Crossing alone does not silently
    /// migrate an actor or invalidate a native reference.
    pub fn regional_owner_at(&self,slot:super::EntitySlot)->Option<super::RegionKey> {
        if !self.slot_matches(slot) {return None;}
        self.cols.entities.region(slot.index())
    }

    pub fn regional_owner(&self,id:u64)->Option<super::RegionKey> {
        self.regional_owner_at(self.slot_of(id)?)
    }

    /// Diagnostic only: validate that all authoritative hot columns follow
    /// the same real owner as the cold record, including vacant native slots.
    /// Live rows currently held by one physical region in a regionalized
    /// store. Used by checked row-transfer capacity preflight.
    pub fn regional_live_rows(&self, region: super::RegionKey) -> usize {
        if self.cols.regional_storage.is_none() { return 0; }
        self.cols.entities.iter().enumerate().filter(|(slot, row)|
            row.is_some() && self.cols.entities.region(*slot) == Some(region)).count()
    }

    pub fn regional_storage_summary(&self)->Option<(usize,usize)> {
        self.cols.regional_storage?;
        let mut regions=std::collections::BTreeSet::new();
        let mut live=0;
        for (slot,row) in self.cols.entities.iter().enumerate() {
            let region=self.cols.entities.region(slot).expect("regional address");
            assert!(self.cols.hot.matches_region(slot,region),"split row ownership");
            if row.is_some() {live+=1;regions.insert(region);}
        }
        Some((regions.len(),live))
    }

    /// A spatial ownership transition may consume rows only outside a live
    /// pass. This is a storage precondition, NOT a world-frame certificate.
    pub fn spatial_rows_extractable(&self) -> bool {
        !self.detached && !self.defer_compaction
    }

    /// Move the actual cold records, with their complete hot rows, out of
    /// this store. No serialization, clone, UnInit, or constructor. The
    /// caller must own a quiescent frame boundary and retire ALL old slot,
    /// pass-stamp, occupancy, expiry and reader-cache handles. New stores
    /// rebuild indexes and start awake; derived Rest state is not transferred.
    /// Do not use as a live-world migration until those boundaries are wired.
    pub fn into_spatial_rows(mut self) -> Result<Vec<SpatialRow>, Self> {
        if !self.spatial_rows_extractable() { return Err(self); }
        let capacity = self.len();
        let mut rows = Vec::with_capacity(capacity);
        let cols = &mut self.cols;
        let mut damage_fires = std::mem::take(&mut cols.damage_fires);
        let mut voxel_recoil = std::mem::take(&mut cols.voxel_recoil);
        let mut rocking = std::mem::take(&mut cols.rocking);
        let mut berserk = std::mem::take(&mut cols.berserk);
        for (slot, entity) in cols.entities.iter_mut().enumerate() {
            if let Some(entity) = entity.take() {
                rows.push(SpatialRow {
                    entity,
                    hot: cols.hot.row(slot),
                    damage_fires: std::mem::replace(&mut damage_fires[slot], Sparse::EMPTY),
                    voxel_recoil: std::mem::take(&mut voxel_recoil[slot]),
                    rocking: std::mem::take(&mut rocking[slot]),
                    berserk: std::mem::replace(&mut berserk[slot], BerserkState::CALM),
                });
            }
        }
        Ok(rows)
    }

    /// Remove one live actor. Leave its row in place until compaction.
    pub fn remove(&mut self, stable_id: u64) -> Option<GameEntity> {
        let slot = self.cols.slots.remove(stable_id)?;
        self.retire_regional_addresses();
        self.removals = self.removals.wrapping_add(1);
        self.cols.rest.wake(slot);
        self.blocker_changes.mark(slot);
        let cols = &mut self.cols;
        let removed = cols.entities[slot]
            .take()
            .expect("a live slot has an entity");
        cols.indexes.remove(stable_id, &removed);
        cols.classes.remove(slot);
        cols.hot.clear_selection(slot);
        // A Sparse is not Copy: drop the taken row before any compaction
        // can shift it, so a hole never resurrects a stored value.
        let _ = std::mem::replace(&mut cols.damage_fires[slot], Sparse::EMPTY);
        // Reset the recoil box before any compaction can shift the hole, so
        // a deferred hole never resurrects a stored recoil.
        let _ = std::mem::replace(&mut cols.voxel_recoil[slot], None);
        // Reset rocking before any compaction can shift the hole, so a
        // deferred hole never resurrects a stored rocking state.
        let _ = std::mem::replace(&mut cols.rocking[slot], None);
        // Reset berserk before any compaction can shift the hole, so a
        // deferred hole never resurrects a stored berserk state.
        cols.berserk[slot] = BerserkState::CALM;
        let live_slots = cols.slots.len();
        self.touched.note(stable_id, live_slots);
        if !self.defer_compaction {
            self.compact_if_needed();
        }
        Some(removed)
    }

    pub fn compact_if_needed(&mut self) {
        let rows = self.cols.slots.ids().len();
        let empty = rows - self.cols.slots.len();
        if empty >= 64 && empty >= rows.div_ceil(4) {
            self.compact();
        }
    }

    /// Copy the small parallel columns together. Retain the large records
    /// in place in the same order, avoiding full actor swaps.
    pub(super) fn compact(&mut self) {
        self.retire_regional_addresses();
        let cols = &mut self.cols;
        let keep=cols.regional_storage.map(|_|cols.entities.iter().map(Option::is_some).collect::<Vec<_>>());
        let regional=keep.is_some();
        cols.slots.compact(|src, dest| {
            cols.owners[dest] = cols.owners[src];
            cols.rest.move_row(src, dest);
            if !regional { cols.hot.move_row(src, dest); }
            cols.damage_fires[dest] = std::mem::take(&mut cols.damage_fires[src]);
            cols.voxel_recoil[dest] = std::mem::take(&mut cols.voxel_recoil[src]);
            cols.rocking[dest] = std::mem::take(&mut cols.rocking[src]);
            cols.berserk[dest] = std::mem::take(&mut cols.berserk[src]);
        });
        let kept = cols.slots.len();
        if let Some(mask)=&keep {cols.entities.retain_mask(mask);}
        else {cols.entities.retain_dense(Option::is_some);}
        debug_assert_eq!(cols.entities.len(), kept);
        cols.owners.truncate(kept);
        cols.classes.compact();
        cols.rest.truncate(kept);
        if let Some(mask) = &keep { cols.hot.retain_regional(mask); }
        else { cols.hot.truncate(kept); }
        cols.damage_fires.truncate(kept);
        cols.voxel_recoil.truncate(kept);
        cols.rocking.truncate(kept);
        cols.berserk.truncate(kept);
    }
}

impl serde::Serialize for EntityStore {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = serializer.serialize_map(Some(self.len()))?;
        for index in 0..self.slot_count() {
            let Some((slot, id)) = self.live_slot_at(index) else {
                continue;
            };
            let Some(entity) = self.get_slot(slot) else {
                continue;
            };
            map.serialize_entry(
                &id,
                &GameEntityWireRef::from_parts(
                    entity,
                    self.hot_at(slot),
                    self.damage_fires_sparse_at(slot),
                    self.voxel_recoil_slot_at(slot).as_deref(),
                    self.rocking_at(slot),
                    self.berserk_at(slot),
                ),
            )?;
        }
        map.end()
    }
}

impl<'de> serde::Deserialize<'de> for EntityStore {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let entities = BTreeMap::<u64, Box<GameEntityWire>>::deserialize(deserializer)?;
        let mut store = Self::new();
        store.cols.reserve(entities.len());
        for (id, wire) in entities {
            let (entity, hot, damage_fires, voxel_recoil, rocking, berserk) =
                wire.into_parts();
            store.cols.put(
                id,
                entity,
                hot,
                damage_fires,
                voxel_recoil,
                rocking,
                berserk,
            );
        }
        Ok(store)
    }
}
