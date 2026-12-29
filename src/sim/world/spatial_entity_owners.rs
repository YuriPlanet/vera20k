//! F2.2b storage slice: actual EntityStore ownership, without an independent
//! native frame runner yet. These stores own cold actor records and hot rows;
//! other world authorities, derived indexes and phase readers still need
//! integration. Do not install this as a running Simulation's substrate.

use std::collections::{BTreeMap, BTreeSet};
use crate::map::entities::EntityCategory;
use crate::sim::entity_store::{EntitySlot, EntityStore, HotRow, RowTransferError};
use crate::sim::game_entity::GameEntity;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::{CellObjectMember, HiddenOccupationGrid, OccupancyGrid};
use super::spatial_contract::{ContractError, OwnerDirectory, OwnershipEpoch, RegionId};

/// A native slot is valid only in its owner address space. Never publish
/// this local slot as a CellOccupant.slot in the coordinator's grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegionalActorAddress {
    pub epoch: OwnershipEpoch,
    pub region: RegionId,
    pub actor: u64,
    pub slot: EntitySlot,
}

/// Actual completed writes in independently borrowed stores. Wall-clock
/// overlap is not CPU accounting and is not assumed from the worker count.
/// Completed real native row migration between persistent region stores.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegionalRowMigrationReport {
    pub epoch: OwnershipEpoch,
    pub moved: usize,
    pub actors: Vec<u64>,
}

#[derive(Debug)]
pub struct RegionalLocalReport {
    pub regions: Vec<(RegionId,usize)>,
    pub writes: usize,
    pub threads: usize,
    pub cross_region_overlap: bool,
}

#[derive(Debug)]
pub struct RegionEntityOwners {
    directory: OwnerDirectory,
    stores: BTreeMap<RegionId, EntityStore>,
}

impl RegionEntityOwners {
    /// Consume the source store. Validate the entire directory before moving
    /// anything. On refusal the caller receives the untouched original store.
    /// Requires a quiescent frame boundary supplied by the future coordinator.
    pub fn split(
        source: EntityStore, directory: OwnerDirectory,
    ) -> Result<Self, (EntityStore, ContractError)> {
        if !source.spatial_rows_extractable() {
            return Err((source, ContractError::UnsupportedNativeState));
        }
        if directory.actors().count() != source.len()
            || source.iter_with_hot().any(|(id, entity, hot)| {
                directory.owner(id).is_none() || entity.stable_id() != id
                    || !hot.is_alive() || !hot.status().is_active()
                    || hot.status().in_limbo() || !hot.status().in_playfield()
            })
        {
            return Err((source, ContractError::WrongWorkset));
        }
        let mut stores: BTreeMap<_, _> = directory.regions()
            .map(|region| (region, EntityStore::new())).collect();
        let rows = source.into_spatial_rows()
            .map_err(|source| (source, ContractError::UnsupportedNativeState))?;
        for row in rows {
            let id = row.actor_id();
            let owner = directory.owner(id).expect("validated actor");
            stores.get_mut(&owner).expect("validated region").insert_spatial_row(row);
        }
        Ok(Self { directory, stores })
    }

    pub fn directory(&self) -> &OwnerDirectory { &self.directory }

    /// Merge every active region's real native rows into one existing target
    /// owner at a quiescent frame fence. Full preflight checks row
    /// extractability, unique actor identity, directory completeness and
    /// target existence before the first write; refusals return `self`
    /// untouched. Success advances the ownership epoch once and retires old
    /// addresses. This is a detached native owner transition only; the live
    /// Simulation master-frame wiring remains separate.
    pub fn merge_all(self, target: RegionId) -> Result<Self, (Self, ContractError)> {
        if !self.stores.contains_key(&target) {
            return Err((self, ContractError::UnknownRegion));
        }
        for store in self.stores.values() {
            if !store.spatial_rows_extractable() || store.regional_storage_enabled() {
                return Err((self, ContractError::UnsupportedNativeState));
            }
        }
        let expected = self.directory.actors().count();
        let mut seen = BTreeSet::new();
        let mut rows_total = 0usize;
        let mut invalid = false;
        'owners: for (&region, store) in &self.stores {
            for (id, _, hot) in store.iter_with_hot() {
                if !seen.insert(id) || hot.status().in_limbo()
                    || self.directory.owner(id) != Some(region)
                {
                    invalid = true;
                    break 'owners;
                }
                rows_total += 1;
            }
        }
        if invalid { return Err((self, ContractError::WrongWorkset)); }
        if rows_total != expected || seen.len() != expected {
            return Err((self, ContractError::WrongWorkset));
        }
        let Some(next) = self.directory.epoch().0.checked_add(1) else {
            return Err((self, ContractError::InvalidEpoch));
        };
        if next == 0 { return Err((self, ContractError::InvalidEpoch)); }
        let next_epoch = OwnershipEpoch(next);
        let owners: BTreeMap<u64, RegionId> = self.directory.actors().map(|(id, _)| (id, target)).collect();
        let directory = match OwnerDirectory::new(next_epoch, [target], owners) {
            Ok(directory) => directory,
            Err(error) => return Err((self, error)),
        };
        let mut rows = Vec::with_capacity(rows_total);
        for (_, store) in self.stores {
            rows.extend(store.into_spatial_rows().expect("preflighted regional store rows"));
        }
        rows.sort_by_key(|row| row.actor_id());
        let mut merged = EntityStore::new();
        for row in rows { merged.insert_spatial_row(row); }
        let mut stores = BTreeMap::new();
        stores.insert(target, merged);
        Ok(Self { directory, stores })
    }

    /// Re-split a single-owner merged store into a new multi-owner directory
    /// at the next quiescent fence. The caller supplies a fresh directory
    /// with a strictly newer epoch and the same actor set. Refusal restores
    /// the original single-owner state unchanged.
    pub fn split_merged(self, directory: OwnerDirectory) -> Result<Self, (Self, ContractError)> {
        if self.stores.len() != 1 { return Err((self, ContractError::UnsupportedNativeState)); }
        let old_region = *self.stores.keys().next().expect("one store checked");
        let store = &self.stores[&old_region];
        if !store.spatial_rows_extractable() || store.regional_storage_enabled() {
            return Err((self, ContractError::UnsupportedNativeState));
        }
        if directory.epoch().0 <= self.directory.epoch().0 {
            return Err((self, ContractError::InvalidEpoch));
        }
        if directory.actors().count() != self.directory.actors().count() {
            return Err((self, ContractError::WrongWorkset));
        }
        let Self { directory: old_directory, mut stores } = self;
        let store = stores.remove(&old_region).expect("single owner store");
        match Self::split(store, directory) {
            Ok(owners) => Ok(owners),
            Err((store, error)) => {
                let mut restored = BTreeMap::new();
                restored.insert(old_region, store);
                Err((Self { directory: old_directory, stores: restored }, error))
            }
        }
    }

    /// Read only the specified region's actual store. Slot handles are local
    /// to that store and epoch, never usable as cross-owner identities.
    pub fn region(&self, region: RegionId) -> Option<&EntityStore> {
        self.stores.get(&region)
    }

    /// Resolve the current actual row using stable identity, not an
    /// unqualified slot cached by an old ordinary world reader.
    pub fn address(&self, actor: u64) -> Result<RegionalActorAddress, ContractError> {
        let region = self.directory.owner(actor).ok_or(ContractError::UnknownActor)?;
        let slot = self.region(region).and_then(|store| store.slot_of(actor))
            .ok_or(ContractError::UnknownActor)?;
        Ok(RegionalActorAddress { epoch:self.directory.epoch(), region, actor, slot })
    }

    /// Strictly validate a previously issued regional address. Unlike an
    /// ordinary lookup hint, a wrong owner/epoch/slot is not silently repaired.
    pub fn resolve(&self, address: RegionalActorAddress)
        -> Result<(&GameEntity, HotRow), ContractError>
    {
        if address.epoch != self.directory.epoch() { return Err(ContractError::WrongStamp); }
        if self.directory.owner(address.actor) != Some(address.region) {
            return Err(ContractError::CrossOwnerWrite);
        }
        let store=self.region(address.region).ok_or(ContractError::UnknownRegion)?;
        if store.slot_of(address.actor) != Some(address.slot) {
            return Err(ContractError::WrongWorkset);
        }
        store.get_with_hot(address.actor).ok_or(ContractError::UnknownActor)
    }

    /// Rebind a native actor to its own physical store. Callers must use a
    /// fresh slot from this store, never a slot from the pre-split planner.
    pub(crate) fn local_pose_store(
        &mut self, region: RegionId, actor: u64,
    ) -> Result<&mut EntityStore, ContractError> {
        if self.directory.owner(actor) != Some(region) {
            return Err(ContractError::CrossOwnerWrite);
        }
        let store = self.stores.get_mut(&region).ok_or(ContractError::UnknownRegion)?;
        if !store.contains(actor) { return Err(ContractError::UnknownActor); }
        Ok(store)
    }

    /// Run a fully preflighted set of actual owner-local jobs. Each worker
    /// receives an exclusive borrow of exactly one real regional EntityStore,
    /// never a mutable ordinary global world or another region's store.
    /// No callback may perform external/global writes. All ordinary
    /// rejection paths occur before the first worker is started. A panic is
    /// a failed phase, not a rollback/commit protocol; the coordinator must
    /// abandon that phase rather than resume a partially written world.
    pub(crate) fn execute_disjoint_local_jobs<T: Send>(
        &mut self, epoch: OwnershipEpoch,
        mut jobs: BTreeMap<RegionId,Vec<(u64,T)>>,
        apply: impl Fn(&mut EntityStore,u64,T) + Sync,
    ) -> Result<RegionalLocalReport, ContractError> {
        if self.directory.epoch()!=epoch {return Err(ContractError::WrongStamp);}
        let mut seen=std::collections::BTreeSet::new();
        for (&region,items) in &jobs {
            let store=self.region(region).ok_or(ContractError::UnknownRegion)?;
            for (id,_) in items {
                if self.directory.owner(*id)!=Some(region) {return Err(ContractError::CrossOwnerWrite);}
                if !seen.insert(*id) {return Err(ContractError::DuplicateActor);}
                if !store.contains(*id) {return Err(ContractError::UnknownActor);}
            }
        }
        // BTreeMap::iter_mut yields disjoint mutable values. Borrow them
        // once; no store copies, detach/rejoin or global slot aliases.
        let mut work:Vec<_>=self.stores.iter_mut().filter_map(|(&region,store)|
            jobs.remove(&region).filter(|items|!items.is_empty())
                .map(|items|(region,store,items))).collect();
        let result=crate::sim::parallel::map_mut(&mut work, |(region,store,items)| {
            let thread=std::thread::current().id();
            let started=std::time::Instant::now();
            let count=items.len();
            for (id,item) in std::mem::take(items) {apply(&mut **store,id,item);}
            (*region,count,thread,started,std::time::Instant::now())
        });
        let threads=result.iter().map(|r|r.2).collect::<std::collections::HashSet<_>>().len();
        let overlap=result.iter().enumerate().any(|(i,a)|result[i+1..].iter().any(|b|
            a.0!=b.0 && a.2!=b.2 && a.3<b.4 && b.3<a.4));
        Ok(RegionalLocalReport {
            regions:result.iter().map(|r|(r.0,r.1)).collect(),
            writes:result.iter().map(|r|r.1).sum(),
            threads, cross_region_overlap:overlap,
        })
    }

    /// First real local kernel: the native per-actor visit/stage clock.
    /// This is not an entire native turn or an assertion of turn eligibility.
    /// The caller must obtain eligibility and stage_now from native planning.
    pub fn count_local_visit(
        &mut self, region: RegionId, actor: u64, stage_now: Option<i32>,
    ) -> Result<(), ContractError> {
        if self.directory.owner(actor) != Some(region) {
            return Err(ContractError::CrossOwnerWrite);
        }
        let store = self.stores.get_mut(&region).ok_or(ContractError::UnknownRegion)?;
        let slot = store.slot_of(actor).ok_or(ContractError::UnknownActor)?;
        store.count_visit_and_tick_stage_at_slot(slot, actor, stage_now);
        Ok(())
    }

    /// Migrate native rows between the persistent per-region EntityStores.
    /// Each moved row is the complete six-column `SpatialRow` taken and
    /// inserted by move (entity, hot row, damage fires, voxel recoil, rocking
    /// and berserk); no clone, serialization, UnInit or reconstruction occurs.
    /// The full batch is preflighted before the first write: every store must
    /// be quiescent, every actor must exist under its directory owner, IDs must
    /// be unique and absent from the destinations, destinations must exist and
    /// fit the caller-supplied capacity, and row handles must still match their
    /// exact slot generation. Success advances the ownership epoch once, swaps
    /// the OwnerDirectory only after all rows moved, and therefore retires
    /// every old RegionalActorAddress via `resolve`/`address`. Rows are taken
    /// and inserted in canonical ascending stable-ID order.
    pub fn migrate_rows(
        &mut self,
        rows: &[vera20k_spatial_core::migration::RowMigration],
        capacity: impl Fn(RegionId) -> usize,
    ) -> Result<RegionalRowMigrationReport, RowTransferError> {
        if rows.is_empty() { return Err(RowTransferError::EmptyBatch); }
        for store in self.stores.values() {
            if !store.spatial_rows_extractable() || store.regional_storage_enabled() {
                return Err(RowTransferError::UnsupportedState);
            }
        }
        let mut ordered: Vec<_> = rows.iter().collect();
        ordered.sort_by_key(|row| row.actor_id);
        let mut unique = BTreeSet::new();
        for row in &ordered {
            if row.actor_id == 0 { return Err(RowTransferError::InvalidActor); }
            if !unique.insert(row.actor_id) { return Err(RowTransferError::DuplicateActor); }
            if row.source == row.destination { return Err(RowTransferError::SameOwner); }
            match self.directory.owner(row.actor_id) {
                Some(owner) if owner == row.source => {}
                Some(_) => return Err(RowTransferError::SourceOwnerMismatch),
                None => return Err(RowTransferError::UnknownActor),
            }
            let source = self.stores.get(&row.source).ok_or(RowTransferError::InvalidOwner)?;
            let destination = self.stores.get(&row.destination).ok_or(RowTransferError::InvalidOwner)?;
            if !source.contains(row.actor_id) { return Err(RowTransferError::UnknownActor); }
            if destination.contains(row.actor_id) { return Err(RowTransferError::DestinationConflict); }
        }
        let mut incoming: BTreeMap<RegionId, usize> = BTreeMap::new();
        for row in &ordered { *incoming.entry(row.destination).or_default() += 1; }
        for (&region, &count) in &incoming {
            let store = self.stores.get(&region).ok_or(RowTransferError::InvalidOwner)?;
            if store.len().saturating_add(count) > capacity(region) {
                return Err(RowTransferError::InsufficientDestination);
            }
        }
        let mut handles = Vec::with_capacity(ordered.len());
        for row in &ordered {
            let source = self.stores.get(&row.source).ok_or(RowTransferError::InvalidOwner)?;
            let handle = source.row_handle(row.actor_id).ok_or(RowTransferError::UnknownActor)?;
            if handle.region().is_some() { return Err(RowTransferError::InvalidOwner); }
            source.validate_row_handle(handle)?;
            handles.push(handle);
        }
        let next_epoch = OwnershipEpoch(
            self.directory.epoch().0.checked_add(1).ok_or(RowTransferError::EpochExhausted)?,
        );
        if next_epoch.0 == 0 { return Err(RowTransferError::EpochExhausted); }
        let mut owners: BTreeMap<u64, RegionId> = self.directory.actors().collect();
        for row in &ordered { owners.insert(row.actor_id, row.destination); }
        let directory = OwnerDirectory::new(next_epoch, self.directory.regions(), owners)
            .map_err(|_| RowTransferError::InvalidOwner)?;
        let mut moved = Vec::with_capacity(ordered.len());
        for (row, &handle) in ordered.iter().zip(&handles) {
            let source = self.stores.get_mut(&row.source).ok_or(RowTransferError::InvalidOwner)?;
            let taken = source.take_spatial_row(handle).expect("preflighted regional row");
            moved.push((row.destination, taken));
        }
        for (destination_region, row) in moved {
            let destination = self.stores.get_mut(&destination_region).ok_or(RowTransferError::InvalidOwner)?;
            destination.insert_transferred_row(row, None).expect("preflighted regional destination");
        }
        let sources: BTreeSet<RegionId> = ordered.iter().map(|row| row.source).collect();
        for source in sources {
            if let Some(store) = self.stores.get_mut(&source) { store.compact_if_needed(); }
        }
        self.directory = directory;
        Ok(RegionalRowMigrationReport {
            epoch: next_epoch,
            moved: ordered.len(),
            actors: ordered.iter().map(|row| row.actor_id).collect(),
        })
    }

    /// Persistent live owner installation seam: at a quiescent native boundary
    /// consume the live store's complete rows by move into per-region native
    /// EntityStores. Any refusal restores the original live store untouched;
    /// on success the live store is left empty, so only a coordinator that
    /// redirects its readers to the returned owners may use this. No production
    /// master-frame caller is wired yet.
    pub fn install_live(
        source: &mut EntityStore,
        directory: OwnerDirectory,
    ) -> Result<Self, ContractError> {
        if !source.spatial_rows_extractable() {
            return Err(ContractError::UnsupportedNativeState);
        }
        let taken = std::mem::take(source);
        match Self::split(taken, directory) {
            Ok(owners) => Ok(owners),
            Err((restored, error)) => {
                *source = restored;
                Err(error)
            }
        }
    }

    /// Production rejoin seam matching `install_live`: move every per-region
    /// store's complete rows back into an empty quiescent dense EntityStore by
    /// move, without clone or serialization. Refuses before consuming any row
    /// when the target is not empty, in a pass, or regionalized.
    pub fn uninstall_into(self, target: &mut EntityStore) -> Result<(), ContractError> {
        if !target.is_empty()
            || !target.spatial_rows_extractable()
            || target.regional_storage_enabled()
            || self.stores.values().any(|store| !store.spatial_rows_extractable())
            || self.stores.values().map(EntityStore::len).sum::<usize>()
                != self.directory.actors().count()
        {
            return Err(ContractError::UnsupportedNativeState);
        }
        let mut unique = BTreeSet::new();
        for store in self.stores.values() {
            for (id, _, _) in store.iter_with_hot() {
                if !unique.insert(id) { return Err(ContractError::WrongWorkset); }
            }
        }
        for (_, store) in self.stores {
            let rows = store.into_spatial_rows().expect("preflighted quiescent regional store");
            for row in rows { target.insert_spatial_row(row); }
        }
        Ok(())
    }

    /// A detached comparison owner, NOT a live commit or migration protocol.
    /// Recombine only at a quiescent boundary; all derived world readers must
    /// be rebuilt before use. Does not preserve source slot generations.
    #[cfg(any(test, feature = "test-support"))]
    pub fn into_comparison_store(self) -> EntityStore {
        let mut joined = EntityStore::new();
        for (_, store) in self.stores {
            let rows = store.into_spatial_rows().expect("comparison stores quiescent");
            for row in rows {
                assert!(!joined.contains(row.actor_id()), "duplicate native owner");
                joined.insert_spatial_row(row);
            }
        }
        joined
    }
}

/// Central native Cell lists for a detached regional reference. The grid
/// is consumed, so an ordinary Simulation must not keep using its old list.
/// No raw mutable grid accessor is provided. Persistent regional world
/// entry/fog/path/target consumers are not yet all converted.
#[derive(Debug)]
pub struct RegionalCellLists {
    directory: OwnerDirectory,
    grid: OccupancyGrid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegionalCellMember {
    Entity(RegionalActorAddress),
    Terrain(u64),
}

impl RegionalCellLists {
    /// Fail before retiring anything if a list refers to an unknown entity
    /// or contains duplicate/invalid native memberships.
    pub fn attach(mut grid: OccupancyGrid, owners: &RegionEntityOwners)
        -> Result<Self, (OccupancyGrid, ContractError)>
    {
        if grid.validate_memberships_by(|id| owners.address(id).is_ok()).is_err() {
            return Err((grid, ContractError::WrongWorkset));
        }
        grid.retire_entity_slot_hints();
        Ok(Self { directory: owners.directory().clone(), grid })
    }

    fn check(&self, owners: &RegionEntityOwners) -> Result<(), ContractError> {
        if &self.directory != owners.directory() { return Err(ContractError::WrongStamp); }
        Ok(())
    }

    /// Native mixed terrain/object list in original order, with actual owner
    /// addresses instead of ordinary slots. No health/visibility filtering.
    pub fn members(
        &self, owners: &RegionEntityOwners, x:u16, y:u16, layer:MovementLayer,
        terrain_ids: impl IntoIterator<Item=u64>,
    ) -> Result<Vec<RegionalCellMember>, ContractError> {
        self.check(owners)?;
        let terrain_ids:Vec<_>=terrain_ids.into_iter().collect();
        self.grid.cell_objects(x,y,layer,terrain_ids).map(|member| match member {
            CellObjectMember::Entity(id) => owners.address(id).map(RegionalCellMember::Entity),
            CellObjectMember::Terrain(id) => Ok(RegionalCellMember::Terrain(id)),
        }).collect()
    }

    /// Reuse the actual native Unit/Infantry cell-category query. The caller
    /// still owns all native GameActive and receiver eligibility checks.
    pub fn first_category(
        &self, owners:&RegionEntityOwners, x:u16,y:u16, layer:MovementLayer,
        category:EntityCategory,
    ) -> Result<Option<RegionalActorAddress>,ContractError> {
        self.check(owners)?;
        // Validate all referenced actors before a first-match result. Never
        // silently skip a stale member as an ordinary missing-row hint.
        if let Some(cell)=self.grid.get(x,y) {
            for member in cell.iter_layer(layer) { owners.address(member.entity_id)?; }
        }
        self.grid.first_category_on_layer_by(x,y,layer,category,|id| {
            let addr=owners.address(id).ok()?;
            owners.resolve(addr).ok().map(|(entity,_)|entity.category())
        }).map(|id|owners.address(id)).transpose()
    }

    /// The real previously extracted serial mixed walk receiver. Only this
    /// path edits the owned grid; new entries carry stable ID, not local slots.
    pub(crate) fn commit_walk(
        &mut self, owners:&mut RegionEntityOwners,
        plan:crate::sim::movement::parallel_pass::RegionalPosePlan,
        hidden:&HiddenOccupationGrid,
    ) -> Result<(usize,usize),ContractError> {
        self.check(owners)?;
        plan.commit_walk_regions(owners,&mut self.grid,hidden)
    }

    /// Run the physical-owner native pose phase while keeping the same
    /// actual coordinator Cell lists attached. Only pose-only plans are
    /// admitted; any occupancy action still belongs to commit_walk.
    pub(crate) fn commit_pose_parallel(
        &self, owners:&mut RegionEntityOwners,
        plan:crate::sim::movement::parallel_pass::RegionalPosePlan,
    ) -> Result<RegionalLocalReport,ContractError> {
        self.check(owners)?;
        plan.commit_parallel(owners)
    }

    /// Inspect the actual stored native hint for tests, not an authority read.
    #[cfg(test)]
    pub(crate) fn hints_retired(&self) -> bool {
        [MovementLayer::Ground,MovementLayer::Bridge].into_iter().all(|layer|
            self.grid.occupied_cells_on_layer(layer).all(|(x,y)|
                self.grid.get(x,y).unwrap().iter_layer(layer).all(|member|member.slot.is_none())))
    }

    /// Test-only rejoin comparison. Does not re-enable live readers.
    #[cfg(any(test,feature="test-support"))]
    pub fn into_comparison_grid(self) -> OccupancyGrid { self.grid }
}

#[cfg(all(test, tests_sim_world_p_s))]
mod tests {
    use super::*;
    use super::super::Simulation;
    use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
    use crate::sim::arena_fixture::rival_arena;
    use crate::sim::combat::BerserkState;
    use crate::sim::rocking::RockingState;
    use crate::util::native_x87::NativeF32Bits;
    use vera20k_spatial_core::migration::RowMigration;

    fn arena() -> (Simulation, u64, u64) {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\n[Sides]\nGDI=Americans\nNod=Russians\n\
             [Countries]\n0=Americans\n1=Russians\n\
             [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
             [VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=100\nArmor=heavy\nSpeed=7\nSight=8\n",
        )).expect("native actor rules");
        let mut sim = rival_arena(&rules, 0xF2_0001);
        let a = sim.spawn_object("MTNK", "Americans", 10, 10, 0, &rules).unwrap();
        let b = sim.spawn_object("MTNK", "Russians", 12, 10, 0, &rules).unwrap();
        (sim, a, b)
    }

    #[test]
    fn spatial_entity_owners_move_native_rows_and_run_local_kernel() {
        let (mut native, a, b) = arena();
        let (mut partitioned, aa, bb) = arena();
        assert_eq!((a,b), (aa,bb));
        assert_eq!(native.state_hash(), partitioned.state_hash());
        let epoch = OwnershipEpoch(1);
        let dir = crate::sim::world::spatial_contract::propose_native_vertical_split(&partitioned, epoch, 11).unwrap();
        let r0 = RegionId(0);
        let r1 = RegionId(1);
        assert_eq!(dir.owner(a), Some(r0));
        assert_eq!(dir.owner(b), Some(r1));
        let source = std::mem::take(&mut partitioned.substrate.entities);
        let old_a = source.hot_of(a).unwrap();
        let old_b = source.hot_of(b).unwrap();
        let mut owners = RegionEntityOwners::split(source, dir).unwrap();
        assert!(partitioned.substrate.entities.is_empty());
        assert_eq!(owners.region(r0).unwrap().len(), 1);
        assert_eq!(owners.region(r1).unwrap().len(), 1);
        assert!(owners.region(r0).unwrap().get(b).is_none());
        assert!(owners.region(r1).unwrap().get(a).is_none());
        assert_eq!(owners.region(r0).unwrap().hot_of(a), Some(old_a));
        assert_eq!(owners.region(r1).unwrap().hot_of(b), Some(old_b));
        assert_eq!(owners.count_local_visit(r0, b, None), Err(ContractError::CrossOwnerWrite));
        assert_eq!(owners.region(r1).unwrap().hot_of(b), Some(old_b));

        for (region, actor) in [(r0,a), (r1,b)] {
            let counter = native.substrate.entities.mission_ai_counter(actor).unwrap();
            let slot = native.substrate.entities.slot_of(actor).unwrap();
            native.substrate.entities.count_visit_and_tick_stage_at_slot(slot, actor, Some(1));
            owners.count_local_visit(region, actor, Some(1)).unwrap();
            let owned = owners.region(region).unwrap();
            assert_eq!(owned.mission_ai_counter(actor), native.substrate.entities.mission_ai_counter(actor));
            assert_ne!(owned.mission_ai_counter(actor), Some(counter));
            assert_eq!(owned.hot_of(actor), native.substrate.entities.hot_of(actor));
        }
        partitioned.substrate.entities = owners.into_comparison_store();
        assert_eq!(native.state_hash(), partitioned.state_hash());
        eprintln!("f2_native_rows owners=2 rows=2 source_empty=true foreign_write_refused=true local_kernel_visits=2 rejoined_hash_equal=true");
        // Deliberately do not advance either reconstructed world: the
        // original per-world slot/read caches have not been rebuilt.
    }

    /// Deterministic G03 gate: two real disjoint native EntityStore owners
    /// are leased by two OS threads, synchronize on a bounded acquisition
    /// latch, and each performs a real native visit/stage mutation through
    /// the exclusive store lease. No sleep or synthetic burn is used.
    #[test]
    fn spatial_live_regions_execute_native_mutations_concurrently() {
        use std::sync::{Arc, Condvar, Mutex};
        use std::time::{Duration, Instant};
        let (mut native, a, b) = arena();
        let epoch = OwnershipEpoch(1);
        let r0 = RegionId(0);
        let r1 = RegionId(1);
        let dir = crate::sim::world::spatial_contract::propose_native_vertical_split(&native, epoch, 11).unwrap();
        assert_eq!((dir.owner(a), dir.owner(b)), (Some(r0), Some(r1)));
        let source = std::mem::take(&mut native.substrate.entities);
        let mut owners = RegionEntityOwners::split(source, dir).unwrap();
        let before_a = owners.region(r0).unwrap().mission_ai_counter(a).unwrap();
        let before_b = owners.region(r1).unwrap().mission_ai_counter(b).unwrap();
        let gate = Arc::new((Mutex::new(0usize), Condvar::new()));
        let gate_for_jobs = Arc::clone(&gate);
        let jobs = BTreeMap::from([(r0, vec![(a, ())]), (r1, vec![(b, ())])]);
        let report = owners
            .execute_disjoint_local_jobs(epoch, jobs, move |store, id, ()| {
                // Bounded acquisition latch: both owner leases must be live
                // together before the native mutation. The timeout prevents
                // a single-worker environment from hanging forever; the
                // assertions below still require two real threads/overlap.
                let (lock, cv) = &*gate_for_jobs;
                let mut arrived = lock.lock().unwrap();
                *arrived += 1;
                cv.notify_all();
                let deadline = Instant::now() + Duration::from_secs(5);
                while *arrived < 2 {
                    let now = Instant::now();
                    if now >= deadline { break; }
                    let (guard, _) = cv.wait_timeout(arrived, deadline - now).unwrap();
                    arrived = guard;
                }
                drop(arrived);
                let slot = store.slot_of(id).expect("admitted real owner row");
                store.count_visit_and_tick_stage_at_slot(slot, id, Some(1));
            })
            .unwrap();
        assert_eq!((report.regions.len(), report.writes, report.threads), (2, 2, 2), "{report:?}");
        assert!(report.cross_region_overlap, "disjoint native stores did not mutate concurrently: {report:?}");
        let after_a = owners.region(r0).unwrap().mission_ai_counter(a).unwrap();
        let after_b = owners.region(r1).unwrap().mission_ai_counter(b).unwrap();
        assert_ne!(after_a, before_a);
        assert_ne!(after_b, before_b);
        eprintln!("spatial_live_regions_execute_native_mutations_concurrently actual_owner_stores=2 writes=2 threads=2 cross_region_overlap=true latch=true real_native_visit_counters=true regions={:?}", report.regions);
    }
    #[test]
    fn spatial_entity_owners_refuses_incomplete_directory_without_consuming_source() {
        let (mut sim, a, b) = arena();
        let before = sim.state_hash();
        let dir = OwnerDirectory::new(OwnershipEpoch(1), [RegionId(0),RegionId(1)], [(a,RegionId(0))]).unwrap();
        let source = std::mem::take(&mut sim.substrate.entities);
        let (source, error) = RegionEntityOwners::split(source, dir).unwrap_err();
        assert_eq!(error, ContractError::WrongWorkset);
        assert_eq!(source.len(), 2);
        assert!(source.contains(a) && source.contains(b));
        sim.substrate.entities = source;
        assert_eq!(sim.state_hash(), before);
    }

    #[test]
    fn spatial_entity_owners_merge_to_single_owner_and_resplit_retire_epochs() {
        let (mut native, a, b) = arena();
        mark_side_state(&mut native, a);
        mark_side_state(&mut native, b);
        let baseline = saved(&native.substrate.entities);
        let before = native.state_hash();
        let r0 = RegionId(0);
        let r1 = RegionId(1);
        let dir = crate::sim::world::spatial_contract::propose_native_vertical_split(&native, OwnershipEpoch(1), 11).unwrap();
        assert_eq!((dir.owner(a), dir.owner(b)), (Some(r0), Some(r1)));
        let source = std::mem::take(&mut native.substrate.entities);
        let owners = RegionEntityOwners::split(source, dir).unwrap();
        let old_a = owners.address(a).unwrap();
        let old_b = owners.address(b).unwrap();
        let mut merged = owners.merge_all(r0).unwrap();
        assert_eq!(merged.directory().epoch(), OwnershipEpoch(2));
        assert_eq!(merged.directory().regions().collect::<Vec<_>>(), vec![r0]);
        assert_eq!(merged.directory().owner(a), Some(r0));
        assert_eq!(merged.directory().owner(b), Some(r0));
        assert_eq!(merged.region(r0).unwrap().len(), 2);
        assert!(merged.region(r1).is_none());
        assert!(matches!(merged.resolve(old_a), Err(ContractError::WrongStamp)));
        assert!(matches!(merged.resolve(old_b), Err(ContractError::WrongStamp)));
        let merged_a = merged.address(a).unwrap();
        assert_eq!((merged_a.epoch, merged_a.region), (OwnershipEpoch(2), r0));
        assert!(merged.resolve(merged_a).is_ok());
        let store = merged.region(r0).unwrap();
        assert_eq!(store.damage_fire_slot_id(a, 1), Some(77));
        assert_eq!(store.berserk(a), BerserkState::for_test(true, 4));
        assert_eq!(store.rocking_angles_native(a), [0.5, 0.0]);
        assert_eq!(store.damage_fire_slot_id(b, 1), Some(77));
        assert_eq!(store.berserk(b), BerserkState::for_test(true, 4));
        assert_eq!(store.rocking_angles_native(b), [0.5, 0.0]);
        assert_eq!(
            merged.execute_disjoint_local_jobs(
                OwnershipEpoch(1),
                BTreeMap::from([(r0, vec![(a, ())])]),
                |_, _, _| panic!("stale epoch must not execute"),
            ).unwrap_err(),
            ContractError::WrongStamp,
        );
        let stale_merged = OwnerDirectory::new(OwnershipEpoch(2), [r0, r1], [(a, r0), (b, r1)]).unwrap();
        let (merged, stale_error) = merged.split_merged(stale_merged).unwrap_err();
        assert_eq!(stale_error, ContractError::InvalidEpoch);
        assert_eq!(merged.directory().epoch(), OwnershipEpoch(2));
        assert_eq!(merged.region(r0).unwrap().len(), 2);
        let next = OwnerDirectory::new(OwnershipEpoch(3), [r0, r1], [(a, r0), (b, r1)]).unwrap();
        let mut split = merged.split_merged(next).unwrap();
        assert_eq!(split.directory().epoch(), OwnershipEpoch(3));
        assert_eq!(split.directory().regions().count(), 2);
        assert_eq!(split.region(r0).unwrap().len(), 1);
        assert_eq!(split.region(r1).unwrap().len(), 1);
        assert!(split.region(r0).unwrap().contains(a));
        assert!(split.region(r1).unwrap().contains(b));
        assert!(matches!(split.resolve(merged_a), Err(ContractError::WrongStamp)));
        assert_eq!(split.region(r0).unwrap().damage_fire_slot_id(a, 1), Some(77));
        assert_eq!(split.region(r1).unwrap().damage_fire_slot_id(b, 1), Some(77));
        let mut joined = EntityStore::new();
        split.uninstall_into(&mut joined).unwrap();
        assert_eq!(saved(&joined), baseline);
        native.substrate.entities = joined;
        assert_eq!(native.state_hash(), before);
        eprintln!("spatial_entity_owners_merge_split merged_epoch=2 regions=1 resplit_epoch=3 regions=2 old_addresses_stale=true side_columns_preserved=true canonical_bytes_equal=true native_hash_equal=true");
    }

    fn saved(store: &EntityStore) -> Vec<u8> {
        crate::util::save_codec::serialize(store).unwrap()
    }

    fn test_rocking() -> RockingState {
        RockingState::from_native_for_test(
            NativeF32Bits::from_bits(0.5f32.to_bits()),
            NativeF32Bits::from_bits(0.0f32.to_bits()),
            NativeF32Bits::from_bits(0.0f32.to_bits()),
            NativeF32Bits::from_bits(0.0f32.to_bits()),
        )
    }

    fn mark_side_state(sim: &mut Simulation, actor: u64) {
        let entities = &mut sim.substrate.entities;
        assert!(entities.set_rocking_for_test(actor, Some(test_rocking())));
        assert!(entities.set_berserk_for_test(actor, BerserkState::for_test(true, 4)));
        entities.fill_damage_fire_slot(actor, 1, 77);
        entities.store_damage_fire_transition(actor, true);
    }

    #[test]
    fn spatial_entity_owners_migrate_native_rows_atomically_and_retire_old_epoch() {
        let (mut native, a, b) = arena();
        mark_side_state(&mut native, a);
        let baseline = saved(&native.substrate.entities);
        let before = native.state_hash();
        let r0 = RegionId(0);
        let r1 = RegionId(1);
        let dir = crate::sim::world::spatial_contract::propose_native_vertical_split(&native, OwnershipEpoch(1), 11).unwrap();
        assert_eq!(dir.owner(a), Some(r0));
        assert_eq!(dir.owner(b), Some(r1));
        let source = std::mem::take(&mut native.substrate.entities);
        let mut owners = RegionEntityOwners::split(source, dir).unwrap();
        let old_a = owners.address(a).unwrap();
        let old_b = owners.address(b).unwrap();
        assert_eq!(old_a.region, r0);
        assert_eq!(old_b.region, r1);
        assert_eq!(owners.region(r0).unwrap().damage_fire_slot_id(a, 1), Some(77));
        assert_eq!(owners.region(r0).unwrap().berserk(a), BerserkState::for_test(true, 4));
        assert_eq!(owners.region(r0).unwrap().rocking_angles_native(a), [0.5, 0.0]);

        // Every refusal leaves both region stores and the directory unchanged.
        let r0_bytes = saved(owners.region(r0).unwrap());
        let r1_bytes = saved(owners.region(r1).unwrap());
        let refusals: [(RowMigration, RowTransferError); 6] = [
            (RowMigration { actor_id: a, source: r0, destination: r0 }, RowTransferError::SameOwner),
            (RowMigration { actor_id: a, source: r1, destination: r0 }, RowTransferError::SourceOwnerMismatch),
            (RowMigration { actor_id: 999, source: r0, destination: r1 }, RowTransferError::UnknownActor),
            (RowMigration { actor_id: a, source: r0, destination: RegionId(9) }, RowTransferError::InvalidOwner),
            (RowMigration { actor_id: a, source: r0, destination: r1 }, RowTransferError::InsufficientDestination),
            (RowMigration { actor_id: 0, source: r0, destination: r1 }, RowTransferError::InvalidActor),
        ];
        for (row, error) in refusals {
            let capacity = |_region: RegionId| 1usize;
            assert_eq!(owners.migrate_rows(&[row], capacity).unwrap_err(), error);
            assert_eq!(owners.directory().epoch(), OwnershipEpoch(1));
            assert_eq!(saved(owners.region(r0).unwrap()), r0_bytes);
            assert_eq!(saved(owners.region(r1).unwrap()), r1_bytes);
        }
        let duplicate = [
            RowMigration { actor_id: a, source: r0, destination: r1 },
            RowMigration { actor_id: a, source: r0, destination: r1 },
        ];
        assert_eq!(owners.migrate_rows(&duplicate, |_| 4).unwrap_err(), RowTransferError::DuplicateActor);
        assert_eq!(owners.migrate_rows(&[], |_| 4).unwrap_err(), RowTransferError::EmptyBatch);
        assert_eq!(saved(owners.region(r0).unwrap()), r0_bytes);
        assert_eq!(saved(owners.region(r1).unwrap()), r1_bytes);

        let report = owners.migrate_rows(
            &[RowMigration { actor_id: a, source: r0, destination: r1 }],
            |region| if region == r1 { 2 } else { 1 },
        ).unwrap();
        assert_eq!(report.epoch, OwnershipEpoch(2));
        assert_eq!(report.moved, 1);
        assert_eq!(report.actors, vec![a]);
        assert_eq!(owners.directory().epoch(), OwnershipEpoch(2));
        assert_eq!(owners.directory().owner(a), Some(r1));
        assert_eq!(owners.directory().owner(b), Some(r1));
        assert!(owners.region(r0).unwrap().is_empty());
        let mut expected_order = [a, b];
        expected_order.sort_unstable();
        assert_eq!(owners.region(r1).unwrap().keys_sorted(), expected_order.to_vec());
        assert!(matches!(owners.resolve(old_a), Err(ContractError::WrongStamp)));
        assert!(matches!(owners.resolve(old_b), Err(ContractError::WrongStamp)));
        let moved = owners.address(a).unwrap();
        assert_eq!(moved.region, r1);
        assert_eq!(moved.epoch, OwnershipEpoch(2));
        assert!(owners.resolve(moved).is_ok());
        assert_eq!(owners.region(r1).unwrap().damage_fire_slot_id(a, 1), Some(77));
        assert_eq!(owners.region(r1).unwrap().berserk(a), BerserkState::for_test(true, 4));
        assert_eq!(owners.region(r1).unwrap().rocking_angles_native(a), [0.5, 0.0]);
        let mut joined = EntityStore::new();
        owners.uninstall_into(&mut joined).unwrap();
        assert_eq!(saved(&joined), baseline);
        assert_eq!(joined.keys_sorted(), {
            let mut all = vec![a, b];
            all.sort_unstable();
            all
        });
        native.substrate.entities = joined;
        assert_eq!(native.state_hash(), before);
        eprintln!("spatial_entity_owners_migration moved=1 epoch=2 old_addresses_stale=true side_columns_moved=true canonical_bytes_equal=true native_hash_equal=true");
    }

    #[test]
    fn spatial_entity_owners_live_install_and_uninstall_seam_preserves_bytes() {
        let (mut native, a, b) = arena();
        mark_side_state(&mut native, b);
        let baseline = saved(&native.substrate.entities);
        let dir = crate::sim::world::spatial_contract::propose_native_vertical_split(&native, OwnershipEpoch(3), 11).unwrap();
        let owners = RegionEntityOwners::install_live(&mut native.substrate.entities, dir).unwrap();
        assert!(native.substrate.entities.is_empty());
        assert_eq!(owners.region(RegionId(0)).unwrap().keys_sorted(), vec![a]);
        assert_eq!(owners.region(RegionId(1)).unwrap().keys_sorted(), vec![b]);
        assert_eq!(owners.region(RegionId(1)).unwrap().damage_fire_slot_id(b, 1), Some(77));
        owners.uninstall_into(&mut native.substrate.entities).unwrap();
        assert_eq!(saved(&native.substrate.entities), baseline);
        assert_eq!(native.substrate.entities.keys_sorted(), {
            let mut all = vec![a, b];
            all.sort_unstable();
            all
        });

        // Refusal restores the live store byte-for-byte.
        let (mut refused, a, b) = arena();
        let before = saved(&refused.substrate.entities);
        let partial = OwnerDirectory::new(OwnershipEpoch(1), [RegionId(0), RegionId(1)], [(a, RegionId(0))]).unwrap();
        assert_eq!(
            RegionEntityOwners::install_live(&mut refused.substrate.entities, partial).unwrap_err(),
            ContractError::WrongWorkset,
        );
        assert_eq!(saved(&refused.substrate.entities), before);
        assert!(refused.substrate.entities.contains(a) && refused.substrate.entities.contains(b));
        eprintln!("spatial_entity_owners_live_seam install_empty_source=true uninstall_bytes_equal=true refusal_restores_source=true");
    }
}
