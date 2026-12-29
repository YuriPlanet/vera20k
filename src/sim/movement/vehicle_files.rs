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

#[path = "vehicle_follow.rs"]
mod vehicle_follow;

type Point = (u16, u16);

#[derive(Clone, Debug, Hash, serde::Serialize, serde::Deserialize)]
pub(super) struct Entry {
    pub(super) files: FileApproach,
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
    pub(super) fn arrival(&self) -> super::formation_arrival::Arrival {
        super::formation_arrival::Arrival::new(
            self.owner,
            self.goal,
            self.start,
            self.lifetime
                .saturating_add(self.lifetime.saturating_sub(self.hold)),
        )
    }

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
            // The first rows across a deck may now be headed for different
            // columns. Keep servicing the front of each incoming file first.
            Reverse(if self.files.full_deck() {
                -i32::from(self.files.behind)
            } else {
                self.files.forward
            }),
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
        let depth = u32::from(files.spacing);
        let wave = u32::from(files.wave);
        // Straight drive tracks advance about eleven leptons per seven
        // points of movement budget. The tail can start turning into
        // position as soon as the front of the previous file is clear.
        let travel_time = |cells: u32| (cells * 256 * 7 + speed * 5) / (11 * speed);
        let period = travel_time(depth.saturating_sub(1).max(1)).max(1);
        let hold = match files.approach {
            _ if wave > 0 && files.merges_in_parallel() => {
                // Both files need the full length of their predecessors.
                // Give a turning leader half a cell at the ramp, or two
                // thirds for the tighter bend through a pair of lanes.
                let bend = if files.behind != 0 {
                    0
                } else if files.deck_length().is_some() {
                    travel_time(1) / 2
                } else {
                    travel_time(1) * 2 / 3
                };
                wave * travel_time(depth).max(1) + bend
            }
            FileApproachKind::Single if wave > 0 => {
                let stagger = travel_time(1).div_ceil(2) * u32::from(files.behind);
                (wave * period).saturating_sub(stagger)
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

    fn matches(&self, entities: &EntityStore, actor: &GameEntity) -> bool {
        actor.owner() == self.owner
            && actor.navigation.nav_com() == Some(NavTargetRef::cell(self.goal.0, self.goal.1))
            && super::corridor_move(entities, actor)
            && actor.unit_follower().is_none()
            && (!entities.on_bridge(actor.stable_id()) || self.files.full_deck())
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

    /// React to the loss of this crossing once, when retiring its file.
    /// A partner losing a different lane may release our turn order but
    /// leaves our path usable. Ignore an old assignment after a redirect.
    pub(super) fn reroute_after(
        &self,
        entities: &EntityStore,
        actor: &GameEntity,
        grid: &PathGrid,
    ) -> Option<usize> {
        if !self.matches(entities, actor)
            || entities.active_tube(actor.stable_id()).is_some()
            || self.files.crossing_open(grid)
        {
            return None;
        }
        let ahead = -self.distance_past(actor);
        if ahead <= 0 {
            return None;
        }
        // Turning every row at once sends the whole group sideways
        // into the next opening. Keep half a file of approach while
        // leaving at least half the distance to the closure to turn.
        let keep = (ahead as usize).min(usize::from(self.files.spacing)) / 2;
        (actor.navigation.path_replay().remaining_directions().len() > keep).then_some(keep)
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
        self.matches(entities, actor)
            && self.files.crossing_open(grid)
            // Keep the front-to-back order while moving onto the landing.
            && (!self.files.full_deck()
                || self.files.on_landing(grid, self.goal, self.distance_past(actor)))
            // The rest of a broad front can keep its service order
            // when a different lane closes. The two sides of a paired
            // merge depend on each other and must be released together.
            && (self.files.approach != FileApproachKind::Pair
                || (grid.is_walkable(a.0, a.1) && grid.is_walkable(b.0, b.1)))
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
    /// A file can start closing up before the deck and continue on the
    /// far ramp. Look only along this lane and on the same movement layer.
    /// The ordered movement pass still checks every cell claim.
    pub(crate) fn deck_budget(
        &self,
        id: u64,
        budget: i32,
        entities: &EntityStore,
        occupancy: &super::OccupancyGrid,
        speeds: crate::sim::movement::SpeedRules<'_>,
    ) -> i32 {
        use crate::sim::movement::{ground_pose, locomotor::MovementLayer};
        if self.files.is_empty() || budget <= 7 {
            return budget;
        }
        let Some(entry) = self.files.get(&id) else {
            return budget;
        };
        let Some(limit) = entry.files.landing_limit() else {
            return budget;
        };
        let Some(actor) = entities.get(id) else {
            return budget;
        };
        let depth = entry.distance_past(actor);
        if depth >= limit || !entry.matches(entities, actor) {
            return budget;
        }
        let on_deck = entities.on_bridge(id);
        let layer = if on_deck {
            MovementLayer::Bridge
        } else {
            MovementLayer::Ground
        };
        let (dx, dy) = entry.files.direction;
        let (dx, dy) = (i32::from(dx), i32::from(dy));
        let [x, y] = ground_pose::position_world_xy(&actor.position);
        for step in 1..=3 {
            let tx = i32::from(actor.position.rx()) + dx * step;
            let ty = i32::from(actor.position.ry()) + dy * step;
            let (Ok(tx), Ok(ty)) = (u16::try_from(tx), u16::try_from(ty)) else {
                break;
            };
            let Some(cell) = occupancy.get(tx, ty) else {
                continue;
            };
            for peer in cell.iter_layer(layer) {
                if peer.entity_id == id || peer.is_building {
                    continue;
                }
                let Some(leader) = entities.get(peer.entity_id) else {
                    continue;
                };
                if leader.owner() != actor.owner()
                    || entities.on_bridge(peer.entity_id) != on_deck
                    || !self.files.get(&peer.entity_id).is_some_and(|ahead| {
                        ahead.files.direction == entry.files.direction
                            && ahead.matches(entities, leader)
                    })
                {
                    continue;
                }
                let [u, v] = ground_pose::position_world_xy(&leader.position);
                let gap = (u - x) * dx + (v - y) * dy;
                if gap < 0 || ((u - x) * dy - (v - y) * dx).abs() > 100 {
                    continue;
                }
                let lead = speeds.owner_current_speed(leader);
                // Only pace a rolling queue on open ground. A stationary
                // blocker there may need to be passed on either side.
                if (!on_deck && lead <= 0) || (lead > 0 && gap == 0) {
                    return budget;
                }
                return following_budget(budget, lead, gap, on_deck || depth >= 0);
            }
        }
        budget
    }

    pub(crate) fn in_file(&self, id: u64) -> bool {
        self.files.contains_key(&id)
    }

    pub(crate) fn rolling_file(&self, entities: &EntityStore, actor: &GameEntity) -> bool {
        self.files
            .get(&actor.stable_id())
            .is_some_and(|entry| entry.matches(entities, actor))
    }

    pub(crate) fn merging(
        &self,
        entities: &EntityStore,
        actor: &GameEntity,
        direction: (i32, i32),
    ) -> bool {
        // Unassigned vehicles can take a bend that opened during the
        // diagonal approach. A reserved file must keep its merge order.
        let Some(entry) = self.files.get(&actor.stable_id()) else {
            let Some(NavTargetRef::Cell { rx, ry }) = actor.navigation.nav_com() else {
                return false;
            };
            // Keep the original short turns when the formation is parking.
            // A bend claims its exit early and can block another slot.
            let distance = rx
                .abs_diff(actor.position.rx())
                .max(ry.abs_diff(actor.position.ry()));
            return usize::from(distance) > FIND_PATH_WINDOW_WORDS / 2
                && actor.unit_follower().is_none()
                && !actor.is_unit_follower()
                && super::corridor_move(entities, actor);
        };
        let (dx, dy) = entry.files.direction;
        entry.files.approach == FileApproachKind::Pair
            && entry.files.behind == 0
            && entry.files.wave > 0
            && direction == (i32::from(dx), i32::from(dy))
            && entry.distance_past(actor) < 0
            && entry.matches(entities, actor)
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

    pub(crate) fn file_waiting(
        &self,
        entities: &EntityStore,
        actor: &GameEntity,
        frame: u32,
    ) -> bool {
        self.files.get(&actor.stable_id()).is_some_and(|entry| {
            frame.wrapping_sub(entry.start) < entry.hold
                && entry.distance_past(actor) < 0
                && entry.matches(entities, actor)
        })
    }

    pub(crate) fn follows_file(&self, entities: &EntityStore, actor: &GameEntity) -> bool {
        self.files.get(&actor.stable_id()).is_some_and(|entry| {
            let clear = match entry.files.approach {
                FileApproachKind::Single => 5,
                FileApproachKind::Counterflow => 3,
                _ => 0,
            };
            entry.distance_past(actor) < clear && entry.matches(entities, actor)
        })
    }
}

/// Limit closing speed so the extra gap takes about ten ticks to use
/// up (eleven leptons per seven movement points). A rolling file needs
/// one cell plus a small buffer. Keep the wider margin for a stopped lead.
pub(super) fn following_budget(budget: i32, lead: i32, gap: i32, in_lane: bool) -> i32 {
    const ROLLING: i32 = 256 + 48;
    const STOPPED: i32 = 360;
    const POINT: i32 = 7;
    // A close pair at equal speeds otherwise reaches consecutive cell
    // centres too soon. Ease back by at most two points once in line.
    if in_lane && budget == lead && budget > POINT {
        let trim = ((256 + 64 - gap) / 16).clamp(0, 2);
        return (budget - trim).max(POINT);
    }
    if budget <= lead {
        return budget;
    }
    let clearance = if lead > 0 { ROLLING } else { STOPPED };
    budget.min(lead.saturating_add((gap - clearance) / 16).max(POINT))
}
