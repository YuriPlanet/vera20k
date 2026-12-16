//! Whether its land army reaches the enemy once it mends a broken bridge or
//! breaks through walls (`RepairableReach=`), and which bridges open the most
//! when mended (`MendRoutes=`).
//!
//! The zone grid says what a land unit reaches now. A bridge that fell
//! leaves its two banks in two zones; while the bridge's repair hut stands
//! where an engineer gets to, the commander counts the banks as joined: the
//! way is cut until the bridge is mended, not closed. Walls are crossed the
//! same way: the zones of a unit that breaks or crushes them
//! (`MovementZone=Destroyer`, and `InfantryDestroyer` for infantry) say where
//! the army gets once it breaks through. Only a way neither opens is closed:
//! true water, a bridge without a hut, a hut on the far bank only.
//!
//! Everything here is read from the match each think and never saved: a
//! loaded game finds the same answer at its first think.

use super::*;
use crate::sim::bridge_state::Axis;
use crate::sim::bridge_state::ordinary;
use crate::sim::bridge_state::ramp_repair::Family;

/// The longest gap, in cells, between the two banks of a bridge that it
/// looks across.
const GAP_MOST: i32 = 40;
/// How near a broken bridge's end a repair hut stands to be that bridge's,
/// in cells.
const HUT_NEAR: i32 = 6;
/// The enemy base counts as reached within this many cells (as the land
/// reach itself, [`super::reaches`]).
const ENEMY_RADIUS: i32 = 5;
/// Rough frames an engineer takes per cell of its way, and to be trained;
/// and the frames breaking through walls takes. For the log and the order of
/// fixes only.
const ENGINEER_CELL_FRAMES: u32 = 20;
const ENGINEER_FRAMES: u32 = 600;
const BREACH_FRAMES: u32 = 900;

/// What its land army reaches of the enemy base.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LandReach {
    /// By land now.
    Yes,
    /// Once it mends bridges or breaks through walls.
    AfterFix(Fix),
    /// Not by land: water, or a bridge nothing mends.
    No,
}

impl LandReach {
    /// The way is open or opens with a fix: it plans as on a land map.
    pub(crate) fn open(&self) -> bool {
        !matches!(self, Self::No)
    }

    /// The fix that opens the way, if the way is cut.
    pub(crate) fn fix(&self) -> Option<&Fix> {
        match self {
            Self::AfterFix(fix) => Some(fix),
            _ => None,
        }
    }
}

/// What opens a cut way.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Fix {
    /// The repair huts of the broken bridges on the way, each by its id.
    pub(crate) huts: Vec<(u64, (u16, u16))>,
    /// Broken bridges on the way whose repair hut it has not seen: a cell at
    /// the end of each, where a scout looks for the hut.
    pub(crate) unseen: Vec<(u16, u16)>,
    /// Walls (or other obstacles a crushing or wall-breaking unit passes)
    /// stand in the way.
    pub(crate) walls: bool,
    /// About how many frames the fix takes.
    pub(crate) eta: u32,
}

impl Fix {
    pub(crate) fn describe(&self) -> String {
        let mut parts = Vec::new();
        if !self.huts.is_empty() {
            let cells: Vec<_> = self.huts.iter().map(|hut| hut.1).collect();
            parts.push(format!("mending the bridges of the huts at {cells:?}"));
        }
        if !self.unseen.is_empty() {
            parts.push(format!(
                "mending the bridges at {:?} (huts not seen yet)",
                self.unseen
            ));
        }
        if self.walls {
            parts.push("breaking through walls".to_owned());
        }
        format!("{}, in about {} frames", parts.join(" and "), self.eta)
    }
}

/// What one think learns of its land way, for the rest of the think and the
/// production plan after it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Outlook {
    /// `RepairableReach=`: whether its land army reaches the enemy base.
    pub(crate) land: Option<LandReach>,
    /// `MendRoutes=`: the bridges worth mending.
    pub(crate) mends: Mends,
}

/// The broken bridges worth an engineer (`MendRoutes=`), the most worth
/// first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Mends {
    /// The huts of the bridges on the way to the enemy.
    pub(crate) way: Vec<u64>,
    /// The huts of the bridges that join its home to ore, its refineries or
    /// its miners.
    pub(crate) ore: Vec<u64>,
    /// Broken bridges on the way to the enemy whose hut it has not seen: a
    /// cell at the end of each, to look at.
    pub(crate) look: Vec<(u16, u16)>,
    /// For each bank in [`Self::look`], the next unseen cell within `HUT_NEAR`
    /// on that bank's land zone so an engineer finishes sweeping the hut
    /// search neighborhood even after `bank` itself enters sight.
    pub(crate) look_steps: Vec<((u16, u16), (u16, u16))>,
}

impl Mends {
    pub(crate) fn plan(
        sim: &Simulation,
        view: &View,
        memory: &Memory,
        profiles: &Profiles,
        state: &ArmyState,
        land: Option<&LandReach>,
    ) -> Self {
        let frame = view.frame;
        let fix = land.and_then(LandReach::fix);
        let look: Vec<(u16, u16)> = fix
            .map(|fix| {
                fix.unseen
                    .iter()
                    .copied()
                    .filter(|&cell| !super::hut_given_up(state, super::look_trip_id(cell), frame))
                    .collect()
            })
            .unwrap_or_default();
        let look_steps = look
            .iter()
            .map(|&bank| (bank, next_look_cell(sim, view, memory, bank)))
            .collect();
        Self {
            way: fix
                .map(|fix| fix.huts.iter().map(|hut| hut.0).collect())
                .unwrap_or_default(),
            ore: ore_huts(sim, view, profiles, &state.ore)
                .into_iter()
                .filter(|&id| {
                    !super::hut_given_up(state, id, frame)
                        && view
                            .huts
                            .iter()
                            .find(|hut| hut.0 == id)
                            .is_some_and(|hut| !super::blew(state, hut.1))
                })
                .collect(),
            look,
            look_steps,
        }
    }

    /// Cell an engineer should walk toward while scouting broken bridge `bank`.
    pub(crate) fn look_step(&self, bank: (u16, u16)) -> (u16, u16) {
        self.look_steps
            .iter()
            .find_map(|&(key, step)| (key == bank).then_some(step))
            .unwrap_or(bank)
    }

    /// How much mending hut `id` opens: 0 the way to the enemy, 1 a way to
    /// ore, 2 nothing it knows of.
    pub(crate) fn rank(&self, id: u64) -> u8 {
        if self.way.contains(&id) {
            0
        } else if self.ore.contains(&id) {
            1
        } else {
            2
        }
    }
}

/// What a commander keeps of its land reach from one think to the next,
/// never saved: whether the zones let its land army reach the enemy base at
/// its last think (`ReachRefresh=`). A loaded game starts without it and
/// takes it at its first think.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Memo {
    pub(crate) zones: Option<bool>,
}

/// One broken bridge in one zone map: its two banks, where each meets the
/// gap, and from which of them an engineer mends it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Crossing {
    banks: [Bank; 2],
    /// The hut it has seen, if any.
    hut: Option<(u64, (u16, u16))>,
}

/// One bank of a broken bridge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Bank {
    zone: ZoneId,
    /// The bank's cell where the bridge met it.
    cell: (u16, u16),
    /// An engineer on this bank mends the bridge: its hut stands here, or
    /// no hut has been seen and the hut may stand here.
    mends: bool,
}

/// The zone at `cell`, or the first valid one in the rings about it out to
/// `radius`.
fn zone_near(map: &ZoneMap, cell: (u16, u16), radius: i32) -> Option<ZoneId> {
    for r in 0..=radius {
        for dy in -r..=r {
            for dx in -r..=r {
                if dx.abs() != r && dy.abs() != r {
                    continue;
                }
                let (Ok(x), Ok(y)) = (
                    u16::try_from(i32::from(cell.0) + dx),
                    u16::try_from(i32::from(cell.1) + dy),
                ) else {
                    continue;
                };
                let zone = map.zone_at(x, y, MovementLayer::Ground);
                if zone != ZONE_INVALID {
                    return Some(zone);
                }
            }
        }
    }
    None
}

/// The zone of the cell `k` steps from `seed` along `step`, in the middle of
/// a strip three cells wide, else at either side, with that cell.
fn strip_zone(
    map: &ZoneMap,
    seed: (u16, u16),
    step: (i32, i32),
    k: i32,
) -> Option<(ZoneId, (u16, u16))> {
    let across = (step.1, step.0);
    [0, -1, 1].into_iter().find_map(|j| {
        let x = i32::from(seed.0) + step.0 * k + across.0 * j;
        let y = i32::from(seed.1) + step.1 * k + across.1 * j;
        let (Ok(x), Ok(y)) = (u16::try_from(x), u16::try_from(y)) else {
            return None;
        };
        let zone = map.zone_at(x, y, MovementLayer::Ground);
        (zone != ZONE_INVALID).then_some((zone, (x, y)))
    })
}

/// The two banks of the bridge through `seed`, along `step`: the zones on
/// either side of the gap nearest `seed` that no land unit crosses, when
/// they differ, each with its cell at the gap. A bridge that stands has the
/// same zone on both banks.
fn banks_along(
    map: &ZoneMap,
    seed: (u16, u16),
    step: (i32, i32),
) -> Option<[(ZoneId, (u16, u16)); 2]> {
    let mut best: Option<(i32, [(ZoneId, (u16, u16)); 2])> = None;
    for sign in [1, -1] {
        let dir = (step.0 * sign, step.1 * sign);
        // The bank before the gap: at the seed, or behind it when the seed
        // lies in the gap.
        let (mut near, mut gap_from) = match strip_zone(map, seed, dir, 0) {
            Some(bank) => (bank, None),
            None => {
                let Some(bank) =
                    (1..=GAP_MOST).find_map(|back| strip_zone(map, seed, dir, -back))
                else {
                    continue;
                };
                (bank, Some(0))
            }
        };
        for k in 1..=GAP_MOST {
            match (strip_zone(map, seed, dir, k), gap_from) {
                (Some(bank), None) => near = bank,
                (None, None) => gap_from = Some(k),
                (None, Some(_)) => {}
                (Some(far), Some(from)) => {
                    if far.0 != near.0 && best.is_none_or(|(at, _)| from < at) {
                        best = Some((from, [near, far]));
                    }
                    break;
                }
            }
        }
    }
    best.map(|(_, banks)| banks)
}

/// The broken bridge beside a repair hut at `hut`: what the engineer's cursor
/// reads (`bridge_hut_can_repair`), its 5 by 5 cells about the hut. High
/// bridges resolve their connected `BridgeEndpointRecord` chain so canyon
/// bridges read their cliff endpoints rather than a passable valley floor.
fn bridge_by(sim: &Simulation, hut: (u16, u16)) -> Option<Fallen> {
    let overlays = sim.overlay_grid();
    let terrain = sim.resolved_terrain();
    let mut high_tile_seed: Option<(u16, u16)> = None;
    for dy in -2i32..=2 {
        for dx in -2i32..=2 {
            let (Ok(x), Ok(y)) = (
                u16::try_from(i32::from(hut.0) + dx),
                u16::try_from(i32::from(hut.1) + dy),
            ) else {
                continue;
            };
            let overlay = overlays
                .and_then(|grid| grid.cell(x, y).overlay_id)
                .map_or(-1, i32::from);
            if let Some(axis) = [Family::Low, Family::High]
                .into_iter()
                .find_map(|family| ordinary::axis(overlay, family))
            {
                return Some(Fallen::Across((x, y), walk_of(axis)));
            }
            if high_tile_seed.is_none()
                && terrain
                    .and_then(|terrain| {
                        terrain
                            .cell(x, y)
                            .and_then(|cell| terrain.high_bridge_tile_offset(cell))
                    })
                    .is_some()
            {
                high_tile_seed = Some((x, y));
            }
        }
    }
    if let Some(seed) = high_tile_seed {
        let has_records = sim
            .bridge_state()
            .is_some_and(|bridges| !bridges.endpoint_records().is_empty());
        if has_records {
            return high_bridge_ends_near(sim, seed).map(|(a, b)| Fallen::Ends(a, b));
        }
        return Some(Fallen::GroundScan(seed));
    }
    None
}

/// Collects the connected high-bridge span chain containing `start` (index into
/// `records`) and returns its two outer endpoints when at least one span in the
/// chain is broken.
fn high_bridge_chain_ends(
    records: &[crate::sim::bridge_state::BridgeEndpointRecord],
    start: usize,
) -> Option<((u16, u16), (u16, u16), Vec<usize>)> {
    let high: Vec<usize> = records
        .iter()
        .enumerate()
        .filter(|(_, record)| record.is_high())
        .map(|(index, _)| index)
        .collect();
    let mut chain = vec![start];
    let mut cursor = 0;
    while cursor < chain.len() {
        let current = &records[chain[cursor]];
        cursor += 1;
        for &other_idx in &high {
            if chain.contains(&other_idx) {
                continue;
            }
            let other = &records[other_idx];
            let linked = [current.endpoint_a, current.endpoint_b].iter().any(|&a| {
                [other.endpoint_a, other.endpoint_b]
                    .iter()
                    .any(|&b| distance_sq(a, b) <= 2 * 2)
            });
            if linked {
                chain.push(other_idx);
            }
        }
    }
    if !chain.iter().any(|&index| !records[index].active) {
        return None;
    }
    let mut endpoints = Vec::with_capacity(chain.len() * 2);
    for &index in &chain {
        endpoints.push(records[index].endpoint_a);
        endpoints.push(records[index].endpoint_b);
    }
    let mut best: Option<(i32, (u16, u16), (u16, u16))> = None;
    for (i, &a) in endpoints.iter().enumerate() {
        for &b in endpoints.iter().skip(i + 1) {
            let d = distance_sq(a, b);
            if best.is_none_or(|(best_d, _, _)| d > best_d) {
                best = Some((d, a, b));
            }
        }
    }
    best.map(|(_, a, b)| (a, b, chain))
}

/// Resolves the two outer endpoints of the connected high-bridge span chain
/// near `seed` when at least one span in the chain is broken.
fn high_bridge_ends_near(sim: &Simulation, seed: (u16, u16)) -> Option<((u16, u16), (u16, u16))> {
    let records = sim.bridge_state()?.endpoint_records();
    let start = records
        .iter()
        .enumerate()
        .filter(|(_, record)| record.is_high())
        .filter(|(_, record)| {
            distance_sq(record.endpoint_a, seed) <= HUT_NEAR * HUT_NEAR
                || distance_sq(record.endpoint_b, seed) <= HUT_NEAR * HUT_NEAR
        })
        .min_by_key(|&(index, record)| {
            (
                distance_sq(record.endpoint_a, seed).min(distance_sq(record.endpoint_b, seed)),
                record.active,
                index,
            )
        })
        .map(|(index, _)| index)
        .or_else(|| {
            crate::sim::pathfinding::zone_build::find_high_bridge_record_index(records, 0, seed, 3)
                .filter(|&index| records[index].is_high())
        })?;
    high_bridge_chain_ends(records, start).map(|(a, b, _)| (a, b))
}

/// The way along an ordinary bridge whose overlay lies on `axis`: across it.
fn walk_of(axis: Axis) -> (i32, i32) {
    match axis {
        Axis::NS => (1, 0),
        Axis::EW => (0, 1),
    }
}

/// The two banks of the bridge through `seed`: along `step` when the bridge
/// says, else along whichever axis finds two.
fn banks(
    map: &ZoneMap,
    seed: (u16, u16),
    step: Option<(i32, i32)>,
) -> Option<[(ZoneId, (u16, u16)); 2]> {
    match step {
        Some(step) => {
            banks_along(map, seed, step).or_else(|| banks_along(map, seed, (step.1, step.0)))
        }
        None => banks_along(map, seed, (1, 0)).or_else(|| banks_along(map, seed, (0, 1))),
    }
}

/// Zone at high-bridge endpoint `end`, stepping outward away from `opposite`
/// onto the cliff rim before falling back to an isotropic ring scan so a
/// passable canyon floor underneath never hijacks the bank zone.
fn high_end_zone(map: &ZoneMap, end: (u16, u16), opposite: (u16, u16)) -> Option<ZoneId> {
    let direct = map.zone_at(end.0, end.1, MovementLayer::Ground);
    if direct != ZONE_INVALID {
        return Some(direct);
    }
    let step = (
        (i32::from(end.0) - i32::from(opposite.0)).signum(),
        (i32::from(end.1) - i32::from(opposite.1)).signum(),
    );
    if step != (0, 0) {
        for k in 1..=3 {
            if let Some((zone, _)) = strip_zone(map, end, step, k) {
                return Some(zone);
            }
        }
    }
    zone_near(map, end, 3)
}

/// A fallen bridge on the map, before its banks are read in one zone map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fallen {
    /// A cell at one end of a fallen ordinary bridge, and the way across it.
    Across((u16, u16), (i32, i32)),
    /// The two ends of a fallen high bridge.
    Ends((u16, u16), (u16, u16)),
    /// Fallback when a high-bridge tile has no endpoint records loaded.
    GroundScan((u16, u16)),
}

impl Fallen {
    /// The cell it is known by: one of its ends.
    fn end(self) -> (u16, u16) {
        match self {
            Self::Across(end, _) | Self::Ends(end, _) | Self::GroundScan(end) => end,
        }
    }

    /// Its two banks in `map`, when they lie in two zones.
    fn banks(self, map: &ZoneMap) -> Option<[(ZoneId, (u16, u16)); 2]> {
        match self {
            Self::Across(end, step) => banks(map, end, Some(step)),
            Self::Ends(a, b) => {
                let (za, zb) = (high_end_zone(map, a, b)?, high_end_zone(map, b, a)?);
                (za != zb).then_some([(za, a), (zb, b)])
            }
            Self::GroundScan(seed) => banks(map, seed, None),
        }
    }
}

/// The broken bridges on the map: each fallen ordinary bridge leaves its
/// collapsed caps at its ends (one cell for each bunch of caps), and each
/// fallen high bridge its two ends, as the map's bridge records hold them.
/// Skips scanning the overlay grid in O(1) when no collapsed ordinary bridge
/// cap overlay is present on the map.
pub(crate) fn broken_ends(sim: &Simulation, map_size: (u16, u16)) -> Vec<Fallen> {
    let mut ends: Vec<Fallen> = Vec::new();
    if let Some(grid) = sim.overlay_grid()
        && grid.has_collapsed_ordinary_bridge()
    {
        for y in 0..map_size.1 {
            for x in 0..map_size.0 {
                let Some(overlay) = grid.cell(x, y).overlay_id.map(i32::from) else {
                    continue;
                };
                let Some(axis) = [Family::Low, Family::High].into_iter().find_map(|family| {
                    (ordinary::member(overlay, family) && !ordinary::standing(overlay, family))
                        .then(|| ordinary::axis(overlay, family))
                        .flatten()
                }) else {
                    continue;
                };
                if !ends
                    .iter()
                    .any(|end| distance_sq(end.end(), (x, y)) <= 3 * 3)
                {
                    ends.push(Fallen::Across((x, y), walk_of(axis)));
                }
            }
        }
    }
    if let Some(bridges) = sim.bridge_state() {
        let records = bridges.endpoint_records();
        let mut visited = vec![false; records.len()];
        for (index, record) in records.iter().enumerate() {
            if visited[index] || !record.is_high() || record.active {
                continue;
            }
            if let Some((a, b, chain)) = high_bridge_chain_ends(records, index) {
                for member in chain {
                    visited[member] = true;
                }
                ends.push(Fallen::Ends(a, b));
            }
        }
    }
    ends
}

/// Whether it has looked at `cell`: in sight now, or explored earlier and not
/// currently covered by a hostile Gap Generator. Bridge repair huts are static
/// map structures, so exploring an empty bank stays known even under Fog of War.
fn looked_at(view: &View, memory: &Memory, cell: (u16, u16)) -> bool {
    view.sight.sees(cell)
        || ((memory.is_explored(cell) || memory.seen_frame(cell) > 0)
            && !view.sight.in_hostile_gap(cell))
}

/// Whether the bank's hut search neighborhood (every cell in `zone` within
/// `HUT_NEAR` of `cell`) has been explored/seen. Checking only `cell` cancels
/// an approaching engineer as soon as `cell` enters sight (`Sight=4`) while
/// the repair hut still stands unseen up to `HUT_NEAR` (6) cells away.
fn bank_looked_at(
    view: &View,
    memory: &Memory,
    map: &ZoneMap,
    zone: ZoneId,
    cell: (u16, u16),
) -> bool {
    if !looked_at(view, memory, cell) {
        return false;
    }
    let cx = i32::from(cell.0);
    let cy = i32::from(cell.1);
    let r2 = HUT_NEAR * HUT_NEAR;
    for dy in -HUT_NEAR..=HUT_NEAR {
        let Ok(ny) = u16::try_from(cy + dy) else {
            continue;
        };
        for dx in -HUT_NEAR..=HUT_NEAR {
            if dx * dx + dy * dy > r2 {
                continue;
            }
            let Ok(nx) = u16::try_from(cx + dx) else {
                continue;
            };
            let candidate = (nx, ny);
            if map.zone_at(nx, ny, MovementLayer::Ground) == zone
                && !looked_at(view, memory, candidate)
            {
                return false;
            }
        }
    }
    true
}

/// The next cell an engineer scouting broken bridge bank `bank` should walk
/// toward: `bank` itself while unseen, else the nearest unseen cell on the
/// same land zone within `HUT_NEAR` so the engineer finishes sweeping the hut
/// search neighborhood instead of stalling on `bank`.
pub(super) fn next_look_cell(
    sim: &Simulation,
    view: &View,
    memory: &Memory,
    bank: (u16, u16),
) -> (u16, u16) {
    if !looked_at(view, memory, bank) {
        return bank;
    }
    let Some(grid) = sim.zone_grid() else {
        return bank;
    };
    let Some(map) = grid
        .map_for(MovementZone::Infantry)
        .or_else(|| grid.map_for(MovementZone::Normal))
    else {
        return bank;
    };
    let Some(zone) = zone_near(map, bank, 3) else {
        return bank;
    };
    let cx = i32::from(bank.0);
    let cy = i32::from(bank.1);
    let r2 = HUT_NEAR * HUT_NEAR;
    let mut best: Option<(i32, (u16, u16))> = None;
    for dy in -HUT_NEAR..=HUT_NEAR {
        let Ok(ny) = u16::try_from(cy + dy) else {
            continue;
        };
        for dx in -HUT_NEAR..=HUT_NEAR {
            let d2 = dx * dx + dy * dy;
            if d2 > r2 {
                continue;
            }
            let Ok(nx) = u16::try_from(cx + dx) else {
                continue;
            };
            let candidate = (nx, ny);
            if map.zone_at(nx, ny, MovementLayer::Ground) == zone
                && !looked_at(view, memory, candidate)
                && best.is_none_or(|(best_d2, best_cell)| (d2, candidate) < (best_d2, best_cell))
            {
                best = Some((d2, candidate));
            }
        }
    }
    best.map_or(bank, |(_, cell)| cell)
}

/// The broken bridges in `map` an engineer may mend: those whose hut it has
/// seen (and has not given up), and those whose bank ends (`ends`) it has not
/// looked at well enough to know no hut stands there.
fn crossings(
    sim: &Simulation,
    view: &View,
    memory: &Memory,
    state: &ArmyState,
    map: &ZoneMap,
    ends: &[Fallen],
) -> Vec<Crossing> {
    let mut list: Vec<Crossing> = Vec::new();
    for &hut in &view.huts {
        if super::hut_given_up(state, hut.0, view.frame) {
            continue;
        }
        let Some([a, b]) = bridge_by(sim, hut.1).and_then(|bridge| bridge.banks(map)) else {
            continue;
        };
        // The bank the hut stands on: its zone, else the nearer one.
        let on_a = match zone_near(map, hut.1, 3) {
            Some(zone) if zone == a.0 || zone == b.0 => zone == a.0,
            _ => distance_sq(hut.1, a.1) <= distance_sq(hut.1, b.1),
        };
        list.push(Crossing {
            banks: [
                Bank {
                    zone: a.0,
                    cell: a.1,
                    mends: on_a,
                },
                Bank {
                    zone: b.0,
                    cell: b.1,
                    mends: !on_a,
                },
            ],
            hut: Some(hut),
        });
    }
    let near_hut_on_bank = |zone: ZoneId, cell: (u16, u16)| {
        view.huts.iter().any(|hut| {
            distance_sq(hut.1, cell) <= HUT_NEAR * HUT_NEAR
                && zone_near(map, hut.1, 3).is_none_or(|hut_zone| hut_zone == zone)
        })
    };
    let bank_already_covered = |list: &[Crossing], bank: (ZoneId, (u16, u16)), other: (ZoneId, (u16, u16))| {
        list.iter().any(|crossing| {
            (0..2).any(|side| {
                let seen = crossing.banks[side];
                let peer = crossing.banks[1 - side];
                seen.mends
                    && seen.zone == bank.0
                    && peer.zone == other.0
                    && distance_sq(seen.cell, bank.1) <= 8 * 8
                    && distance_sq(peer.cell, other.1) <= 8 * 8
            })
        })
    };
    for &fallen in ends {
        let Some([a, b]) = fallen.banks(map) else {
            continue;
        };
        // Evaluate each bank independently: seeing a hut on the far bank must
        // not suppress scouting an unseen near bank where another hut may sit.
        let bank = |this: (ZoneId, (u16, u16)), other: (ZoneId, (u16, u16))| Bank {
            zone: this.0,
            cell: this.1,
            mends: !near_hut_on_bank(this.0, this.1)
                && !bank_already_covered(&list, this, other)
                && !bank_looked_at(view, memory, map, this.0, this.1)
                && !super::hut_given_up(state, super::look_trip_id(this.1), view.frame),
        };
        let (ba, bb) = (bank(a, b), bank(b, a));
        if ba.mends || bb.mends {
            list.push(Crossing {
                banks: [ba, bb],
                hut: None,
            });
        }
    }
    list
}

/// The crossings that take `start` to one of `goals`, fewest first, if any,
/// each with the bank the way comes from: an engineer mends a bridge from a
/// bank it stands on ([`Bank::mends`]).
fn way(start: ZoneId, goals: &[ZoneId], crossings: &[Crossing]) -> Option<Vec<(usize, usize)>> {
    if goals.contains(&start) {
        return Some(Vec::new());
    }
    // Each zone reached, with the crossing and bank it was reached over.
    let mut reached: Vec<(ZoneId, Option<(usize, usize)>)> = vec![(start, None)];
    let mut next = 0;
    while next < reached.len() {
        let (zone, _) = reached[next];
        next += 1;
        for (index, crossing) in crossings.iter().enumerate() {
            let Some(side) = (0..2).find(|&side| {
                crossing.banks[side].zone == zone && crossing.banks[side].mends
            }) else {
                continue;
            };
            let other = crossing.banks[1 - side].zone;
            if reached.iter().any(|&(z, _)| z == other) {
                continue;
            }
            reached.push((other, Some((index, side))));
            if goals.contains(&other) {
                let mut path = Vec::new();
                let mut at = other;
                while let Some(&(_, Some((index, side)))) =
                    reached.iter().find(|&&(z, _)| z == at)
                {
                    path.push((index, side));
                    at = crossings[index].banks[side].zone;
                }
                path.reverse();
                return Some(path);
            }
        }
    }
    None
}

/// The zones of `map` within `radius` cells of `cell`.
fn zones_about(map: &ZoneMap, cell: (u16, u16), radius: i32) -> Vec<ZoneId> {
    let mut zones = Vec::new();
    for dy in -radius..=radius {
        for dx in -radius..=radius {
            let (Ok(x), Ok(y)) = (
                u16::try_from(i32::from(cell.0) + dx),
                u16::try_from(i32::from(cell.1) + dy),
            ) else {
                continue;
            };
            let zone = map.zone_at(x, y, MovementLayer::Ground);
            if zone != ZONE_INVALID && !zones.contains(&zone) {
                zones.push(zone);
            }
        }
    }
    zones
}

/// The fix in `zone`'s map that takes the land army from `from` to the
/// enemy base at `to`.
#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
fn fix_in(
    sim: &Simulation,
    view: &View,
    memory: &Memory,
    state: &ArmyState,
    ends: &[Fallen],
    zone: MovementZone,
    from: (u16, u16),
    to: (u16, u16),
    walls: bool,
) -> Option<Fix> {
    let map = sim.zone_grid()?.map_for(zone)?;
    let start = zone_near(map, from, 3)?;
    let goals = zones_about(map, to, ENEMY_RADIUS);
    let crossings = crossings(sim, view, memory, state, map, ends);
    let path = way(start, &goals, &crossings)?;
    let mut fix = Fix {
        walls,
        eta: if walls { BREACH_FRAMES } else { 0 },
        ..Fix::default()
    };
    for (index, side) in path {
        let crossing = &crossings[index];
        let bank = crossing.banks[side];
        let cells = isqrt(distance_sq(view.base_center, bank.cell)).max(0) as u32;
        match crossing.hut {
            Some(hut) => {
                fix.huts.push(hut);
                fix.eta = fix
                    .eta
                    .saturating_add(ENGINEER_FRAMES + cells * ENGINEER_CELL_FRAMES);
            }
            None => {
                // Every bridge between the same two zones whose hut may stand
                // on this bank: the engineer looks at the nearest.
                let other = crossing.banks[1 - side].zone;
                for alike in &crossings {
                    if alike.hut.is_none()
                        && let Some(here) = alike
                            .banks
                            .iter()
                            .find(|b| b.zone == bank.zone && b.mends)
                        && alike.banks.iter().any(|b| b.zone == other)
                        && !fix.unseen.contains(&here.cell)
                    {
                        fix.unseen.push(here.cell);
                    }
                }
                // A scout looks first, then the engineer walks there.
                fix.eta = fix
                    .eta
                    .saturating_add(ENGINEER_FRAMES + 2 * cells * ENGINEER_CELL_FRAMES);
            }
        }
    }
    Some(fix)
}

/// The zones that break or crush what blocks `zone`: walls among them.
fn breaker_of(zone: MovementZone) -> Option<MovementZone> {
    match zone {
        MovementZone::Normal | MovementZone::Crusher => Some(MovementZone::Destroyer),
        MovementZone::Infantry => Some(MovementZone::InfantryDestroyer),
        _ => None,
    }
}

/// Whether `view.owner` owns, can currently build, or (while it owns a
/// Construction Yard and has not yet built the matching factory) has a
/// country/tech-eligible unit capable of traversing `breaker`.
fn has_wall_breacher(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    breaker: MovementZone,
) -> bool {
    let matches_zone = |zone: MovementZone| match breaker {
        MovementZone::Destroyer => matches!(zone, MovementZone::Destroyer | MovementZone::CrusherAll),
        MovementZone::InfantryDestroyer => zone == MovementZone::InfantryDestroyer,
        _ => zone == breaker,
    };
    if view.own.iter().any(|unit| {
        profiles
            .get(unit.type_id)
            .is_some_and(|p| !p.kind.building() && !p.flies && !p.naval && matches_zone(p.zone))
    }) {
        return true;
    }
    let Some(house) = sim.houses().get(&view.owner) else {
        return false;
    };
    let category = match breaker {
        MovementZone::InfantryDestroyer => crate::rules::object_type::ObjectCategory::Infantry,
        _ => crate::rules::object_type::ObjectCategory::Vehicle,
    };
    let has_yard = view.own.iter().any(|u| {
        u.kind.building()
            && profiles.get(u.type_id).is_some_and(|p| {
                p.factory == Some(crate::rules::object_type::FactoryType::BuildingType)
            })
    });
    let has_matching_factory = view.own.iter().any(|u| {
        u.kind.building()
            && profiles.get(u.type_id).is_some_and(|p| {
                !p.naval_factory
                    && matches!(
                        (category, p.factory),
                        (
                            crate::rules::object_type::ObjectCategory::Infantry,
                            Some(crate::rules::object_type::FactoryType::InfantryType),
                        ) | (
                            crate::rules::object_type::ObjectCategory::Vehicle,
                            Some(crate::rules::object_type::FactoryType::UnitType),
                        )
                    )
            })
    });
    let country = house
        .country()
        .and_then(|id| sim.interner().try_resolve(id));
    let masks = country.map(|name| crate::sim::ai_buildable::CountryBuildMasks::for_country(rules, name));
    let house_tech = house.tech_level();
    let side_index = house.side_index();
    let super_weapons = sim.session().game_options().super_weapons;
    rules.type_array_ids(category).iter().any(|name| {
        let Some(obj) = rules.object_in_category(category, name) else {
            return false;
        };
        if !matches_zone(obj.movement_zone)
            || obj.naval
            || obj.considered_aircraft
            || obj.jumpjet
        {
            return false;
        }
        if super::super::production::buildable(sim, rules, view.owner, obj) {
            return true;
        }
        has_yard
            && !has_matching_factory
            && obj.tech_level >= 0
            && obj.tech_level <= house_tech
            && masks.is_some_and(|m| {
                crate::sim::ai_buildable::candidate_allowed(obj, m, side_index, super_weapons, rules)
            })
    })
}

/// Whether its land army at home (`home_reaches`, the land units at home
/// first) reaches the enemy base at `to`: by land now, once it mends seen
/// bridges or breaks through walls, or not. `blocked`: its attacks found
/// every enemy building it knows out of the land army's reach.
#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
pub(crate) fn land_reach(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    state: &ArmyState,
    ends: &[Fallen],
    home_reaches: &[Reach],
    to: (u16, u16),
    blocked: bool,
) -> LandReach {
    if home_reaches
        .iter()
        .take(3)
        .any(|&reach| reaches(sim, reach, to, ENEMY_RADIUS))
    {
        return if blocked {
            LandReach::No
        } else {
            LandReach::Yes
        };
    }
    let mut fixes: Vec<Fix> = Vec::new();
    let mut tried_destroyer = false;
    for &reach in home_reaches.iter().take(3) {
        let Some(from) = reach_cell(sim, reach, view.base_center, 12) else {
            continue;
        };
        if let Some(fix) = fix_in(sim, view, memory, state, ends, reach.zone, from, to, false) {
            fixes.push(fix);
        } else if !blocked
            && let Some(breaker) = breaker_of(reach.zone)
        {
            if breaker == MovementZone::Destroyer {
                tried_destroyer = true;
            }
            if has_wall_breacher(sim, rules, view, profiles, breaker)
                && let Some(fix) = fix_in(sim, view, memory, state, ends, breaker, from, to, true)
            {
                fixes.push(fix);
            }
        }
    }
    // Opening with only infantry at home (before the first tank leaves the war
    // factory) still checks whether the house's vehicle roster can breach walls.
    if fixes.is_empty()
        && !blocked
        && !tried_destroyer
        && has_wall_breacher(sim, rules, view, profiles, MovementZone::Destroyer)
        && let Some(from) = zone_cell(sim, MovementZone::Destroyer, view.base_center)
        && let Some(fix) = fix_in(
            sim,
            view,
            memory,
            state,
            ends,
            MovementZone::Destroyer,
            from,
            to,
            true,
        )
    {
        fixes.push(fix);
    }
    // The quickest fix, the one that needs no hut found first.
    fixes
        .into_iter()
        .min_by_key(|fix| (fix.eta, fix.unseen.len()))
        .map_or(LandReach::No, LandReach::AfterFix)
}

/// The repair huts it has seen whose bridge, once mended, joins its home to
/// a bank where its miners have work: an ore field it knows (`ore`), one of
/// its refineries or one of its miners, out of reach from home now, and whose
/// repair hut stands on the reachable home bank.
pub(crate) fn ore_huts(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    ore: &[(u16, u16)],
) -> Vec<u64> {
    let zone = view
        .own
        .iter()
        .find(|object| object.kind == Kind::Harvester)
        .and_then(|object| profiles.get(object.type_id))
        .map(|profile| profile.zone)
        .unwrap_or(MovementZone::Normal);
    let Some(map) = sim
        .zone_grid()
        .and_then(|grid| grid.map_for(zone).or_else(|| grid.map_for(MovementZone::Normal)))
    else {
        return Vec::new();
    };
    let Some(home) = zone_near(map, view.base_center, 6) else {
        return Vec::new();
    };
    let mut work: Vec<(u16, u16)> = ore.to_vec();
    work.extend(
        view.own
            .iter()
            .filter(|object| {
                object.kind == Kind::Harvester
                    || (object.kind.building()
                        && profiles.get(object.type_id).is_some_and(|p| p.refinery))
            })
            .map(|object| object.cell),
    );
    let far_zones: Vec<ZoneId> = work
        .iter()
        .filter_map(|&cell| zone_near(map, cell, 3))
        .filter(|&zone| zone != home)
        .collect();
    view.huts
        .iter()
        .filter(|hut| {
            let Some([a, b]) = bridge_by(sim, hut.1).and_then(|bridge| bridge.banks(map)) else {
                return false;
            };
            let on_a = match zone_near(map, hut.1, 3) {
                Some(z) if z == a.0 || z == b.0 => z == a.0,
                _ => distance_sq(hut.1, a.1) <= distance_sq(hut.1, b.1),
            };
            (on_a && a.0 == home && far_zones.contains(&b.0))
                || (!on_a && b.0 == home && far_zones.contains(&a.0))
        })
        .map(|hut| hut.0)
        .collect()
}

#[cfg(all(test, tests_sim_commander))]
#[path = "reach_tests.rs"]
mod tests;
