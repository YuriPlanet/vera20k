//! VERA improvement (docs/en/vera-ai.md, `HarvesterRoute=`): where its
//! harvesters mine, chosen again for every trip.
//!
//! A harvester's own search (`miner::ore_scan`) walks rings out from where it
//! stands and stops at the first ring that holds ore. The nearest ore always
//! wins: ore beats gems one ring further, a field next to the enemy's base
//! wins over a safe one farther off, and once its field is spent the few
//! cells that grow back there are always the first ring, so its harvesters
//! wait on them while full fields lie farther out.
//!
//! So each time one of its harvesters sets out empty, the commander weighs
//! all ore fields on the map for that trip. It considers what the
//! harvester would bring back from each (the ore's worth per bale, by its
//! `[Tiberiums]` `Value=`: gems are worth twice ore in the stock rules), over
//! the frames the trip takes there, loading and back to the nearest refinery
//! (a Chrono Miner jumps back within `ChronoHarvTooFarDistance=`), less what
//! the active harvesters already working or headed there still need, and less
//! when there are more of them than the field has room for. A field that would
//! not fill half its hold is no goal. It sends the harvester to the best
//! field, unless the one it goes to already is about as good. A harvester that
//! has stood idle for a while, or works/searches on a field left with less
//! than it has room for while under half full, gets the same choice.
//!
//! It leaves out fields:
//! - near an enemy defense it knows (within its reach and a little more),
//!   near an enemy building, or,
//!   away from its own base, with enemy fighters it saw lately next to them;
//! - where several of its harvesters were lost lately;
//! - its harvesters cannot drive to: behind water, a broken bridge or a wall,
//!   unless the commander has committed to open that way ([`Opens`]).
//!
//! With no field left it changes nothing: the harvesters search as before.
//!
//! What it keeps between thinks ([`Routes`]: the trips it weighed, how long
//! each harvester has stood idle, where harvesters were lost) is never saved
//! or hashed. A loaded game starts it empty and rebuilds it from the match:
//! a harvester under way is weighed again (it keeps its field unless another
//! is clearly better), idle time counts from the load, and losses from
//! before the load are forgotten. Every machine of a match loads alike, so
//! they still think alike; a loaded game may choose differently from the
//! same game played on.

use std::collections::BTreeMap;

use super::army::{Reach, reach_at, reach_of};
use super::model::{Kind, Part, Profile, Profiles, distance_sq, isqrt};
use super::view::{Memory, Own, Seen, View};
use crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
use crate::rules::object_type::ObjectCategory;
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_rules::LandType;
use crate::sim::combat::TargetKind;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::components::NavTargetRef;
use crate::sim::intern::InternedId;
use crate::sim::miner::MinerState;
use crate::sim::mission::MissionType;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::world::Simulation;

/// Ore cells this close (across or down, in cells) belong to one field.
pub(crate) const FIELD_GAP: i32 = crate::sim::commander_bridge::ORE_GAP;
/// Frames a harvester takes to load one bale, moves between cells included.
pub(crate) const LOAD_FRAMES_PER_BALE: i64 = 20;
/// Frames it takes to dock and unload at a refinery.
pub(crate) const DOCK_FRAMES: i64 = 250;
/// How much longer than a straight line a drive is, in percent.
pub(crate) const PATH_PERCENT: i64 = 133;
/// Cells of a field each harvester working it needs to work it at full speed.
pub(crate) const CELLS_EACH: i64 = 4;
/// A harvester setting out changes field only for one this many percent
/// better than the one it goes to.
pub(crate) const KEEP_PERCENT: i64 = 20;
/// How long a commander keeps its saved survey of expansion and bridge sites.
const FIELD_FRAMES: u32 = 90;
/// A harvester standing idle this many frames gets a field.
pub(crate) const IDLE_FRAMES: u32 = 450;
/// An idle harvester, or one on a spent field, sent off waits this many
/// frames before it is sent again.
pub(crate) const REORDER_FRAMES: u32 = 450;
/// Ore within a known enemy defense's ground reach and this many cells more
/// is not safe.
pub(crate) const DEFENSE_MARGIN: i32 = 3;
/// Ore within this many cells of an enemy building it knows is the enemy's
/// doorstep.
pub(crate) const DOORSTEP_CELLS: i32 = 16;
/// Ore within this many cells of one of its buildings is its base's: enemy
/// fighters there do not keep its harvesters off.
pub(crate) const HOME_CELLS: i32 = 12;
/// Enemy fighters it saw this many frames ago or less ...
pub(crate) const ARMY_FRAMES: u32 = 1800;
/// ... within this many cells of a field ...
pub(crate) const ARMY_CELLS: i32 = 10;
/// ... worth this much together make the field unsafe.
pub(crate) const ARMY_VALUE: i64 = 1000;
/// Its harvesters lost within this many cells of a field ...
pub(crate) const LOSS_CELLS: i32 = 10;
/// ... this many times ...
pub(crate) const LOSSES: usize = 2;
/// ... within this many frames ...
pub(crate) const LOSS_FRAMES: u32 = 8100;
/// ... keep its harvesters off it until this many frames after the last.
pub(crate) const LOSS_AVOID_FRAMES: u32 = 5400;

/// Whether the commander has committed to open the way for a unit of
/// `reach` to `cell`: to mend the broken bridge or breach the wall between,
/// next. A field its harvesters cannot drive to counts only then. Nothing
/// commits to a way yet (`|_, _| false`).
pub(crate) type Opens<'a> = &'a dyn Fn(Reach, (u16, u16)) -> bool;

/// Dense bounding-box index mapping ore cells to field indices (`u32::MAX` = none),
/// falling back to a `BTreeMap` only if coordinates span more than `MAX_DENSE_CELLS`.
#[derive(Clone, Debug, Default)]
enum CellFieldGrid {
    #[default]
    Empty,
    Dense {
        min_x: u16,
        min_y: u16,
        width: usize,
        height: usize,
        cells: Vec<u32>,
    },
    Sparse(BTreeMap<(u16, u16), usize>),
}

const MAX_DENSE_CELLS: usize = 1_000_000;

impl CellFieldGrid {
    fn from_fields(fields: &[Field]) -> Self {
        let mut min_x = u16::MAX;
        let mut min_y = u16::MAX;
        let mut max_x = 0u16;
        let mut max_y = 0u16;
        let mut any = false;
        for field in fields {
            if field.cells.is_empty() {
                continue;
            }
            any = true;
            min_x = min_x.min(field.bounds.0);
            min_y = min_y.min(field.bounds.1);
            max_x = max_x.max(field.bounds.2);
            max_y = max_y.max(field.bounds.3);
        }
        if !any {
            return Self::Empty;
        }
        let width = usize::from(max_x - min_x) + 1;
        let height = usize::from(max_y - min_y) + 1;
        if width.saturating_mul(height) > MAX_DENSE_CELLS {
            let map = fields
                .iter()
                .enumerate()
                .flat_map(|(index, field)| field.cells.iter().map(move |cell| (cell.cell, index)))
                .collect();
            return Self::Sparse(map);
        }
        let mut cells = vec![u32::MAX; width * height];
        for (index, field) in fields.iter().enumerate() {
            let idx = index as u32;
            for ore in &field.cells {
                let gx = usize::from(ore.cell.0 - min_x);
                let gy = usize::from(ore.cell.1 - min_y);
                cells[gy * width + gx] = idx;
            }
        }
        Self::Dense {
            min_x,
            min_y,
            width,
            height,
            cells,
        }
    }

    #[inline]
    fn get(&self, cell: (u16, u16)) -> Option<usize> {
        match self {
            Self::Empty => None,
            Self::Dense {
                min_x,
                min_y,
                width,
                height,
                cells,
            } => {
                if cell.0 < *min_x || cell.1 < *min_y {
                    return None;
                }
                let gx = usize::from(cell.0 - *min_x);
                let gy = usize::from(cell.1 - *min_y);
                if gx >= *width || gy >= *height {
                    return None;
                }
                let idx = cells[gy * *width + gx];
                (idx != u32::MAX).then_some(idx as usize)
            }
            Self::Sparse(map) => map.get(&cell).copied(),
        }
    }
}

/// Map-wide fields and their cell index, shared by every commander.
#[derive(Clone, Debug)]
struct CachedFields {
    fields: Vec<Field>,
    cell_index: CellFieldGrid,
}

/// What the commander keeps between its thinks for its harvesters' trips.
/// Never saved or hashed: a loaded game starts it empty (module docs).
#[derive(Clone, Debug, Default)]
pub(crate) struct Routes {
    /// Harvesters whose trip it has weighed, and the cell each went for.
    trips: BTreeMap<u64, (u16, u16)>,
    /// Each harvester it had at its last think.
    harvesters: BTreeMap<u64, Tracked>,
    /// Where its harvesters were lost, and when, the latest last.
    losses: Vec<((u16, u16), u32)>,
}

use crate::sim::commander_bridge::{MinerTrips, TrackedMiner as Tracked};

impl Routes {
    pub(super) fn replay_trips(&self) -> MinerTrips {
        MinerTrips {
            trips: self.trips.clone(),
            harvesters: self.harvesters.clone(),
            losses: self.losses.clone(),
        }
    }

    pub(super) fn resume(&mut self, record: MinerTrips) {
        self.trips = record.trips;
        self.harvesters = record.harvesters;
        self.losses = record.losses;
    }

    /// The harvesters it has weighed a trip for.
    #[cfg(test)]
    pub(crate) fn trips_for_test(&self) -> &BTreeMap<u64, (u16, u16)> {
        &self.trips
    }

    /// Where its harvesters were lost, and when.
    #[cfg(test)]
    pub(crate) fn losses_for_test(&self) -> &[((u16, u16), u32)] {
        &self.losses
    }

    /// Note a harvester lost at `cell` on `frame`.
    #[cfg(test)]
    pub(crate) fn lose_for_test(&mut self, cell: (u16, u16), frame: u32) {
        self.losses.push((cell, frame));
    }
}

/// One cell of a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OreCell {
    pub cell: (u16, u16),
    /// The bales it holds.
    pub bales: i64,
    /// What one of its bales is worth (`Value=`).
    pub bale_value: i64,
    gem: bool,
}

/// One ore field: ore cells no more than `FIELD_GAP` apart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Field {
    pub cells: Vec<OreCell>,
    pub bales: i64,
    pub value: i64,
    /// Bales of gems (the second resource slot).
    pub gem_bales: i64,
    /// The box round its cells: left, top, right, bottom.
    pub bounds: (u16, u16, u16, u16),
}

impl Field {
    fn new(cells: Vec<OreCell>) -> Self {
        let gem_bales = cells.iter().filter(|c| c.gem).map(|c| c.bales).sum();
        let bales = cells.iter().map(|cell| cell.bales).sum();
        let value = cells.iter().map(|cell| cell.bales * cell.bale_value).sum();
        let bounds = cells.iter().fold(
            (u16::MAX, u16::MAX, 0, 0),
            |(left, top, right, bottom), cell| {
                (
                    left.min(cell.cell.0),
                    top.min(cell.cell.1),
                    right.max(cell.cell.0),
                    bottom.max(cell.cell.1),
                )
            },
        );
        Self {
            cells,
            bales,
            value,
            gem_bales,
            bounds,
        }
    }

    /// What a bale of it is worth on average.
    fn bale_value(&self) -> i64 {
        if self.bales > 0 {
            self.value / self.bales
        } else {
            0
        }
    }

    /// Whether some cell of it lies within `radius` cells of `at`.
    pub(crate) fn within(&self, at: (u16, u16), radius: i32) -> bool {
        let (left, top, right, bottom) = self.bounds;
        let (x, y) = (i32::from(at.0), i32::from(at.1));
        if x < i32::from(left) - radius
            || x > i32::from(right) + radius
            || y < i32::from(top) - radius
            || y > i32::from(bottom) + radius
        {
            return false;
        }
        let reach = radius * radius;
        self.cells
            .iter()
            .any(|cell| distance_sq(cell.cell, at) <= reach)
    }

    fn full(&self, workers: i64, load: i64) -> bool {
        let slots = crate::sim::commander_bridge::field_workers(self.cells.len() as i64, self.bales, load);
        workers >= i64::from(slots.max(1))
    }

    fn holds_gems(&self) -> bool {
        self.gem_bales * 2 > self.bales
    }
}

/// Harvestable raw ore cells inside the playfield and not on structural high
/// bridge spans. Shared by the commanders thinking this frame.
fn read_raw_ore(sim: &Simulation, rules: &RuleSet) -> Vec<OreCell> {
    let (Some(terrain), Some(overlays)) = (sim.resolved_terrain(), sim.overlay_grid()) else {
        return Vec::new();
    };
    let ore_land = LandType::Tiberium.as_index();
    let registry = rules.overlay_registry();
    let max_y = terrain.height().min(overlays.height());
    let max_x = terrain.width().min(overlays.width());
    // Cache `overlay_id -> Option<(bale_value, is_gem)>` for stock 0..256 IDs
    // so ore cells avoid repeated overlay/tiberium registry lookups.
    let mut overlay_lut: [Option<Option<(i64, bool)>>; 256] = [None; 256];
    let mut raw = Vec::new();
    for y in 0..max_y {
        for x in 0..max_x {
            // Filter via the dense 8-byte hot terrain column before touching
            // the 256-byte cold `ResolvedTerrainCell` or overlay grid.
            let Some(hot) = terrain.hot_cell_at(x, y) else {
                continue;
            };
            if hot.land_type != ore_land || (hot.raw_flags & BRIDGE_FLAG_STRUCTURAL) != 0 {
                continue;
            }
            if terrain.cell(x, y).is_none_or(|cell| cell.outside_playfield) {
                continue;
            }
            let overlay = *overlays.cell(x, y);
            let Some(overlay_id) = overlay.overlay_id else {
                continue;
            };
            // `ReduceTiberium` hands out one bale per density level.
            let bales = i64::from(overlay.overlay_data);
            if bales <= 0 {
                continue;
            }
            let info = if usize::from(overlay_id) < overlay_lut.len() {
                let slot = &mut overlay_lut[usize::from(overlay_id)];
                *slot.get_or_insert_with(|| {
                    let tid = registry
                        .tiberium_type_for_overlay(&rules.tiberium_types, overlay_id)
                        .ok()
                        .flatten()?;
                    let kind = rules.tiberium_types.get(tid)?;
                    let gem = crate::sim::tiberium::resource_type_for_tiberium_slot(tid)
                        == crate::sim::miner::ResourceType::Gem;
                    Some((i64::from(kind.value), gem))
                })
            } else {
                registry
                    .tiberium_type_for_overlay(&rules.tiberium_types, overlay_id)
                    .ok()
                    .flatten()
                    .and_then(|tid| {
                        let kind = rules.tiberium_types.get(tid)?;
                        let gem = crate::sim::tiberium::resource_type_for_tiberium_slot(tid)
                            == crate::sim::miner::ResourceType::Gem;
                        Some((i64::from(kind.value), gem))
                    })
            };
            let Some((bale_value, gem)) = info else {
                continue;
            };
            if bale_value <= 0 {
                continue;
            }
            raw.push(OreCell {
                cell: (x, y),
                bales,
                bale_value,
                gem,
            });
        }
    }
    raw
}

/// Clusters ore cells no more than `FIELD_GAP` apart into fields in top-row
/// order, removing each cell from the open grid when pushed so no cell is
/// queued more than once.
fn cluster_fields(raw: impl Iterator<Item = OreCell>) -> Vec<Field> {
    let mut entries: Vec<OreCell> = raw.collect();
    if entries.is_empty() {
        return Vec::new();
    }
    let mut min_x = u16::MAX;
    let mut min_y = u16::MAX;
    let mut max_x = 0u16;
    let mut max_y = 0u16;
    for entry in &entries {
        let (x, y) = entry.cell;
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
    }
    let width = usize::from(max_x - min_x) + 1;
    let height = usize::from(max_y - min_y) + 1;
    if width.saturating_mul(height) > MAX_DENSE_CELLS {
        let mut ore: BTreeMap<(u16, u16), OreCell> = entries
            .into_iter()
            .map(|entry| ((entry.cell.1, entry.cell.0), entry))
            .collect();
        let mut fields = Vec::new();
        while let Some((&first_key, _)) = ore.iter().next() {
            let first = ore.remove(&first_key).expect("peeked first ore cell");
            let mut cells = Vec::new();
            let mut open = vec![first];
            while let Some(entry) = open.pop() {
                let at = entry.cell;
                cells.push(entry);
                let (x, y) = (i32::from(at.0), i32::from(at.1));
                for dy in -FIELD_GAP..=FIELD_GAP {
                    for dx in -FIELD_GAP..=FIELD_GAP {
                        let (Ok(ny), Ok(nx)) = (u16::try_from(y + dy), u16::try_from(x + dx))
                        else {
                            continue;
                        };
                        if let Some(next) = ore.remove(&(ny, nx)) {
                            open.push(next);
                        }
                    }
                }
            }
            cells.sort_by_key(|cell| (cell.cell.1, cell.cell.0));
            fields.push(Field::new(cells));
        }
        return fields;
    }
    // Sort stably by `(y, x)` so seeds are discovered in exact top-row order,
    // keeping the last entry if duplicate coordinates appear.
    entries.sort_by_key(|entry| (entry.cell.1, entry.cell.0));
    let mut grid = vec![u32::MAX; width * height];
    for (idx, entry) in entries.iter().enumerate() {
        let gx = usize::from(entry.cell.0 - min_x);
        let gy = usize::from(entry.cell.1 - min_y);
        grid[gy * width + gx] = idx as u32;
    }
    let mut fields = Vec::new();
    let mut open: Vec<OreCell> = Vec::new();
    let min_x_i = i32::from(min_x);
    let min_y_i = i32::from(min_y);
    let width_i = width as i32;
    let height_i = height as i32;
    for (seed_idx, seed_entry) in entries.iter().enumerate() {
        let sx = usize::from(seed_entry.cell.0 - min_x);
        let sy = usize::from(seed_entry.cell.1 - min_y);
        let seed_pos = sy * width + sx;
        if grid[seed_pos] != seed_idx as u32 {
            continue;
        }
        grid[seed_pos] = u32::MAX;
        let mut cells = Vec::new();
        open.clear();
        open.push(*seed_entry);
        while let Some(entry) = open.pop() {
            let at = entry.cell;
            cells.push(entry);
            let gx = i32::from(at.0) - min_x_i;
            let gy = i32::from(at.1) - min_y_i;
            let y0 = (gy - FIELD_GAP).max(0);
            let y1 = (gy + FIELD_GAP).min(height_i - 1);
            let x0 = (gx - FIELD_GAP).max(0);
            let x1 = (gx + FIELD_GAP).min(width_i - 1);
            for ny in y0..=y1 {
                let row = (ny as usize) * width;
                for nx in x0..=x1 {
                    let pos = row + nx as usize;
                    let slot = grid[pos];
                    if slot != u32::MAX {
                        grid[pos] = u32::MAX;
                        open.push(entries[slot as usize]);
                    }
                }
            }
        }
        cells.sort_by_key(|cell| (cell.cell.1, cell.cell.0));
        fields.push(Field::new(cells));
    }
    fields
}

/// The map's ore fields, in the order of their first cell (top row first):
/// ore land with bales on it, cells within `FIELD_GAP` of each other in one
/// field.
#[cfg(test)]
pub(crate) fn read_fields(sim: &Simulation, rules: &RuleSet) -> Vec<Field> {
    cluster_fields(read_raw_ore(sim, rules).into_iter())
}

/// Why a field is not safe for its harvesters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Danger {
    Defense,
    Doorstep,
    Army,
    Losses,
}

impl Danger {
    fn says(self) -> &'static str {
        match self {
            Self::Defense => "an enemy defense",
            Self::Doorstep => "the enemy's base",
            Self::Army => "enemy forces seen there lately",
            Self::Losses => "harvesters lost there lately",
        }
    }
}

/// What makes ore unsafe, from what it remembers.
pub(crate) struct Threats {
    /// Known enemy defenses (an occupied building that fires included):
    /// where, and how far their ground fire reaches, in cells.
    defenses: Vec<((u16, u16), i32)>,
    /// Enemy buildings.
    bases: Vec<(u16, u16)>,
    /// Enemy fighters it saw lately, with what each is worth.
    army: Vec<((u16, u16), i64)>,
    /// Its own buildings: ore by them is its base's, which its army and
    /// defenses answer raids on.
    home: Vec<(u16, u16)>,
    /// Where its harvesters were lost lately, and when.
    losses: Vec<((u16, u16), u32)>,
    frame: u32,
}

impl Threats {
    pub(crate) fn read(
        view: &View,
        memory: &Memory,
        profiles: &Profiles,
        losses: &[((u16, u16), u32)],
    ) -> Self {
        let frame = view.frame;
        let mut defenses = Vec::new();
        let mut bases = Vec::new();
        let mut army = Vec::new();
        let mut fighter = |cell, profile: &super::model::Profile| {
            if profile.kind.fights()
                && profile.hits_ground()
                && profile.hits_land
                && !profile.only_submerged
            {
                army.push((cell, i64::from(profile.cost)));
            }
        };
        for object in memory.objects.values() {
            let Some(profile) = profiles.get(object.type_id) else {
                continue;
            };
            if object.building {
                if profile.kind == Kind::Defense
                    && profile.hits_ground()
                    && profile.hits_land
                    && !profile.only_submerged
                {
                    defenses.push((object.cell, profile.ground_range.max(1)));
                } else if profile.occupy_fire && !object.cargo.is_empty() {
                    let rider_range = object
                        .cargo
                        .iter()
                        .filter_map(|&rider| {
                            profiles
                                .part(Part::Rider(object.type_id, rider))
                                .or_else(|| profiles.get(rider))
                        })
                        .filter(|rider| {
                            rider.hits_ground() && rider.hits_land && !rider.only_submerged
                        })
                        .map(|rider| rider.ground_range)
                        .max();
                    if let Some(range) = rider_range {
                        defenses.push((object.cell, range.max(1)));
                    }
                }
                if profile.kind.building() && profile.cost > 0 && !profile.capturable_tech {
                    bases.push(object.cell);
                }
            } else if !object.lost && frame.saturating_sub(object.seen) <= ARMY_FRAMES {
                fighter(object.cell, profile);
            }
        }
        for unit in view.formation_members() {
            if let Some(profile) = profiles.get(unit.type_id) {
                fighter(unit.cell, profile);
            }
        }
        let home = view
            .own
            .iter()
            .filter(|object| object.kind.building())
            .map(|object| object.cell)
            .collect();
        Self {
            defenses,
            bases,
            army,
            home,
            losses: losses
                .iter()
                .copied()
                .filter(|&(_, at)| frame.saturating_sub(at) <= LOSS_FRAMES)
                .collect(),
            frame,
        }
    }

    // A long seam can touch both bases. Weigh only ore served by a
    // working dock and clear of every enemy doorstep. Do not credit
    // unsafe cells toward the load, its value or the number of workers.
    fn home_end(&self, field: &Field, docks: &[(u16, u16)]) -> Option<Field> {
        let cells: Vec<_> = field.cells.iter().copied().filter(|c| {
            crate::sim::commander_bridge::refinery_serves_ore(docks, c.cell)
                && self.bases.iter().all(|&b| distance_sq(b, c.cell) > DOORSTEP_CELLS.pow(2))
        }).collect();
        if cells.is_empty() {
            return None;
        }
        let local = Field::new(cells);
        self.danger(&local).is_none().then_some(local)
    }

    /// Why `field` is not safe, if it is not.
    pub(crate) fn danger(&self, field: &Field) -> Option<Danger> {
        if self
            .defenses
            .iter()
            .any(|&(at, reach)| field.within(at, reach + DEFENSE_MARGIN))
        {
            return Some(Danger::Defense);
        }
        if self
            .bases
            .iter()
            .any(|&at| field.within(at, DOORSTEP_CELLS))
        {
            return Some(Danger::Doorstep);
        }
        let army: i64 = self
            .army
            .iter()
            .filter(|&&(at, _)| field.within(at, ARMY_CELLS))
            .map(|&(_, worth)| worth)
            .sum();
        if army >= ARMY_VALUE && !self.home.iter().any(|&at| field.within(at, HOME_CELLS)) {
            return Some(Danger::Army);
        }
        let mut lost_count = 0usize;
        let mut recent_loss = false;
        for &(at, when) in &self.losses {
            if field.within(at, LOSS_CELLS) {
                lost_count += 1;
                if self.frame.saturating_sub(when) < LOSS_AVOID_FRAMES {
                    recent_loss = true;
                }
                if lost_count >= LOSSES && recent_loss {
                    return Some(Danger::Losses);
                }
            }
        }
        None
    }
}

/// One of its harvesters to send.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Hauler {
    pub cell: (u16, u16),
    /// Bales it can still take.
    pub room: i64,
    /// It jumps back to a refinery (a Chrono Miner).
    pub jumps_back: bool,
    /// Max return distance in cells a teleporter can directly jump
    /// (`ChronoHarvTooFarDistance=`).
    pub jump_range: i64,
    /// Frames it takes to drive one cell, times 100.
    pub frames_per_cell: i64,
    pub reach: Option<Reach>,
}

/// One field weighed for a hauler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Choice {
    pub field: usize,
    /// The cell of it to go to.
    pub cell: (u16, u16),
    /// What the trip brings per frame, times 1,000,000.
    pub rate: i64,
    /// Its harvesters there besides this one.
    pub others: i64,
}

/// What `hauler` brings back per frame from `field` (times 1,000,000), on a
/// trip to the field's cell nearest it that it can drive to (or that
/// `opens` a way to), loading there and back to the nearest of
/// `refineries`, with `others` of its harvesters there besides it holding
/// `claimed` bales in all. `None` when it cannot get there or what is left
/// for it would not fill half its hold.
pub(crate) fn weigh(
    sim: &Simulation,
    hauler: &Hauler,
    index: usize,
    field: &Field,
    refineries: &[(u16, u16)],
    others: i64,
    claimed: i64,
    opens: Opens<'_>,
) -> Option<Choice> {
    // A field that cannot fill half its hold is no trip's goal.
    let take = hauler.room.min(field.bales - claimed);
    if take <= 0 || take * 2 < hauler.room || hauler.frames_per_cell <= 0 {
        return None;
    }
    let map = hauler
        .reach
        .and_then(|reach| sim.zone_grid()?.map_for(reach.zone()));
    // Ore lies on ground, never on a high bridge deck.
    let drives = |cell: (u16, u16)| match (hauler.reach, map) {
        (Some(reach), Some(map)) => {
            map.zone_at(cell.0, cell.1, MovementLayer::Ground) == reach.component()
        }
        _ => true,
    };
    let nearest = |admit: &dyn Fn((u16, u16)) -> bool| {
        field
            .cells
            .iter()
            .map(|cell| cell.cell)
            .filter(|&cell| admit(cell))
            .min_by_key(|&cell| (distance_sq(cell, hauler.cell), cell.1, cell.0))
    };
    let cell = match nearest(&drives) {
        Some(cell) => cell,
        None => {
            let reach = hauler.reach?;
            let cell = nearest(&|_| true)?;
            if !opens(reach, cell) {
                return None;
            }
            cell
        }
    };
    let there = i64::from(isqrt(distance_sq(hauler.cell, cell)));
    let nearest_refinery = refineries
        .iter()
        .map(|&refinery| i64::from(isqrt(distance_sq(refinery, cell))))
        .min();
    let back = if hauler.jumps_back {
        nearest_refinery.map_or(0, |dist| (dist - hauler.jump_range).max(0))
    } else {
        nearest_refinery.unwrap_or(there)
    };
    let frames =
        (there + back) * hauler.frames_per_cell / 100 + take * LOAD_FRAMES_PER_BALE + DOCK_FRAMES;
    let mut rate = take * field.bale_value() * 1_000_000 / frames.max(1);
    let workers = others + 1;
    let cells = field.cells.len() as i64;
    if workers * CELLS_EACH > cells {
        rate = rate * cells / (workers * CELLS_EACH);
    }
    Some(Choice {
        field: index,
        cell,
        rate,
        others,
    })
}

/// Why a harvester gets a field this think.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Why {
    /// It sets out empty from a refinery or its factory.
    SetsOut,
    /// It has stood idle `IDLE_FRAMES`.
    Idle,
    /// Its field holds less than it has room for.
    Spent,
    /// Harvesters were just lost at the field it heads for.
    Lost,
    /// Reprice an active trip as seams and the other workers change.
    Review,
    /// Loaded, with no docking route since the local refinery disappeared.
    Stranded,
}

impl Why {
    fn says(self) -> &'static str {
        match self {
            Self::SetsOut => "sets out",
            Self::Idle => "stood idle",
            Self::Spent => "its field is spent",
            Self::Review => "reviews its route",
            Self::Stranded => "has no return route",
            Self::Lost => "harvesters were lost where it was going",
        }
    }
}

/// The field holding `cell` or a cell next to it.
#[inline]
fn field_at(cells: &CellFieldGrid, cell: (u16, u16)) -> Option<usize> {
    let (x, y) = (i32::from(cell.0), i32::from(cell.1));
    for dy in -1..=1 {
        let Ok(ny) = u16::try_from(y + dy) else {
            continue;
        };
        for dx in -1..=1 {
            let Ok(nx) = u16::try_from(x + dx) else {
                continue;
            };
            if let Some(field) = cells.get((nx, ny)) {
                return Some(field);
            }
        }
    }
    None
}

/// Where a harvester works or is headed: its destination, else the ore it
/// last cut and returns to, else where it stands.
fn heading(sim: &Simulation, id: u64, cell: (u16, u16)) -> [Option<(u16, u16)>; 3] {
    let Some(entity) = sim.entities().get(id) else {
        return [Some(cell), None, None];
    };
    let mut places = [None; 3];
    let mut len = 0usize;
    if let Some(NavTargetRef::Cell { rx, ry }) = entity.navigation.nav_com() {
        places[len] = Some((rx, ry));
        len += 1;
    }
    if let Some(TargetKind::Cell(x, y)) = entity.archive_target() {
        places[len] = Some((x, y));
        len += 1;
    }
    places[len] = Some(cell);
    places
}

/// Each of its harvesters (War and Chrono Miners: Yuri's slave miners dig
/// where their miner stands) not in a map team, with what it holds, where it
/// is in its harvest, and its type.
struct Harvester<'a> {
    own: &'a Own,
    cargo: i64,
    capacity: i64,
    state: Option<MinerState>,
    jumps_back: bool,
    speed: i32,
}

// The current footprint can be impassable until the building packs up.
// Use its edges only for connectivity. Measure fire from the actual building.
fn refinery_exits(
    sim: &Simulation,
    building: &Own,
    foundation: (u16, u16),
    vehicle: &Profile,
) -> Vec<Reach> {
    let (x, y) = building.cell;
    let (width, height) = foundation;
    let mut exits = Vec::new();
    let Some(map) = sim.zone_grid().and_then(|grid| grid.map_for(vehicle.zone)) else {
        return exits;
    };
    let x_end = x.saturating_add(width).min(map.width());
    let y_end = y.saturating_add(height).min(map.height());
    let mut add = |cell| {
        if let Some(reach) = reach_at(sim, vehicle.zone, cell)
            && !exits.contains(&reach)
        {
            exits.push(reach);
        }
    };
    for rx in x..x_end {
        if y > 0 {
            add((rx, y - 1));
        }
        add((rx, y_end));
    }
    for ry in y..y_end {
        if x > 0 {
            add((x - 1, ry));
        }
        add((x_end, ry));
    }
    exits
}

// Keep reach and damage on the same weapon. The longest range and the
// strongest shot in a profile can belong to different slots.
struct Exchange {
    reach: i32,
    volley: i64,
    rate: i64,
}

fn ground_fire(
    sim: &Simulation,
    rules: &RuleSet,
    source: u64,
    target: u64,
    defending: bool,
) -> Option<Exchange> {
    use crate::sim::combat::combat_weapon::{
        attacker_facts_with_gattling_stage, select_weapon_against,
    };
    let actors = sim.entities();
    let (unit, hot) = actors.get_with_hot(source)?;
    let ty = sim.interner().object_type(unit.type_ref(), rules)?;
    let victim = actors.get(target)?;
    let facts = attacker_facts_with_gattling_stage(
        unit, hot.mission(), ty, actors.gattling(source).stage(),
    );
    let (_, selected) = select_weapon_against(
        rules, unit, ty, &facts, Some(&TargetKind::Entity(target)), actors,
        sim.terrain_objects(), sim.overlay_grid(), sim.session().binary_frame(),
        sim.interner(), sim.resolved_terrain(), Some(sim.house_alliances()),
    )?;
    let selected = selected?;
    let gun = selected.weapon;
    let target_type = sim.interner().object_type(victim.type_ref(), rules)?;
    // A shield may change the target armor or absorb the first volley.
    if victim.shield().is_some() {
        return None;
    }
    let hit = selected.warhead.interaction(target_type.armor_id());
    if !hit.can_fire() || gun.range_leptons <= 0 || gun.damage <= 0 {
        return None;
    }
    // A closing enemy can get inside a gun's minimum range. Do not
    // count on passive defense if the engine may never take the shot.
    if defending && (!ty.can_passive_acquire || !hit.can_passively_acquire()
        || gun.minimum_range_leptons > 0 || gun.suicide || ty.ammo >= 0
        || unit.ammo().is_some_and(|ammo| ammo.is_empty())
        || (!unit.category().is_structure() && !ty.opportunity_fire
            && hot.mission().effective().known() != Some(MissionType::Guard))
        || unit.emp_remaining() > 0 || hot.status().is_offline()
        || (unit.category().is_structure() && !unit.building_online())
        || !target_type.legal_target)
    {
        return None;
    }
    let percent = (f64::from_bits(hit.multiplier().bits()) * 100.0).round() as i64;
    let volley = i64::from(gun.damage).saturating_mul(percent)
        .saturating_mul(i64::from(gun.burst.max(1))) / 100;
    let rate = volley.saturating_mul(1000) / i64::from(gun.rof.max(1));
    (rate > 0).then_some(Exchange { reach: gun.range_leptons, volley, rate })
}

// Let an armed refinery keep working or finish relocating under light
// fire. Assume every attacker fires until the last one is dealt with.
fn can_defend_refinery<'a>(
    sim: &Simulation,
    rules: &RuleSet,
    miner: &Own,
    hull: &Profile,
    attackers: impl Iterator<Item = (&'a Seen, &'a Profile)>,
) -> bool {
    let mut incoming = 0i64;
    let mut opening = 0i64;
    let mut frames = 0i64;
    for (enemy, gun) in attackers {
        if enemy.invulnerable || gun.flies || hull.rate_vs(gun) <= 0 {
            return false;
        }
        let Some(ours) = ground_fire(sim, rules, miner.id, enemy.id, true) else {
            return false;
        };
        let Some(theirs) = ground_fire(sim, rules, enemy.id, miner.id, false) else {
            return false;
        };
        if ours.reach < theirs.reach {
            return false;
        }
        incoming = incoming.saturating_add(theirs.rate.max(gun.rate_vs(hull)));
        opening = opening.saturating_add(theirs.volley);
        frames = frames.saturating_add((i64::from(enemy.hp.max(1)) * 1000 - 1) / ours.rate + 1);
        // Budget one fifth of current health, including the first volley
        // even if an attacker is about to die. Rates are per 1000 frames.
        let damage = opening.saturating_mul(1000).max(incoming.saturating_mul(frames));
        if damage > i64::from(miner.hp) * 200 {
            return false;
        }
    }
    true
}

// Check live fire on every mining think, including a half-loaded truck
// on home ore. Keep unloading, return and docking under the native miner.
fn shelter(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    miner: &Own,
    refinery: bool,
    packed: Option<&Profile>,
) -> Option<(u16, u16)> {
    // A Move may also be a long trip to ore. Only preserve a destination
    // within the area covered by this local threat scan.
    const LOCAL_RANGE: i32 = 12;
    let hull = profiles.get(miner.type_id)?;
    let from = miner.cell;
    let threats: Vec<_> = view
        .contacts()
        .filter_map(|e| {
            let p = profiles.get(e.type_id)?;
            // Packing interrupts mining for longer than a bombing pass.
            // Even a direct strike calls for AA support, not relocation.
            if refinery && p.airport_bound
                && sim.interner().object_type(e.type_id, rules)
                    .is_some_and(|ty| ty.category == ObjectCategory::Aircraft)
            {
                return None;
            }
            let radius = p.ground_range.clamp(1, 64) + 4;
            let threatens = p.rate_vs(hull) > 0;
            let avoid = threatens || packed.is_some_and(|vehicle| p.rate_vs(vehicle) > 0);
            (p.ground_range > 0 && avoid && distance_sq(from, e.cell) <= (radius + LOCAL_RANGE).pow(2))
                .then_some((e.cell, radius, e, p, threatens))
        })
        .collect();
    if !threats.iter().any(|&(c, r, _, gun, threatens)| {
        threatens
            && distance_sq(from, c) <= r * r
            && (gun.cost >= 500 || distance_sq(from, c) <= (r - 3).pow(2))
    }) {
        return None;
    }
    if refinery
        && can_defend_refinery(sim, rules, miner, hull, threats.iter().filter_map(
            |&(cell, radius, enemy, gun, threatens)| {
                (threatens && distance_sq(from, cell) <= radius * radius).then_some((enemy, gun))
            },
        ))
    {
        return None;
    }
    let mobile_reach;
    let exits;
    let reachable: &[Reach] = if let Some(vehicle) = packed {
        exits = refinery_exits(sim, miner, hull.foundation, vehicle);
        if exits.is_empty() {
            return None;
        }
        &exits
    } else {
        mobile_reach = reach_of(sim, profiles, miner)?;
        std::slice::from_ref(&mobile_reach)
    };
    let can_reach = |to| {
        reachable
            .iter()
            .any(|&r| super::army::reach_cell(sim, r, to, 0).is_some())
    };
    let exposure = |cell| {
        threats
            .iter()
            .map(|&(c, r, ..)| i64::from((r * r - distance_sq(cell, c)).max(0)))
            .sum::<i64>()
    };
    let here = exposure(from);
    // Retain a mobile refinery's current escape while its route still
    // leads out of fire. Replan if enemies cut off the destination.
    if hull.deploys_into_refinery
        && miner.mission == Some(MissionType::Move)
        && let Some(NavTargetRef::Cell { rx, ry }) =
            sim.entities().get(miner.id)?.navigation.nav_com()
        && (2..=LOCAL_RANGE.pow(2)).contains(&distance_sq(from, (rx, ry)))
        && exposure((rx, ry)) == 0
        && can_reach((rx, ry))
        && threats.iter().all(|&(c, r, ..)| {
            super::army::distance_to_way_sq(c, from, (rx, ry)) >= distance_sq(c, from).min(r * r)
        })
    {
        return None;
    }
    let mut best = None;
    for dy in -10i32..=10 {
        for dx in -10i32..=10 {
            if !(25..=100).contains(&(dx * dx + dy * dy)) {
                continue;
            }
            let to = (
                from.0.saturating_add_signed(dx as i16),
                from.1.saturating_add_signed(dy as i16),
            );
            if !threats.iter().all(|&(c, r, ..)| {
                let before = distance_sq(from, c);
                super::army::distance_to_way_sq(c, from, to) >= before.min(r * r)
            }) || !can_reach(to)
            {
                continue;
            }
            let danger = exposure(to);
            if danger >= here
                && (here > 0
                    || threats
                        .iter()
                        .any(|&(c, r, ..)| distance_sq(to, c) <= r * r))
            {
                continue;
            }
            let key = (
                danger,
                distance_sq(to, view.base_center),
                distance_sq(from, to),
                to,
            );
            if best.is_none_or(|prior| key < prior) {
                best = Some(key);
            }
        }
    }
    best.map(|(_, _, _, to)| to)
}

/// Mobile refineries have no ordinary harvest trip. Give the building
/// its destination before packing so the vehicle can use it immediately.
fn refinery_escape(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    unit: &Own,
) -> Option<Vec<CommandEnvelope>> {
    if unit.in_team || unit.docked || unit.deploy_transitioning || unit.invulnerable {
        return None;
    }
    let profile = profiles.get(unit.type_id)?;
    if !profile.mobile_refinery && !profile.deploys_into_refinery {
        return None;
    }
    let ty = sim.interner().object_type(unit.type_id, rules)?;
    let packed = if profile.mobile_refinery {
        // Packing requires a rally order. A module that owns production
        // also owns that order, including during recorded playback.
        if super::module_claims(
            sim.houses(),
            sim.ext_modules(),
            view.owner,
            vera20k_wasm_ext_abi::DOMAIN_PRODUCTION,
        ) || ty.construction_yard
            || !rules.has_buildup(&ty.id)
            || matches!(
                unit.mission,
                Some(MissionType::Construction | MissionType::Selling)
            )
        {
            return None;
        }
        // Only pack a refinery whose vehicle can deploy back into it.
        let name = ty.undeploys_into.as_deref()?;
        let vehicle = rules.object_in_category(ObjectCategory::Vehicle, name)?;
        if vehicle.speed <= 0
            || vehicle.enslaves.is_none()
            || !vehicle
                .deploys_into
                .as_deref()?
                .eq_ignore_ascii_case(&ty.id)
        {
            return None;
        }
        Some(profiles.get(sim.interner().get(name)?)?)
    } else {
        if unit.deployed
            || ty.category != ObjectCategory::Vehicle
            || ty.enslaves.is_none()
            || ty.speed <= 0
        {
            return None;
        }
        None
    };
    let (rx, ry) = shelter(sim, rules, view, profiles, unit, true, packed)?;
    let order = |command| CommandEnvelope::new(view.owner, sim.session().tick(), command);
    Some(if packed.is_some() {
        vec![
            order(Command::SetRally {
                producer_ids: vec![unit.id],
                rx,
                ry,
            }),
            order(Command::UndeployBuilding { entity_id: unit.id }),
        ]
    } else {
        vec![order(Command::Move {
            entity_id: unit.id,
            target_rx: rx,
            target_ry: ry,
        })]
    })
}

fn own_harvesters<'a>(
    sim: &Simulation,
    rules: &RuleSet,
    view: &'a View,
    profiles: &Profiles,
) -> Vec<Harvester<'a>> {
    view.own
        .iter()
        .filter(|object| object.kind == Kind::Harvester && !object.in_team)
        .filter_map(|object| {
            let entity = sim.entities().get(object.id)?;
            let miner = sim.miner(object.id);
            if !entity.is_harvester(miner) {
                return None;
            }
            let miner = miner?;
            let state = sim
                .entities()
                .mission(object.id)
                .and_then(|mission| entity.miner_state(Some(miner), mission));
            let ty = sim.interner().object_type(object.type_id, rules)?;
            if !ty.harvester || ty.weeder {
                return None;
            }
            Some(Harvester {
                own: object,
                cargo: miner.cargo().len() as i64,
                capacity: i64::from(miner.capacity_bales()),
                state,
                jumps_back: ty.teleporter,
                speed: profiles.get(object.type_id).map_or(ty.speed, |p| p.speed),
            })
        })
        .collect()
}

/// Its refineries' middles (not Yuri's slave miners, which move).
fn refineries(view: &View, profiles: &Profiles, accepts: impl Fn(InternedId, (u16, u16)) -> bool) -> Vec<(u16, u16)> {
    view.own
        .iter()
        .filter_map(|object| {
            if !object.kind.building() {
                return None;
            }
            let profile = profiles.get(object.type_id)?;
            if !profile.refinery || profile.mobile_refinery {
                return None;
            }
            let (width, height) = profile.foundation;
            let center = (
                object.cell.0.saturating_add(width / 2),
                object.cell.1.saturating_add(height / 2),
            );
            accepts(object.type_id, center).then_some(center)
        })
        .collect()
}

/// Score the next trip *from* each free dock. A remote seam is useful
/// only if the miner can actually leave the refinery and drive to it.
/// Never use a dock as an arbitrary waypoint or interrupt a working return.
#[allow(clippy::too_many_arguments)]
fn next_dock(
    sim: &Simulation, rules: &RuleSet, view: &View, profiles: &Profiles,
    worker: &Harvester<'_>, trip: Hauler, why: Why, direct: Option<Choice>,
    fields: &[Field], dangers: &[Option<Danger>], load: &[(i64, i64)],
    current: Option<usize>, reserved: &std::collections::BTreeSet<u64>,
) -> Option<(u64, Option<usize>)> {
    let ty = sim.interner().object_type(worker.own.type_id, rules)?;
    let zone = profiles.get(worker.own.type_id)?.zone;
    let returning = why == Why::Stranded;
    // A fresh trip uses the whole hold. Comparing it with just the space
    // left on an active trip makes unloading more attractive with every
    // bale collected. Keep working while a safe field can finish the load.
    // Idle, unsafe and stranded workers can still change docks mid-trip.
    if why == Why::Review && worker.cargo > 0 && direct.is_some() {
        return None;
    }
    let mut best = None;
    for dock in &view.own {
        if !dock.kind.building() || reserved.contains(&dock.id)
            || matches!(dock.mission, Some(MissionType::Construction | MissionType::Selling))
            || !ty.dock.iter().any(|name| name.eq_ignore_ascii_case(sim.interner().resolve(dock.type_id)))
            || !sim.entities().get(dock.id).is_some_and(|e| e.seldom.radio_contacts.has_free_or(worker.own.id))
        { continue; }
        let Some(profile) = profiles.get(dock.type_id) else { continue };
        if !profile.refinery || profile.mobile_refinery {continue;}
        let (w,h) = profile.foundation;
        let center = (dock.cell.0.saturating_add(w/2), dock.cell.1.saturating_add(h/2));
        let distance = distance_sq(center, trip.cell);
        if !trip.jumps_back && trip.reach.is_none_or(|reach| !super::army::reaches(sim, reach, center, 1)) {
            continue;
        }
        if !returning && distance < 8*8 {continue;}
        let Some(reach) = reach_at(sim, zone, center) else {continue};
        let outbound = Hauler { cell: center, reach: Some(reach), room: worker.capacity, ..trip };
        let mut next = None;
        let mut rate = 0;
        for (f, field) in fields.iter().enumerate() {
            if dangers[f].is_some() || current == Some(f) {continue;}
            let (n, claimed) = load[f];
            if field.full(n, worker.capacity) { continue; }
            if let Some(choice) = weigh(sim, &outbound, f, field, &[center], n, claimed, &|_,_| false)
                && distance_sq(center,choice.cell) <= crate::sim::commander_bridge::LOCAL_HAUL.pow(2) && choice.rate > rate
            {
                next = Some(f);
                rate = choice.rate;
            }
        }
        // Paying for another docking cycle needs a clear advantage.
        // A stranded load is worth recovering even on a depleted map.
        if !returning && (next.is_none() || direct.is_some_and(|c| rate * 100 <= c.rate * (100 + KEEP_PERCENT))) {
            continue;
        }
        let key = (rate, std::cmp::Reverse(distance), std::cmp::Reverse(dock.id));
        if best.is_none_or(|(old,_,_)| key > old) { best = Some((key, dock.id, next)); }
    }
    best.map(|(_,id,next)| (id,next))
}

/// Whether a harvester stands idle: parked by its search, out of its
/// harvest altogether, or searching without moving.
fn idle(harvester: &Harvester<'_>, moved: bool) -> bool {
    match harvester.own.mission {
        Some(MissionType::Harvest) => match harvester.state {
            Some(MinerState::WaitNoOre) => true,
            Some(MinerState::SearchOre) => !moved,
            _ => false,
        },
        Some(MissionType::Guard | MissionType::AreaGuard | MissionType::Sleep) | None => {
            !harvester.own.docked
        }
        _ => false,
    }
}

/// Whether `harvester` is actively outbound to or mining a field (not docked,
/// returning, unloading, waiting, or off-harvest).
fn actively_working(harvester: &Harvester<'_>) -> bool {
    !harvester.own.docked
        && harvester.own.mission == Some(MissionType::Harvest)
        && matches!(
            harvester.state,
            Some(MinerState::SearchOre | MinerState::Harvest)
        )
}

// Keep a working pair. Beyond it allow a miner to cut while another
// unloads, and keep the extra pad if the remaining ones would queue.
fn spare_pad(remaining: usize, workers: usize, ore: bool) -> bool {
    match remaining {
        0 => false,
        1 => !ore && workers < 2,
        n => workers <= n.saturating_mul(2),
    }
}

/// One lazy field index for all commanders thinking on this frame. Never
/// retain a map read across frames: a load would have to reconstruct it.
#[derive(Default)]
pub(super) struct OreScan(vera20k_util::util::sync::OnceLock<CachedFields>);

impl OreScan {
    /// Bridge and expansion orders use the same ore as harvester routes.
    pub(super) fn survey(
        &self,
        sim: &Simulation,
        rules: &RuleSet,
        view: &View,
        army: &mut crate::sim::commander_state::ArmyState,
    ) {
        // The saved timestamp owns the decision. Zero denotes no prior survey.
        if army.ore_frame != 0 && view.frame.saturating_sub(army.ore_frame) < FIELD_FRAMES {
            return;
        }
        army.ore = self
            .read(sim, rules)
            .fields
            .iter()
            .filter(|field| field.cells.len() >= 6)
            .map(|field| {
                let (x0, y0, x1, y1) = field.bounds;
                (x0 + (x1 - x0) / 2, y0 + (y1 - y0) / 2)
            })
            .collect();
        army.ore_frame = view.frame.max(1);
    }

    /// Retire at most one idle duplicate per survey. A replacement must
    /// accept the same workers and preserve access to the remaining ore.
    pub(super) fn surplus_refinery(
        &self, sim: &Simulation, rules: &RuleSet, view: &View, profiles: &Profiles,
        groups: &[Vec<CommandEnvelope>],
    ) -> Option<u64> {
        use crate::sim::commander_bridge::{refinery_serves_ore, shared_refinery_area, stationary_refinery};
        if groups.iter().flatten().any(|e| matches!(e.payload, Command::SellBuilding { .. })) {
            return None;
        }
        let zones = sim.zone_grid()?.map_for(crate::rules::locomotor_type::MovementZone::Crusher)?;
        let docks: Vec<_> = view.own.iter().filter_map(|u| {
            if !u.kind.building() || u.hp <= 0
                || matches!(u.mission, Some(MissionType::Construction | MissionType::Selling))
            {
                return None;
            }
            let p = profiles.get(u.type_id)?;
            let ty = sim.interner().object_type(u.type_id, rules)?;
            if !p.refinery || p.mobile_refinery || !stationary_refinery(ty)
                || p.construction_yard || p.factory.is_some() || p.range > 0
                || ty.radar || ty.super_weapon.is_some() || ty.super_weapon2.is_some()
                || (ty.storage > 0 && rules.ares_form())
            {
                return None;
            }
            let (w, h) = p.foundation;
            Some((u, (u.cell.0.saturating_add(w / 2), u.cell.1.saturating_add(h / 2))))
        }).collect();
        if docks.len() <= super::REFINERIES_FIRST as usize {
            return None;
        }
        let fields = &self.read(sim, rules).fields;
        docks.iter().filter_map(|&(dock, center)| {
            let id = dock.id;
            let live = sim.entities().get(id)?;
            if !live.seldom.radio_contacts.is_empty()
                || live.seldom.mind_control.is_mind_controlled()
                || !crate::sim::production::can_sell_building(sim, rules, id)
                || view.own.iter().any(|u| sim.entities().get(u.id).and_then(|e| e.navigation.nav_com())
                    == Some(NavTargetRef::Object { id }))
                || groups.iter().flatten().any(|e| matches!(e.payload, Command::MegaMission {
                    mission: MissionType::Enter, destination: Some(TargetKind::Entity(to)), ..
                } if to == id))
            {
                return None;
            }
            let others: Vec<_> = docks.iter().filter_map(|&(other, at)| {
                (other.id != id && other.type_id == dock.type_id
                    && shared_refinery_area(zones, center, at)
                    && sim.entities().get(other.id).is_some_and(|e| !e.seldom.mind_control.is_mind_controlled()))
                    .then_some(at)
            }).collect();
            if others.is_empty() {
                return None;
            }
            let mut total = 0i64;
            let mut unique = 0i64;
            for ore in fields.iter().flat_map(|f| &f.cells) {
                if refinery_serves_ore(&[center], ore.cell) {
                    let worth = ore.bales * ore.bale_value;
                    total += worth;
                    if !refinery_serves_ore(&others, ore.cell) {
                        unique += worth;
                    }
                }
            }
            // A free pad between two deliveries is not necessarily spare.
            // Count compatible miners across the whole shared collection area.
            let workers = view.own.iter().filter(|u| {
                u.kind == Kind::Harvester && u.hp > 0
                    && sim.interner().object_type(u.type_id, rules).is_some_and(|ty|
                        ty.dock.iter().any(|n| n.eq_ignore_ascii_case(sim.interner().resolve(dock.type_id))))
                    && (shared_refinery_area(zones, center, u.cell)
                        || others.iter().any(|&at| shared_refinery_area(zones, at, u.cell)))
            }).count();
            if unique >= super::NEEDS_ORE_VALUE || !spare_pad(others.len(), workers, total > 0) {
                return None;
            }
            Some((unique, total, std::cmp::Reverse(id)))
        }).min().map(|(_, _, id)| id.0)
    }

    fn read(&self, sim: &Simulation, rules: &RuleSet) -> &CachedFields {
        self.0.get_or_init(|| {
            let fields = cluster_fields(read_raw_ore(sim, rules).into_iter());
            let cell_index = CellFieldGrid::from_fields(&fields);
            CachedFields { fields, cell_index }
        })
    }
}

/// Every think: note its harvesters lost since the last, and send each that
/// sets out empty, stood idle `IDLE_FRAMES`, works a spent field or heads for
/// a field where harvesters were just lost, to the best field for its trip
/// (module docs). Off unless `HarvesterRoute=`.
#[allow(clippy::too_many_arguments)]
pub(super) fn route(
    adaptive: bool,
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    routes: &mut Routes,
    raw_ore: &OreScan,
    opens: Opens<'_>,
    groups: &mut Vec<Vec<CommandEnvelope>>,
    log: &mut Vec<String>,
) {
    let frame = view.frame;
    if adaptive {
        groups.extend(view.own.iter().filter_map(|u| refinery_escape(sim, rules, view, profiles, u)));
    }
    let harvesters = own_harvesters(sim, rules, view, profiles);
    let lost = note_losses(sim, view.owner, routes, &harvesters, frame);
    let has_refinery = view.own.iter().any(|object| {
        object.kind.building()
            && profiles
                .get(object.type_id)
                .is_some_and(|profile| profile.refinery && !profile.mobile_refinery)
    });
    let mut due: Vec<(usize, Why)> = Vec::new();
    for (index, harvester) in harvesters.iter().enumerate() {
        let id = harvester.own.id;
        let tracked = routes.harvesters.get(&id).copied();
        let moved = tracked.is_none_or(|tracked| tracked.cell != harvester.own.cell);
        // An automatic return can have no legal *ground* route. A normal
        // Enter click can still take a teleporter to a compatible dock.
        let stranded = adaptive && (!moved || tracked.is_none()) && harvester.cargo > 0 && !harvester.own.docked
            && harvester.own.mission == Some(MissionType::Harvest)
            && harvester.state == Some(MinerState::ReturnToRefinery)
            && sim.entities().get(id).is_some_and(|e| e.navigation.nav_com().is_none()
                && e.seldom.radio_contacts.slot(0).is_none());
        let idle_now = stranded || idle(harvester, moved);
        let idle_since = if idle_now {
            tracked
                .and_then(|tracked| tracked.idle_since)
                .filter(|_| !moved)
                .or(Some(frame))
        } else {
            None
        };
        let sent = tracked.and_then(|tracked| tracked.sent);
        routes.harvesters.insert(
            id,
            Tracked {
                cell: harvester.own.cell,
                idle_since,
                sent,
            },
        );
        if harvester.cargo > 0
            || harvester.own.docked
            || harvester.own.mission != Some(MissionType::Harvest)
            || harvester.state != Some(MinerState::SearchOre)
        {
            routes.trips.remove(&id);
        }
        if harvester.own.docked {
            continue;
        }
        let rested = sent.is_none_or(|sent| frame.saturating_sub(sent) >= REORDER_FRAMES);
        if adaptive && actively_working(harvester) && !harvester.own.invulnerable
            && let Some(to) = shelter(sim, rules, view, profiles, harvester.own, false, None)
        {
            routes.trips.remove(&id);
            groups.push(vec![CommandEnvelope::new(view.owner,sim.session().tick(),
                Command::Move{entity_id:id,target_rx:to.0,target_ry:to.1})]);
            continue;
        }
        // Shelter wins, but routine ore routing must not cancel a crate detour.
        if adaptive && groups.iter().flatten().any(|order| {
            matches!(order.payload, Command::Move { entity_id, .. } if entity_id == id)
        }) {
            routes.trips.remove(&id);
            continue;
        }
        let harvesting = harvester.own.mission == Some(MissionType::Harvest);
        if stranded && rested && has_refinery
            && idle_since.is_some_and(|since| frame.saturating_sub(since) >= 90)
        {
            due.push((index, Why::Stranded));
        } else if harvesting
            && harvester.state == Some(MinerState::SearchOre)
            && harvester.cargo == 0
            && !routes.trips.contains_key(&id)
        {
            due.push((index, Why::SetsOut));
        } else if rested
            && has_refinery
            && harvester.cargo < harvester.capacity
            && harvester.state != Some(MinerState::WaitNoOre)
            && idle_since.is_some_and(|since| frame.saturating_sub(since) >= IDLE_FRAMES)
        {
            due.push((index, Why::Idle));
        } else if !adaptive && rested
            && harvesting
            && matches!(
                harvester.state,
                Some(MinerState::SearchOre | MinerState::Harvest)
            )
            && harvester.cargo > 0
            && harvester.cargo * 2 < harvester.capacity
        {
            // Weighed once the fields are read.
            due.push((index, Why::Spent));
        } else if !lost.is_empty()
            && harvesting
            && harvester.state == Some(MinerState::SearchOre)
            && harvester.cargo == 0
            && routes.trips.contains_key(&id)
        {
            // Verified against the target field once fields are read.
            due.push((index, Why::Lost));
        } else if adaptive && rested && actively_working(harvester)
            && harvester.cargo < harvester.capacity
        {
            due.push((index, Why::Review));
        }
    }
    if due.is_empty() {
        return;
    }
    let read = raw_ore.read(sim, rules);
    send(
        sim,
        rules,
        view,
        memory,
        profiles,
        routes,
        opens,
        groups,
        log,
        &harvesters,
        &lost,
        due,
        &read.fields,
        &read.cell_index,
        adaptive,
    );
}

/// [`route`] for the harvesters `due`, on `fields`.
#[allow(clippy::too_many_arguments)]
fn send(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    routes: &mut Routes,
    opens: Opens<'_>,
    groups: &mut Vec<Vec<CommandEnvelope>>,
    log: &mut Vec<String>,
    harvesters: &[Harvester<'_>],
    lost: &[(u16, u16)],
    mut due: Vec<(usize, Why)>,
    fields: &[Field],
    cell_fields: &CellFieldGrid,
    adaptive: bool,
) {
    let frame = view.frame;
    // Spent: on a field that holds less than it has room for.
    // Lost: headed for a cell or field within `LOSS_CELLS` of a fresh loss.
    due.retain(|&(index, why)| match why {
        Why::Spent => {
            let harvester = &harvesters[index];
            let standing = field_at(cell_fields, harvester.own.cell);
            let headed = heading(sim, harvester.own.id, harvester.own.cell)
                .into_iter()
                .flatten()
                .find_map(|at| field_at(cell_fields, at));
            standing.is_some_and(|field| {
                headed.is_none_or(|target| target == field)
                    && fields[field].bales < harvester.capacity - harvester.cargo
            })
        }
        Why::Lost => {
            let id = harvesters[index].own.id;
            routes.trips.get(&id).is_some_and(|&to| {
                let target_field = field_at(cell_fields, to);
                lost.iter().any(|&at| {
                    distance_sq(at, to) <= LOSS_CELLS * LOSS_CELLS
                        || target_field.is_some_and(|field| fields[field].within(at, LOSS_CELLS))
                })
            })
        }
        _ => true,
    });
    if due.is_empty() || (fields.is_empty() && !due.iter().any(|&(_,why)| why == Why::Stranded)) {
        return;
    }
    let threats = Threats::read(view, memory, profiles, &routes.losses);
    let dangers: Vec<Option<Danger>> = fields.iter().map(|field| threats.danger(field)).collect();
    let docks = refineries(view, profiles, |_, _| true);
    let mut reserved: std::collections::BTreeSet<_> = harvesters.iter().filter_map(|h| {
        if h.own.mission != Some(MissionType::Enter) {return None;}
        match sim.entities().get(h.own.id)?.navigation.nav_com()? {
            NavTargetRef::Object { id } => Some(id),
            _ => None,
        }
    }).collect();
    let split = adaptive && dangers.iter().any(|d| matches!(d, Some(Danger::Doorstep | Danger::Defense)));
    // Harvesters with different Dock= lists or movement zones can share
    // the survey, but not necessarily the same end of a seam.
    let mut portions = BTreeMap::new();
    let mut destinations: Vec<_> = harvesters.iter().map(|h| {
        let id = h.own.id;
        heading(sim, id, h.own.cell).into_iter().flatten()
            .find(|&at| field_at(cell_fields, at).is_some())
            .or_else(|| routes.trips.get(&id).copied())
    }).collect();
    let jump_range = i64::from(rules.general.chrono_harv_too_far_distance.max(0));
    // Who actively works or heads for each field, and the remaining room they
    // still need from it. Precomputed in O(H) for O(1) lookup per field.
    let mut working: Vec<Option<usize>> = Vec::with_capacity(harvesters.len());
    let mut field_load: Vec<(i64, i64)> = vec![(0, 0); fields.len()];
    for harvester in harvesters {
        if !actively_working(harvester) {
            working.push(None);
            continue;
        }
        let id = harvester.own.id;
        let field = routes
            .trips
            .get(&id)
            .and_then(|&to| field_at(cell_fields, to))
            .or_else(|| {
                heading(sim, id, harvester.own.cell)
                    .into_iter()
                    .flatten()
                    .find_map(|at| field_at(cell_fields, at))
            });
        if let Some(field) = field {
            let room = (harvester.capacity - harvester.cargo).max(0);
            field_load[field].0 += 1;
            field_load[field].1 += room;
        }
        working.push(field);
    }
    let assign_working = |working: &mut [Option<usize>],
                          field_load: &mut [(i64, i64)],
                          index: usize,
                          room: i64,
                          new_field: Option<usize>| {
        if let Some(old) = working[index] {
            field_load[old].0 -= 1;
            field_load[old].1 -= room;
        }
        working[index] = new_field;
        if let Some(new) = new_field {
            field_load[new].0 += 1;
            field_load[new].1 += room;
        }
    };
    let log_on = super::logging_enabled();
    for (index, why) in due {
        let harvester = &harvesters[index];
        let id = harvester.own.id;
        let room = (harvester.capacity - harvester.cargo).max(0);
        let hauler = Hauler {
            cell: harvester.own.cell,
            room,
            jumps_back: harvester.jumps_back,
            jump_range,
            frames_per_cell: frames_per_cell(harvester.speed),
            reach: reach_of(sim, profiles, harvester.own),
        };
        let eligible;
        let refineries = if adaptive {
            let Some(ty) = sim.interner().object_type(harvester.own.type_id, rules) else {continue};
            eligible = refineries(view, profiles, |kind, center| {
                ty.dock.iter().any(|name| name.eq_ignore_ascii_case(sim.interner().resolve(kind)))
                    && hauler.reach.is_none_or(|reach| super::army::reaches(sim, reach, center, 1))
            });
            &eligible
        } else {
            &docks
        };
        let local = portions.entry(refineries.clone()).or_insert_with(|| {
            fields.iter().zip(&dangers).map(|(field, danger)| {
                if split && matches!(danger, Some(Danger::Doorstep | Danger::Defense)) {
                    threats.home_end(field, refineries)
                } else {None}
            }).collect::<Vec<_>>()
        });
        // Reconsider the whole fleet periodically, without issuing a
        // new order just because it was evaluated. Count claims by other
        // workers, including decisions already made in this pass.
        let can_transfer = routes.harvesters[&id].sent
            .is_none_or(|last| frame.saturating_sub(last) >= REORDER_FRAMES);
        if adaptive && why != Why::Stranded && let Some(tracked) = routes.harvesters.get_mut(&id) {
            tracked.sent = Some(frame);
        }
        if why == Why::Spent && let Some(f) = field_at(cell_fields, harvester.own.cell)
            && local[f].as_ref().unwrap_or(&fields[f]).bales >= room
        {
            continue;
        }
        let at = working[index];
        let mut best: Option<Choice> = None;
        let mut current: Option<Choice> = None;
        let mut overflow: Option<Choice> = None;
        for (field, field_data) in fields.iter().enumerate() {
            let field_data = match &local[field] {
                Some(part) => part,
                None if dangers[field].is_some() => continue,
                None => field_data,
            };
            let (others, claimed) = if local[field].is_some() {
                // Miners working the far side cannot drain the near end.
                destinations.iter().enumerate().filter(|&(i, dest)| {
                    i != index && working[i].is_some()
                        && dest.is_some_and(|at| field_data.within(at, 0))
                }).fold((0, 0), |(n, b), (i, _)| {
                    (n + 1, b + (harvesters[i].capacity - harvesters[i].cargo).max(0))
                })
            } else {
                let (n, b) = field_load[field];
                if at == Some(field) { (n - 1, b - room) } else { (n, b) }
            };
            let Some(choice) = weigh(
                sim,
                &hauler,
                field,
                field_data,
                refineries,
                others,
                claimed,
                opens,
            ) else {
                continue;
            };
            // Split empty departures before sending more workers to a
            // saturated seam. Keep partial loads moving and use the busiest
            // field if there is no productive alternative.
            if adaptive && harvester.cargo == 0 && field_data.full(others, harvester.capacity) {
                if overflow.is_none_or(|top| choice.rate > top.rate) { overflow = Some(choice); }
                continue;
            }
            if let Some(part) = &local[field] {
                if let Some(cell) = destinations[index].filter(|&cell| part.within(cell, 0)) {
                    current = Some(Choice { cell, ..choice });
                }
            } else if at == Some(field) {
                current = Some(choice);
            }
            if best.is_none_or(|top| {
                choice.rate > top.rate || (choice.rate == top.rate && choice.field < top.field)
            }) {
                best = Some(choice);
            }
        }
        // A nearly spent or very distant alternative need not draw a
        // miner away from a field still paying twice as much per frame.
        if let Some(extra) = overflow
            && best.is_none_or(|free| extra.rate > 2 * free.rate)
        {
            if at == Some(extra.field) && matches!(why, Why::Review | Why::SetsOut) {
                current = Some(extra);
            }
            best = Some(extra);
        }
        if adaptive && (why == Why::Stranded || harvester.jumps_back
            && can_transfer)
            && let Some((dock, next)) = next_dock(
                sim, rules, view, profiles, harvester, hauler, why, best, fields,
                &dangers, &field_load, at, &reserved,
            )
        {
            if let Some(tracked) = routes.harvesters.get_mut(&id) {tracked.sent = Some(frame);}
            reserved.insert(dock);
            routes.trips.remove(&id);
            assign_working(&mut working, &mut field_load, index, room, None);
            if let Some(f) = next {
                field_load[f].0 += 1;
                field_load[f].1 += harvester.capacity;
            }
            groups.push(vec![CommandEnvelope::new(
                view.owner, sim.session().tick(),
                Command::clicked_mission(id, MissionType::Enter, TargetKind::Entity(dock)),
            )]);
            continue;
        }
        let Some(best) = best else {
            if why == Why::SetsOut {
                routes.trips.insert(id, harvester.own.cell);
            } else if matches!(why, Why::Idle | Why::Spent)
                && let Some(tracked) = routes.harvesters.get_mut(&id)
            {
                tracked.sent = Some(frame);
            }
            continue;
        };
        if let Some(current) = current.filter(|&current| keeps(why, current, best)) {
            destinations[index] = Some(current.cell);
            routes.trips.insert(id, current.cell);
            assign_working(
                &mut working,
                &mut field_load,
                index,
                room,
                Some(current.field),
            );
            continue;
        }
        if matches!(why, Why::Review | Why::Spent) && at == Some(best.field) && local[best.field].is_none() {
            if let Some(tracked) = routes.harvesters.get_mut(&id) {
                tracked.sent = Some(frame);
            }
            continue;
        }
        destinations[index] = Some(best.cell);
        routes.trips.insert(id, best.cell);
        assign_working(&mut working, &mut field_load, index, room, Some(best.field));
        if matches!(why, Why::Idle | Why::Spent)
            && let Some(tracked) = routes.harvesters.get_mut(&id)
        {
            tracked.sent = Some(frame);
            tracked.idle_since = None;
        }
        groups.push(vec![CommandEnvelope::new(
            view.owner,
            sim.session().tick(),
            Command::clicked_mission(
                id,
                MissionType::Harvest,
                TargetKind::Cell(best.cell.0, best.cell.1),
            ),
        )]);
        if log_on {
            let field = local[best.field].as_ref().unwrap_or(&fields[best.field]);
            let was = match at.map(|field| (field, dangers[field])) {
                Some((_, Some(danger))) => format!(", away from {}", danger.says()),
                Some((field, None)) if field != best.field => {
                    format!(", not the field at {:?}", fields[field].cells[0].cell)
                }
                _ => String::new(),
            };
            log.push(format!(
                "harvester {id} ({}) goes to the {} at {:?}: {} left, {} harvesters there, {} cells{was}",
                why.says(),
                if field.holds_gems() { "gems" } else { "ore" },
                best.cell,
                field.value,
                best.others,
                isqrt(distance_sq(hauler.cell, best.cell)),
            ));
        }
    }
}

/// Whether a harvester due for `why` keeps the safe field it works or heads
/// for, weighed `current`, over the `best`: one setting out, or whose way
/// saw a loss, does unless `best` brings `KEEP_PERCENT` more; one that stood
/// idle or works a spent field is sent to `best`.
pub(crate) fn keeps(why: Why, current: Choice, best: Choice) -> bool {
    matches!(why, Why::SetsOut | Why::Lost | Why::Review)
        && (current.field == best.field || best.rate * 100 <= current.rate * (100 + KEEP_PERCENT))
}

/// Frames a unit of `Speed=` `speed` takes to drive one cell, times 100.
pub(crate) fn frames_per_cell(speed: i32) -> i64 {
    let leptons = i64::from(vera20k_util::util::fixed_math::ra2_speed_to_leptons_per_frame(speed));
    if leptons <= 0 {
        return 0;
    }
    256 * PATH_PERCENT / leptons
}

/// Note where each harvester it had at its last think and has no more was
/// lost (destroyed, or taken), forget losses older than `LOSS_FRAMES`, and
/// drop what it kept for those harvesters. Returns the cells of the new
/// losses.
fn note_losses(
    sim: &Simulation,
    owner: InternedId,
    routes: &mut Routes,
    harvesters: &[Harvester<'_>],
    frame: u32,
) -> Vec<(u16, u16)> {
    let mut present: Vec<u64> = harvesters.iter().map(|h| h.own.id).collect();
    if present.len() > 16 {
        present.sort_unstable();
    }
    let mut lost = Vec::new();
    routes.harvesters.retain(|&id, tracked| {
        let found = if present.len() > 16 {
            present.binary_search(&id).is_ok()
        } else {
            present.contains(&id)
        };
        if found {
            return true;
        }
        // Out of sight in a refinery, a transport or a jump, it is still its.
        let kept = sim.entities().is_object_alive(id)
            && sim
                .entities()
                .get(id)
                .is_some_and(|entity| entity.owner() == owner);
        if !kept {
            lost.push(tracked.cell);
        }
        kept
    });
    routes
        .trips
        .retain(|id, _| routes.harvesters.contains_key(id));
    routes
        .losses
        .retain(|&(_, at)| frame.saturating_sub(at) <= LOSS_FRAMES);
    routes.losses.extend(lost.iter().map(|&cell| (cell, frame)));
    lost
}

#[cfg(all(test, tests_sim_commander))]
mod dense_cluster_tests {
    use super::*;

    fn reference_cluster(raw: impl Iterator<Item = OreCell>) -> Vec<Field> {
        let mut ore: BTreeMap<(u16, u16), OreCell> = raw
            .map(|entry| ((entry.cell.1, entry.cell.0), entry))
            .collect();
        let mut fields = Vec::new();
        while let Some((&first_key, _)) = ore.iter().next() {
            let first = ore.remove(&first_key).expect("peeked first ore cell");
            let mut cells = Vec::new();
            let mut open = vec![first];
            while let Some(entry) = open.pop() {
                let at = entry.cell;
                cells.push(entry);
                let (x, y) = (i32::from(at.0), i32::from(at.1));
                for dy in -FIELD_GAP..=FIELD_GAP {
                    for dx in -FIELD_GAP..=FIELD_GAP {
                        let (Ok(ny), Ok(nx)) = (u16::try_from(y + dy), u16::try_from(x + dx))
                        else {
                            continue;
                        };
                        if let Some(next) = ore.remove(&(ny, nx)) {
                            open.push(next);
                        }
                    }
                }
            }
            cells.sort_by_key(|cell| (cell.cell.1, cell.cell.0));
            fields.push(Field::new(cells));
        }
        fields
    }

    #[test]
    fn dense_cluster_fields_and_grid_match_reference() {
        let mut seed = 0x5EED_1234u32;
        let mut next = |limit: u32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 16) % limit
        };
        let mut raw = Vec::new();
        for _ in 0..180 {
            let x = 10 + next(40) as u16;
            let y = 5 + next(40) as u16;
            let bales = 1 + i64::from(next(12));
            let gem = next(4) == 0;
            raw.push(OreCell {
                cell: (x, y),
                bales,
                bale_value: if gem { 50 } else { 25 },
                gem,
            });
        }
        let expected = reference_cluster(raw.iter().copied());
        let actual = cluster_fields(raw.into_iter());
        assert_eq!(actual, expected);

        let grid = CellFieldGrid::from_fields(&actual);
        let ref_map: BTreeMap<(u16, u16), usize> = actual
            .iter()
            .enumerate()
            .flat_map(|(i, f)| f.cells.iter().map(move |c| (c.cell, i)))
            .collect();
        for y in 0..55u16 {
            for x in 0..60u16 {
                let ref_at = (-1..=1)
                    .flat_map(|dy| (-1..=1).map(move |dx| (i32::from(x) + dx, i32::from(y) + dy)))
                    .filter_map(|(nx, ny)| Some((u16::try_from(nx).ok()?, u16::try_from(ny).ok()?)))
                    .find_map(|at| ref_map.get(&at).copied());
                assert_eq!(field_at(&grid, (x, y)), ref_at, "cell ({x}, {y})");
            }
        }
    }
}

#[cfg(all(test, tests_sim_commander))]
#[path = "harvester_route_tests.rs"]
mod tests;
