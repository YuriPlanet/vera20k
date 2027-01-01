//! Engine-side micro routines for Wasm extension modules (RFC 0001 §6i,
//! atomic actions `AttachRoutine` 1043 and `DetachRoutine` 1044).
//!
//! Each attached routine is a small deterministic state machine stored in
//! [`super::held::ActionHeld`]: saved in player snapshots, included in the
//! simulation state hash and multiplayer frame checksum, and stepped once per
//! frame during the module phase. A match without attached routines takes a
//! single empty-map early return and allocates nothing.
//!
//! When any routine is due on a frame, a transient flat CSR cell-bucket grid
//! (8×8 cells per bucket) is rebuilt into reusable scratch buffers on
//! [`super::ExtModules`] in one `O(N)` pass over live entities so every due
//! routine queries only expanding rings of local buckets with exact lower-bound
//! early exit and per-frame visibility/disguise caching. All arithmetic is
//! integer-only and every tie breaks deterministically by `(dist_sq, entity_id)`.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::rules::locomotor_type::MovementZone;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::cloak_disguise::{DisguiseGateOutcome, disguise_rejects_candidate};
use crate::sim::combat::{TargetKind, combat_weapon};
use crate::sim::command::Command;
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_state::ModuleSource;
use crate::sim::game_entity::GameEntityRuntime;
use crate::sim::houses::Houses;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::mission::MissionType;
use crate::sim::movement::ground_pose::position_world_coord;
use crate::sim::pathfinding::is_passable_for_zone;
use crate::sim::world::display_layers::DisplayLayer;
use crate::sim::world::{FrameEffects, Simulation, entity_layer};
use crate::util::lepton::LEPTONS_PER_CELL_I32;

/// Maximum objects holding an attached routine per [`ModuleSource`] origin
/// (Mod, Map, or each individual Bot seat), preventing one bot seat or module
/// from starving another.
pub const MAX_ROUTINES_PER_ORIGIN: usize = 512;
/// Maximum configurable standoff or threat-scan radius in cells.
pub const MAX_ROUTINE_RADIUS_CELLS: u16 = 64;
/// Maximum configurable cadence / hold wait in simulation frames.
pub const MAX_ROUTINE_HOLD_FRAMES: u32 = 600;
/// Consecutive command refusals before a routine detaches itself.
const MAX_ROUTINE_REFUSALS: u8 = 4;
/// Maximum consecutive `SpyApproach` avoid steps before falling back.
const MAX_AVOID_CYCLES: u8 = 8;
/// Maximum consecutive stationary steps on a movement/capture goal before
/// falling back on an unreachable destination.
const MAX_STALL_CYCLES: u8 = 8;
/// Sentinel stored in `WeaponType::range_leptons` for `Range=-2` (infinite).
const INFINITE_RANGE_LEPTONS: i32 = -512;
/// Cell-bucket shift: 8×8 cells per spatial bucket.
const BUCKET_SHIFT: u32 = 3;
/// Width of one 8-cell bucket in leptons.
const BUCKET_SPAN_LEPTONS: i64 = 8 * LEPTONS_PER_CELL_I32 as i64;

/// Which engine-side micro routine drives an object (RFC 0001 appendix 8.3
/// `RoutineKind`).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum RoutineKind {
    /// Break off a hurt unit to its rally post, or away from the nearest threat.
    Retreat,
    /// Engage, step back when inside MinimumRange or reloading, then re-engage.
    Kite,
    /// Evade nearby armed hostiles, then capture or infiltrate the target building.
    SpyApproach,
    /// Split aircraft attack runs across nearby engageable threats while respecting ammo.
    AirSplit,
}

impl RoutineKind {
    pub const fn from_id(id: i32) -> Option<Self> {
        match id {
            vera20k_wasm_ext_abi::routine_kind::RETREAT => Some(Self::Retreat),
            vera20k_wasm_ext_abi::routine_kind::KITE => Some(Self::Kite),
            vera20k_wasm_ext_abi::routine_kind::SPY_APPROACH => Some(Self::SpyApproach),
            vera20k_wasm_ext_abi::routine_kind::AIR_SPLIT => Some(Self::AirSplit),
            _ => None,
        }
    }

    pub const fn id(self) -> i32 {
        match self {
            Self::Retreat => vera20k_wasm_ext_abi::routine_kind::RETREAT,
            Self::Kite => vera20k_wasm_ext_abi::routine_kind::KITE,
            Self::SpyApproach => vera20k_wasm_ext_abi::routine_kind::SPY_APPROACH,
            Self::AirSplit => vera20k_wasm_ext_abi::routine_kind::AIR_SPLIT,
        }
    }
}

/// Routine tuning knobs supplied by `AttachRoutine`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct RoutineParams {
    /// Health fraction in permille (0..=1000) at or below which the unit breaks
    /// off; 0 disables the floor (on `Retreat`, retreats unconditionally until
    /// reaching `post` or clearing all threats).
    pub health_floor: u16,
    /// Cells kept between the object and a threat when stepping away or avoiding.
    pub standoff_cells: u16,
    /// Cells within which hostiles are considered.
    pub radius_cells: u16,
    /// Frames between routine steps (1 = every frame).
    pub hold_frames: u32,
}

impl Default for RoutineParams {
    fn default() -> Self {
        Self {
            health_floor: 250,
            standoff_cells: 3,
            radius_cells: 8,
            hold_frames: 15,
        }
    }
}

/// Current stage of a routine cycle.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum RoutineStage {
    #[default]
    Engage,
    Withdraw,
    Reload,
    Regroup,
    Avoid,
}

/// Last command goal emitted by a routine, used to avoid re-issuing identical
/// orders while the unit is still actively carrying out that mission.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum RoutineLastGoal {
    Move(u16, u16),
    AttackMove(u16, u16),
    Attack(u64),
    Capture(u64),
}

/// Persistent per-object routine phase, saved and hashed with [`HeldRoutine`].
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct RoutinePhase {
    pub stage: RoutineStage,
    /// Frames remaining before the next step (`0` means due this frame).
    pub wait: u32,
    /// Target object (building for `SpyApproach`, current threat otherwise).
    pub target: Option<u64>,
    /// Optional rally/retreat cell.
    pub post: Option<(u16, u16)>,
    /// Wave counter for `AirSplit` target rotation.
    pub wave: u32,
    /// Last emitted command goal, to skip duplicate re-sends.
    pub last_goal: Option<RoutineLastGoal>,
    /// Cell observed when tracking progress on a movement/capture goal.
    pub last_cell: Option<(u16, u16)>,
    /// Consecutive stalls or `SpyApproach` avoid cycles.
    pub stalls: u8,
    /// Last observed ammo count (`AirSplit` detects expended ordnance).
    pub last_ammo: i32,
}

/// One attached micro routine in [`super::held::ActionHeld`].
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct HeldRoutine {
    pub kind: RoutineKind,
    pub origin: ModuleSource,
    /// House array index of the unit when the routine was attached; ownership
    /// changes detach the routine automatically.
    pub house: u32,
    pub params: RoutineParams,
    pub phase: RoutinePhase,
    /// Consecutive refused orders; detaches once [`MAX_ROUTINE_REFUSALS`] is hit.
    pub refusals: u8,
    /// Transient runtime stamp incremented on each attach to detect mid-loop
    /// replacement by synchronous `Commanded`/`OrderRefused` triggers. Never
    /// serialized, hashed, or compared for state equality.
    #[serde(skip)]
    pub(crate) generation: u64,
}

impl HeldRoutine {
    pub const fn new(
        kind: RoutineKind,
        origin: ModuleSource,
        house: u32,
        params: RoutineParams,
        phase: RoutinePhase,
    ) -> Self {
        Self {
            kind,
            origin,
            house,
            params,
            phase,
            refusals: 0,
            generation: 0,
        }
    }
}

impl PartialEq for HeldRoutine {
    fn eq(&self, other: &Self) -> bool {
        self.kind == other.kind
            && self.origin == other.origin
            && self.house == other.house
            && self.params == other.params
            && self.phase == other.phase
            && self.refusals == other.refusals
    }
}

impl Eq for HeldRoutine {}

impl Hash for HeldRoutine {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.kind.hash(state);
        self.origin.hash(state);
        self.house.hash(state);
        self.params.hash(state);
        self.phase.hash(state);
        self.refusals.hash(state);
    }
}

/// Command emitted by one routine step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RoutineGoal {
    Move(u16, u16),
    AttackMove(u16, u16),
    Attack(u64),
    Capture(u64),
}

impl RoutineGoal {
    fn as_last_goal(self) -> RoutineLastGoal {
        match self {
            Self::Move(x, y) => RoutineLastGoal::Move(x, y),
            Self::AttackMove(x, y) => RoutineLastGoal::AttackMove(x, y),
            Self::Attack(id) => RoutineLastGoal::Attack(id),
            Self::Capture(id) => RoutineLastGoal::Capture(id),
        }
    }

    fn into_command(self, actor: u64) -> Command {
        match self {
            Self::Move(target_rx, target_ry) => Command::Move {
                entity_id: actor,
                target_rx,
                target_ry,
            },
            Self::AttackMove(x, y) => Command::AttackMove {
                entity_id: actor,
                target: None,
                destination: Some(TargetKind::Cell(x, y)),
            },
            Self::Attack(target_id) => Command::Attack {
                attacker_id: actor,
                target_id,
            },
            Self::Capture(target_building_id) => Command::CaptureBuilding {
                engineer_id: actor,
                target_building_id,
            },
        }
    }
}

/// Outcome of one pure routine step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RoutineStep {
    Goal(RoutineGoal),
    Wait(u32),
    Done,
    Fallback,
}

/// Live status of `phase.target` when `SpyApproach` tracks a building.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TargetStatus {
    /// Not applicable for this routine kind.
    Unused,
    /// Target exists, is alive, out of limbo, and legally capturable/infiltratable.
    Eligible,
    /// Target is already owned by the actor's house (capture succeeded).
    OwnedBySelf,
    /// Target is gone, in limbo, allied, or no longer capturable/infiltratable.
    GoneOrFriendly,
}

/// Weapon engagement envelope in leptons (`max_range_leptons == i64::MAX` for
/// `Range=-2` infinite weapons).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct WeaponReach {
    min_range_leptons: i64,
    max_range_leptons: i64,
}

/// Immutable per-object facts read by a routine step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ObjectSnapshot {
    cell: (u16, u16),
    world: (i32, i32),
    health: i32,
    max_health: i32,
    rearm_frames_left: i32,
    ammo_current: i32,
    ammo_max: i32,
    mission: Option<MissionType>,
    attack_target: Option<u64>,
    is_aircraft: bool,
    is_structure: bool,
    close_enough_leptons: i32,
    bounds: Option<PlayfieldBounds>,
    target_status: TargetStatus,
}

impl ObjectSnapshot {
    fn health_permille(&self) -> u16 {
        if self.max_health <= 0 {
            return 0;
        }
        let scaled = i64::from(self.health.max(0)) * 1000 / i64::from(self.max_health);
        u16::try_from(scaled.clamp(0, 1000)).unwrap_or(1000)
    }

    fn weapon_ready(&self) -> bool {
        self.rearm_frames_left <= 0
    }

    fn aircraft_reloading_or_empty(&self) -> bool {
        if !self.is_aircraft {
            return false;
        }
        let empty = self.ammo_max > 0 && self.ammo_current <= 0;
        let docking = matches!(
            self.mission,
            Some(MissionType::Return | MissionType::Enter | MissionType::Sleep)
        );
        empty || docking
    }

    fn matches_active_goal(&self, goal: RoutineLastGoal) -> bool {
        match goal {
            RoutineLastGoal::Move(_, _) => self.mission == Some(MissionType::Move),
            RoutineLastGoal::AttackMove(_, _) => self.mission == Some(MissionType::AttackMove),
            RoutineLastGoal::Attack(id) => {
                self.mission == Some(MissionType::Attack) && self.attack_target == Some(id)
            }
            RoutineLastGoal::Capture(_) => self.mission == Some(MissionType::Capture),
        }
    }
}

/// One candidate hostile entry inside [`ThreatGrid`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ThreatEntry {
    entity_id: u64,
    owner: u32,
    cell: (u16, u16),
    world: (i32, i32),
}

/// One resolved hostile hit with exact squared lepton distance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ThreatHit {
    entity_id: u64,
    cell: (u16, u16),
    world: (i32, i32),
    dist_sq: i64,
}

/// One pending command queued from Pass 2 to Pass 3 of `step_ext_module_routines`.
struct PendingRoutineAction {
    object_id: u64,
    owner: InternedId,
    expected_generation: u64,
    expected_house: u32,
    command: Command,
    hold_frames: u32,
}

/// Transient flat CSR cell-bucket index (8×8 cells per bucket) rebuilt into
/// reusable buffers once per frame when at least one attached routine is due.
#[derive(Default)]
struct ThreatGrid {
    width_buckets: usize,
    height_buckets: usize,
    offsets: Vec<u32>,
    write_cursor: Vec<u32>,
    entries: Vec<ThreatEntry>,
    /// Flat row-major hostility matrix (`house_count × house_count`): true when
    /// house `a` treats live units of house `b` as hostile targets.
    house_count: usize,
    hostile: Vec<bool>,
}

impl ThreatGrid {
    fn clear(&mut self) {
        self.width_buckets = 0;
        self.height_buckets = 0;
        self.offsets.clear();
        self.write_cursor.clear();
        self.entries.clear();
        self.house_count = 0;
        self.hostile.clear();
    }

    fn rebuild(
        &mut self,
        entities: &EntityStore,
        houses: &Houses,
        interner: &StringInterner,
        alliances: &crate::sim::house_diplomacy::HouseAlliances,
    ) {
        self.clear();
        let order = houses.order();
        let house_count = order.len();
        self.house_count = house_count;
        self.hostile.resize(house_count * house_count, false);
        for (i, &house_a) in order.iter().enumerate() {
            for (j, &house_b) in order.iter().enumerate() {
                if i == j {
                    continue;
                }
                let passive = houses.get(&house_b).is_some_and(|h| h.multiplay_passive());
                if !passive && !alliances.is_allied(interner, house_a, house_b) {
                    self.hostile[i * house_count + j] = true;
                }
            }
        }

        let mut max_rx = 0usize;
        let mut max_ry = 0usize;
        let mut count = 0usize;
        for (_, entity, hot) in entities.iter_with_hot() {
            let status = hot.status();
            if !status.is_object_alive() || status.in_limbo() {
                continue;
            }
            if houses.index_of(entity.owner()).is_none() {
                continue;
            }
            max_rx = max_rx.max(usize::from(entity.position.rx()));
            max_ry = max_ry.max(usize::from(entity.position.ry()));
            count += 1;
        }
        if count == 0 {
            return;
        }

        let width_buckets = (max_rx >> BUCKET_SHIFT) + 1;
        let height_buckets = (max_ry >> BUCKET_SHIFT) + 1;
        let Some(bucket_count) = width_buckets
            .checked_mul(height_buckets)
            .filter(|&n| n <= 1_048_576)
        else {
            return;
        };

        self.width_buckets = width_buckets;
        self.height_buckets = height_buckets;
        self.offsets.resize(bucket_count + 1, 0);

        for (_, entity, hot) in entities.iter_with_hot() {
            let status = hot.status();
            if !status.is_object_alive() || status.in_limbo() {
                continue;
            }
            if houses.index_of(entity.owner()).is_none() {
                continue;
            }
            let bx = usize::from(entity.position.rx()) >> BUCKET_SHIFT;
            let by = usize::from(entity.position.ry()) >> BUCKET_SHIFT;
            let bucket = by * width_buckets + bx;
            self.offsets[bucket + 1] += 1;
        }

        for i in 0..bucket_count {
            self.offsets[i + 1] += self.offsets[i];
        }

        self.entries.resize(
            count,
            ThreatEntry {
                entity_id: 0,
                owner: 0,
                cell: (0, 0),
                world: (0, 0),
            },
        );
        self.write_cursor.clear();
        self.write_cursor
            .extend_from_slice(&self.offsets[..bucket_count]);

        for (entity_id, entity, hot) in entities.iter_with_hot() {
            let status = hot.status();
            if !status.is_object_alive() || status.in_limbo() {
                continue;
            }
            let Some(owner_idx) = houses.index_of(entity.owner()) else {
                continue;
            };
            let Ok(owner) = u32::try_from(owner_idx) else {
                continue;
            };
            let rx = entity.position.rx();
            let ry = entity.position.ry();
            let coord = position_world_coord(&entity.position);
            let bx = usize::from(rx) >> BUCKET_SHIFT;
            let by = usize::from(ry) >> BUCKET_SHIFT;
            let bucket = by * width_buckets + bx;
            let slot = self.write_cursor[bucket] as usize;
            self.write_cursor[bucket] += 1;
            self.entries[slot] = ThreatEntry {
                entity_id,
                owner,
                cell: (rx, ry),
                world: (coord.x, coord.y),
            };
        }

        // Canonical deterministic order inside every bucket.
        for b in 0..bucket_count {
            let start = self.offsets[b] as usize;
            let end = self.offsets[b + 1] as usize;
            if end - start > 1 {
                self.entries[start..end].sort_unstable_by_key(|e| e.entity_id);
            }
        }
    }

    #[inline]
    fn is_hostile(&self, house_a: u32, house_b: u32) -> bool {
        let a = house_a as usize;
        let b = house_b as usize;
        a < self.house_count && b < self.house_count && self.hostile[a * self.house_count + b]
    }

    /// Visits every live hostile entry inside exact squared lepton radius around
    /// `origin_world` in expanding bucket rings (`ring = 0..=max_ring`).
    /// `visit` returns `Some(best_dist_sq)` whenever a tighter best distance is
    /// known; outer rings whose minimum squared distance exceeds that bound are
    /// skipped cleanly.
    fn for_each_hostile_in_rings(
        &self,
        house: u32,
        origin_cell: (u16, u16),
        origin_world: (i32, i32),
        radius_cells: u16,
        mut visit: impl FnMut(&ThreatEntry, i64) -> Option<i64>,
    ) {
        if self.entries.is_empty() || self.width_buckets == 0 || self.height_buckets == 0 {
            return;
        }
        let radius_lep = i64::from(radius_cells) * i64::from(LEPTONS_PER_CELL_I32);
        let radius_sq = radius_lep * radius_lep;
        let ox = usize::from(origin_cell.0);
        let oy = usize::from(origin_cell.1);
        let obx = (ox >> BUCKET_SHIFT) as isize;
        let oby = (oy >> BUCKET_SHIFT) as isize;
        let w = self.width_buckets as isize;
        let h = self.height_buckets as isize;
        let max_ring = ((usize::from(radius_cells) >> BUCKET_SHIFT) + 1) as isize;
        let mut best_sq: Option<i64> = None;

        let mut visit_bucket = |bx: isize, by: isize, best_sq: &mut Option<i64>| {
            if bx < 0 || by < 0 || bx >= w || by >= h {
                return;
            }
            let bucket = (by as usize) * self.width_buckets + (bx as usize);
            let start = self.offsets[bucket] as usize;
            let end = self.offsets[bucket + 1] as usize;
            for entry in &self.entries[start..end] {
                if !self.is_hostile(house, entry.owner) {
                    continue;
                }
                let dist_sq = dist_sq_leptons(origin_world, entry.world);
                if dist_sq <= radius_sq
                    && let Some(bound) = visit(entry, dist_sq)
                {
                    *best_sq = Some(best_sq.map_or(bound, |cur| cur.min(bound)));
                }
            }
        };

        for ring in 0..=max_ring {
            if ring == 0 {
                visit_bucket(obx, oby, &mut best_sq);
            } else {
                let top = oby - ring;
                let bottom = oby + ring;
                let left = obx - ring;
                let right = obx + ring;
                for bx in left..=right {
                    visit_bucket(bx, top, &mut best_sq);
                }
                for by in (top + 1)..bottom {
                    visit_bucket(left, by, &mut best_sq);
                    visit_bucket(right, by, &mut best_sq);
                }
                for bx in left..=right {
                    visit_bucket(bx, bottom, &mut best_sq);
                }
            }

            if ring < max_ring
                && let Some(cur_best_sq) = best_sq
            {
                let r_next = (ring + 1) as i64;
                let ox_lep = i64::from(origin_world.0);
                let oy_lep = i64::from(origin_world.1);
                let dx_pos = ((obx as i64 + r_next) * BUCKET_SPAN_LEPTONS - ox_lep).max(0);
                let dx_neg =
                    (ox_lep - ((obx as i64 - r_next + 1) * BUCKET_SPAN_LEPTONS - 1)).max(0);
                let dy_pos = ((oby as i64 + r_next) * BUCKET_SPAN_LEPTONS - oy_lep).max(0);
                let dy_neg =
                    (oy_lep - ((oby as i64 - r_next + 1) * BUCKET_SPAN_LEPTONS - 1)).max(0);
                let min_lep = dx_pos.min(dx_neg).min(dy_pos).min(dy_neg);
                if cur_best_sq < min_lep * min_lep {
                    return;
                }
            }
        }
    }

    /// Nearest hostile within `radius_cells` passing `accept`, stopping outer
    /// rings as soon as no outer bucket can beat the current best squared
    /// distance. Ties break strictly by `(dist_sq, entity_id)`.
    fn nearest_with<T: Copy>(
        &self,
        house: u32,
        origin_cell: (u16, u16),
        origin_world: (i32, i32),
        radius_cells: u16,
        exclude: Option<u64>,
        mut accept: impl FnMut(u64) -> Option<T>,
    ) -> Option<(ThreatHit, T)> {
        let mut best: Option<(ThreatHit, T)> = None;
        self.for_each_hostile_in_rings(
            house,
            origin_cell,
            origin_world,
            radius_cells,
            |entry, dist_sq| {
                if exclude == Some(entry.entity_id) {
                    return None;
                }
                if let Some((cur, _)) = best
                    && (dist_sq, entry.entity_id) >= (cur.dist_sq, cur.entity_id)
                {
                    return None;
                }
                if let Some(payload) = accept(entry.entity_id) {
                    best = Some((
                        ThreatHit {
                            entity_id: entry.entity_id,
                            cell: entry.cell,
                            world: entry.world,
                            dist_sq,
                        },
                        payload,
                    ));
                    return Some(dist_sq);
                }
                None
            },
        );
        best
    }

    /// Collects all hostiles within `radius_cells` passing `accept` into `out`,
    /// sorted deterministically by `entity_id` so multiple `AirSplit` aircraft
    /// index identical target lists cleanly.
    fn collect_by_id(
        &self,
        house: u32,
        origin_cell: (u16, u16),
        origin_world: (i32, i32),
        radius_cells: u16,
        out: &mut Vec<ThreatHit>,
        mut accept: impl FnMut(u64) -> bool,
    ) {
        out.clear();
        self.for_each_hostile_in_rings(
            house,
            origin_cell,
            origin_world,
            radius_cells,
            |entry, dist_sq| {
                if accept(entry.entity_id) {
                    out.push(ThreatHit {
                        entity_id: entry.entity_id,
                        cell: entry.cell,
                        world: entry.world,
                        dist_sq,
                    });
                }
                None
            },
        );
        out.sort_unstable_by_key(|h| h.entity_id);
    }
}

/// Transient per-`ExtModules` scratch buffers reused across frames so routine
/// stepping performs zero steady-state heap allocations. Never serialized or
/// hashed.
#[derive(Default)]
pub(crate) struct RoutineScratch {
    grid: ThreatGrid,
    /// Per-frame `(viewer_house_idx, actor_detects_disguise, candidate_id) -> visible`.
    seen_cache: HashMap<(u32, bool, u64), bool>,
    candidates: Vec<ThreatHit>,
    due: Vec<u64>,
    detach: Vec<u64>,
    actions: Vec<PendingRoutineAction>,
}

/// Exact squared Euclidean distance between two world lepton points.
#[inline]
fn dist_sq_leptons(a: (i32, i32), b: (i32, i32)) -> i64 {
    let dx = i64::from(a.0) - i64::from(b.0);
    let dy = i64::from(a.1) - i64::from(b.1);
    dx * dx + dy * dy
}

/// Whether `dist_sq` is within `range_leptons` (`i64::MAX` = infinite).
#[inline]
fn within_range_leptons(dist_sq: i64, range_leptons: i64) -> bool {
    if range_leptons == i64::MAX {
        return true;
    }
    if range_leptons <= 0 {
        return false;
    }
    let r = range_leptons.min(3_000_000_000);
    dist_sq <= r * r
}

/// Whether `dist_sq` is strictly inside `min_range_leptons`.
#[inline]
fn inside_min_range_leptons(dist_sq: i64, min_range_leptons: i64) -> bool {
    if min_range_leptons <= 0 {
        return false;
    }
    let r = min_range_leptons.min(3_000_000_000);
    dist_sq < r * r
}

/// True when `from_world` is within `close_enough_leptons` of `target_cell`'s
/// center, using integer squared lepton distance (no floats).
fn close_enough(
    from_world: (i32, i32),
    target_cell: (u16, u16),
    close_enough_leptons: i32,
) -> bool {
    let half = LEPTONS_PER_CELL_I32 / 2;
    let target_world = (
        i32::from(target_cell.0) * LEPTONS_PER_CELL_I32 + half,
        i32::from(target_cell.1) * LEPTONS_PER_CELL_I32 + half,
    );
    let threshold = i64::from(close_enough_leptons.max(0));
    dist_sq_leptons(from_world, target_world) <= threshold * threshold
}

/// Steps up to `standoff` cells away from `threat`, honoring isometric
/// [`PlayfieldBounds`] and terrain passability. Tries the primary retreat ray
/// plus deterministic ±45° / ±90° escape angles at each distance from
/// `standoff` down to `1`; returns `from` if completely boxed in.
fn step_away(
    from: (u16, u16),
    threat: (u16, u16),
    standoff: u16,
    bounds: Option<PlayfieldBounds>,
    mut is_passable: impl FnMut((u16, u16)) -> bool,
) -> (u16, u16) {
    let mut dx = i32::from(from.0) - i32::from(threat.0);
    let dy = i32::from(from.1) - i32::from(threat.1);
    if dx == 0 && dy == 0 {
        dx = 1;
    }
    let dirs = [
        (dx, dy),
        (dx - dy, dx + dy),
        (dx + dy, dy - dx),
        (-dy, dx),
        (dy, -dx),
    ];
    let want = i32::from(standoff.max(1));
    for step in (1..=want).rev() {
        for &(vx, vy) in &dirs {
            let span = vx.abs().max(vy.abs());
            if span == 0 {
                continue;
            }
            let cx = i32::from(from.0) + (vx * step) / span;
            let cy = i32::from(from.1) + (vy * step) / span;
            let (Ok(tx), Ok(ty)) = (u16::try_from(cx), u16::try_from(cy)) else {
                continue;
            };
            if (tx, ty) == from {
                continue;
            }
            if bounds.is_some_and(|b| !b.contains_geometry_packed(i32::from(tx), i32::from(ty))) {
                continue;
            }
            if is_passable((tx, ty)) {
                return (tx, ty);
            }
        }
    }
    from
}

/// Evaluates whether `attacker_id` has an offensive weapon capable of hitting
/// `target_id` (matching native weapon selection, AA/AG altitude rules, warhead
/// `Verses`, and explicit `Range=-2` infinite handling).
#[allow(clippy::too_many_arguments)]
fn weapon_reach_against(
    rules: &RuleSet,
    entities: &EntityStore,
    terrain_objects: &crate::sim::terrain_object::TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    alliances: &crate::sim::house_diplomacy::HouseAlliances,
    interner: &StringInterner,
    binary_frame: u32,
    attacker_id: u64,
    target_id: u64,
    world: Option<&crate::sim::combat::phobos_multiweapon::WeaponSelectionWorld<'_>>,
) -> Option<WeaponReach> {
    let attacker = entities.get(attacker_id)?;
    let attacker_obj = interner.object_type(attacker.type_ref(), rules)?;
    let (target, target_status) = entities.get_with_status(target_id)?;
    let target_obj = interner.object_type(target.type_ref(), rules)?;
    let cells = terrain.map(NativeCellQuery::isolated);
    let mission = entities.mission(attacker_id).unwrap_or_default();
    let (_, selected) =
        crate::sim::combat::phobos_multiweapon::select_weapon_against_in_query_with_world(
            rules,
            attacker,
            attacker_obj,
            &combat_weapon::attacker_facts_with_gattling_stage(
                attacker,
                mission,
                attacker_obj,
                entities.gattling(attacker_id).stage(),
            ),
            Some(&TargetKind::Entity(target_id)),
            entities,
            terrain_objects,
            overlays,
            binary_frame,
            interner,
            cells.as_ref(),
            Some(alliances),
            world,
        )?;
    let weapon = selected?.weapon;
    let target_layer = if target.category().is_foot() {
        entity_layer(target, target_status, terrain, Some((rules, interner)))
    } else {
        DisplayLayer::GROUND
    };
    if target_layer == DisplayLayer::UNDERGROUND {
        return None;
    }
    let target_in_air = target_layer != DisplayLayer::GROUND;
    let (aa, ag) = rules
        .weapon_projectile(weapon)
        .map_or((false, true), |proj| (proj.aa, proj.ag));
    if (target_in_air && !aa) || (!target_in_air && !ag) {
        return None;
    }
    let warhead = rules.weapon_warhead(weapon);
    let armor = warhead.map_or_else(
        || target_obj.armor_id(),
        |wh| crate::sim::shield::warhead_armor_for_target(interner, rules, target, wh),
    );
    if combat_weapon::verses_is_zero(warhead, armor) {
        return None;
    }
    let offensive = weapon.damage > 0
        || warhead.is_some_and(|wh| {
            wh.mind_control || wh.temporal || wh.parasite || wh.ivan_bomb || wh.psychedelic
        });
    if !offensive {
        return None;
    }
    let max_range_leptons = if weapon.range_leptons == INFINITE_RANGE_LEPTONS {
        i64::MAX
    } else if weapon.range_leptons <= 0 {
        return None;
    } else {
        i64::from(weapon.range_leptons)
    };
    let min_range_leptons = i64::from(weapon.minimum_range_leptons.max(0));
    Some(WeaponReach {
        min_range_leptons,
        max_range_leptons,
    })
}

/// Whether `cell` is passable for a unit with `movement_zone` on `terrain`.
fn cell_is_passable(
    terrain: Option<&ResolvedTerrainGrid>,
    movement_zone: MovementZone,
    cell: (u16, u16),
) -> bool {
    if movement_zone == MovementZone::Fly {
        return true;
    }
    let Some(grid) = terrain else {
        return true;
    };
    let Some(data) = grid.cell(cell.0, cell.1) else {
        return false;
    };
    !data.outside_playfield && is_passable_for_zone(data.zone_type, movement_zone)
}

/// Query callbacks decoupled from `Simulation` so unit tests can exercise every
/// routine branch deterministically without constructing a full world.
trait RoutineOracle {
    /// Whether `threat_id` is visible (not shrouded/cloaked/disguised) and can
    /// damage the routine actor.
    fn threat_can_damage_actor(&mut self, threat_id: u64) -> bool;
    /// Weapon reach if `threat_id` is visible and the routine actor can engage it.
    fn actor_reach_against(&mut self, threat_id: u64) -> Option<WeaponReach>;
    /// Whether `cell` is passable for the routine actor's movement zone.
    fn is_passable(&mut self, cell: (u16, u16)) -> bool;
}

/// Runs one pure step of `kind`, mutating `phase` and returning the next action.
fn step_routine(
    kind: RoutineKind,
    house: u32,
    actor: &ObjectSnapshot,
    grid: &ThreatGrid,
    phase: &mut RoutinePhase,
    params: &RoutineParams,
    candidates: &mut Vec<ThreatHit>,
    oracle: &mut impl RoutineOracle,
) -> RoutineStep {
    match kind {
        RoutineKind::Retreat => step_retreat(house, actor, grid, phase, params, oracle),
        RoutineKind::Kite => step_kite(house, actor, grid, phase, params, oracle),
        RoutineKind::SpyApproach => step_spy_approach(house, actor, grid, phase, params, oracle),
        RoutineKind::AirSplit => {
            step_air_split(house, actor, grid, phase, params, candidates, oracle)
        }
    }
}

fn step_retreat(
    house: u32,
    actor: &ObjectSnapshot,
    grid: &ThreatGrid,
    phase: &mut RoutinePhase,
    params: &RoutineParams,
    oracle: &mut impl RoutineOracle,
) -> RoutineStep {
    if actor.is_structure {
        return RoutineStep::Fallback;
    }
    if params.health_floor > 0 && actor.health_permille() > params.health_floor {
        return RoutineStep::Done;
    }
    if let Some(post) = phase.post {
        if close_enough(actor.world, post, actor.close_enough_leptons) {
            if params.health_floor == 0 {
                return RoutineStep::Done;
            }
            phase.stage = RoutineStage::Regroup;
            phase.stalls = 0;
            return RoutineStep::Wait(params.hold_frames.max(1));
        }
        phase.stage = RoutineStage::Withdraw;
        return RoutineStep::Goal(RoutineGoal::Move(post.0, post.1));
    }
    let Some((threat, ())) = grid.nearest_with(
        house,
        actor.cell,
        actor.world,
        params.radius_cells,
        None,
        |id| oracle.threat_can_damage_actor(id).then_some(()),
    ) else {
        return if params.health_floor == 0 {
            RoutineStep::Done
        } else {
            RoutineStep::Fallback
        };
    };
    let dest = step_away(
        actor.cell,
        threat.cell,
        params.standoff_cells,
        actor.bounds,
        |c| oracle.is_passable(c),
    );
    if dest == actor.cell {
        return RoutineStep::Fallback;
    }
    phase.stage = RoutineStage::Withdraw;
    phase.target = Some(threat.entity_id);
    RoutineStep::Goal(RoutineGoal::Move(dest.0, dest.1))
}

fn step_kite(
    house: u32,
    actor: &ObjectSnapshot,
    grid: &ThreatGrid,
    phase: &mut RoutinePhase,
    params: &RoutineParams,
    oracle: &mut impl RoutineOracle,
) -> RoutineStep {
    if actor.is_structure || actor.is_aircraft {
        return RoutineStep::Fallback;
    }
    if params.health_floor > 0 && actor.health_permille() <= params.health_floor {
        if let Some(post) = phase.post
            && !close_enough(actor.world, post, actor.close_enough_leptons)
        {
            phase.stage = RoutineStage::Withdraw;
            return RoutineStep::Goal(RoutineGoal::Move(post.0, post.1));
        }
        let threat = grid
            .nearest_with(
                house,
                actor.cell,
                actor.world,
                params.radius_cells,
                None,
                |id| oracle.threat_can_damage_actor(id).then_some(()),
            )
            .or_else(|| {
                grid.nearest_with(
                    house,
                    actor.cell,
                    actor.world,
                    params.radius_cells,
                    None,
                    |id| oracle.actor_reach_against(id).map(|_| ()),
                )
            });
        let Some((threat, ())) = threat else {
            return RoutineStep::Fallback;
        };
        let dest = step_away(
            actor.cell,
            threat.cell,
            params.standoff_cells,
            actor.bounds,
            |c| oracle.is_passable(c),
        );
        if dest == actor.cell {
            return RoutineStep::Fallback;
        }
        phase.stage = RoutineStage::Withdraw;
        phase.target = Some(threat.entity_id);
        return RoutineStep::Goal(RoutineGoal::Move(dest.0, dest.1));
    }

    // Prefer threats that can actually shoot back; fall back to any engageable
    // hostile within scan radius if none can damage the actor.
    let target = grid
        .nearest_with(
            house,
            actor.cell,
            actor.world,
            params.radius_cells,
            None,
            |id| {
                let reach = oracle.actor_reach_against(id)?;
                oracle.threat_can_damage_actor(id).then_some(reach)
            },
        )
        .or_else(|| {
            grid.nearest_with(
                house,
                actor.cell,
                actor.world,
                params.radius_cells,
                None,
                |id| oracle.actor_reach_against(id),
            )
        });
    let Some((threat, reach)) = target else {
        return RoutineStep::Fallback;
    };

    phase.target = Some(threat.entity_id);

    // Inside weapon MinimumRange: must step back before firing is possible.
    if inside_min_range_leptons(threat.dist_sq, reach.min_range_leptons) {
        let min_cells = ((reach.min_range_leptons + i64::from(LEPTONS_PER_CELL_I32) - 1)
            / i64::from(LEPTONS_PER_CELL_I32))
        .clamp(1, i64::from(MAX_ROUTINE_RADIUS_CELLS)) as u16;
        let escape_cells = min_cells.max(params.standoff_cells);
        let dest = step_away(actor.cell, threat.cell, escape_cells, actor.bounds, |c| {
            oracle.is_passable(c)
        });
        if dest == actor.cell {
            return RoutineStep::Fallback;
        }
        phase.stage = RoutineStage::Withdraw;
        return RoutineStep::Goal(RoutineGoal::Move(dest.0, dest.1));
    }

    if within_range_leptons(threat.dist_sq, reach.max_range_leptons) {
        let standoff_lep = i64::from(params.standoff_cells) * i64::from(LEPTONS_PER_CELL_I32);
        if !actor.weapon_ready() && threat.dist_sq < standoff_lep * standoff_lep {
            let dest = step_away(
                actor.cell,
                threat.cell,
                params.standoff_cells,
                actor.bounds,
                |c| oracle.is_passable(c),
            );
            if dest != actor.cell {
                phase.stage = RoutineStage::Reload;
                return RoutineStep::Goal(RoutineGoal::Move(dest.0, dest.1));
            }
        }
        phase.stage = RoutineStage::Engage;
        return RoutineStep::Goal(RoutineGoal::Attack(threat.entity_id));
    }

    phase.stage = RoutineStage::Engage;
    RoutineStep::Goal(RoutineGoal::AttackMove(threat.cell.0, threat.cell.1))
}

fn step_spy_approach(
    house: u32,
    actor: &ObjectSnapshot,
    grid: &ThreatGrid,
    phase: &mut RoutinePhase,
    params: &RoutineParams,
    oracle: &mut impl RoutineOracle,
) -> RoutineStep {
    if actor.is_structure || actor.is_aircraft {
        return RoutineStep::Fallback;
    }
    let Some(target) = phase.target else {
        return RoutineStep::Fallback;
    };
    match actor.target_status {
        TargetStatus::OwnedBySelf => return RoutineStep::Done,
        TargetStatus::GoneOrFriendly | TargetStatus::Unused => return RoutineStep::Fallback,
        TargetStatus::Eligible => {}
    }

    // Evade armed hostiles (excluding the target building) within standoff.
    if let Some((threat, ())) = grid.nearest_with(
        house,
        actor.cell,
        actor.world,
        params.standoff_cells,
        Some(target),
        |id| oracle.threat_can_damage_actor(id).then_some(()),
    ) {
        let avoid_count = if phase.stage == RoutineStage::Avoid {
            phase.stalls.saturating_add(1)
        } else {
            1
        };
        if avoid_count > MAX_AVOID_CYCLES {
            return RoutineStep::Fallback;
        }
        phase.stage = RoutineStage::Avoid;
        phase.stalls = avoid_count;
        let dest = step_away(
            actor.cell,
            threat.cell,
            params.standoff_cells,
            actor.bounds,
            |c| oracle.is_passable(c),
        );
        if dest != actor.cell {
            return RoutineStep::Goal(RoutineGoal::Move(dest.0, dest.1));
        }
        return RoutineStep::Wait(params.hold_frames.max(1));
    }

    if phase.stage == RoutineStage::Avoid {
        phase.stalls = 0;
        phase.last_goal = None;
    }
    phase.stage = RoutineStage::Engage;
    RoutineStep::Goal(RoutineGoal::Capture(target))
}

fn step_air_split(
    house: u32,
    actor: &ObjectSnapshot,
    grid: &ThreatGrid,
    phase: &mut RoutinePhase,
    params: &RoutineParams,
    candidates: &mut Vec<ThreatHit>,
    oracle: &mut impl RoutineOracle,
) -> RoutineStep {
    if !actor.is_aircraft {
        return RoutineStep::Fallback;
    }
    // Rotate to the next target only after ordnance was actually expended,
    // including single-ammo aircraft that drop straight to 0 / Reload.
    if phase.last_ammo > 0 && actor.ammo_current < phase.last_ammo {
        phase.wave = phase.wave.wrapping_add(1);
        phase.target = None;
        phase.last_goal = None;
    }

    // Wait without interrupting reloading, docking, or empty-ammo return runs.
    if actor.aircraft_reloading_or_empty() {
        phase.last_ammo = actor.ammo_current;
        phase.stage = RoutineStage::Reload;
        return RoutineStep::Wait(params.hold_frames.max(1));
    }
    phase.last_ammo = actor.ammo_current;

    grid.collect_by_id(
        house,
        actor.cell,
        actor.world,
        params.radius_cells,
        candidates,
        |id| oracle.actor_reach_against(id).is_some(),
    );
    if candidates.is_empty() {
        return RoutineStep::Fallback;
    }

    // Keep pressing the assigned target while it remains valid & engageable.
    let chosen = if let Some(current) = phase.target
        && candidates.iter().any(|c| c.entity_id == current)
    {
        current
    } else {
        let pick = (phase.wave as usize) % candidates.len();
        candidates[pick].entity_id
    };
    phase.stage = RoutineStage::Engage;
    phase.target = Some(chosen);
    RoutineStep::Goal(RoutineGoal::Attack(chosen))
}

/// Live oracle backed by immutable `Simulation` references and the per-frame
/// visibility/disguise cache.
struct SimRoutineOracle<'a> {
    sim: &'a Simulation,
    rules: &'a RuleSet,
    actor_id: u64,
    actor_owner: InternedId,
    actor_house: u32,
    actor_detect_disguise: bool,
    actor_movement_zone: MovementZone,
    has_sight_map: bool,
    binary_frame: u32,
    seen_cache: &'a mut HashMap<(u32, bool, u64), bool>,
}

impl SimRoutineOracle<'_> {
    fn is_seen(&mut self, candidate_id: u64) -> bool {
        let key = (self.actor_house, self.actor_detect_disguise, candidate_id);
        if let Some(&cached) = self.seen_cache.get(&key) {
            return cached;
        }
        let visible = self
            .sim
            .substrate
            .entities
            .get_with_status(candidate_id)
            .is_some_and(|(entity, status)| {
                let seen = if self.has_sight_map {
                    crate::sim::world::object_seen_by(
                        &self.sim.interner,
                        &self.sim.session,
                        &self.sim.houses,
                        self.sim.fog.simulation_sight(self.actor_owner),
                        &self.sim.house_alliances,
                        self.sim.map.resolved_terrain.as_ref(),
                        self.rules,
                        entity,
                        self.sim.substrate.entities.cloak(candidate_id),
                        status,
                    )
                } else {
                    crate::sim::world::object_visible_on_known_cell(
                        &self.sim.interner,
                        &self.sim.session,
                        &self.sim.fog,
                        &self.sim.house_alliances,
                        entity,
                        self.sim.substrate.entities.cloak(candidate_id),
                        self.rules,
                        self.actor_owner,
                    )
                };
                if !seen {
                    return false;
                }
                let disguised = entity.is_disguised_to(
                    self.actor_owner,
                    Some(&self.sim.fog),
                    Some(&self.sim.house_alliances),
                    &self.sim.interner,
                );
                let blink = entity
                    .disguise_state()
                    .map_or(0, |d| d.blink_remaining(self.binary_frame));
                matches!(
                    disguise_rejects_candidate(disguised, self.actor_detect_disguise, blink, true),
                    DisguiseGateOutcome::Accept
                )
            });
        self.seen_cache.insert(key, visible);
        visible
    }
}

impl RoutineOracle for SimRoutineOracle<'_> {
    fn threat_can_damage_actor(&mut self, threat_id: u64) -> bool {
        if !self.is_seen(threat_id) {
            return false;
        }
        let world = crate::sim::combat::phobos_multiweapon::WeaponSelectionWorld {
            houses: &self.sim.houses,
            bombs: &self.sim.bombs,
            occupancy: Some(&self.sim.substrate.occupancy),
        };
        weapon_reach_against(
            self.rules,
            &self.sim.substrate.entities,
            &self.sim.terrain_objects,
            self.sim.map.resolved_terrain.as_ref(),
            self.sim.map.overlay_grid.as_ref(),
            &self.sim.house_alliances,
            &self.sim.interner,
            self.binary_frame,
            threat_id,
            self.actor_id,
            Some(&world),
        )
        .is_some()
    }

    fn actor_reach_against(&mut self, threat_id: u64) -> Option<WeaponReach> {
        if !self.is_seen(threat_id) {
            return None;
        }
        let world = crate::sim::combat::phobos_multiweapon::WeaponSelectionWorld {
            houses: &self.sim.houses,
            bombs: &self.sim.bombs,
            occupancy: Some(&self.sim.substrate.occupancy),
        };
        weapon_reach_against(
            self.rules,
            &self.sim.substrate.entities,
            &self.sim.terrain_objects,
            self.sim.map.resolved_terrain.as_ref(),
            self.sim.map.overlay_grid.as_ref(),
            &self.sim.house_alliances,
            &self.sim.interner,
            self.binary_frame,
            self.actor_id,
            threat_id,
            Some(&world),
        )
    }

    fn is_passable(&mut self, cell: (u16, u16)) -> bool {
        cell_is_passable(
            self.sim.map.resolved_terrain.as_ref(),
            self.actor_movement_zone,
            cell,
        )
    }
}

/// Checks live entity and house eligibility for an attached routine.
fn routine_entity_is_eligible(
    entities: &EntityStore,
    houses: &Houses,
    object_id: u64,
    expected_house: u32,
) -> bool {
    entities
        .get_with_status(object_id)
        .is_some_and(|(entity, status)| {
            status.is_object_alive()
                && !status.in_limbo()
                && houses.index_of(entity.owner()) == Some(expected_house as usize)
                && houses.get(&entity.owner()).is_some_and(|house| {
                    !house.is_human() && !house.player_control() && !house.is_defeated()
                })
                && entities.health(object_id).is_some_and(|h| h.current() > 0)
        })
}

impl Simulation {
    /// Steps every due engine-side micro routine once per frame, dispatching
    /// emitted goals through the house-order command receiver.
    pub fn step_ext_module_routines(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        if self.ext_modules.held().routines().is_empty() {
            return;
        }
        // Take reusable scratch buffers without heap allocation; always
        // restored before returning.
        let mut scratch = self.ext_modules.take_routine_scratch();
        scratch.detach.clear();
        scratch.due.clear();
        scratch.actions.clear();

        {
            let entities = &self.substrate.entities;
            let houses = &self.houses;
            self.ext_modules.held_mut().tick_and_collect_due_routines(
                |object_id, expected_house| {
                    routine_entity_is_eligible(entities, houses, object_id, expected_house)
                },
                &mut scratch.due,
                &mut scratch.detach,
            );
        }
        if scratch.due.is_empty() {
            self.ext_modules.restore_routine_scratch(scratch);
            return;
        }

        scratch.grid.rebuild(
            &self.substrate.entities,
            &self.houses,
            &self.interner,
            &self.house_alliances,
        );
        scratch.seen_cache.clear();
        let binary_frame = self.session.binary_frame();
        let now_frame = binary_frame as i32;
        let bounds = self.playfield_bounds();
        let close_enough_leptons = rules.general.close_enough;

        for idx in 0..scratch.due.len() {
            let object_id = scratch.due[idx];
            let Some((kind, generation, house, params, mut phase)) = self
                .ext_modules
                .held()
                .routines()
                .get(&object_id)
                .map(|r| (r.kind, r.generation, r.house, r.params, r.phase))
            else {
                continue;
            };
            let Some(&owner) = self.houses.order().get(house as usize) else {
                scratch.detach.push(object_id);
                continue;
            };
            let (snapshot, actor_detect_disguise, actor_movement_zone) = {
                let Some((entity, _)) = self.substrate.entities.get_with_status(object_id) else {
                    scratch.detach.push(object_id);
                    continue;
                };
                let Some(object) = self.object_type(entity.type_ref(), rules) else {
                    scratch.detach.push(object_id);
                    continue;
                };
                let health = self
                    .substrate
                    .entities
                    .health(object_id)
                    .map_or(0, |h| h.current());
                let rearm_frames_left = self
                    .substrate
                    .entities
                    .rearm_timer(object_id)
                    .map_or(0, |timer| timer.remaining(now_frame));
                let (ammo_current, ammo_max) =
                    entity.ammo().map_or((-1, -1), |a| (a.current(), a.max()));
                let mission = self
                    .substrate
                    .entities
                    .mission(object_id)
                    .and_then(|m| m.queued().known().or_else(|| m.current().known()));
                let attack_target = match self.substrate.entities.attack_target_of(object_id) {
                    Some(TargetKind::Entity(id)) => Some(id),
                    _ => None,
                };
                let target_status = if kind == RoutineKind::SpyApproach {
                    match phase.target {
                        None => TargetStatus::GoneOrFriendly,
                        Some(target_id) => match self.substrate.entities.get_with_status(target_id)
                        {
                            Some((target, status))
                                if status.is_object_alive() && !status.in_limbo() =>
                            {
                                if target.owner() == owner {
                                    TargetStatus::OwnedBySelf
                                } else if self
                                    .can_capture_or_infiltrate_building(object_id, target_id, rules)
                                {
                                    TargetStatus::Eligible
                                } else {
                                    TargetStatus::GoneOrFriendly
                                }
                            }
                            _ => TargetStatus::GoneOrFriendly,
                        },
                    }
                } else {
                    TargetStatus::Unused
                };
                let coord = position_world_coord(&entity.position);
                let snap = ObjectSnapshot {
                    cell: (entity.position.rx(), entity.position.ry()),
                    world: (coord.x, coord.y),
                    health,
                    max_health: object.strength,
                    rearm_frames_left,
                    ammo_current,
                    ammo_max,
                    mission,
                    attack_target,
                    is_aircraft: entity.category().is_aircraft(),
                    is_structure: entity.category().is_structure(),
                    close_enough_leptons,
                    bounds,
                    target_status,
                };
                (snap, object.detect_disguise, object.movement_zone)
            };

            let has_sight_map = self.fog.by_owner().contains_key(&owner);
            let step = {
                let mut oracle = SimRoutineOracle {
                    sim: self,
                    rules,
                    actor_id: object_id,
                    actor_owner: owner,
                    actor_house: house,
                    actor_detect_disguise,
                    actor_movement_zone,
                    has_sight_map,
                    binary_frame,
                    seen_cache: &mut scratch.seen_cache,
                };
                step_routine(
                    kind,
                    house,
                    &snapshot,
                    &scratch.grid,
                    &mut phase,
                    &params,
                    &mut scratch.candidates,
                    &mut oracle,
                )
            };

            let cadence_wait = params.hold_frames.saturating_sub(1);
            let mut should_detach = false;
            match step {
                RoutineStep::Goal(goal) => {
                    let last = goal.as_last_goal();
                    let is_move_like = matches!(
                        last,
                        RoutineLastGoal::Move(_, _)
                            | RoutineLastGoal::AttackMove(_, _)
                            | RoutineLastGoal::Capture(_)
                    );
                    let same_active =
                        phase.last_goal == Some(last) && snapshot.matches_active_goal(last);
                    if same_active {
                        if is_move_like {
                            if phase.last_cell == Some(snapshot.cell) {
                                phase.stalls = phase.stalls.saturating_add(1);
                                if phase.stalls >= MAX_STALL_CYCLES {
                                    should_detach = true;
                                }
                            } else {
                                phase.last_cell = Some(snapshot.cell);
                                if phase.stage != RoutineStage::Avoid {
                                    phase.stalls = 0;
                                }
                            }
                        }
                        if !should_detach {
                            phase.wait = cadence_wait;
                        }
                    } else {
                        if phase.last_goal != Some(last) && phase.stage != RoutineStage::Avoid {
                            phase.stalls = 0;
                        } else if is_move_like && phase.last_cell == Some(snapshot.cell) {
                            phase.stalls = phase.stalls.saturating_add(1);
                            if phase.stalls >= MAX_STALL_CYCLES {
                                should_detach = true;
                            }
                        }
                        phase.last_goal = Some(last);
                        phase.last_cell = Some(snapshot.cell);
                        if !should_detach {
                            scratch.actions.push(PendingRoutineAction {
                                object_id,
                                owner,
                                expected_generation: generation,
                                expected_house: house,
                                command: goal.into_command(object_id),
                                hold_frames: params.hold_frames.max(1),
                            });
                        }
                    }
                }
                RoutineStep::Wait(frames) => {
                    phase.wait = frames.saturating_sub(1);
                }
                RoutineStep::Done | RoutineStep::Fallback => {
                    should_detach = true;
                }
            }

            if should_detach {
                scratch.detach.push(object_id);
            } else {
                self.ext_modules
                    .held_mut()
                    .update_routine_phase(object_id, phase);
            }
        }
        for object_id in scratch.detach.drain(..) {
            self.ext_modules.held_mut().remove_routine(object_id);
        }

        for idx in 0..scratch.actions.len() {
            let PendingRoutineAction {
                object_id,
                owner,
                expected_generation,
                expected_house,
                command,
                hold_frames,
            } = scratch.actions[idx].clone();
            // Re-verify before dispatch in case an earlier synchronous
            // `Commanded`/`OrderRefused` trigger detached, replaced, or
            // invalidated this routine mid-loop.
            let still_matches = self
                .ext_modules
                .held()
                .routines()
                .get(&object_id)
                .is_some_and(|r| r.generation == expected_generation)
                && routine_entity_is_eligible(
                    &self.substrate.entities,
                    &self.houses,
                    object_id,
                    expected_house,
                );
            if !still_matches {
                continue;
            }
            let applied =
                self.apply_routine_command(owner, command, rules, overlay_registry, frame_effects);
            self.ext_modules.held_mut().record_routine_command_outcome(
                object_id,
                expected_generation,
                applied,
                hold_frames,
                MAX_ROUTINE_REFUSALS,
            );
        }

        self.ext_modules.restore_routine_scratch(scratch);
    }
}

impl Clone for PendingRoutineAction {
    fn clone(&self) -> Self {
        Self {
            object_id: self.object_id,
            owner: self.owner,
            expected_generation: self.expected_generation,
            expected_house: self.expected_house,
            command: self.command.clone(),
            hold_frames: self.hold_frames,
        }
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;

    fn cell_center(c: (u16, u16)) -> (i32, i32) {
        let half = LEPTONS_PER_CELL_I32 / 2;
        (
            i32::from(c.0) * LEPTONS_PER_CELL_I32 + half,
            i32::from(c.1) * LEPTONS_PER_CELL_I32 + half,
        )
    }

    fn grid_with(
        house_count: usize,
        hostiles: &[(usize, usize)],
        raw: &[(u64, u32, (u16, u16))],
    ) -> ThreatGrid {
        let mut hostile = vec![false; house_count * house_count];
        for &(a, b) in hostiles {
            hostile[a * house_count + b] = true;
        }
        let max_rx = raw
            .iter()
            .map(|(_, _, (x, _))| usize::from(*x))
            .max()
            .unwrap_or(0);
        let max_ry = raw
            .iter()
            .map(|(_, _, (_, y))| usize::from(*y))
            .max()
            .unwrap_or(0);
        let width_buckets = (max_rx >> BUCKET_SHIFT) + 1;
        let height_buckets = (max_ry >> BUCKET_SHIFT) + 1;
        let bucket_count = width_buckets * height_buckets;
        let mut offsets = vec![0u32; bucket_count + 1];
        for &(_, _, (x, y)) in raw {
            let b =
                (usize::from(y) >> BUCKET_SHIFT) * width_buckets + (usize::from(x) >> BUCKET_SHIFT);
            offsets[b + 1] += 1;
        }
        for i in 0..bucket_count {
            offsets[i + 1] += offsets[i];
        }
        let mut write = offsets[..bucket_count].to_vec();
        let mut entries = vec![
            ThreatEntry {
                entity_id: 0,
                owner: 0,
                cell: (0, 0),
                world: (0, 0),
            };
            raw.len()
        ];
        for &(entity_id, owner, cell) in raw {
            let b = (usize::from(cell.1) >> BUCKET_SHIFT) * width_buckets
                + (usize::from(cell.0) >> BUCKET_SHIFT);
            let slot = write[b] as usize;
            write[b] += 1;
            entries[slot] = ThreatEntry {
                entity_id,
                owner,
                cell,
                world: cell_center(cell),
            };
        }
        for b in 0..bucket_count {
            let s = offsets[b] as usize;
            let e = offsets[b + 1] as usize;
            entries[s..e].sort_unstable_by_key(|x| x.entity_id);
        }
        ThreatGrid {
            width_buckets,
            height_buckets,
            offsets,
            write_cursor: Vec::new(),
            entries,
            house_count,
            hostile,
        }
    }

    struct StubOracle {
        reach: Option<WeaponReach>,
        threats_can_damage: Vec<u64>,
        invisible: Vec<u64>,
        blocked_cells: Vec<(u16, u16)>,
    }

    impl Default for StubOracle {
        fn default() -> Self {
            Self {
                reach: Some(WeaponReach {
                    min_range_leptons: 0,
                    max_range_leptons: 5 * i64::from(LEPTONS_PER_CELL_I32),
                }),
                threats_can_damage: Vec::new(),
                invisible: Vec::new(),
                blocked_cells: Vec::new(),
            }
        }
    }

    impl RoutineOracle for StubOracle {
        fn threat_can_damage_actor(&mut self, threat_id: u64) -> bool {
            !self.invisible.contains(&threat_id)
                && (self.threats_can_damage.is_empty()
                    || self.threats_can_damage.contains(&threat_id))
        }

        fn actor_reach_against(&mut self, threat_id: u64) -> Option<WeaponReach> {
            if self.invisible.contains(&threat_id) {
                return None;
            }
            self.reach
        }

        fn is_passable(&mut self, cell: (u16, u16)) -> bool {
            !self.blocked_cells.contains(&cell)
        }
    }

    fn base_actor(cell: (u16, u16)) -> ObjectSnapshot {
        ObjectSnapshot {
            cell,
            world: cell_center(cell),
            health: 100,
            max_health: 100,
            rearm_frames_left: 0,
            ammo_current: -1,
            ammo_max: -1,
            mission: None,
            attack_target: None,
            is_aircraft: false,
            is_structure: false,
            close_enough_leptons: 256,
            bounds: Some(crate::sim::arena_fixture::OPEN_PLAYFIELD),
            target_status: TargetStatus::Unused,
        }
    }

    #[test]
    fn threat_grid_ring_search_matches_full_scan_and_breaks_ties_by_id() {
        let grid = grid_with(
            3,
            &[(0, 1)],
            &[
                (50, 2, (10, 10)), // allied/non-hostile
                (42, 1, (14, 10)), // dist 4 cells
                (17, 1, (6, 10)),  // dist 4 cells, lower ID wins
                (9, 1, (22, 10)),  // dist 12 cells (outside radius 8)
                (5, 1, (11, 10)),  // dist 1 cell, filtered out as invisible
            ],
        );
        let hit = grid
            .nearest_with(0, (10, 10), cell_center((10, 10)), 8, None, |id| {
                (id != 5).then_some(())
            })
            .expect("should find enemy 17");
        assert_eq!(hit.0.entity_id, 17);
        assert_eq!(hit.0.dist_sq, (4 * i64::from(LEPTONS_PER_CELL_I32)).pow(2));
    }

    #[test]
    fn step_away_respects_playfield_bounds_and_skips_impassable_cells() {
        let bounds = crate::sim::arena_fixture::OPEN_PLAYFIELD;
        // Primary ray (east) is blocked at distance 3; must detour deterministically.
        let dest = step_away((30, 30), (28, 30), 3, Some(bounds), |c| c != (33, 30));
        assert_ne!(dest, (33, 30));
        assert_ne!(dest, (30, 30));
        assert!(bounds.contains_geometry_packed(i32::from(dest.0), i32::from(dest.1)));
    }

    #[test]
    fn close_enough_uses_squared_leptons_not_chebyshev() {
        assert!(close_enough(cell_center((10, 10)), (11, 10), 256));
        assert!(!close_enough(cell_center((10, 10)), (11, 11), 256));
    }

    #[test]
    fn retreat_pulls_back_to_post_and_supports_unconditional_floor_zero() {
        let grid = grid_with(2, &[(0, 1)], &[(10, 1, (12, 10))]);
        let mut oracle = StubOracle::default();
        let mut cands = Vec::new();
        let params = RoutineParams {
            health_floor: 250,
            standoff_cells: 3,
            radius_cells: 8,
            hold_frames: 10,
        };
        let mut phase = RoutinePhase {
            post: Some((4, 10)),
            ..Default::default()
        };
        let mut hurt = base_actor((10, 10));
        hurt.health = 20;
        assert_eq!(
            step_routine(
                RoutineKind::Retreat,
                0,
                &hurt,
                &grid,
                &mut phase,
                &params,
                &mut cands,
                &mut oracle
            ),
            RoutineStep::Goal(RoutineGoal::Move(4, 10))
        );
        // Healthy unit finishes immediately when floor > 0.
        hurt.health = 80;
        assert_eq!(
            step_routine(
                RoutineKind::Retreat,
                0,
                &hurt,
                &grid,
                &mut phase,
                &params,
                &mut cands,
                &mut oracle
            ),
            RoutineStep::Done
        );
        // Unconditional retreat (health_floor == 0 / arg = -1) moves healthy unit to post,
        // then finishes Done upon arrival.
        let uncond = RoutineParams {
            health_floor: 0,
            ..params
        };
        assert_eq!(
            step_routine(
                RoutineKind::Retreat,
                0,
                &hurt,
                &grid,
                &mut phase,
                &uncond,
                &mut cands,
                &mut oracle
            ),
            RoutineStep::Goal(RoutineGoal::Move(4, 10))
        );
        let at_post = base_actor((4, 10));
        assert_eq!(
            step_routine(
                RoutineKind::Retreat,
                0,
                &at_post,
                &grid,
                &mut phase,
                &uncond,
                &mut cands,
                &mut oracle
            ),
            RoutineStep::Done
        );
    }

    #[test]
    fn kite_respects_minimum_range_exact_diagonal_range_and_infinite_range() {
        let grid = grid_with(2, &[(0, 1)], &[(10, 1, (11, 10))]);
        let params = RoutineParams {
            health_floor: 250,
            standoff_cells: 2,
            radius_cells: 10,
            hold_frames: 10,
        };
        let mut phase = RoutinePhase::default();
        let mut cands = Vec::new();
        let actor = base_actor((10, 10));

        // Enemy 1 cell away with MinimumRange=3 cells -> must step back (Withdraw).
        let mut oracle = StubOracle {
            reach: Some(WeaponReach {
                min_range_leptons: 3 * i64::from(LEPTONS_PER_CELL_I32),
                max_range_leptons: 7 * i64::from(LEPTONS_PER_CELL_I32),
            }),
            ..Default::default()
        };
        let step = step_routine(
            RoutineKind::Kite,
            0,
            &actor,
            &grid,
            &mut phase,
            &params,
            &mut cands,
            &mut oracle,
        );
        assert!(matches!(step, RoutineStep::Goal(RoutineGoal::Move(x, 10)) if x < 10));
        assert_eq!(phase.stage, RoutineStage::Withdraw);

        // Diagonal distance (4, 4) is ~5.66 cells > Range 5 -> AttackMove, NOT Attack.
        let diag_grid = grid_with(2, &[(0, 1)], &[(10, 1, (14, 14))]);
        let mut range5 = StubOracle::default();
        assert_eq!(
            step_routine(
                RoutineKind::Kite,
                0,
                &actor,
                &diag_grid,
                &mut phase,
                &params,
                &mut cands,
                &mut range5
            ),
            RoutineStep::Goal(RoutineGoal::AttackMove(14, 14))
        );

        // Infinite range (Range=-2 -> i64::MAX) engages directly at diagonal distance.
        let mut inf = StubOracle {
            reach: Some(WeaponReach {
                min_range_leptons: 0,
                max_range_leptons: i64::MAX,
            }),
            ..Default::default()
        };
        assert_eq!(
            step_routine(
                RoutineKind::Kite,
                0,
                &actor,
                &diag_grid,
                &mut phase,
                &params,
                &mut cands,
                &mut inf
            ),
            RoutineStep::Goal(RoutineGoal::Attack(10))
        );
    }

    #[test]
    fn spy_approach_steps_away_from_armed_patrol_caps_avoids_and_captures_when_clear() {
        let target_building = 200u64;
        let armed_patrol = 99u64;
        let unarmed_building = 101u64;
        let grid = grid_with(
            2,
            &[(0, 1)],
            &[
                (target_building, 1, (11, 10)),
                (unarmed_building, 1, (10, 11)),
                (armed_patrol, 1, (12, 10)),
            ],
        );
        let params = RoutineParams {
            standoff_cells: 3,
            hold_frames: 6,
            ..Default::default()
        };
        let mut phase = RoutinePhase {
            target: Some(target_building),
            ..Default::default()
        };
        let mut spy = base_actor((10, 10));
        spy.target_status = TargetStatus::Eligible;
        let mut cands = Vec::new();

        // Only armed_patrol can damage the spy -> actively steps back away from patrol.
        let mut oracle = StubOracle {
            threats_can_damage: vec![armed_patrol],
            ..Default::default()
        };
        let avoid = step_routine(
            RoutineKind::SpyApproach,
            0,
            &spy,
            &grid,
            &mut phase,
            &params,
            &mut cands,
            &mut oracle,
        );
        assert!(matches!(avoid, RoutineStep::Goal(RoutineGoal::Move(x, 10)) if x < 10));
        assert_eq!(phase.stage, RoutineStage::Avoid);
        assert_eq!(phase.stalls, 1);

        // Exhausting MAX_AVOID_CYCLES falls back instead of stalling forever.
        phase.stalls = MAX_AVOID_CYCLES;
        assert_eq!(
            step_routine(
                RoutineKind::SpyApproach,
                0,
                &spy,
                &grid,
                &mut phase,
                &params,
                &mut cands,
                &mut oracle
            ),
            RoutineStep::Fallback
        );

        // Once patrol is gone (only unarmed building + target building remain), captures!
        phase.stalls = 0;
        oracle.invisible.push(armed_patrol);
        assert_eq!(
            step_routine(
                RoutineKind::SpyApproach,
                0,
                &spy,
                &grid,
                &mut phase,
                &params,
                &mut cands,
                &mut oracle
            ),
            RoutineStep::Goal(RoutineGoal::Capture(target_building))
        );
    }

    #[test]
    fn air_split_spreads_targets_by_wave_waits_when_empty_and_rotates_after_firing() {
        let grid = grid_with(
            2,
            &[(0, 1)],
            &[(30, 1, (12, 10)), (10, 1, (13, 10)), (20, 1, (14, 10))],
        );
        let mut oracle = StubOracle::default();
        let params = RoutineParams::default();
        let mut cands = Vec::new();

        let mut jet_a = base_actor((10, 10));
        jet_a.is_aircraft = true;
        jet_a.ammo_max = 2;
        jet_a.ammo_current = 2;
        let mut phase_a = RoutinePhase {
            wave: 0,
            last_ammo: 2,
            ..Default::default()
        };
        let mut phase_b = RoutinePhase {
            wave: 1,
            last_ammo: 2,
            ..Default::default()
        };

        // Two jets with different starting waves pick distinct targets (10 vs 20).
        assert_eq!(
            step_routine(
                RoutineKind::AirSplit,
                0,
                &jet_a,
                &grid,
                &mut phase_a,
                &params,
                &mut cands,
                &mut oracle
            ),
            RoutineStep::Goal(RoutineGoal::Attack(10))
        );
        assert_eq!(
            step_routine(
                RoutineKind::AirSplit,
                0,
                &jet_a,
                &grid,
                &mut phase_b,
                &params,
                &mut cands,
                &mut oracle
            ),
            RoutineStep::Goal(RoutineGoal::Attack(20))
        );

        // Without spending ammo, jet_a stays locked onto 10 instead of thrashing.
        assert_eq!(
            step_routine(
                RoutineKind::AirSplit,
                0,
                &jet_a,
                &grid,
                &mut phase_a,
                &params,
                &mut cands,
                &mut oracle
            ),
            RoutineStep::Goal(RoutineGoal::Attack(10))
        );

        // After firing one shot (ammo 2 -> 1), jet_a rotates wave to 20.
        jet_a.ammo_current = 1;
        assert_eq!(
            step_routine(
                RoutineKind::AirSplit,
                0,
                &jet_a,
                &grid,
                &mut phase_a,
                &params,
                &mut cands,
                &mut oracle
            ),
            RoutineStep::Goal(RoutineGoal::Attack(20))
        );

        // At 0 ammo, jet_a waits without overriding its return-to-pad mission.
        jet_a.ammo_current = 0;
        assert_eq!(
            step_routine(
                RoutineKind::AirSplit,
                0,
                &jet_a,
                &grid,
                &mut phase_a,
                &params,
                &mut cands,
                &mut oracle
            ),
            RoutineStep::Wait(params.hold_frames)
        );
    }

    #[test]
    fn air_split_rotates_targets_for_single_ammo_aircraft_across_reload() {
        let grid = grid_with(2, &[(0, 1)], &[(10, 1, (10, 10)), (20, 1, (11, 10))]);
        let mut oracle = StubOracle::default();
        let params = RoutineParams {
            radius_cells: 12,
            hold_frames: 4,
            ..Default::default()
        };
        let mut cands = Vec::new();

        // Single-ammo aircraft (Harrier / Black Eagle): ammo 1 -> 0 (reload) -> 1.
        let mut jet = base_actor((5, 10));
        jet.is_aircraft = true;
        jet.ammo_max = 1;
        jet.ammo_current = 1;
        let mut phase = RoutinePhase {
            wave: 0,
            last_ammo: 1,
            ..Default::default()
        };

        // Wave 0 attacks target 10.
        assert_eq!(
            step_routine(
                RoutineKind::AirSplit,
                0,
                &jet,
                &grid,
                &mut phase,
                &params,
                &mut cands,
                &mut oracle
            ),
            RoutineStep::Goal(RoutineGoal::Attack(10))
        );

        // Ordnance expended (ammo 1 -> 0): aircraft enters reload wait AND
        // advances wave / clears target so the next sortie rotates to 20.
        jet.ammo_current = 0;
        assert_eq!(
            step_routine(
                RoutineKind::AirSplit,
                0,
                &jet,
                &grid,
                &mut phase,
                &params,
                &mut cands,
                &mut oracle
            ),
            RoutineStep::Wait(params.hold_frames)
        );
        assert_eq!(phase.wave, 1);
        assert_eq!(phase.target, None);

        // Reload completes (ammo 0 -> 1): aircraft now picks target 20.
        jet.ammo_current = 1;
        assert_eq!(
            step_routine(
                RoutineKind::AirSplit,
                0,
                &jet,
                &grid,
                &mut phase,
                &params,
                &mut cands,
                &mut oracle
            ),
            RoutineStep::Goal(RoutineGoal::Attack(20))
        );
    }
}
