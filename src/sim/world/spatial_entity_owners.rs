//! F2.2b storage slice: actual EntityStore ownership, without an independent
//! native frame runner yet. These stores own cold actor records and hot rows;
//! other world authorities, derived indexes and phase readers still need
//! integration. Do not install this as a running Simulation's substrate.

use std::collections::BTreeMap;
use crate::map::entities::EntityCategory;
use crate::sim::entity_store::{EntitySlot, EntityStore, HotRow};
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
}
