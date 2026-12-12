//! Service order for vehicle files sharing an approach.
//! Owned by the path batch. The formation slots and ordinary cell claims
//! remain authoritative throughout the move.

use super::{
    EntityStore, FootSearchKey, GameEntity, InternedId, LocomotorKind, MissionType, NavTargetRef,
    PathBatch, PathGrid, RuleSet, StringInterner,
};
use crate::sim::components::FIND_PATH_WINDOW_WORDS;
use crate::sim::pathfinding::{FileApproach, FileApproachKind};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

type Point = (u16, u16);

#[derive(Clone, Debug, Hash, serde::Serialize, serde::Deserialize)]
pub(super) struct Entry {
    files: FileApproach,
    owner: InternedId,
    goal: Point,
    start: u32,
    hold: u32,
    lifetime: u32,
}

/// Independent openings and separate orders keep their own turn slots.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Group(InternedId, Point, Point, (i8, i8), u32);

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Rank(u8, Reverse<i32>, i32);

/// The serial object walk can lose slots to removal while it is running.
/// Track outstanding visits separately so a hole does not split a moving
/// file or give a vehicle a second turn.
#[derive(Default)]
pub(crate) struct FileTurns {
    pending: BTreeMap<Group, BTreeSet<(Rank, u64)>>,
}

impl FileTurns {
    pub(crate) fn take_slot(&mut self, batch: &PathBatch, id: u64) -> Option<u64> {
        let group = batch.files.get(&id)?.group();
        self.pending
            .get_mut(&group)?
            .pop_first()
            .map(|(_, next)| next)
    }

    pub(crate) fn remaining(&mut self) -> Option<u64> {
        while let Some(mut group) = self.pending.first_entry() {
            if let Some((_, id)) = group.get_mut().pop_first() {
                return Some(id);
            }
            group.remove();
        }
        None
    }
}

impl Entry {
    fn group(&self) -> Group {
        Group(
            self.owner,
            self.files.left,
            self.files.right,
            self.files.direction,
            self.start,
        )
    }

    fn rank(&self) -> Rank {
        Rank(
            self.files.wave,
            Reverse(self.files.forward),
            self.files.side,
        )
    }

    pub(super) fn new(
        files: FileApproach,
        key: &FootSearchKey,
        start: u32,
        interner: &StringInterner,
        rules: &RuleSet,
    ) -> Option<Self> {
        let object = interner.object_type(key.type_ref, rules)?;
        let speed = crate::util::fixed_math::ra2_speed_to_leptons_per_frame(object.speed);
        if speed <= 0 || key.mission.known() != Some(MissionType::Move) {
            return None;
        }
        let speed = speed as u32;
        let grace = rules.general.blockage_path_delay_ticks.max(0) as u32;
        let depth = u32::from(files.spacing);
        let wave = u32::from(files.wave);
        // Straight drive tracks advance about eleven leptons per seven
        // points of movement budget. The tail can start turning into
        // position as soon as the front of the previous file is clear.
        let travel_time = |cells: u32| (cells * 256 * 7 + speed * 5) / (11 * speed);
        let period = travel_time(depth.saturating_sub(1).max(1)).max(1);
        let hold = match files.approach {
            FileApproachKind::Pair => wave * (depth * 256).div_ceil(speed).min(grace),
            FileApproachKind::Single if wave > 0 => {
                let stagger = travel_time(u32::from(files.behind)).div_ceil(2);
                (period + (wave - 1) * travel_time(depth)).saturating_sub(stagger)
            }
            _ => wave * period,
        };
        // Retire stale priorities even if a stopped vehicle keeps its order.
        // Allow one full path queue on either side of the opening.
        let travel = (2 * FIND_PATH_WINDOW_WORDS as u32 * 256).div_ceil(speed);
        let lifetime = hold + travel;
        Some(Self {
            files,
            owner: key.owner,
            goal: key.goal,
            start,
            hold,
            lifetime,
        })
    }

    fn matches(&self, actor: &GameEntity) -> bool {
        actor.owner() == self.owner
            && actor.navigation.nav_com() == Some(NavTargetRef::cell(self.goal.0, self.goal.1))
            && actor.mission.effective().known() == Some(MissionType::Move)
            && actor.unit_follower().is_none()
            && !actor.on_bridge()
            && actor
                .locomotor
                .as_ref()
                .is_some_and(|l| l.active_kind() == LocomotorKind::Drive)
    }

    fn distance_past(&self, actor: &GameEntity) -> i32 {
        let (x, y) = self.files.left;
        let (dx, dy) = self.files.direction;
        (i32::from(actor.position.rx()) - i32::from(x)) * i32::from(dx)
            + (i32::from(actor.position.ry()) - i32::from(y)) * i32::from(dy)
    }

    pub(super) fn active(
        &self,
        entities: &EntityStore,
        id: u64,
        grid: Option<&PathGrid>,
        frame: u32,
    ) -> bool {
        let Some(actor) = entities.get(id) else {
            return false;
        };
        let Some(grid) = grid else { return false };
        let (a, b) = (self.files.left, self.files.right);
        self.matches(actor)
            && grid.is_walkable(self.files.crossing.0, self.files.crossing.1)
            && grid.is_walkable(a.0, a.1)
            && grid.is_walkable(b.0, b.1)
            && frame.wrapping_sub(self.start) <= self.lifetime
            && actor
                .position
                .rx()
                .abs_diff(a.0)
                .max(actor.position.ry().abs_diff(a.1))
                <= FIND_PATH_WINDOW_WORDS as u16
    }
}

impl PathBatch {
    pub(crate) fn in_file(&self, id: u64) -> bool {
        self.files.contains_key(&id)
    }

    pub(crate) fn rolling_file(&self, actor: &GameEntity) -> bool {
        self.files.get(&actor.stable_id()).is_some_and(|entry| {
            entry.files.approach != FileApproachKind::Pair && entry.matches(actor)
        })
    }
    pub(crate) fn file_turns(&self) -> FileTurns {
        let mut order = FileTurns::default();
        for (&id, entry) in &self.files {
            order
                .pending
                .entry(entry.group())
                .or_default()
                .insert((entry.rank(), id));
        }
        order
    }

    /// Keep unrelated movers in place. Only vehicles headed for the same
    /// opening exchange their movement slots.
    pub(crate) fn order_files(&self, deferred: &mut [usize], id: impl Fn(usize) -> u64) {
        if self.files.is_empty() {
            return;
        }
        let mut groups = BTreeMap::<Group, Vec<_>>::new();
        for (slot, &idx) in deferred.iter().enumerate() {
            if let Some(entry) = self.files.get(&id(idx)) {
                groups
                    .entry(entry.group())
                    .or_default()
                    .push((slot, entry.rank(), idx));
            }
        }
        for members in groups.values() {
            let mut order: Vec<_> = members
                .iter()
                .map(|&(_, rank, idx)| (rank, id(idx), idx))
                .collect();
            order.sort_unstable();
            for (&(slot, _, _), (_, _, idx)) in members.iter().zip(order) {
                deferred[slot] = idx;
            }
        }
    }

    pub(crate) fn file_waiting(&self, actor: &GameEntity, frame: u32) -> bool {
        self.files.get(&actor.stable_id()).is_some_and(|entry| {
            frame.wrapping_sub(entry.start) < entry.hold
                && entry.distance_past(actor) < 0
                && entry.matches(actor)
        })
    }

    pub(crate) fn follows_file(&self, actor: &GameEntity) -> bool {
        self.files.get(&actor.stable_id()).is_some_and(|entry| {
            entry.distance_past(actor)
                < if entry.files.approach == FileApproachKind::Counterflow {
                    3
                } else {
                    0
                }
                && entry.matches(actor)
        })
    }
}
