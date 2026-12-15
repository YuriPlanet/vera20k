//! Phobos `Veinholes & Weeds`: the TS veinhole monster's growth, shrink and
//! strength loop plus the `IsVeins=` animation attack.
//!
//! Phobos itself only supplies hooks (`Misc/Hooks.VeinholeMonster.cpp`):
//! overlay damage at `0x00489671`, the animation attack at `0x004243BC`, art
//! load at `0x004AD097`, drawing at `0x006D4656` and cleanup at `0x005349A5`.
//! The monster AI follows `VeinholeMonsterClass::AI`; retail YR never
//! configures a veinhole monster, so a mod supplies the three fixed overlay
//! ids, `[General]` rates and a `VeinAttack=` anim.
//!
//! Ownership is split deliberately:
//! - the monster's health and runtime live on one `TerrainObjectState` whose
//!   type is `[General] VeinholeTypeClass=` (retail `VEINTREE`), so the
//!   existing Terrain save/hash/read paths carry them;
//! - every vein cell it claims is indexed in `TerrainObjectStore::veinhole_cells`;
//! - the overlay grid stays the only owner of the cells themselves.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_rules::LandType;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::ore_growth::{OreGrowthConfig, OreGrowthState};
use crate::sim::overlay_grid::{OverlayGrid, recalc_overlay_passability};
use crate::sim::projectile::ProjectileStore;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::{
    AlphaShapes, FrameChannel, ObjectSubstrate, SimSoundEvent, Simulation, WorldMap,
};

/// Disjoint simulation owners borrowed by veinhole monster AI and vein triggers.
pub(crate) struct VeinWorld<'a> {
    pub(crate) placement_scope_depth: u32,
    pub(crate) substrate: &'a mut ObjectSubstrate,
    pub(crate) interner: &'a mut StringInterner,
    pub(crate) terrain_objects: &'a mut TerrainObjectStore,
    pub(crate) ore_growth_config: &'a OreGrowthConfig,
    pub(crate) ore_growth_state: &'a mut OreGrowthState,
    pub(crate) session: &'a ScenarioSession,
    pub(crate) scenario_rng: &'a mut crate::sim::rng::SimRng,
    pub(crate) native_unique_ids: &'a mut Option<NativeUniqueIdCursor>,
    pub(crate) lifecycle_test_events: &'a mut LifecycleTestEvents,
    pub(crate) sound_events: &'a mut FrameChannel<SimSoundEvent>,
    pub(crate) projectiles: &'a mut ProjectileStore,
    pub(crate) waves: &'a mut WaveStore,
    pub(crate) map: &'a mut WorldMap,
    pub(crate) dirty_cells: &'a mut DirtyCells,
    pub(crate) alpha_shapes: &'a mut AlphaShapes,
}

/// Planned `IsVeins=` animation attack step, returning any eligible victims
/// for the caller to damage through the combat receiver before detaching on
/// `!keep_alive`.
pub(crate) struct VeinAnimAttackPlan {
    pub(crate) cell: (u16, u16),
    pub(crate) keep_alive: bool,
    pub(crate) warhead: Option<InternedId>,
    pub(crate) damage: i32,
    pub(crate) targets: Vec<u64>,
}

/// `OVERLAYDATA_FIRST_SOLID_VEIN`: the first overlay data value that counts
/// as a mature, harvestable vein. Values below it are young connecting art
/// only.
pub const FIRST_SOLID_VEIN: u8 = 0x30;

/// `OVERLAYDATA_FIRST_RAMP_VEIN`: ramp vein data starts after the three flat
/// solid frames. `Place_Veins` writes
/// `2 * Ramp + (Random & 1) + FIRST_RAMP_VEIN`; `Redraw_Veins` never keeps a
/// ramp vein.
pub const FIRST_RAMP_VEIN: u8 = FIRST_SOLID_VEIN + 3;

/// `RAMP_SOUTH`: `Can_Place_Veins` accepts the flat tile and the four standard
/// direction ramps, and rejects every corner, mid and steep ramp above this
/// value.
const RAMP_SOUTH: u8 = 4;

/// The fixed Phobos overlay identities. The page requires a mod to keep these
/// exact indices because the stock `[OverlayTypes]` entries at 126/167/178 are
/// other types in retail YR.
pub const VEINS_OVERLAY_ID: crate::rules::overlay_types::OverlayId = 0x7E;
pub const VEINHOLE_OVERLAY_ID: crate::rules::overlay_types::OverlayId = 0xA7;

/// `VeinholeMonsterClass::Draw_It` and its point-pick anchor lift the hole
/// shape 49 px above the cell centre. The renderer and input picker share it.
pub const VEINHOLE_DRAW_LIFT_PX: f32 = 49.0;

/// One growth/shrink work item. The first key is the native score
/// (`CurrentFrame / 50 + Random(0, 50) + 1`); the second is a stable tie-break
/// sequence so equal scores keep insertion order. A BTreeSet is the min-heap:
/// native `NativeHeap` is also a min-heap, and a sorted set serializes
/// deterministically.
type GrowthNode = (u32, u64, u16, u16);

/// `VeinholeMonsterClass`'s four mouth states, in the native enum's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum MouthState {
    #[default]
    Idle,
    Alert,
    Attacking,
    Dying,
}

impl MouthState {
    const COUNT: usize = 4;

    #[inline]
    fn index(self) -> usize {
        match self {
            Self::Idle => 0,
            Self::Alert => 1,
            Self::Attacking => 2,
            Self::Dying => 3,
        }
    }
}

/// `_state_to_mouth_frame`, indexed by `MouthState` then `Control.Stage`.
///
/// Native stores each entry biased by one so that zero means "no frame";
/// [`VeinholeRuntime::shape_frame`] removes that bias exactly as `AI` does.
const MOUTH_FRAME: [[i32; 13]; MouthState::COUNT] = [
    [1, 7, 6, 5, 4, 3, 2, 1, 0, 0, 0, 0, 0],
    [4, 3, 2, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    [1, 8, 9, 10, 11, 11, 11, 11, 11, 10, 9, 8, 1],
    [12, 11, 10, 9, 8, 1, 0, 0, 0, 0, 0, 0, 0],
];
const STATE_TRANSITION_STAGE: [i32; MouthState::COUNT] = [-1, 4, -1, -1];
const STATE_LOOP_STAGE: [i32; MouthState::COUNT] = [8, 4, 13, 6];
const STATE_ENTRY_STEP: [i32; MouthState::COUNT] = [0, -1, -1, -1];
const STATE_ENTRY_STAGE: [i32; MouthState::COUNT] = [-1, 3, 12, 5];

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct VeinholeRuntime {
    center: (u16, u16),
    /// Frames until the next growth or shrink step. Native starts this at
    /// `VeinholeGrowthRate` and resets it to `rate + Random(0, rate/2)`.
    pub growth_timer: i32,
    /// Set when health reaches zero; growth stops and shrink starts.
    pub dead: bool,
    /// Vein cells this monster owns. A cell belongs to at most one monster.
    owned: BTreeSet<(u16, u16)>,
    /// Frontier of candidate cells, ordered by the native score.
    growth_queue: BTreeSet<GrowthNode>,
    /// Every cell this monster has ever queued, the native `GrowthState` /
    /// `GlobalGrowthState` bit: a cell skipped by one growth pass is not
    /// retried by a later neighbor.
    #[serde(default)]
    seen_cells: BTreeSet<(u16, u16)>,
    next_sequence: u64,
    /// Native `CurrentState`: the mouth pose currently playing.
    #[serde(default)]
    mouth_state: MouthState,
    /// Native `DesiredState`: the pose the AI wants next. The switch waits
    /// until `Control.Stage` reaches `_state_transition_stage`.
    #[serde(default)]
    desired_state: MouthState,
    /// `StageClass::Stage`; signed in the native interface even though the
    /// field is unsigned, because `-1` is the "not started" sentinel.
    #[serde(default = "default_control_stage")]
    control_stage: i32,
    /// `StageClass::Timer`, the countdown to the next stage step.
    #[serde(default = "default_control_timer")]
    control_timer: i32,
    /// `StageClass::Rate`; the constructor sets 4.
    #[serde(default = "default_control_rate")]
    control_rate: i32,
    /// `StageClass::Step`; negative runs the mouth backwards.
    #[serde(default)]
    control_step: i32,
    /// `LogicTimer`: `8 * TICKS_PER_SECOND` after a non-lethal hit keeps an
    /// otherwise idle mouth attacking.
    #[serde(default)]
    logic_timer: i32,
    /// `ShapeFrame`: the draw frame selected from the current state table.
    #[serde(default)]
    shape_frame: i32,
    /// Native `IsToPuffGas`: one gas cloud per open-mouth hold.
    #[serde(default)]
    is_to_puff_gas: bool,
}

#[inline]
const fn default_control_stage() -> i32 {
    -1
}

#[inline]
const fn default_control_timer() -> i32 {
    4
}

#[inline]
const fn default_control_rate() -> i32 {
    4
}

impl VeinholeRuntime {
    pub fn new(center: (u16, u16), growth_rate: i32) -> Self {
        Self {
            center,
            growth_timer: growth_rate.max(0),
            dead: false,
            owned: BTreeSet::new(),
            growth_queue: BTreeSet::new(),
            seen_cells: BTreeSet::new(),
            next_sequence: 0,
            mouth_state: MouthState::Idle,
            desired_state: MouthState::Idle,
            // `VeinholeMonsterClass` constructor: Control.Set_Rate(4) starts
            // its timer at 4, Set_Step(0), Set_Stage(-1).
            control_stage: -1,
            control_timer: 4,
            control_rate: 4,
            control_step: 0,
            logic_timer: 0,
            shape_frame: 0,
            is_to_puff_gas: false,
        }
    }

    #[inline]
    pub fn center(&self) -> (u16, u16) {
        self.center
    }

    #[inline]
    pub fn owned(&self) -> impl Iterator<Item = (u16, u16)> + '_ {
        self.owned.iter().copied()
    }

    #[inline]
    pub fn owned_len(&self) -> usize {
        self.owned.len()
    }

    #[inline]
    pub fn growth_count(&self) -> usize {
        self.seen_cells.len()
    }

    #[inline]
    pub fn mouth_state(&self) -> MouthState {
        self.mouth_state
    }

    #[inline]
    pub fn shape_frame(&self) -> i32 {
        self.shape_frame
    }

    /// `VeinholeMonsterClass::Take_Damage`'s surviving arm: wake the mouth and
    /// hold it open for eight seconds. Native returns immediately for an
    /// already-dead monster; the shrinking body keeps its dying pose.
    pub(crate) fn wake_from_damage(&mut self, ticks_per_second: i32) {
        if self.dead {
            return;
        }
        self.desired_state = MouthState::Attacking;
        self.logic_timer = 8 * ticks_per_second;
    }

    /// `VeinholeMonsterClass::Take_Damage`'s `RESULT_DESTROYED` arm only asks
    /// for the dying pose. Native keeps playing (and growing) until
    /// `Destroy_Monster` runs at the end of that pose and raises `IsDead`.
    pub(crate) fn begin_death(&mut self) {
        self.desired_state = MouthState::Dying;
    }

    fn push_node(&mut self, cell: (u16, u16), score: u32) {
        let sequence = self.next_sequence;
        self.next_sequence = self.next_sequence.wrapping_add(1);
        self.growth_queue.insert((score, sequence, cell.0, cell.1));
    }

    /// `GlobalGrowthState` guard. Native tests the bit before drawing the
    /// score, so a cell another pass already queued consumes no random number.
    #[inline]
    fn has_seen(&self, cell: (u16, u16)) -> bool {
        self.seen_cells.contains(&cell)
    }

    fn queue(&mut self, cell: (u16, u16), score: u32) {
        if !self.seen_cells.insert(cell) {
            return;
        }
        self.push_node(cell, score);
    }

    fn pop_min(&mut self) -> Option<(u16, u16)> {
        let entry = self.growth_queue.iter().next().copied()?;
        self.growth_queue.remove(&entry);
        Some((entry.2, entry.3))
    }
}

fn is_mature_vein(grid: &OverlayGrid, cell: (u16, u16)) -> bool {
    let overlay = grid.cell(cell.0, cell.1);
    overlay.overlay_id == Some(VEINS_OVERLAY_ID) && overlay.overlay_data >= FIRST_SOLID_VEIN
}

fn is_vein_cell(grid: &OverlayGrid, cell: (u16, u16)) -> bool {
    grid.cell(cell.0, cell.1).overlay_id == Some(VEINS_OVERLAY_ID)
}

/// Cardinal directions in the native order `FACING_N`, `FACING_E`,
/// `FACING_S`, `FACING_W` (`0`, `2`, `4`, `6`). `vein_frame` uses the
/// position as the bit index.
const NEIGHBORS: [(i16, i16); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];

/// Eight-way neighbours in `FACING_N..FACING_NW` order. `Build_Growth_Queue`
/// walks the authored patch this way; growth itself expands cardinally.
const EIGHT_NEIGHBORS: [(i16, i16); 8] = [
    (0, -1),
    (1, -1),
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
    (-1, -1),
];

fn neighbor(cell: (u16, u16), delta: (i16, i16)) -> Option<(u16, u16)> {
    let x = i32::from(cell.0) + i32::from(delta.0);
    let y = i32::from(cell.1) + i32::from(delta.1);
    (x >= 0 && y >= 0 && x <= i32::from(u16::MAX) && y <= i32::from(u16::MAX))
        .then_some((x as u16, y as u16))
}

/// `CellClass::Can_Place_Veins`: the cell may be flat or one of the four
/// standard direction ramps, it must not be water/rock/beach/ice, its overlay
/// must be empty or `IsVeins=yes`, and its four cardinal neighbours repeat the
/// same land/overlay test. On a flat cell, a neighbour that is a non-standard
/// ramp (> `RAMP_SOUTH`) must carry a vein overlay, otherwise the neighbour
/// would not join the field. Height differences belong to `Grow`, not here.
fn can_place_veins(
    grid: &OverlayGrid,
    registry: &OverlayTypeRegistry,
    terrain: &crate::map::resolved_terrain::ResolvedTerrainGrid,
    cell: (u16, u16),
) -> bool {
    let Some(cell_data) = terrain.cell(cell.0, cell.1) else {
        return false;
    };
    if cell_data.slope_type > RAMP_SOUTH {
        return false;
    }
    if matches!(
        cell_data.land_type,
        land if land == LandType::Water as u8
            || land == LandType::Rock as u8
            || land == LandType::Beach as u8
            || land == LandType::Ice as u8
    ) {
        return false;
    }
    if let Some(overlay_id) = grid.cell(cell.0, cell.1).overlay_id
        && !registry
            .flags(overlay_id)
            .is_some_and(|flags| flags.is_veins)
    {
        return false;
    }
    NEIGHBORS.iter().all(|&delta| {
        neighbor(cell, delta).is_none_or(|next| {
            let Some(data) = terrain.cell(next.0, next.1) else {
                return true;
            };
            if data.slope_type > RAMP_SOUTH && cell_data.slope_type == 0 {
                let Some(overlay_id) = grid.cell(next.0, next.1).overlay_id else {
                    return false;
                };
                if !registry
                    .flags(overlay_id)
                    .is_some_and(|flags| flags.is_veins)
                {
                    return false;
                }
            }
            if matches!(
                data.land_type,
                land if land == LandType::Water as u8
                    || land == LandType::Rock as u8
                    || land == LandType::Beach as u8
                    || land == LandType::Ice as u8
            ) {
                return false;
            }
            if let Some(overlay_id) = grid.cell(next.0, next.1).overlay_id
                && !registry
                    .flags(overlay_id)
                    .is_some_and(|flags| flags.is_veins)
            {
                return false;
            }
            true
        })
    })
}

/// `CellClass::Get_Vein_Frame`: a four-bit mask of the cardinal neighbours
/// that carry a solid vein. A neighbour on a ramp only contributes when its
/// overlay has `IsVeins=yes`; the `VEINS` overlay contributes only at or above
/// `FIRST_SOLID_VEIN`. The mask is the index of the connecting art frame.
fn vein_frame(
    grid: &OverlayGrid,
    registry: &OverlayTypeRegistry,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    cell: (u16, u16),
) -> u8 {
    let mut frame = 0;
    for (bit, delta) in NEIGHBORS.iter().copied().enumerate() {
        let Some(next) = neighbor(cell, delta) else {
            continue;
        };
        let overlay = grid.cell(next.0, next.1);
        let Some(overlay_id) = overlay.overlay_id else {
            continue;
        };
        let is_veins = registry
            .flags(overlay_id)
            .is_some_and(|flags| flags.is_veins);
        let ramp = terrain
            .and_then(|terrain| terrain.cell(next.0, next.1))
            .is_some_and(|data| data.slope_type != 0);
        if ramp && !is_veins {
            continue;
        }
        if overlay_id == VEINS_OVERLAY_ID {
            if overlay.overlay_data >= FIRST_SOLID_VEIN {
                frame |= 1 << bit;
            }
        } else if is_veins {
            frame |= 1 << bit;
        }
    }
    frame
}

/// `CellClass::Place_Veins`: paint a solid vein and rebuild the connecting
/// frames of its neighbours. The four cardinal neighbours get a young
/// (`0..=0x2f`) frame so the patch joins up on screen; a later growth pass
/// thickens them. Returns every cell whose overlay changed.
fn place_veins(
    grid: &mut OverlayGrid,
    terrain: &mut Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    registry: &OverlayTypeRegistry,
    rng: &mut crate::sim::rng::SimRng,
    cell: (u16, u16),
) -> Vec<(u16, u16)> {
    let Some(terrain_ref) = terrain.as_ref() else {
        return Vec::new();
    };
    if !can_place_veins(grid, registry, terrain_ref, cell) {
        return Vec::new();
    }
    let mut changed = Vec::with_capacity(5);
    let center_ramp = terrain_ref
        .cell(cell.0, cell.1)
        .map_or(0, |data| data.slope_type);
    let data = if center_ramp == 0 {
        FIRST_SOLID_VEIN + rng.next_raw_abs_modulo(3) as u8
    } else {
        2 * center_ramp + (rng.next_raw_abs_modulo(2) as u8) + FIRST_RAMP_VEIN
    };
    replace_vein(grid, terrain, registry, cell, data);
    changed.push(cell);
    if center_ramp != 0 {
        // A ramp gets only its own ramp frame; TS does not paint the four
        // cardinal neighbours from a ramp cell.
        return changed;
    }

    for delta in NEIGHBORS {
        let Some(next) = neighbor(cell, delta) else {
            continue;
        };
        let overlay = grid.cell(next.0, next.1);
        if overlay.overlay_id == Some(VEINS_OVERLAY_ID) && overlay.overlay_data >= FIRST_SOLID_VEIN
        {
            continue;
        }
        if let Some(overlay_id) = overlay.overlay_id
            && overlay_id != VEINS_OVERLAY_ID
            && registry
                .flags(overlay_id)
                .is_some_and(|flags| flags.is_veins)
        {
            continue;
        }
        let Some(next_data) = terrain
            .as_ref()
            .and_then(|terrain| terrain.cell(next.0, next.1))
        else {
            continue;
        };
        if next_data.slope_type != 0 {
            let next_overlay_data =
                2 * next_data.slope_type + (rng.next_raw_abs_modulo(2) as u8) + FIRST_RAMP_VEIN;
            replace_vein(grid, terrain, registry, next, next_overlay_data);
            changed.push(next);
            continue;
        }
        let frame = vein_frame(grid, registry, terrain.as_ref(), next);
        if overlay.overlay_id.is_none() || overlay.overlay_data / 3 != frame {
            let next_overlay_data = 3 * frame + rng.next_raw_abs_modulo(3) as u8;
            replace_vein(grid, terrain, registry, next, next_overlay_data);
            changed.push(next);
        }
    }
    changed
}

/// `CellClass::Redraw_Veins`: recompute a cell's connecting frame after one
/// vein stage is removed. A cell with no remaining solid neighbour loses its
/// overlay; otherwise it falls back to the young frame that joins the
/// remaining patch. The four cardinal young neighbours are refreshed too.
fn redraw_veins(
    grid: &mut OverlayGrid,
    terrain: &mut Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    registry: &OverlayTypeRegistry,
    rng: &mut crate::sim::rng::SimRng,
    cell: (u16, u16),
) -> Vec<(u16, u16)> {
    let mut changed = Vec::with_capacity(5);
    if grid.cell(cell.0, cell.1).overlay_id != Some(VEINS_OVERLAY_ID) {
        return changed;
    }
    grid.write_cell_data(cell.0, cell.1, 0);
    let frame = vein_frame(grid, registry, terrain.as_ref(), cell);
    let ramp = terrain
        .as_ref()
        .and_then(|terrain| terrain.cell(cell.0, cell.1))
        .is_some_and(|data| data.slope_type != 0);
    if frame == 0 || ramp {
        clear_vein(grid, terrain, registry, cell);
    } else {
        replace_vein(
            grid,
            terrain,
            registry,
            cell,
            3 * frame + rng.next_raw_abs_modulo(3) as u8,
        );
    }
    changed.push(cell);

    for delta in NEIGHBORS {
        let Some(next) = neighbor(cell, delta) else {
            continue;
        };
        let overlay = grid.cell(next.0, next.1);
        if overlay.overlay_id != Some(VEINS_OVERLAY_ID) || overlay.overlay_data >= FIRST_SOLID_VEIN
        {
            continue;
        }
        let ramp = terrain
            .as_ref()
            .and_then(|terrain| terrain.cell(next.0, next.1))
            .is_some_and(|data| data.slope_type != 0);
        if ramp {
            continue;
        }
        let next_frame = vein_frame(grid, registry, terrain.as_ref(), next);
        if next_frame == 0 {
            clear_vein(grid, terrain, registry, next);
        } else {
            replace_vein(
                grid,
                terrain,
                registry,
                next,
                3 * next_frame + rng.next_raw_abs_modulo(3) as u8,
            );
        }
        changed.push(next);
    }
    changed
}

/// Claim existing veins in the native 5x5 box, then flood across connected
/// vein cells. `Build_Growth_Queue` does the same before it seeds the
/// frontier; cells already claimed by another hole stay with the first hole.
fn seed_owned_cells(
    runtime: &mut VeinholeRuntime,
    grid: &OverlayGrid,
    store: &mut TerrainObjectStore,
    stable_id: u64,
    registry: &OverlayTypeRegistry,
    terrain: &crate::map::resolved_terrain::ResolvedTerrainGrid,
    max_growth: usize,
) {
    let (cx, cy) = runtime.center;
    let mut pending = Vec::new();
    for dy in -2i32..=2 {
        for dx in -2i32..=2 {
            let x = i32::from(cx) + dx;
            let y = i32::from(cy) + dy;
            if !(0..=i32::from(u16::MAX)).contains(&x) || !(0..=i32::from(u16::MAX)).contains(&y) {
                continue;
            }
            let cell = (x as u16, y as u16);
            if is_vein_cell(grid, cell) && store.claim_veinhole_cell(cell, stable_id) {
                runtime.owned.insert(cell);
                // Every authored cell in the 5x5 box is traversed once, even
                // a young one. The native build also queues a cell outside
                // the normal solid range, whether or not it may be placed.
                let data = grid.cell(cell.0, cell.1).overlay_data;
                if (data < FIRST_SOLID_VEIN || data > FIRST_SOLID_VEIN + 3)
                    && runtime.growth_count() < max_growth
                {
                    runtime.queue(cell, 0);
                }
                pending.push(cell);
            }
        }
    }
    while let Some(cell) = pending.pop() {
        for delta in EIGHT_NEIGHBORS {
            let Some(next) = neighbor(cell, delta) else {
                continue;
            };
            if runtime.owned.contains(&next) || !is_vein_cell(grid, next) {
                continue;
            }
            if !store.claim_veinhole_cell(next, stable_id) {
                continue;
            }
            runtime.owned.insert(next);
            let data = grid.cell(next.0, next.1).overlay_data;
            let normal_or_blocked = (data >= FIRST_SOLID_VEIN && data < FIRST_SOLID_VEIN + 5)
                || !can_place_veins(grid, registry, terrain, next);
            if normal_or_blocked {
                // `Build_Growth_Queue` walks across complete veins and any
                // vein where new veins may not be placed, but does not queue
                // them for another growth step.
                pending.push(next);
                continue;
            }
            if runtime.growth_count() < max_growth {
                runtime.queue(next, 0);
            }
            if data >= FIRST_SOLID_VEIN {
                pending.push(next);
            }
        }
    }
}

/// Spawn one Terrain instance per `IsVeinholeMonster=` overlay. The instance
/// carries the monster's strength but is not a Cell occupier: a TS
/// `VeinholeMonsterClass` is not a TerrainClass footprint.
pub(crate) fn construct_monsters(
    sim: &mut Simulation,
    rules: &RuleSet,
    registry: &OverlayTypeRegistry,
    snow_theater: bool,
) {
    let Some(overlay_grid) = sim.map.overlay_grid.as_ref() else {
        return;
    };
    // Phobos requires a mod to restore overlay 126 as `IsVeins=yes`. Retail
    // YR's 126 is an unrelated overlay; treating it as a vein here would erase
    // real retail art on every map load.
    if !registry
        .flags(VEINS_OVERLAY_ID)
        .is_some_and(|flags| flags.is_veins)
    {
        return;
    }
    let width = overlay_grid.width();
    let height = overlay_grid.height();
    let type_name = if rules.general.veinhole_type_class.is_empty() {
        "VEINTREE"
    } else {
        rules.general.veinhole_type_class.as_str()
    };
    let Some(veinhole_type) = rules.terrain_object_type_case_insensitive(type_name) else {
        // `Init_Vein_Growth_System` still runs without a monster type: every
        // `OVERLAY_VEINS` cell no monster claimed becomes plain ground.
        remove_unclaimed_veins(sim, registry, width, height);
        return;
    };
    let centers: Vec<(u16, u16)> = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            overlay_grid.cell(x, y).overlay_id.is_some_and(|id| {
                registry
                    .flags(id)
                    .is_some_and(|flags| flags.is_veinhole_monster)
            })
        })
        .collect();

    for center in centers {
        if sim.terrain_objects.veinhole_monster_at(center).is_some() {
            continue;
        }
        let stable_id = sim.substrate.allocate_stable_id();
        let type_ref = sim.interner.intern(&veinhole_type.name);
        let state = crate::sim::terrain_object::TerrainObjectState::new(
            stable_id,
            type_ref,
            center,
            veinhole_type,
            snow_theater,
            sim.map.resolved_terrain.as_ref(),
        );
        let mut runtime = VeinholeRuntime::new(center, rules.general.veinhole_growth_rate);
        let Some(grid) = sim.map.overlay_grid.as_ref() else {
            return;
        };
        if let Some(terrain) = sim.map.resolved_terrain.as_ref() {
            seed_owned_cells(
                &mut runtime,
                grid,
                &mut sim.terrain_objects,
                stable_id,
                registry,
                terrain,
                rules.general.max_veinhole_growth.max(0) as usize,
            );
        }
        let mut state = state;
        // A pre-veinhole save may already carry the `VEINTREE` Terrain instance
        // at the hole cell. Attach the new runtime to that object instead of
        // creating a second instance at the same cell.
        if let Some(existing) = sim.terrain_objects.id_at(center)
            && sim.terrain_objects.get(existing).is_some_and(|object| {
                object.veinhole().is_none()
                    && sim
                        .interner
                        .resolve(object.type_ref())
                        .eq_ignore_ascii_case(&veinhole_type.name)
            })
        {
            // The old `VEINTREE` was an ordinary Terrain in the Cell list; a
            // TS veinhole monster is not a Cell occupier. Detach it before the
            // runtime takes ownership, or the same object would be hit both as
            // Terrain and through the veinhole damage hook.
            sim.terrain_objects.detach_from_cell(existing, center);
            sim.terrain_objects
                .put_veinhole_runtime(existing, runtime.clone());
            sim.terrain_objects.register_veinhole(existing, &runtime);
            continue;
        }
        state.set_veinhole(runtime.clone());
        sim.terrain_objects
            .insert_constructed(state, veinhole_type.spawns_tiberium);
        sim.terrain_objects.register_veinhole(stable_id, &runtime);
    }

    // `Init_Vein_Growth_System` removes every vein cell no monster claimed.
    // A mod's map can leave decorative VEINS outside the 5x5 seed boxes;
    // native turns those into plain ground, so VERA does the same.
    remove_unclaimed_veins(sim, registry, width, height);
}

fn remove_unclaimed_veins(
    sim: &mut Simulation,
    registry: &OverlayTypeRegistry,
    width: u16,
    height: u16,
) {
    let mut unclaimed = Vec::new();
    if let Some(grid) = sim.map.overlay_grid.as_ref() {
        for y in 0..height {
            for x in 0..width {
                let cell = (x, y);
                if is_vein_cell(grid, cell) && sim.terrain_objects.veinhole_at(cell).is_none() {
                    unclaimed.push(cell);
                }
            }
        }
    }
    if !unclaimed.is_empty() {
        if let Some(grid) = sim.map.overlay_grid.as_mut() {
            for &cell in &unclaimed {
                clear_vein(grid, &mut sim.map.resolved_terrain, registry, cell);
            }
        }
        sim.dirty_cells.mark_radar(unclaimed);
    }
}

fn replace_vein(
    grid: &mut OverlayGrid,
    terrain: &mut Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    registry: &OverlayTypeRegistry,
    cell: (u16, u16),
    data: u8,
) {
    grid.place_overlay(cell.0, cell.1, VEINS_OVERLAY_ID, data);
    if let Some(terrain) = terrain.as_mut() {
        recalc_overlay_passability(grid, terrain, registry, cell.0, cell.1);
    }
}

fn clear_vein(
    grid: &mut OverlayGrid,
    terrain: &mut Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    registry: &OverlayTypeRegistry,
    cell: (u16, u16),
) {
    if grid.cell(cell.0, cell.1).overlay_id == Some(VEINS_OVERLAY_ID) {
        clear_overlay(grid, terrain, registry, cell);
    }
}

fn clear_overlay(
    grid: &mut OverlayGrid,
    terrain: &mut Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    registry: &OverlayTypeRegistry,
    cell: (u16, u16),
) {
    grid.clear_overlay(cell.0, cell.1);
    if let Some(terrain) = terrain.as_mut() {
        recalc_overlay_passability(grid, terrain, registry, cell.0, cell.1);
    }
}

/// `VeinholeMonsterClass::Grow`: take at most five frontier cells, place
/// mature veins and extend the frontier from each new cell. The native
/// `GrowthCount <= Max-40 && VeinCount <= Max-100` gate is retained.
fn grow(
    world: &mut VeinWorld<'_>,
    runtime: &mut VeinholeRuntime,
    registry: &OverlayTypeRegistry,
    stable_id: u64,
    rules: &RuleSet,
    max_growth: i32,
    frame: u32,
    changed_cells: &mut Vec<(u16, u16)>,
) {
    let max_growth = max_growth.max(0) as usize;
    let mature = {
        let Some(grid) = world.map.overlay_grid.as_ref() else {
            return;
        };
        runtime
            .owned
            .iter()
            .filter(|&&cell| is_mature_vein(grid, cell))
            .count()
    };
    // Native's two subtractions happen in signed arithmetic: a limit below
    // 100 makes `VeinCount <= Max - 100` false even with no mature cells.
    if max_growth < 100
        || runtime.growth_count() > max_growth.saturating_sub(40)
        || mature > max_growth.saturating_sub(100)
    {
        return;
    }
    let count = world.scenario_rng.next_raw_abs_modulo(5) + 1;
    let mut processed = 0;
    while processed < count {
        processed += 1;
        let Some(cell) = runtime.pop_min() else {
            break;
        };
        if world
            .terrain_objects
            .veinhole_at(cell)
            .is_some_and(|owner| owner != stable_id)
        {
            continue;
        }
        let Some(mut overlay) = world
            .map
            .overlay_grid
            .as_ref()
            .map(|grid| grid.cell(cell.0, cell.1))
        else {
            return;
        };
        if overlay.overlay_data < FIRST_SOLID_VEIN {
            let can_place = {
                let (Some(grid), Some(terrain_ref)) = (
                    world.map.overlay_grid.as_ref(),
                    world.map.resolved_terrain.as_ref(),
                ) else {
                    break;
                };
                can_place_veins(grid, registry, terrain_ref, cell)
            };
            if !can_place {
                continue;
            }
            let placed = {
                let grid = world
                    .map
                    .overlay_grid
                    .as_mut()
                    .expect("overlay grid checked above");
                place_veins(
                    grid,
                    &mut world.map.resolved_terrain,
                    registry,
                    world.scenario_rng,
                    cell,
                )
            };
            let flat = world
                .map
                .resolved_terrain
                .as_ref()
                .and_then(|terrain| terrain.cell(cell.0, cell.1))
                .is_some_and(|data| data.slope_type == 0);
            if placed.contains(&cell) && flat {
                // `Place_Veins` calls `Trigger_Veins` before the next growth
                // cell, so the attack animation is created in that order.
                trigger_veins_at(world, rules, cell);
            }
            changed_cells.extend(placed);
            overlay = world
                .map
                .overlay_grid
                .as_ref()
                .expect("overlay grid checked above")
                .cell(cell.0, cell.1);
        }
        if overlay.overlay_id != Some(VEINS_OVERLAY_ID) {
            continue;
        }
        if !world.terrain_objects.claim_veinhole_cell(cell, stable_id) {
            continue;
        }
        runtime.owned.insert(cell);
        if overlay.overlay_data < FIRST_SOLID_VEIN {
            continue;
        }
        for delta in NEIGHBORS {
            let Some(next) = neighbor(cell, delta) else {
                continue;
            };
            if runtime.owned.contains(&next) {
                continue;
            }
            if world
                .terrain_objects
                .veinhole_at(next)
                .is_some_and(|owner| owner != stable_id)
            {
                continue;
            }
            let Some(terrain_ref) = world.map.resolved_terrain.as_ref() else {
                break;
            };
            let Some(cell_level) = terrain_ref.cell(cell.0, cell.1).map(|data| data.level) else {
                continue;
            };
            let Some(next_level) = terrain_ref.cell(next.0, next.1).map(|data| data.level) else {
                continue;
            };
            if i32::from(next_level).abs_diff(i32::from(cell_level)) >= 2 {
                continue;
            }
            let Some(grid) = world.map.overlay_grid.as_ref() else {
                return;
            };
            if !can_place_veins(grid, registry, terrain_ref, next) {
                continue;
            }
            if runtime.has_seen(next) {
                continue;
            }
            let score = frame / 50 + world.scenario_rng.next_raw_abs_modulo(50) + 1;
            runtime.queue(next, score);
        }
    }
}

/// `Build_Shrinking_Queue` scores a vein by `1000 - distance` so the
/// farthest cell is popped first. Squared distance preserves that order
/// exactly for map-sized deltas, and avoids the ties an integer square root
/// would create between unequal distances.
fn shrink_score(cell: (u16, u16), center: (u16, u16)) -> u32 {
    let dx = u64::from(cell.0.abs_diff(center.0));
    let dy = u64::from(cell.1.abs_diff(center.1));
    let squared = dx * dx + dy * dy;
    u32::MAX.saturating_sub(squared.min(u64::from(u32::MAX)) as u32)
}

/// `VeinholeMonsterClass::Destroy_Monster`: on death the centre becomes a
/// `VEINS` cell at data 0, the diagonals are cleared, every cell in the 5x5
/// box is passed through `Place_Veins`, and the shrinking queue is seeded
/// with the mature cells this monster owns.
fn destroy_monster(
    world: &mut VeinWorld<'_>,
    runtime: &mut VeinholeRuntime,
    registry: &OverlayTypeRegistry,
    rules: &RuleSet,
    changed_cells: &mut Vec<(u16, u16)>,
) {
    let center = runtime.center();
    // Native `Destroy_Monster` writes the centre without rechecking its
    // overlay: another monster's 5x5 pass or a script may already have
    // replaced it. Only a world with no overlay grid or terrain data cannot
    // take the pass.
    if world.map.overlay_grid.is_none() || world.map.resolved_terrain.is_none() {
        return;
    }
    if world
        .map
        .overlay_grid
        .as_ref()
        .is_some_and(|grid| center.0 >= grid.width() || center.1 >= grid.height())
    {
        return;
    }
    // Native writes VEINS with data 0 at the centre before the 5x5 pass.
    {
        let grid = world.map.overlay_grid.as_mut().expect("checked above");
        replace_vein(grid, &mut world.map.resolved_terrain, registry, center, 0);
    }
    changed_cells.push(center);
    // Native runs all eight `Adjacent_Cell` directions: even facings
    // (cardinal N/E/S/W) become young `VEINS` cells at data 0, odd facings
    // (the diagonals) are cleared. The 5x5 `Place_Veins` pass below then
    // rebuilds whatever the terrain allows.
    for (direction, &(dx, dy)) in EIGHT_NEIGHBORS.iter().enumerate() {
        let x = i32::from(center.0) + i32::from(dx);
        let y = i32::from(center.1) + i32::from(dy);
        if !(0..=i32::from(u16::MAX)).contains(&x) || !(0..=i32::from(u16::MAX)).contains(&y) {
            continue;
        }
        let cell = (x as u16, y as u16);
        {
            let grid = world.map.overlay_grid.as_mut().expect("checked above");
            if direction % 2 == 0 {
                replace_vein(grid, &mut world.map.resolved_terrain, registry, cell, 0);
            } else {
                clear_overlay(grid, &mut world.map.resolved_terrain, registry, cell);
            }
        }
        changed_cells.push(cell);
    }
    for dy in -2i32..=2 {
        for dx in -2i32..=2 {
            let x = i32::from(center.0) + dx;
            let y = i32::from(center.1) + dy;
            if !(0..=i32::from(u16::MAX)).contains(&x) || !(0..=i32::from(u16::MAX)).contains(&y) {
                continue;
            }
            let cell = (x as u16, y as u16);
            let placed = {
                let grid = world.map.overlay_grid.as_mut().expect("checked above");
                place_veins(
                    grid,
                    &mut world.map.resolved_terrain,
                    registry,
                    world.scenario_rng,
                    cell,
                )
            };
            let flat = world
                .map
                .resolved_terrain
                .as_ref()
                .and_then(|terrain| terrain.cell(cell.0, cell.1))
                .is_some_and(|data| data.slope_type == 0);
            if placed.contains(&cell) && flat {
                // Each native `Place_Veins` triggers before the next cell.
                trigger_veins_at(world, rules, cell);
            }
            changed_cells.extend(placed);
        }
    }
    // Build_Shrinking_Queue: only mature cells this monster owns, farthest
    // first. GrowthState survives death, but the pending growth queue is
    // discarded.
    runtime.growth_queue.clear();
    runtime.seen_cells.clear();
    let mature: Vec<_> = {
        let Some(grid) = world.map.overlay_grid.as_ref() else {
            return;
        };
        runtime
            .owned
            .iter()
            .copied()
            .filter(|&cell| is_mature_vein(grid, cell))
            .collect()
    };
    for cell in mature {
        let score = shrink_score(cell, center);
        runtime.push_node(cell, score);
    }
    runtime.dead = true;
}

/// `VeinholeMonsterClass::Shrink`: take one to four cells from the shrinking
/// queue and remove one growth stage from each. `Build_Shrinking_Queue` scores
/// mature cells by `1000 - distance`, so a min-heap pops the farthest cell
/// first. A reduced cell keeps a young connecting frame while any solid
/// neighbour remains; only an isolated cell loses its overlay.
fn shrink(
    runtime: &mut VeinholeRuntime,
    grid: &mut OverlayGrid,
    terrain: &mut Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    registry: &OverlayTypeRegistry,
    store: &mut TerrainObjectStore,
    stable_id: u64,
    rng: &mut crate::sim::rng::SimRng,
    changed_cells: &mut Vec<(u16, u16)>,
) {
    if runtime.growth_queue.is_empty() {
        let (cx, cy) = runtime.center;
        let mature: Vec<_> = runtime
            .owned
            .iter()
            .copied()
            .filter(|&cell| is_mature_vein(grid, cell))
            .collect();
        for cell in mature {
            runtime.push_node(cell, shrink_score(cell, (cx, cy)));
        }
        if runtime.growth_queue.is_empty() {
            return;
        }
    }
    let count = rng.next_raw_abs_modulo(4) + 1;
    for _ in 0..count {
        let Some(cell) = runtime.pop_min() else {
            break;
        };
        let local = redraw_veins(grid, terrain, registry, rng, cell);
        for changed in &local {
            if grid.cell(changed.0, changed.1).overlay_id != Some(VEINS_OVERLAY_ID) {
                if runtime.owned.remove(changed) {
                    store.release_veinhole_cell(*changed, stable_id);
                }
                // Native `Reduce_Veins_At` clears `GlobalGrowthState` for
                // every cardinal neighbour that became empty, including a
                // young cell grown by another hole. Release that claim too;
                // otherwise the other hole can never grow through the gap.
                if let Some(owner) = store.veinhole_at(*changed) {
                    store.release_veinhole_cell(*changed, owner);
                }
            }
        }
        changed_cells.extend(local);
    }
}

/// `Probability_Of(0.004)`: one synchronized draw, quantized to ten
/// thousandths exactly as the native helper is.
fn probability_of(rng: &mut crate::sim::rng::SimRng, probability: f64) -> bool {
    let draw = rng.next_u32() as i32;
    (draw.wrapping_abs() as u32 % 10_000) as f64 / 10_000.0 < probability
}

/// `Random_Double(0.0, 1.0)`: inclusive `RandomNumber(0, INT_MAX-1)` over
/// `INT_MAX-1`. This is the pre-Phobos `Random_Double` spelling the veinhole
/// AI uses, not `SimRng::random_double`'s `[1/2^31, 1)` Phobos helper.
fn vein_random_double(rng: &mut crate::sim::rng::SimRng) -> f64 {
    let draw = rng.next_range_i32_inclusive(0, i32::MAX - 1);
    f64::from(draw) / f64::from(i32::MAX - 1)
}

/// `MapClass::Is_Something_Nearby`: any occupier in the 5x5 block around the
/// centre, including the centre itself. Native walks `Cell_Occupier()` and
/// does not filter by house, layer or category.
fn something_nearby(occupancy: &OccupancyGrid, center: (u16, u16)) -> bool {
    let cx = i32::from(center.0);
    let cy = i32::from(center.1);
    for y in cy - 2..=cy + 2 {
        for x in cx - 2..=cx + 2 {
            let (Ok(x), Ok(y)) = (u16::try_from(x), u16::try_from(y)) else {
                continue;
            };
            if occupancy.get(x, y).is_some_and(|cell_occ| {
                cell_occ
                    .iter_layer(crate::sim::movement::locomotor::MovementLayer::Ground)
                    .next()
                    .is_some()
            }) {
                return true;
            }
        }
    }
    false
}

/// One `VeinholeMonsterClass::AI` visit, in native order: `Graphic_Logic`,
/// the current state's transition/nearby logic, then `GrowthTimer`, then the
/// state transition and `ShapeFrame` update. Growth/shrink stays in `tick`
/// because it needs the overlay and terrain owners.
fn mouth_ai(
    world: &mut VeinWorld<'_>,
    runtime: &mut VeinholeRuntime,
    rules: &RuleSet,
    center: (u16, u16),
) {
    // `StageClass::Graphic_Logic`: the timer counts down once per logic frame;
    // at zero the stage advances and the timer restarts at the stage rate.
    if runtime.control_timer > 0 {
        runtime.control_timer -= 1;
    }
    if runtime.control_timer == 0 && runtime.control_rate != 0 {
        runtime.control_stage = runtime.control_stage.wrapping_add(runtime.control_step);
        runtime.control_timer = runtime.control_rate;
    }
    // `CDTimerClass` counts down against the global frame clock. One logic
    // frame per tick is the same cadence.
    if runtime.logic_timer > 0 {
        runtime.logic_timer -= 1;
    }

    let nearby = something_nearby(&world.substrate.occupancy, center);
    match runtime.mouth_state {
        MouthState::Idle => {
            if runtime.logic_timer != 0 {
                if runtime.desired_state != MouthState::Dying {
                    runtime.desired_state = MouthState::Attacking;
                }
            } else if runtime.desired_state != MouthState::Dying {
                if nearby {
                    runtime.desired_state = MouthState::Alert;
                } else if runtime.control_stage == STATE_TRANSITION_STAGE[MouthState::Idle.index()]
                    && probability_of(world.scenario_rng, 0.004)
                {
                    runtime.control_stage = STATE_LOOP_STAGE[MouthState::Idle.index()] - 1;
                    runtime.control_step = -1;
                }
            }
        }
        MouthState::Alert => {
            if runtime.logic_timer == 0 && runtime.desired_state != MouthState::Dying {
                if !nearby && runtime.desired_state == MouthState::Alert {
                    runtime.desired_state = MouthState::Idle;
                    runtime.control_step = 1;
                    if runtime.control_stage < 0 {
                        runtime.control_stage = 0;
                    }
                }
            } else if runtime.desired_state != MouthState::Dying {
                runtime.desired_state = MouthState::Attacking;
                runtime.control_step = 1;
                if runtime.control_stage < 0 {
                    runtime.control_stage = 0;
                }
            } else {
                runtime.control_step = 1;
                if runtime.control_stage < 0 {
                    runtime.control_stage = 0;
                }
            }
        }
        MouthState::Attacking => {
            if runtime.control_stage >= 0
                && mouth_is_open(MouthState::Attacking, runtime.control_stage)
            {
                if !runtime.is_to_puff_gas {
                    spawn_vein_gas(world, center, rules);
                    runtime.is_to_puff_gas = true;
                }
            } else {
                runtime.is_to_puff_gas = false;
            }
            if runtime.logic_timer != 0 || runtime.is_to_puff_gas {
                if runtime.control_stage == STATE_TRANSITION_STAGE[MouthState::Attacking.index()]
                    && vein_random_double(world.scenario_rng) < 0.1
                {
                    runtime.control_stage = STATE_LOOP_STAGE[MouthState::Attacking.index()] - 1;
                    runtime.control_step = -1;
                }
            } else {
                if runtime.desired_state != MouthState::Dying {
                    runtime.desired_state = MouthState::Idle;
                }
                runtime.control_step = -1;
            }
        }
        MouthState::Dying => {}
    }

    if !runtime.dead {
        if runtime.control_stage == STATE_TRANSITION_STAGE[runtime.mouth_state.index()] {
            if runtime.desired_state != runtime.mouth_state {
                runtime.mouth_state = runtime.desired_state;
                runtime.control_step = STATE_ENTRY_STEP[runtime.mouth_state.index()];
                runtime.control_stage = STATE_ENTRY_STAGE[runtime.mouth_state.index()];
            } else {
                runtime.control_step = 0;
            }
        } else if runtime.control_stage != -1 {
            runtime.shape_frame = MOUTH_FRAME[runtime.mouth_state.index()]
                [usize::try_from(runtime.control_stage).unwrap_or(0)]
                - 1;
        } else {
            runtime.control_step = 0;
        }
    }
}

/// Advance every monster once per logic frame. The timer decrements before
/// the native `GrowthTimer == 0` branch, matching the stock AI's frame order.
/// Native `Update_All` walks `VeinholeMonsters` from its last entry to the
/// first; construction allocates ids in map order, so reverse id order keeps
/// that sequence.
pub(crate) fn tick(world: &mut VeinWorld<'_>, rules: &RuleSet, registry: &OverlayTypeRegistry) {
    let ids = world.terrain_objects.veinhole_ids();
    if ids.is_empty() {
        return;
    }
    let growth_enabled = world.session.vein_growth_enabled();
    let frame = world.session.binary_frame();
    let mut changed_cells = Vec::new();
    for stable_id in ids.into_iter().rev() {
        let Some(mut runtime) = world.terrain_objects.take_veinhole_runtime(stable_id) else {
            continue;
        };
        let center = runtime.center();
        mouth_ai(world, &mut runtime, rules, center);
        // `VeinholeMonsterClass::AI` calls `Destroy_Monster` from the DYING
        // arm once the death pose reaches its transition stage. That call is
        // what raises `IsDead`; until then the hurt monster keeps growing.
        if !runtime.dead
            && runtime.mouth_state == MouthState::Dying
            && runtime.control_stage == STATE_TRANSITION_STAGE[MouthState::Dying.index()]
        {
            destroy_monster(world, &mut runtime, registry, rules, &mut changed_cells);
        }
        if runtime.growth_timer > 0 {
            runtime.growth_timer -= 1;
        }
        if runtime.growth_timer == 0 {
            if !runtime.dead {
                if growth_enabled {
                    grow(
                        world,
                        &mut runtime,
                        registry,
                        stable_id,
                        rules,
                        rules.general.max_veinhole_growth,
                        frame,
                        &mut changed_cells,
                    );
                }
                runtime.growth_timer = rules.general.veinhole_growth_rate.max(0)
                    + world
                        .scenario_rng
                        .next_range_i32_inclusive(0, rules.general.veinhole_growth_rate.max(0) / 2);
            } else {
                if let Some(grid) = world.map.overlay_grid.as_mut() {
                    shrink(
                        &mut runtime,
                        grid,
                        &mut world.map.resolved_terrain,
                        registry,
                        world.terrain_objects,
                        stable_id,
                        world.scenario_rng,
                        &mut changed_cells,
                    );
                }
                runtime.growth_timer = rules.general.veinhole_shrink_rate.max(0)
                    + world
                        .scenario_rng
                        .next_range_i32_inclusive(0, rules.general.veinhole_shrink_rate.max(0) / 2);
            }
        }
        // `Remove_Dead` deletes a dead monster as soon as its shrinking queue
        // is empty; it does not wait for the shrink timer.
        let finished = runtime.dead && runtime.growth_queue.is_empty();
        if !finished {
            world
                .terrain_objects
                .put_veinhole_runtime(stable_id, runtime);
        } else {
            // TS `Destroy_Monster` ends with the hole replaced by veins; the
            // destructor then clears the remaining 5x5 patch. VERA owns a
            // larger connected body, so it clears every cell the monster
            // still claims once the shrinking queue is exhausted.
            let center = runtime.center();
            let owned: Vec<_> = runtime.owned().collect();
            if let Some(grid) = world.map.overlay_grid.as_mut() {
                for &cell in &owned {
                    clear_vein(grid, &mut world.map.resolved_terrain, registry, cell);
                }
                // `Destroy_Monster`'s destructor also scrubs the 5x5 box,
                // including young connecting cells that were painted by
                // `Place_Veins` but never claimed by a growth pass.
                for dy in -2i32..=2 {
                    for dx in -2i32..=2 {
                        let x = i32::from(center.0) + dx;
                        let y = i32::from(center.1) + dy;
                        if !(0..=i32::from(u16::MAX)).contains(&x)
                            || !(0..=i32::from(u16::MAX)).contains(&y)
                        {
                            continue;
                        }
                        let cell = (x as u16, y as u16);
                        let overlay_id = grid.cell(cell.0, cell.1).overlay_id;
                        if overlay_id == Some(VEINS_OVERLAY_ID)
                            || overlay_id.is_some_and(|id| {
                                registry.flags(id).is_some_and(|flags| flags.is_veins)
                            })
                        {
                            clear_overlay(grid, &mut world.map.resolved_terrain, registry, cell);
                            changed_cells.push(cell);
                        }
                        // The native destructor clears `GrowthState` and
                        // `GlobalGrowthState` for the whole 5x5 box, even a
                        // cell another hole had claimed, so release its index
                        // entry as well.
                        if let Some(owner) = world.terrain_objects.veinhole_at(cell) {
                            world.terrain_objects.release_veinhole_cell(cell, owner);
                        }
                    }
                }
                if grid.cell(center.0, center.1).overlay_id.is_some_and(|id| {
                    registry
                        .flags(id)
                        .is_some_and(|flags| flags.is_veinhole_monster)
                }) {
                    grid.clear_overlay(center.0, center.1);
                    if let Some(terrain) = world.map.resolved_terrain.as_mut() {
                        recalc_overlay_passability(grid, terrain, registry, center.0, center.1);
                    }
                }
            }
            changed_cells.extend(owned);
            changed_cells.push(center);
            world.terrain_objects.remove_veinhole(stable_id);
        }
    }
    if !changed_cells.is_empty() {
        world.dirty_cells.mark_radar(changed_cells);
    }
}

/// `IsVeins=` animation AI: stop on a cell that no longer carries a mature
/// vein or a grounded first occupier, otherwise collect every eligible
/// occupier to damage on even scenario frames.
pub(crate) fn plan_anim_attack(
    map: &WorldMap,
    substrate: &ObjectSubstrate,
    interner: &mut StringInterner,
    session: &ScenarioSession,
    rules: &RuleSet,
    location: crate::sim::anim_class::AnimWorldCoord,
) -> VeinAnimAttackPlan {
    let cell = (
        crate::util::lepton::lepton_to_cell_packed(location.x) as u16,
        crate::util::lepton::lepton_to_cell_packed(location.y) as u16,
    );
    let Some((overlay_id, overlay_data)) = map.overlay_grid.as_ref().map(|grid| {
        let overlay = grid.cell(cell.0, cell.1);
        (overlay.overlay_id, overlay.overlay_data)
    }) else {
        return VeinAnimAttackPlan {
            cell,
            keep_alive: false,
            warhead: None,
            damage: 0,
            targets: Vec::new(),
        };
    };
    let slope = map
        .resolved_terrain
        .as_ref()
        .and_then(|terrain| terrain.cell(cell.0, cell.1))
        .map_or(0, |data| data.slope_type);
    let occupants: Vec<u64> = substrate
        .occupancy
        .get(cell.0, cell.1)
        .map(|occupancy| {
            occupancy
                .iter_layer(crate::sim::movement::locomotor::MovementLayer::Ground)
                .map(|member| member.entity_id)
                .collect()
        })
        .unwrap_or_default();
    let heights: Vec<(u64, i32)> = {
        let cells = map
            .resolved_terrain
            .as_ref()
            .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
        occupants
            .iter()
            .map(|&id| {
                let height =
                    substrate
                        .entities
                        .get_with_status(id)
                        .map_or(0, |(entity, status)| {
                            crate::sim::movement::air_movement::queried_flight_height(
                                entity,
                                status.on_bridge(),
                                cells.as_ref(),
                            )
                        });
                (id, height)
            })
            .collect()
    };
    let first_height = heights.first().map_or(0, |&(_, height)| height);
    let invalid = overlay_id != Some(VEINS_OVERLAY_ID)
        || overlay_data < FIRST_SOLID_VEIN
        || slope != 0
        || occupants.is_empty()
        || first_height > 0;
    let mut warhead = None;
    let mut damage = 0;
    let mut targets = Vec::new();
    if session.binary_frame() % 2 == 0
        && let Some(warhead_name) = rules.general.veinhole_warhead.as_deref()
        && let Some(warhead_type) = rules.warhead(warhead_name)
    {
        let resolved_warhead = interner.intern(&warhead_type.id);
        let vein_damage = rules.general.vein_damage;
        if vein_damage > 0 {
            targets = heights
                .into_iter()
                .filter_map(|(id, height)| {
                    if height > 5 {
                        return None;
                    }
                    let (entity, core) = substrate.entities.get_with_core(id)?;
                    let object_type = interner.object_type(entity.type_ref(), rules)?;
                    if !matches!(
                        entity.category(),
                        crate::map::entities::EntityCategory::Unit
                            | crate::map::entities::EntityCategory::Infantry
                            | crate::map::entities::EntityCategory::Aircraft
                            | crate::map::entities::EntityCategory::Structure
                    ) || object_type.immune_to_veins
                        || crate::sim::combat::veterancy::has_weapon_ability(
                            entity.veterancy.rank_kind(),
                            object_type,
                            crate::rules::object_type::Ability::VeinProof,
                        )
                        || !core.is_alive()
                    {
                        return None;
                    }
                    Some(id)
                })
                .collect();
            warhead = Some(resolved_warhead);
            damage = vein_damage;
        }
    }
    VeinAnimAttackPlan {
        cell,
        keep_alive: !invalid,
        warhead,
        damage,
        targets,
    }
}

/// Spawn `[AudioVisual] VeinAttack=` on one mature weed cell.
fn spawn_vein_attack(world: &mut VeinWorld<'_>, cell: (u16, u16), rules: &RuleSet) -> bool {
    let Some(name) = rules.general.vein_attack.as_deref() else {
        return false;
    };
    let at = crate::sim::movement::navcom::target_cell_coord(
        cell.0,
        cell.1,
        world
            .map
            .resolved_terrain
            .as_ref()
            .map(crate::map::resolved_terrain::NativeCellQuery::canonical)
            .as_ref(),
    );
    crate::sim::anim_class::spawn_named_anim(
        world.placement_scope_depth,
        world.substrate,
        world.interner,
        world.terrain_objects,
        world.ore_growth_config,
        world.ore_growth_state,
        world.session,
        world.scenario_rng,
        world.native_unique_ids,
        world.lifecycle_test_events,
        world.sound_events,
        world.projectiles,
        world.waves,
        &mut world.map.resolved_terrain,
        &world.map.shared_cell_dummy,
        &mut world.map.overlay_grid,
        &mut world.map.smudge_grid,
        world.dirty_cells,
        world.alpha_shapes,
        rules,
        name,
        crate::sim::anim_class::AnimWorldCoord {
            x: at.x,
            y: at.y,
            z: at.z,
        },
        0,
        0x600,
        0,
    )
}

/// `VeinholeMonsterClass::AI`'s open-mouth arm: `GasSystem->Spawn_Particle`
/// for `GasCloudM1`, then the native drift override. The particle's own
/// constructor draws happen first, exactly as `Spawn_Particle` does.
fn spawn_vein_gas(world: &mut VeinWorld<'_>, cell: (u16, u16), rules: &RuleSet) -> bool {
    let Some(kind) = rules.p_type_id_by_name("GasCloudM1") else {
        return false;
    };
    let cells = world
        .map
        .resolved_terrain
        .as_ref()
        .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
    let at = crate::sim::movement::navcom::target_cell_coord(cell.0, cell.1, cells.as_ref());
    let coords = glam::IVec3::new(at.x, at.y, at.z.wrapping_add(400));
    let Some(id) = crate::sim::particles::gas::spawn_gas_particle(
        world.substrate,
        world.interner,
        world.terrain_objects,
        world.scenario_rng,
        world.native_unique_ids,
        world.lifecycle_test_events,
        world.projectiles,
        world.waves,
        world.map.resolved_terrain.as_ref(),
        world.map.smudge_grid.as_ref(),
        world.alpha_shapes,
        kind,
        coords,
        rules,
    ) else {
        return false;
    };
    let angle = vein_random_double(world.scenario_rng) * std::f64::consts::TAU;
    let drift = [
        (libm::cos(angle) * 8.0) as i32,
        (libm::sin(angle) * 8.0) as i32,
        12,
    ];
    crate::sim::particles::gas::set_gas_drift(world.substrate, id, drift)
}

/// Open-mouth frame test from `VeinholeMonsterClass::AI`: table value 11 is
/// the held-open mouth.
#[inline]
fn mouth_is_open(state: MouthState, stage: i32) -> bool {
    usize::try_from(stage)
        .ok()
        .and_then(|stage| MOUTH_FRAME[state.index()].get(stage))
        .is_some_and(|frame| *frame == 11)
}

/// `CellClass::Trigger_Veins`: attach the `VeinAttack` animation to one
/// mature, flat vein cell when a grounded, non-immune techno occupies it and
/// no `IsVeins` animation is already attached. Native calls this on movement
/// arrival and at the end of `Place_Veins`, never from a per-frame field scan.
pub(crate) fn trigger_veins_at(world: &mut VeinWorld<'_>, rules: &RuleSet, cell: (u16, u16)) {
    if rules.general.vein_attack.is_none()
        || !rules
            .overlay_registry()
            .flags(VEINS_OVERLAY_ID)
            .is_some_and(|flags| flags.is_veins)
    {
        return;
    }
    let Some(grid) = world.map.overlay_grid.as_ref() else {
        return;
    };
    let overlay = grid.cell(cell.0, cell.1);
    if overlay.overlay_id != Some(VEINS_OVERLAY_ID) || overlay.overlay_data < FIRST_SOLID_VEIN {
        return;
    }
    if world
        .map
        .resolved_terrain
        .as_ref()
        .and_then(|terrain| terrain.hot_cell_at(cell.0, cell.1))
        .is_none_or(|data| data.slope_type != 0)
    {
        return;
    }
    if world.terrain_objects.vein_anim_attached(cell) {
        return;
    }
    let cells = world
        .map
        .resolved_terrain
        .as_ref()
        .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
    let eligible = world
        .substrate
        .occupancy
        .get(cell.0, cell.1)
        .map(|occupancy| {
            occupancy
                .iter_layer(crate::sim::movement::locomotor::MovementLayer::Ground)
                .filter(|member| {
                    vein_occupier_is_eligible(
                        &world.substrate.entities,
                        world.interner,
                        rules,
                        member.entity_id,
                        cells.as_ref(),
                    )
                })
                .count()
        })
        .unwrap_or(0);
    // TS creates one `VeinAttack` animation per eligible occupier in the
    // same call; the cell flag only blocks later calls, not this loop.
    let mut spawned = false;
    for _ in 0..eligible {
        spawned |= spawn_vein_attack(world, cell, rules);
    }
    if spawned {
        // CellClass::Trigger_Veins sets IsAnimAttached only when a new
        // VeinAttack was actually constructed.
        world.terrain_objects.attach_vein_anim(cell);
    }
}

fn vein_occupier_is_eligible(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    id: u64,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
) -> bool {
    let Some((entity, core)) = entities.get_with_core(id) else {
        return false;
    };
    let Some(object_type) = interner.object_type(entity.type_ref(), rules) else {
        return false;
    };
    matches!(
        entity.category(),
        crate::map::entities::EntityCategory::Unit
            | crate::map::entities::EntityCategory::Infantry
            | crate::map::entities::EntityCategory::Aircraft
            | crate::map::entities::EntityCategory::Structure
    ) && core.is_alive()
        && !object_type.immune_to_veins
        && !crate::sim::combat::veterancy::has_weapon_ability(
            entity.veterancy.rank_kind(),
            object_type,
            crate::rules::object_type::Ability::VeinProof,
        )
        && crate::sim::movement::air_movement::queried_flight_height(
            entity,
            core.status().on_bridge(),
            cells,
        ) <= 5
}

#[cfg(all(test, tests_sim_t_z))]
mod tests {
    use super::*;
    use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};
    use crate::rules::ini_parser::IniFile;
    use crate::sim::overlay_grid::OverlayGrid;

    fn vein_world(sim: &mut Simulation) -> VeinWorld<'_> {
        VeinWorld {
            placement_scope_depth: sim.object_placement_scope.depth(),
            substrate: &mut sim.substrate,
            interner: &mut sim.interner,
            terrain_objects: &mut sim.terrain_objects,
            ore_growth_config: &sim.ore_growth_config,
            ore_growth_state: &mut sim.ore_growth_state,
            session: &sim.session,
            scenario_rng: &mut sim.scenario_rng,
            native_unique_ids: &mut sim.native_unique_ids,
            lifecycle_test_events: &mut sim.lifecycle_test_events,
            sound_events: &mut sim.sound_events,
            projectiles: &mut sim.projectiles,
            waves: &mut sim.waves,
            map: &mut sim.map,
            dirty_cells: &mut sim.dirty_cells,
            alpha_shapes: &mut sim.alpha_shapes,
        }
    }

    fn tick(sim: &mut Simulation, rules: &RuleSet, registry: &OverlayTypeRegistry) {
        super::tick(&mut vein_world(sim), rules, registry);
    }

    fn grow(
        sim: &mut Simulation,
        runtime: &mut VeinholeRuntime,
        registry: &OverlayTypeRegistry,
        stable_id: u64,
        rules: &RuleSet,
        max_growth: i32,
        frame: u32,
        changed_cells: &mut Vec<(u16, u16)>,
    ) {
        super::grow(
            &mut vein_world(sim),
            runtime,
            registry,
            stable_id,
            rules,
            max_growth,
            frame,
            changed_cells,
        );
    }

    fn mouth_ai(
        sim: &mut Simulation,
        runtime: &mut VeinholeRuntime,
        rules: &RuleSet,
        center: (u16, u16),
    ) {
        super::mouth_ai(&mut vein_world(sim), runtime, rules, center);
    }

    const WIDTH: u16 = 16;
    const HEIGHT: u16 = 16;
    const VEINHOLE: (u16, u16) = (8, 8);

    fn test_rules() -> RuleSet {
        let mut text = String::from(
            "[General]\n\
             VeinholeGrowthRate=300\n\
             VeinholeShrinkRate=100\n\
             MaxVeinholeGrowth=2000\n\
             VeinDamage=5\n\
             VeinholeTypeClass=VEINTREE\n\
             [CombatDamage]\nVeinholeWarhead=VeinholeWH\nMaxDamage=1000\n\
             [AudioVisual]\nVeinAttack=VEINATAC\n\
             [InfantryTypes]\n\
             [VehicleTypes]\n0=TESTUNIT\n1=PLAIN\n\
             [AircraftTypes]\n\
             [BuildingTypes]\n\
             [TerrainTypes]\n0=VEINTREE\n\
             [Animations]\n0=VEINATAC\n\
             [Warheads]\n0=VeinholeWH\n1=NormalWH\n\
             [TESTUNIT]\nStrength=100\nArmor=heavy\nImmuneToVeins=yes\n\
             [PLAIN]\nStrength=100\nArmor=heavy\n\
             [VEINTREE]\nIsVeinhole=true\nStrength=10\nArmor=None\nLegalTarget=true\n\
             [VeinholeWH]\nVeinhole=yes\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [NormalWH]\nWood=yes\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [Particles]\n0=GasCloudM1\n\
             [GasCloudM1]\nBehavesLike=Gas\nMaxEC=0\n\
             [ParticleSystems]\n0=GasCloudSys\n\
             [GasCloudSys]\nBehavesLike=Gas\nHoldsWhat=GasCloudM1\n\
             [OverlayTypes]\n",
        );
        for index in 0..=VEINHOLE_OVERLAY_ID {
            text.push_str(&format!("{index}=OV{index}\n"));
        }
        text.push_str("[OV126]\nIsVeins=yes\n[OV167]\nIsVeinholeMonster=yes\n");
        RuleSet::from_ini(&IniFile::from_str(&text)).expect("veinhole rules")
    }

    fn test_registry() -> OverlayTypeRegistry {
        let mut text = String::from("[OverlayTypes]\n");
        for index in 0..=VEINHOLE_OVERLAY_ID {
            text.push_str(&format!("{index}=OV{index}\n"));
        }
        text.push_str("[OV126]\nIsVeins=yes\n[OV167]\nIsVeinholeMonster=yes\n");
        OverlayTypeRegistry::from_ini(&IniFile::from_str(&text), None)
    }

    fn flat_terrain() -> ResolvedTerrainGrid {
        let cells = (0..HEIGHT)
            .flat_map(|ry| {
                (0..WIDTH).map(move |rx| ResolvedTerrainCell {
                    rx,
                    ry,
                    ..crate::map::resolved_terrain::test_retail_clear_cell(rx, ry)
                })
            })
            .collect();
        ResolvedTerrainGrid::from_cells(WIDTH, HEIGHT, cells)
    }

    fn world() -> (Simulation, RuleSet, OverlayTypeRegistry) {
        let rules = test_rules();
        let registry = test_registry();
        let mut sim = Simulation::new();
        sim.map.overlay_grid = Some(OverlayGrid::new(WIDTH, HEIGHT));
        sim.install_resolved_terrain_for_new_map(flat_terrain());
        (sim, rules, registry)
    }

    fn place_monster(sim: &mut Simulation, rules: &RuleSet, registry: &OverlayTypeRegistry) -> u64 {
        let grid = sim.map.overlay_grid.as_mut().unwrap();
        grid.place_overlay(VEINHOLE.0, VEINHOLE.1, VEINHOLE_OVERLAY_ID, 0);
        grid.place_overlay(
            VEINHOLE.0,
            VEINHOLE.1 + 1,
            VEINS_OVERLAY_ID,
            FIRST_SOLID_VEIN,
        );
        construct_monsters(sim, rules, registry, false);
        *sim.terrain_objects
            .veinhole_ids()
            .first()
            .expect("one monster")
    }

    fn place_growing_monster(
        sim: &mut Simulation,
        rules: &RuleSet,
        registry: &OverlayTypeRegistry,
    ) -> u64 {
        let grid = sim.map.overlay_grid.as_mut().unwrap();
        grid.place_overlay(VEINHOLE.0, VEINHOLE.1, VEINHOLE_OVERLAY_ID, 0);
        grid.place_overlay(
            VEINHOLE.0,
            VEINHOLE.1 + 1,
            VEINS_OVERLAY_ID,
            FIRST_SOLID_VEIN,
        );
        // `Build_Growth_Queue` only queues a vein that still has room to
        // thicken; a lone mature cell would wait forever.
        grid.place_overlay(VEINHOLE.0, VEINHOLE.1 + 2, VEINS_OVERLAY_ID, 0x20);
        construct_monsters(sim, rules, registry, false);
        *sim.terrain_objects
            .veinhole_ids()
            .first()
            .expect("one monster")
    }

    #[test]
    fn unlimbo_triggers_vein_attack_on_a_mature_cell() {
        let (mut sim, mut rules, _) = world();
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(
            &IniFile::from_str(
                "[Animations]\n0=VEINATAC\n[VEINATAC]\nIsVeins=yes\nRate=100\nLoopCount=-1\n",
            ),
        ));
        let owner = sim.interner.intern("Americans");
        let type_ref = sim.interner.intern("PLAIN");
        let (mut entity, entity_hot) =
            crate::sim::game_entity::GameEntity::new_at_frame_zero_for_test(
                1,
                VEINHOLE.0,
                VEINHOLE.1,
                0,
                0,
                owner,
                crate::sim::combat::Health::new(100),
                type_ref,
                crate::map::entities::EntityCategory::Unit,
                0,
                5,
                false,
            );
        entity.set_category_for_test(crate::map::entities::EntityCategory::Unit);
        sim.substrate.entities.insert_pair((entity, entity_hot));
        sim.map.overlay_grid.as_mut().unwrap().place_overlay(
            VEINHOLE.0,
            VEINHOLE.1,
            VEINS_OVERLAY_ID,
            FIRST_SOLID_VEIN,
        );

        let outcome = sim.try_reveal_entity_with_context(
            1,
            crate::sim::world::lifecycle::RevealRequest {
                position: crate::sim::world::lifecycle::RevealPosition::new(
                    VEINHOLE.0,
                    VEINHOLE.1,
                    0,
                    None,
                    crate::util::fixed_math::SimFixed::from_num(128),
                    crate::util::fixed_math::SimFixed::from_num(128),
                ),
                placement: crate::sim::world::lifecycle::PlacementEvidence::MarkSucceeded,
                logic_eligible: true,
            },
            crate::sim::world::lifecycle::UninitContext::new(&rules),
        );

        assert!(
            matches!(
                outcome,
                crate::sim::world::lifecycle::RevealOutcome::Revealed { .. }
            ),
            "unlimbo outcome: {outcome:?}"
        );
        assert_eq!(
            sim.substrate.anims.iter().count(),
            1,
            "ObjectClass::Unlimbo must trigger the mature cell once"
        );
        let anim_id = *sim
            .substrate
            .anims
            .iter()
            .next()
            .expect("vein attack animation")
            .0;
        assert!(
            sim.terrain_objects
                .vein_anim_attached((VEINHOLE.0, VEINHOLE.1)),
            "Trigger_Veins raises the cell's IsAnimAttached bit"
        );
        // The test ART receipt does not mark VEINATAC as an ART-read type, so
        // carry the type bit the production spawn copies from `config.is_veins`.
        sim.substrate
            .anims
            .get_mut(anim_id)
            .expect("vein attack animation")
            .runtime_mut_for_test()
            .is_veins = true;
        sim.conceal(anim_id);
        assert!(
            !sim.terrain_objects
                .vein_anim_attached((VEINHOLE.0, VEINHOLE.1)),
            "AnimClass::Limbo clears the cell bit for an IsVeins animation"
        );
    }

    #[test]
    fn monsters_update_in_native_reverse_order() {
        let (mut sim, rules, registry) = world();
        let centers = [(5, 8), (9, 8)];
        for center in centers {
            sim.map.overlay_grid.as_mut().unwrap().place_overlay(
                center.0,
                center.1,
                VEINHOLE_OVERLAY_ID,
                0,
            );
        }
        construct_monsters(&mut sim, &rules, &registry, false);
        let ids = sim.terrain_objects.veinhole_ids();
        assert_eq!(ids.len(), 2, "two veinhole monsters");
        let contested = (7, 8);
        for (&id, &center) in ids.iter().zip(centers.iter()) {
            let mut runtime = VeinholeRuntime::new(center, 0);
            runtime.queue(contested, 0);
            sim.terrain_objects.put_veinhole_runtime(id, runtime);
        }

        tick(&mut sim, &rules, &registry);

        assert_eq!(
            sim.terrain_objects.veinhole_at(contested),
            ids.iter().copied().max(),
            "Update_All walks the monster array backwards, so the last-created hole claims first"
        );
    }

    #[test]
    fn finishing_destructor_releases_another_holes_claim_in_the_5x5_box() {
        let (mut sim, rules, registry) = world();
        for center in [(8, 8), (12, 8)] {
            sim.map.overlay_grid.as_mut().unwrap().place_overlay(
                center.0,
                center.1,
                VEINHOLE_OVERLAY_ID,
                0,
            );
        }
        construct_monsters(&mut sim, &rules, &registry, false);
        let ids = sim.terrain_objects.veinhole_ids();
        assert_eq!(ids.len(), 2, "two veinhole monsters");
        let dying = ids[0];
        let neighbour = ids[1];
        let cell = (8, 9);
        sim.map.overlay_grid.as_mut().unwrap().place_overlay(
            cell.0,
            cell.1,
            VEINS_OVERLAY_ID,
            0x20,
        );
        assert!(sim.terrain_objects.claim_veinhole_cell(cell, neighbour));
        let mut runtime = sim
            .terrain_objects
            .take_veinhole_runtime(dying)
            .expect("dying monster");
        runtime.begin_death();
        runtime.dead = true;
        runtime.growth_queue.clear();
        sim.terrain_objects.put_veinhole_runtime(dying, runtime);

        tick(&mut sim, &rules, &registry);

        assert_eq!(
            sim.terrain_objects.veinhole_at(cell),
            None,
            "the destructor's 5x5 pass clears and releases the neighbour's claim"
        );
        assert_eq!(
            sim.map
                .overlay_grid
                .as_ref()
                .unwrap()
                .cell(cell.0, cell.1)
                .overlay_id,
            None
        );
    }

    #[test]
    fn veinhole_rules_read_ts_keys_and_immunity() {
        let rules = test_rules();
        assert_eq!(rules.general.veinhole_growth_rate, 300);
        assert_eq!(rules.general.veinhole_shrink_rate, 100);
        assert_eq!(rules.general.max_veinhole_growth, 2000);
        assert_eq!(rules.general.vein_damage, 5);
        assert_eq!(rules.general.veinhole_type_class, "VEINTREE");
        assert_eq!(
            rules.general.veinhole_warhead.as_deref(),
            Some("VeinholeWH")
        );
        assert_eq!(rules.general.vein_attack.as_deref(), Some("VEINATAC"));
        assert!(rules.object("TESTUNIT").unwrap().immune_to_veins);
        assert!(rules.warhead("VeinholeWH").unwrap().veinhole);
        assert!(!rules.warhead("NormalWH").unwrap().veinhole);
    }

    #[test]
    fn can_place_veins_rejects_slopes_land_and_keeps_existing_veins() {
        let registry = test_registry();
        let mut grid = OverlayGrid::new(WIDTH, HEIGHT);
        let terrain = flat_terrain();
        assert!(can_place_veins(&grid, &registry, &terrain, (4, 4)));

        grid.place_overlay(4, 4, VEINS_OVERLAY_ID, 0x20);
        assert!(
            can_place_veins(&grid, &registry, &terrain, (4, 4)),
            "a young vein cell can be repainted by Place_Veins"
        );
        grid.place_overlay(5, 5, VEINHOLE_OVERLAY_ID, 0);
        let mut rock = flat_terrain();
        rock.cell_mut_for_test(5, 5).unwrap().land_type = LandType::Rock as u8;
        assert!(!can_place_veins(&grid, &registry, &rock, (5, 5)));

        let mut wet = flat_terrain();
        wet.cell_mut_for_test(6, 6).unwrap().land_type = LandType::Water as u8;
        assert!(!can_place_veins(&grid, &registry, &wet, (6, 6)));
        let mut ramp = flat_terrain();
        ramp.cell_mut_for_test(7, 7).unwrap().slope_type = 2;
        assert!(
            can_place_veins(&grid, &registry, &ramp, (7, 7)),
            "RAMP_NORTH is one of the four standard ramps"
        );
        let mut steep = flat_terrain();
        steep.cell_mut_for_test(7, 7).unwrap().slope_type = 5;
        assert!(!can_place_veins(&grid, &registry, &steep, (7, 7)));
    }

    #[test]
    fn placing_on_a_ramp_writes_ramp_data_without_painting_neighbours() {
        let registry = test_registry();
        let mut grid = OverlayGrid::new(WIDTH, HEIGHT);
        let mut terrain = Some(flat_terrain());
        terrain
            .as_mut()
            .unwrap()
            .cell_mut_for_test(7, 7)
            .unwrap()
            .slope_type = 2;
        let mut rng = crate::sim::rng::SimRng::new(0);
        let changed = place_veins(&mut grid, &mut terrain, &registry, &mut rng, (7, 7));
        assert_eq!(changed, vec![(7, 7)]);
        let overlay = grid.cell(7, 7);
        assert_eq!(overlay.overlay_id, Some(VEINS_OVERLAY_ID));
        assert!(
            (2 * 2 + FIRST_RAMP_VEIN..=2 * 2 + 1 + FIRST_RAMP_VEIN).contains(&overlay.overlay_data)
        );
        assert_eq!(grid.cell(7, 6).overlay_id, None);
    }

    #[test]
    fn monsters_claim_existing_veins_but_not_a_cell_footprint() {
        let (mut sim, rules, registry) = world();
        sim.map.overlay_grid.as_mut().unwrap().place_overlay(
            VEINHOLE.0,
            VEINHOLE.1,
            VEINHOLE_OVERLAY_ID,
            0,
        );
        sim.map.overlay_grid.as_mut().unwrap().place_overlay(
            VEINHOLE.0,
            VEINHOLE.1 + 1,
            VEINS_OVERLAY_ID,
            0x30,
        );
        construct_monsters(&mut sim, &rules, &registry, false);
        let id = *sim
            .terrain_objects
            .veinhole_ids()
            .first()
            .expect("one monster");
        let runtime = sim.terrain_objects.get(id).unwrap().veinhole().unwrap();
        assert_eq!(runtime.center(), VEINHOLE);
        assert!(
            runtime
                .owned()
                .any(|cell| cell == (VEINHOLE.0, VEINHOLE.1 + 1))
        );
        assert_eq!(
            sim.terrain_objects
                .veinhole_at((VEINHOLE.0, VEINHOLE.1 + 1)),
            Some(id)
        );
        assert_eq!(
            sim.terrain_objects.veinhole_monster_at(VEINHOLE),
            Some(id),
            "the hole cell forwards damage to the monster"
        );
        assert_eq!(
            sim.terrain_objects
                .veinhole_monster_at((VEINHOLE.0, VEINHOLE.1 + 1)),
            None,
            "a vein cell is not an IsVeinholeMonster overlay"
        );
        assert!(
            !sim.terrain_objects.cell_index().contains_key(&VEINHOLE),
            "the TS monster is not a Cell occupier"
        );
    }

    #[test]
    fn placing_a_solid_vein_draws_the_cardinal_connecting_frames() {
        let registry = test_registry();
        let mut grid = OverlayGrid::new(WIDTH, HEIGHT);
        let mut terrain = Some(flat_terrain());
        let mut rng = crate::sim::rng::SimRng::new(0);

        let changed = place_veins(&mut grid, &mut terrain, &registry, &mut rng, (4, 4));
        assert_eq!(changed.len(), 5, "the centre and its four neighbours");
        let centre = grid.cell(4, 4);
        assert_eq!(centre.overlay_id, Some(VEINS_OVERLAY_ID));
        assert!((FIRST_SOLID_VEIN..FIRST_SOLID_VEIN + 3).contains(&centre.overlay_data));

        // NEIGHBORS is north, east, south, west, so the west neighbour of
        // (5, 4) contributes bit 3 and the south neighbour of (4, 3) bit 2.
        assert_eq!(vein_frame(&grid, &registry, terrain.as_ref(), (5, 4)), 8);
        let east = grid.cell(5, 4);
        assert_eq!(east.overlay_id, Some(VEINS_OVERLAY_ID));
        assert_eq!(east.overlay_data / 3, 8);
        assert!(east.overlay_data < FIRST_SOLID_VEIN);
        assert_eq!(vein_frame(&grid, &registry, terrain.as_ref(), (4, 3)), 4);
        assert_eq!(grid.cell(4, 3).overlay_data / 3, 4);
    }

    #[test]
    fn redrawing_a_connected_cell_keeps_a_young_frame_and_isolated_cells_clear() {
        let registry = test_registry();
        let mut grid = OverlayGrid::new(WIDTH, HEIGHT);
        let mut terrain = Some(flat_terrain());
        let mut rng = crate::sim::rng::SimRng::new(0);
        grid.place_overlay(4, 4, VEINS_OVERLAY_ID, FIRST_SOLID_VEIN);
        grid.place_overlay(5, 4, VEINS_OVERLAY_ID, FIRST_SOLID_VEIN);

        let changed = redraw_veins(&mut grid, &mut terrain, &registry, &mut rng, (4, 4));
        assert!(changed.contains(&(4, 4)));
        let connected = grid.cell(4, 4);
        assert_eq!(connected.overlay_id, Some(VEINS_OVERLAY_ID));
        assert!(connected.overlay_data < FIRST_SOLID_VEIN);
        assert_eq!(connected.overlay_data / 3, 2, "east solid neighbour");

        grid.place_overlay(8, 8, VEINS_OVERLAY_ID, FIRST_SOLID_VEIN);
        redraw_veins(&mut grid, &mut terrain, &registry, &mut rng, (8, 8));
        assert_eq!(grid.cell(8, 8).overlay_id, None);
    }

    #[test]
    fn growth_checks_seen_cells_and_the_native_limits_before_its_rolls() {
        let (mut sim, rules, registry) = world();
        let stable_id = sim.substrate.allocate_stable_id();
        {
            let terrain = sim.map.resolved_terrain.as_mut().unwrap();
            for cell in [(4, 5), (6, 5), (5, 6)] {
                terrain.cell_mut_for_test(cell.0, cell.1).unwrap().land_type = LandType::Rock as u8;
            }
        }
        sim.map.overlay_grid.as_mut().unwrap().place_overlay(
            5,
            5,
            VEINS_OVERLAY_ID,
            FIRST_SOLID_VEIN,
        );

        let mut runtime = VeinholeRuntime::new((5, 5), 300);
        runtime.owned.insert((5, 5));
        runtime.queue((5, 5), 0);
        // This neighbour is already in `GlobalGrowthState`; native skips it
        // before `RandomNumber`, so it must not consume a score roll.
        runtime.seen_cells.insert((5, 4));

        let mut expected = sim.scenario_rng.clone();
        expected.next_raw_abs_modulo(5); // Grow's `count` roll
        let expected_next = expected.next_raw_abs_modulo(50);
        let mut changed = Vec::new();
        grow(
            &mut sim,
            &mut runtime,
            &registry,
            stable_id,
            &rules,
            2000,
            0,
            &mut changed,
        );
        assert_eq!(
            sim.scenario_rng.next_raw_abs_modulo(50),
            expected_next,
            "a seen neighbour must not draw a growth score"
        );

        // Native returns before its `count` roll when MaxVeinholeGrowth is
        // too small for the signed `Max - 40` / `Max - 100` gates.
        let mut tiny = VeinholeRuntime::new((5, 5), 300);
        tiny.owned.insert((5, 5));
        tiny.queue((5, 5), 0);
        let mut untouched = sim.scenario_rng.clone();
        let untouched_next = untouched.next_raw_abs_modulo(50);
        grow(
            &mut sim,
            &mut tiny,
            &registry,
            stable_id,
            &rules,
            50,
            0,
            &mut changed,
        );
        assert_eq!(
            sim.scenario_rng.next_raw_abs_modulo(50),
            untouched_next,
            "a sub-100 growth limit must not roll at all"
        );
    }

    #[test]
    fn shrinking_releases_a_neighbour_cleared_from_another_holes_claim() {
        let registry = test_registry();
        let mut grid = OverlayGrid::new(WIDTH, HEIGHT);
        let mut terrain = Some(flat_terrain());
        grid.place_overlay(4, 4, VEINS_OVERLAY_ID, FIRST_SOLID_VEIN);
        grid.place_overlay(5, 4, VEINS_OVERLAY_ID, 0x20);

        let mut runtime = VeinholeRuntime::new((4, 4), 100);
        runtime.owned.insert((4, 4));
        runtime.push_node((4, 4), 0);
        runtime.dead = true;
        let mut store = crate::sim::terrain_object::TerrainObjectStore::default();
        assert!(store.claim_veinhole_cell((4, 4), 11));
        assert!(store.claim_veinhole_cell((5, 4), 12));

        let mut rng = crate::sim::rng::SimRng::new(0);
        let mut changed = Vec::new();
        shrink(
            &mut runtime,
            &mut grid,
            &mut terrain,
            &registry,
            &mut store,
            11,
            &mut rng,
            &mut changed,
        );
        assert_eq!(grid.cell(4, 4).overlay_id, None);
        assert_eq!(grid.cell(5, 4).overlay_id, None);
        assert_eq!(store.veinhole_at((4, 4)), None);
        assert_eq!(
            store.veinhole_at((5, 4)),
            None,
            "the other hole's now-empty young cell must lose its stale claim"
        );
    }

    #[test]
    fn growth_places_mature_veins_and_shrink_clears_them() {
        let (mut sim, rules, registry) = world();
        let id = place_growing_monster(&mut sim, &rules, &registry);
        sim.session.set_vein_growth(1);
        let mut runtime = sim
            .terrain_objects
            .get(id)
            .unwrap()
            .veinhole()
            .unwrap()
            .clone();
        runtime.growth_timer = 1;
        sim.terrain_objects
            .put_veinhole_runtime(id, runtime.clone());
        tick(&mut sim, &rules, &registry);
        let grown = sim.terrain_objects.get(id).unwrap().veinhole().unwrap();
        assert!(grown.owned_len() > 2);
        assert!(grown.owned_len() <= 7);
        for cell in grown.owned() {
            let overlay = sim.map.overlay_grid.as_ref().unwrap().cell(cell.0, cell.1);
            assert_eq!(overlay.overlay_id, Some(VEINS_OVERLAY_ID));
            assert!(overlay.overlay_data >= FIRST_SOLID_VEIN);
            assert_eq!(sim.terrain_objects.veinhole_at(cell), Some(id));
        }

        let before: BTreeSet<_> = grown.owned().collect();
        let before_mature = before
            .iter()
            .filter(|&&cell| is_mature_vein(sim.map.overlay_grid.as_ref().unwrap(), cell))
            .count();
        let mut runtime = grown.clone();
        runtime.begin_death();
        runtime.dead = true;
        runtime.growth_queue.clear();
        runtime.growth_timer = 1;
        sim.terrain_objects.put_veinhole_runtime(id, runtime);
        tick(&mut sim, &rules, &registry);
        let after = sim
            .terrain_objects
            .get(id)
            .and_then(crate::sim::terrain_object::TerrainObjectState::veinhole)
            .expect("the connected body is still shrinking")
            .clone();
        assert!(
            after
                .owned()
                .filter(|&cell| is_mature_vein(sim.map.overlay_grid.as_ref().unwrap(), cell))
                .count()
                < before_mature,
            "one to four mature cells lose a growth stage"
        );
        assert!(after.owned_len() <= before.len());
        for cell in before.difference(&after.owned().collect()) {
            assert_ne!(
                sim.map
                    .overlay_grid
                    .as_ref()
                    .unwrap()
                    .cell(cell.0, cell.1)
                    .overlay_id,
                Some(VEINS_OVERLAY_ID),
                "cells dropped from the body lose their vein overlay"
            );
        }
    }

    #[test]
    fn an_old_terrain_snapshot_defaults_the_monster_runtime() {
        let (mut sim, rules, registry) = world();
        let id = place_monster(&mut sim, &rules, &registry);
        let mut value =
            serde_json::to_value(sim.terrain_objects.get(id).unwrap()).expect("terrain json");
        assert!(value.get("veinhole").is_some());
        value.as_object_mut().unwrap().remove("veinhole");
        let restored: crate::sim::terrain_object::TerrainObjectState =
            serde_json::from_value(value).expect("old terrain save");
        assert!(restored.veinhole().is_none());
    }

    #[test]
    fn only_a_veinhole_warhead_damages_and_death_clears_the_center() {
        let (mut sim, rules, registry) = world();
        let id = place_monster(&mut sim, &rules, &registry);
        let normal = rules.warhead("NormalWH").unwrap();
        let mut finalizing = BTreeSet::new();
        let mut damage = 1;
        assert!(matches!(
            sim.terrain_objects.receive_damage(
                &mut finalizing,
                id,
                VEINHOLE,
                &mut damage,
                0,
                &normal,
                &rules,
                &sim.interner,
                false,
                false,
            ),
            crate::sim::terrain_object::TerrainAreaReceiveResult::Ignored
        ));
        let vein = rules.warhead("VeinholeWH").unwrap();
        let mut damage = 10;
        let result = sim.terrain_objects.receive_damage(
            &mut finalizing,
            id,
            VEINHOLE,
            &mut damage,
            0,
            &vein,
            &rules,
            &sim.interner,
            false,
            false,
        );
        assert!(
            matches!(
                result,
                crate::sim::terrain_object::TerrainAreaReceiveResult::Damaged { remaining: 0 }
            ),
            "damage result {result:?}, raw {damage}"
        );
        let runtime = sim.terrain_objects.get(id).unwrap().veinhole().unwrap();
        assert_eq!(
            runtime.desired_state,
            MouthState::Dying,
            "Take_Damage only asks for the dying pose"
        );
        assert!(
            !runtime.dead,
            "IsDead stays clear until Destroy_Monster finishes the pose"
        );

        let mut runtime = runtime.clone();
        runtime.growth_timer = 2;
        sim.terrain_objects.put_veinhole_runtime(id, runtime);
        tick(&mut sim, &rules, &registry);
        assert_eq!(
            sim.map
                .overlay_grid
                .as_ref()
                .unwrap()
                .cell(VEINHOLE.0, VEINHOLE.1)
                .overlay_id,
            Some(VEINHOLE_OVERLAY_ID),
            "the hole keeps its centre through the death animation"
        );
        assert_eq!(
            sim.terrain_objects
                .get(id)
                .unwrap()
                .veinhole()
                .unwrap()
                .mouth_state(),
            MouthState::Dying
        );

        // The entry stage is 5 and a stage step takes four logic frames, so
        // `Destroy_Monster` replaces the centre after 24 visits.
        for _ in 0..64 {
            tick(&mut sim, &rules, &registry);
            if sim
                .map
                .overlay_grid
                .as_ref()
                .unwrap()
                .cell(VEINHOLE.0, VEINHOLE.1)
                .overlay_id
                != Some(VEINHOLE_OVERLAY_ID)
            {
                break;
            }
        }
        assert_ne!(
            sim.map
                .overlay_grid
                .as_ref()
                .unwrap()
                .cell(VEINHOLE.0, VEINHOLE.1)
                .overlay_id,
            Some(VEINHOLE_OVERLAY_ID),
            "Destroy_Monster turns the centre into plain veins"
        );

        if let Some(mut runtime) = sim.terrain_objects.take_veinhole_runtime(id) {
            runtime.growth_queue.clear();
            runtime.growth_timer = 1;
            sim.terrain_objects.put_veinhole_runtime(id, runtime);
            tick(&mut sim, &rules, &registry);
        }
        assert!(sim.terrain_objects.veinhole_ids().is_empty());
        assert_eq!(
            sim.terrain_objects.veinhole_monster_at(VEINHOLE),
            None,
            "the finished centre no longer forwards damage"
        );
        assert_ne!(
            sim.map
                .overlay_grid
                .as_ref()
                .unwrap()
                .cell(VEINHOLE.0, VEINHOLE.1)
                .overlay_id,
            Some(VEINHOLE_OVERLAY_ID)
        );
    }

    #[test]
    fn a_dead_monster_still_destroys_after_another_pass_cleared_its_center() {
        let (mut sim, rules, registry) = world();
        let id = place_monster(&mut sim, &rules, &registry);
        let mut runtime = sim
            .terrain_objects
            .take_veinhole_runtime(id)
            .expect("monster runtime");
        runtime.begin_death();
        runtime.growth_timer = 1;
        sim.terrain_objects.put_veinhole_runtime(id, runtime);
        // Another monster's 5x5 destructor, or a script, may clear the
        // centre before this monster's death pose finishes.
        sim.map
            .overlay_grid
            .as_mut()
            .unwrap()
            .clear_overlay(VEINHOLE.0, VEINHOLE.1);

        // The entry stage is 5 and a stage step takes four logic frames.
        for _ in 0..64 {
            tick(&mut sim, &rules, &registry);
            let dead = sim
                .terrain_objects
                .get(id)
                .and_then(|obj| obj.veinhole())
                .is_some_and(|runtime| runtime.dead);
            if dead {
                break;
            }
        }

        let runtime = sim
            .terrain_objects
            .get(id)
            .and_then(|obj| obj.veinhole())
            .expect("the shrinking runtime stays until its queue drains");
        assert!(
            runtime.dead,
            "Destroy_Monster must still run without its centre overlay"
        );
        assert_eq!(
            sim.map
                .overlay_grid
                .as_ref()
                .unwrap()
                .cell(VEINHOLE.0, VEINHOLE.1)
                .overlay_id,
            Some(VEINS_OVERLAY_ID),
            "Destroy_Monster rewrites the centre even after it was cleared"
        );
    }

    #[test]
    fn idle_mouth_loops_on_the_native_probability_and_frame_table() {
        let (mut sim, rules, _) = world();
        sim.scenario_rng = crate::sim::rng::SimRng::with_next_draws_for_test(&[0]);
        let mut runtime = VeinholeRuntime::new(VEINHOLE, 0);

        mouth_ai(&mut sim, &mut runtime, &rules, VEINHOLE);

        assert_eq!(runtime.mouth_state(), MouthState::Idle);
        assert_eq!(runtime.control_stage, 7, "loop starts at stage - 1");
        assert_eq!(runtime.control_step, -1, "the idle mouth closes backwards");

        // Stage 7 lasts four logic frames, then stage 6 exposes frame 1.
        for _ in 0..4 {
            mouth_ai(&mut sim, &mut runtime, &rules, VEINHOLE);
        }
        assert_eq!(runtime.control_stage, 6);
        assert_eq!(
            runtime.shape_frame(),
            MOUTH_FRAME[MouthState::Idle.index()][6] - 1
        );
    }

    #[test]
    fn nearby_occupiers_alert_the_mouth_and_clearing_them_restores_idle() {
        let (mut sim, rules, _) = world();
        sim.substrate.occupancy.add(
            VEINHOLE.0,
            VEINHOLE.1 + 2,
            1,
            crate::sim::movement::locomotor::MovementLayer::Ground,
            None,
            crate::sim::occupancy::CellListInsertion::PrependNonBuilding,
        );
        let mut runtime = VeinholeRuntime::new(VEINHOLE, 0);

        mouth_ai(&mut sim, &mut runtime, &rules, VEINHOLE);

        assert_eq!(runtime.mouth_state(), MouthState::Alert);
        assert_eq!(runtime.control_stage, STATE_ENTRY_STAGE[1]);
        assert_eq!(runtime.control_step, -1);

        sim.substrate
            .occupancy
            .remove(VEINHOLE.0, VEINHOLE.1 + 2, 1);
        runtime.control_stage = STATE_TRANSITION_STAGE[1];
        mouth_ai(&mut sim, &mut runtime, &rules, VEINHOLE);

        assert_eq!(runtime.mouth_state(), MouthState::Idle);
        assert_eq!(runtime.control_stage, STATE_ENTRY_STAGE[0]);
        assert_eq!(runtime.control_step, 0);
    }

    #[test]
    fn an_alert_mouth_holds_its_pose_while_the_occupier_stays() {
        let (mut sim, rules, _) = world();
        sim.substrate.occupancy.add(
            VEINHOLE.0,
            VEINHOLE.1 + 2,
            1,
            crate::sim::movement::locomotor::MovementLayer::Ground,
            None,
            crate::sim::occupancy::CellListInsertion::PrependNonBuilding,
        );
        let mut runtime = VeinholeRuntime::new(VEINHOLE, 0);
        runtime.mouth_state = MouthState::Alert;
        runtime.desired_state = MouthState::Alert;
        runtime.control_stage = STATE_ENTRY_STAGE[MouthState::Alert.index()];
        runtime.control_step = STATE_ENTRY_STEP[MouthState::Alert.index()];
        runtime.control_timer = 1;
        runtime.logic_timer = 0;

        mouth_ai(&mut sim, &mut runtime, &rules, VEINHOLE);

        // `AI`'s ALERT branch only returns to IDLE when the occupier leaves;
        // a nearby occupier leaves the desired state alone.
        assert_eq!(runtime.mouth_state(), MouthState::Alert);
        assert_eq!(runtime.desired_state, MouthState::Alert);
        assert_eq!(
            runtime.control_stage,
            STATE_ENTRY_STAGE[MouthState::Alert.index()] - 1
        );
        assert_eq!(
            runtime.control_step,
            STATE_ENTRY_STEP[MouthState::Alert.index()]
        );
    }

    #[test]
    fn damage_wakes_an_alert_mouth_into_attacking() {
        let (mut sim, rules, _) = world();
        let mut runtime = VeinholeRuntime::new(VEINHOLE, 0);
        runtime.mouth_state = MouthState::Alert;
        runtime.desired_state = MouthState::Alert;
        runtime.control_stage = -1;
        runtime.control_step = -1;

        runtime.wake_from_damage(crate::util::fixed_math::RA2_LOGIC_FRAMES_PER_SECOND as i32);
        mouth_ai(&mut sim, &mut runtime, &rules, VEINHOLE);

        assert_eq!(runtime.desired_state, MouthState::Attacking);
        assert_eq!(runtime.control_step, 1);
        assert_eq!(runtime.control_stage, 0);
    }

    #[test]
    fn an_open_attack_mouth_puffs_one_gas_cloud_per_hold() {
        let (mut sim, rules, _) = world();
        let mut runtime = VeinholeRuntime::new(VEINHOLE, 0);
        runtime.mouth_state = MouthState::Attacking;
        runtime.desired_state = MouthState::Attacking;
        runtime.control_stage = 4;
        runtime.control_timer = 1;
        runtime.control_step = 0;
        runtime.logic_timer = 100;

        mouth_ai(&mut sim, &mut runtime, &rules, VEINHOLE);

        assert!(runtime.is_to_puff_gas);
        let system = sim
            .particle_systems()
            .gas_cloud_system()
            .expect("GasCloudSys");
        let particles = sim
            .particle_systems()
            .get(system)
            .expect("gas system")
            .particles();
        assert_eq!(particles.len(), 1);
        assert_eq!(particles[0].drift_z(), 12);
        assert!(particles[0].drift_x().abs() <= 8);
        assert!(particles[0].drift_y().abs() <= 8);

        // The same open hold does not puff again, and neither does the next
        // open frame while the latch stays raised.
        mouth_ai(&mut sim, &mut runtime, &rules, VEINHOLE);
        runtime.control_stage = 5;
        runtime.control_timer = 1;
        mouth_ai(&mut sim, &mut runtime, &rules, VEINHOLE);
        assert_eq!(
            sim.particle_systems()
                .get(system)
                .unwrap()
                .particles()
                .len(),
            1
        );

        // A closed frame drops the latch, so the next hold puffs again.
        runtime.control_stage = 2;
        runtime.control_timer = 1;
        mouth_ai(&mut sim, &mut runtime, &rules, VEINHOLE);
        assert!(!runtime.is_to_puff_gas);
        runtime.control_stage = 4;
        runtime.control_timer = 1;
        mouth_ai(&mut sim, &mut runtime, &rules, VEINHOLE);
        assert!(runtime.is_to_puff_gas);
        assert_eq!(
            sim.particle_systems()
                .get(system)
                .unwrap()
                .particles()
                .len(),
            2
        );
    }

    #[test]
    fn vein_damage_defaults_to_the_ts_constructor_two() {
        let rules = RuleSet::from_ini(&IniFile::from_str("[General]\n")).expect("empty rules");
        assert_eq!(rules.general.vein_damage, 2);
        assert_eq!(rules.general.max_veinhole_growth, 1000);
        assert_eq!(rules.general.veinhole_growth_rate, 100);
        assert_eq!(rules.general.veinhole_shrink_rate, 100);
    }

    #[test]
    fn construct_without_a_monster_type_still_scrubs_unclaimed_veins() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nVeinholeTypeClass=VEINTREE\n",
        ))
        .expect("rules without TerrainTypes");
        let registry = test_registry();
        let mut sim = Simulation::new();
        sim.map.overlay_grid = Some(OverlayGrid::new(WIDTH, HEIGHT));
        sim.install_resolved_terrain_for_new_map(flat_terrain());
        sim.map.overlay_grid.as_mut().unwrap().place_overlay(
            4,
            4,
            VEINS_OVERLAY_ID,
            FIRST_SOLID_VEIN,
        );
        construct_monsters(&mut sim, &rules, &registry, false);
        assert_eq!(
            sim.map.overlay_grid.as_ref().unwrap().cell(4, 4).overlay_id,
            None,
            "an unclaimed vein is plain ground when no monster type exists"
        );
    }

    #[test]
    fn retail_overlay_126_without_is_veins_is_not_scrubbed() {
        let rules = test_rules();
        let mut text = String::from("[OverlayTypes]\n");
        for index in 0..=VEINHOLE_OVERLAY_ID {
            text.push_str(&format!("{index}=OV{index}\n"));
        }
        text.push_str("[OV167]\nIsVeinholeMonster=yes\n");
        let registry = OverlayTypeRegistry::from_ini(&IniFile::from_str(&text), None);
        let mut sim = Simulation::new();
        sim.map.overlay_grid = Some(OverlayGrid::new(WIDTH, HEIGHT));
        sim.install_resolved_terrain_for_new_map(flat_terrain());
        sim.map.overlay_grid.as_mut().unwrap().place_overlay(
            4,
            4,
            VEINS_OVERLAY_ID,
            FIRST_SOLID_VEIN,
        );
        construct_monsters(&mut sim, &rules, &registry, false);
        assert_eq!(
            sim.map.overlay_grid.as_ref().unwrap().cell(4, 4).overlay_id,
            Some(VEINS_OVERLAY_ID),
            "retail YR's unrelated overlay 126 must survive"
        );
    }

    #[test]
    fn an_existing_veintree_at_a_hole_becomes_the_monster() {
        let (mut sim, rules, registry) = world();
        let type_ref = sim.interner.intern("VEINTREE");
        let state = crate::sim::terrain_object::TerrainObjectState::for_test(
            77, type_ref, VEINHOLE.0, VEINHOLE.1,
        );
        sim.terrain_objects.insert_constructed(state, false);
        sim.terrain_objects.add_to_cell(77, VEINHOLE);
        sim.map.overlay_grid.as_mut().unwrap().place_overlay(
            VEINHOLE.0,
            VEINHOLE.1,
            VEINHOLE_OVERLAY_ID,
            0,
        );
        construct_monsters(&mut sim, &rules, &registry, false);
        assert_eq!(
            sim.terrain_objects.veinhole_ids(),
            vec![77],
            "the pre-veinhole Terrain object receives the runtime"
        );
        assert_eq!(
            sim.terrain_objects.id_at(VEINHOLE),
            None,
            "the monster must leave the Cell occupier list, as the TS object is not Terrain"
        );
        assert_eq!(
            sim.terrain_objects
                .get(77)
                .unwrap()
                .veinhole()
                .unwrap()
                .center(),
            VEINHOLE
        );
        sim.terrain_objects.remove_veinhole(77);
        assert_eq!(
            sim.terrain_objects.id_at(VEINHOLE),
            None,
            "a pre-existing VEINTREE must leave the cell list when the monster retires"
        );
    }
}
