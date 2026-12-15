//! A local movement step can write its own pose and speed. It cannot
//! inspect another actor, change ownership or publish a cell claim.
//! Issue the dirty notifications in candidate order. The actual writes
//! then touch disjoint chunks of the store, before post-movement reads.

use super::{EntitySlot, EntityStore, FacingClass, GameEntity};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::components::{FootPathRuntime, FootSpeedState, Position};
use crate::sim::movement::locomotor::LocomotorState;

pub(crate) struct GroundPoseMut<'a> {
    pub(crate) position: &'a mut Position,
    pub(crate) facing: &'a mut FacingClass,
    pub(crate) speed: &'a mut FootSpeedState,
    pub(crate) path: &'a mut FootPathRuntime,
    pub(crate) locomotor: Option<&'a mut LocomotorState>,
}

impl<'a> GroundPoseMut<'a> {
    #[inline]
    pub(crate) fn borrow(actor: &'a mut GameEntity, facing: &'a mut FacingClass) -> Self {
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
    summaries: &'a mut [super::SteadySummary],
    edits: &'a mut [u32],
}

pub(crate) struct GroundSteps<'a> {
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
    pub(crate) fn for_batch(
        entities: &EntityStore,
        candidates: usize,
        edits: &'a mut Vec<u32>,
    ) -> Option<Self> {
        let slot_count = entities.slot_count();
        (candidates >= 2048 && candidates >= slot_count / 4).then(|| {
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
    pub(crate) fn stage(
        &mut self,
        entities: &mut EntityStore,
        slot: EntitySlot,
        id: u64,
        step: u32,
    ) {
        debug_assert_ne!(step, EMPTY_EDIT);
        let index = slot.index();
        debug_assert!(entities.slot_matches(slot));
        debug_assert_eq!(entities.cols.ids[index], id);
        debug_assert_eq!(self.edits[index], EMPTY_EDIT);
        entities.note_hand_out_without_expiry(id, index);
        entities.wake_slot_preserving_steady(index);
        self.edits[index] = step;
        self.count += 1;
    }

    pub(crate) fn publish(
        mut self,
        entities: &mut EntityStore,
        terrain: Option<&ResolvedTerrainGrid>,
        apply: impl Fn(GroundPoseMut<'_>, u32) + Sync,
    ) {
        if self.count == 0 {
            return;
        }
        assert_eq!(entities.slot_layout_version(), self.layout_version);
        let cols = &mut entities.cols;
        debug_assert_eq!(self.slot_count, cols.entities.len());
        const CHUNK: usize = 192;
        let mut chunks: Vec<_> = cols
            .entities
            .chunks_mut(CHUNK)
            .zip(cols.hot.ground_cores_mut().chunks_mut(CHUNK))
            .zip(cols.steady_summaries.chunks_mut(CHUNK))
            .zip(self.edits[..self.slot_count].chunks_mut(CHUNK))
            .map(|(((actors, cores), summaries), edits)| Chunk {
                actors,
                cores,
                summaries,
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
                if chunk.summaries[index].is_valid() {
                    chunk.summaries[index].sync_pure_ground_pose(actor, core.status(), terrain);
                }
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
