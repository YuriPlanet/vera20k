//! A local movement step can write its own pose and speed. It cannot
//! inspect another actor, change ownership or publish a cell claim.
//! Issue the dirty notifications in candidate order. The actual writes
//! then touch disjoint chunks of the store, before post-movement reads.

use super::{EntitySlot, EntityStore, GameEntity};
use crate::sim::components::{FootPathRuntime, FootSpeedState, Position};
use crate::sim::movement::FacingClass;
use crate::sim::movement::locomotor::LocomotorState;

pub struct GroundPoseMut<'a> {
    pub position: &'a mut Position,
    pub facing: &'a mut FacingClass,
    pub speed: &'a mut FootSpeedState,
    pub path: &'a mut FootPathRuntime,
    pub locomotor: Option<&'a mut LocomotorState>,
}

impl<'a> GroundPoseMut<'a> {
    #[inline]
    pub fn borrow(actor: &'a mut GameEntity, facing: &'a mut FacingClass) -> Self {
        Self {
            position: &mut actor.position,
            facing,
            speed: &mut actor.foot_speed,
            path: actor.navigation.path_runtime_mut(),
            locomotor: actor.locomotor.as_mut(),
        }
    }
}

const EMPTY_EDIT: u32 = u32::MAX;

struct Chunk<'a> {
    actors: &'a mut [Option<GameEntity>],
    cores: &'a mut [super::HotCore],
    edits: &'a mut [u32],
}

pub struct GroundSteps<'a> {
    edits: &'a mut Vec<u32>,
    slot_count: usize,
    layout_version: u64,
    count: usize,
}

impl Drop for GroundSteps<'_> {
    fn drop(&mut self) {
        if self.count != 0 {
            self.edits[..self.slot_count].fill(EMPTY_EDIT);
            self.count = 0;
        }
    }
}

impl<'a> GroundSteps<'a> {
    /// A sparse set of movers is cheaper to commit inline.
    pub fn for_batch(
        entities: &EntityStore,
        candidates: usize,
        edits: &'a mut Vec<u32>,
        pure_local_phase:bool,
    ) -> Option<Self> {
        let slot_count = entities.slot_count();
        ((candidates >= 2048 && candidates >= slot_count / 4)
            || (entities.regional_storage_enabled() && pure_local_phase)).then(|| {
            if edits.len() < slot_count {
                edits.resize(slot_count, EMPTY_EDIT);
            }
            debug_assert!(edits[..slot_count].iter().all(|&entry| entry == EMPTY_EDIT));
            Self {
                edits,
                slot_count,
                layout_version: entities.slot_layout_version(),
                count: 0,
            }
        })
    }

    /// The logic list has at most one visit per object. A local step never
    /// allocates or removes an object. Keep all invalidation in issue order
    /// so readers of either journal see the same IDs as for serial steps.
    #[inline]
    pub fn stage(&mut self, entities: &mut EntityStore, slot: EntitySlot, id: u64, step: u32) {
        debug_assert_ne!(step, EMPTY_EDIT);
        let index = slot.index();
        debug_assert!(entities.slot_matches(slot));
        debug_assert_eq!(entities.cols.slots.ids()[index], id);
        debug_assert_eq!(self.edits[index], EMPTY_EDIT);
        entities.note_hand_out_without_expiry(id, index);
        entities.cols.rest.wake_preserving_steady(index);
        self.edits[index] = step;
        self.count += 1;
    }

    pub fn publish(
        mut self,
        entities: &mut EntityStore,
        apply: impl Fn(GroundPoseMut<'_>, u32) + Sync,
    ) {
        if self.count == 0 {
            return;
        }
        assert_eq!(entities.slot_layout_version(), self.layout_version);
        let cols = &mut entities.cols;
        debug_assert_eq!(self.slot_count, cols.entities.len());
        if let Some(config)=cols.regional_storage {
            let actors=cols.entities.buckets_mut().expect("regional cold rows");
            let cores=cols.hot.ground_cores_mut().buckets_mut().expect("regional hot rows");
            assert_eq!(actors.len(),cores.len());
            let mut work=Vec::new();
            // The two physical maps have matching region and local-slot
            // order. Finish all globally ordered journal writes before
            // borrowing the actual independent regional arrays.
            for ((&key,a),(&core_key,c)) in actors.iter_mut().zip(cores.iter_mut()) {
                assert_eq!(key,core_key);
                assert_eq!(a.slots,c.slots);
                let mut edits=Vec::new();
                for (local,&slot) in a.slots.iter().enumerate() {
                    let packed=std::mem::replace(&mut self.edits[slot],EMPTY_EDIT);
                    if packed!=EMPTY_EDIT {edits.push((local,packed));}
                }
                if !edits.is_empty() {
                    work.push((key,&mut a.values,&mut c.values,edits));
                }
            }
            assert_eq!(work.iter().map(|job|job.3.len()).sum::<usize>(),self.count);
            let run=|(key,actors,cores,edits):&mut (super::RegionKey,
                &mut Vec<Option<GameEntity>>,&mut Vec<super::HotCore>,Vec<(usize,u32)>)| {
                let started=std::time::Instant::now();
                let thread=std::thread::current().id();
                for &(local,packed) in edits.iter() {
                    let actor=actors[local].as_mut().expect("owned mover live");
                    let core=&mut cores[local];
                    apply(GroundPoseMut::borrow(actor,core.ground_facing_mut()),packed);
                }
                (*key,thread,started,std::time::Instant::now())
            };
            let (done, dispatch) = cols.regional_cohorts.dispatch(
                work, config.parallel, |job| Some(job.0), run,
            );
            cols.regional_cohorts.record_physical_dispatch(dispatch);
            let threads=done.iter().map(|d|d.1).collect::<std::collections::HashSet<_>>().len();
            let overlap=done.iter().enumerate().any(|(i,a)|done[i+1..].iter().any(|b|
                a.0!=b.0 && a.1!=b.1 && a.2<b.3 && b.2<a.3));
            let stats=&mut cols.regional_writes;
            stats.phases+=1;
            stats.writes+=self.count as u64;
            stats.multi_region_phases+=(done.len()>1) as u64;
            stats.max_threads=stats.max_threads.max(threads);
            stats.overlap_phases+=overlap as u64;
            if stats.phases==1 || stats.phases%120==0 {
                log::info!("spatial_regional_pose mode={} phases={} writes={} regions={} threads={} cross_region_overlap={} physical_columns=true",
                    if config.parallel {"parallel"} else {"serial"},
                    stats.phases,stats.writes,done.len(),threads,overlap);
            }
            self.count=0;
            return;
        }
        const CHUNK: usize = 192;
        let mut chunks: Vec<_> = cols
            .entities.dense_mut().expect("ordinary cold rows")
            .chunks_mut(CHUNK)
            .zip(cols.hot.ground_cores_mut().dense_mut().expect("ordinary hot rows").chunks_mut(CHUNK))
            .zip(self.edits[..self.slot_count].chunks_mut(CHUNK))
            .map(|((actors, cores), edits)| Chunk {
                actors,
                cores,
                edits,
            })
            .collect();
        let write = |chunk: &mut Chunk<'_>| {
            for (index, edit) in chunk.edits.iter_mut().enumerate() {
                let step = *edit;
                if step == EMPTY_EDIT {
                    continue;
                }
                *edit = EMPTY_EDIT;
                let actor = chunk.actors[index]
                    .as_mut()
                    .expect("a planned mover is live");
                let core = &mut chunk.cores[index];
                let pose = GroundPoseMut::borrow(actor, core.ground_facing_mut());
                apply(pose, step);
            }
        };
        if self.count < 768 {
            chunks.iter_mut().for_each(write);
        } else {
            crate::sim::parallel::for_each_mut(&mut chunks, write);
        }
        self.count = 0;
    }
}
