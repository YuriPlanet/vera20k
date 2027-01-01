//! VERA improvement (docs/en/vera-ai.md): the ore a commander's refineries
//! serve, for `RefineryAtOre=` ([`crate::sim::ai_base_building::refinery_ore_site`]).
//!
//! Ore lies in a refinery's reach within `ORE_RADIUS` cells of its middle; ore
//! within `CLAIM_RADIUS` cells of a refinery the house has is that refinery's.
//! An ore mine or gem drill (a terrain object that spawns ore) counts as
//! `SPAWNER_VALUE` credits of ore beside what it already grew. A site's worth
//! is the value of the ore in its reach that no refinery of the house serves
//! yet, by the ore's value as it lies now (`Value=` times its stage). With
//! `RefineryNeedsOre=`, ore counts only where a harvester gets to it from one
//! of the house's construction yards (`OreWorld::harvest_zones`).

use std::collections::BTreeSet;

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::zone::{ZONE_INVALID, ZoneId, ZoneMap};

/// How far from one of its construction yards, in cells, the middle of a
/// refinery site may be.
pub(crate) const SITE_REACH: i32 = 20;
/// The ore a refinery serves: within this many cells of its middle.
pub(crate) const ORE_RADIUS: i32 = 7;
/// Precomputed horizontal half-widths for each row `dy` in `-ORE_RADIUS..=ORE_RADIUS`.
const ORE_CIRCLE_HALF: [i32; (ORE_RADIUS * 2 + 1) as usize] =
    [0, 3, 4, 5, 6, 6, 6, 7, 6, 6, 6, 5, 4, 3, 0];
/// Ore within this many cells of a refinery the house has is that refinery's.
pub(crate) const CLAIM_RADIUS: i32 = 6;
/// The least worth of a site a new refinery goes to; with none, the base's
/// own search places it.
pub(crate) const SITE_MIN_VALUE: i64 = 1_500;
/// What an ore mine or gem drill counts for, in credits of ore.
pub(crate) const SPAWNER_VALUE: i64 = 2_000;
/// The best sites tried for room to build, at most.
pub(crate) const MOST_TRIES: usize = 400;
/// A site is tried only with its middle this near the middle of one of the
/// house's buildings, as a player may build only next to the base.
const BUILD_NEAR: i32 = 10;
/// Precomputed horizontal half-widths for each row `dy` in `-BUILD_NEAR..=BUILD_NEAR`.
const BUILD_NEAR_HALF: [i32; (BUILD_NEAR * 2 + 1) as usize] = [
    0, 4, 6, 7, 8, 8, 9, 9, 9, 9, 10, 9, 9, 9, 9, 8, 8, 7, 6, 4, 0,
];
/// With `OreWorld::harvest_zones`: the zones of the cells this near the
/// middle of one of its construction yards are the ones its harvesters
/// start from.
const YARD_ZONE_RADIUS: i32 = 4;

/// The world a house's ore is read from.
pub(crate) struct OreWorld<'a> {
    pub entities: &'a EntityStore,
    pub interner: &'a StringInterner,
    pub terrain: &'a ResolvedTerrainGrid,
    pub overlays: Option<&'a OverlayGrid>,
    /// Cells of the terrain objects that spawn ore.
    pub spawners: &'a BTreeSet<(u16, u16)>,
    pub rules: &'a RuleSet,
    /// With `RefineryNeedsOre=`: the harvesters' zone map (`Crusher`). Ore
    /// counts only in a zone of it next to one of the house's construction
    /// yards, so ore behind a wall or a broken bridge does not.
    pub harvest_zones: Option<&'a ZoneMap>,
}

/// Local ore access for the automatic harvester choice. Read only when
/// the original quota would actually order another conventional miner.
#[derive(Clone, Copy)]
pub(crate) struct HarvestMap<'a> {
    pub terrain: &'a ResolvedTerrainGrid,
    pub overlays: &'a OverlayGrid,
    pub zones: &'a crate::sim::pathfinding::zone::ZoneGrid,
}

impl HarvestMap<'_> {
    pub(crate) fn capacity(
        self, entities: &EntityStore, interner: &StringInterner, rules: &RuleSet,
        owner: InternedId, miner: &crate::rules::object_type::ObjectType,
    ) -> Option<i32> {
        use crate::sim::commander_bridge::{income_post_access, stationary_refinery};
        use crate::sim::miner::{Miner, MinerConfig, miner_kind_for_object};
        if !miner.harvester || miner.weeder || miner.enslaves.is_some() || miner.dock.is_empty() {
            return None;
        }
        let storage = u16::try_from(miner.storage.max(0)).ok()?;
        let load = Miner::new(miner_kind_for_object(miner)?, &MinerConfig::default(), storage);
        let map = self.zones.map_for(miner.movement_zone)?;
        let mut docks = Vec::new();
        for &id in entities.owned_ids(owner, crate::map::entities::EntityCategory::Structure) {
            let Some((e, core)) = entities.get_with_core(id) else { continue };
            if !core.is_alive() || core.status().in_limbo() || core.status().is_dying() {
                continue;
            }
            let Some(ty) = interner.object_type(e.type_ref(), rules) else { continue };
            if !stationary_refinery(ty) || !miner.dock.iter().any(|n| n.eq_ignore_ascii_case(&ty.id)) {
                continue;
            }
            let center = middle((e.position.rx(), e.position.ry()), ty);
            if let Some(zone) = income_post_access(map, center) {
                docks.push((center, zone));
            }
        }
        if docks.is_empty() { return None; }

        // Allow a field to extend a few cells past a normal transfer.
        // Two docks serving it still see just one set of ore cells.
        let mut ore = std::collections::BTreeMap::new();
        let radius = crate::sim::commander_bridge::LOCAL_HAUL + 4;
        for ((x, y), zone) in docks {
            for dy in -radius..=radius {
                for dx in -radius..=radius {
                    if dx * dx + dy * dy > radius * radius { continue; }
                    let (Some(x), Some(y)) = (x.checked_add_signed(dx as i16), y.checked_add_signed(dy as i16)) else { continue };
                    if x >= self.overlays.width() || y >= self.overlays.height()
                        || self.terrain.hot_cell_at(x, y).is_none_or(|h|
                            h.land_type != crate::rules::terrain_rules::LandType::Tiberium.as_index()
                            || h.raw_flags & crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL != 0)
                        || map.zone_at(x, y, MovementLayer::Ground) != zone
                        || self.terrain.cell(x, y).is_none_or(|c| c.outside_playfield)
                    { continue; }
                    if let Some(cell) = crate::sim::tiberium::tiberium_cell_view(
                        self.overlays, rules.overlay_registry(), &rules.tiberium_types, (x, y),
                    ).ok().flatten().filter(|c| c.overlay_data > 0 && c.nominal_value > 0) {
                        ore.insert((x, y), i64::from(cell.overlay_data));
                    }
                }
            }
        }
        Some(field_capacity(ore, i64::from(load.capacity_bales())))
    }
}

// Use the same gap as the route survey. Fragments with less than two
// loads still feed existing miners but cannot justify another purchase.
fn field_capacity(mut ore: std::collections::BTreeMap<(u16, u16), i64>, load: i64) -> i32 {
    use crate::sim::commander_bridge::{ORE_GAP, field_workers};
    let mut slots = 0;
    while let Some((first, mut bales)) = ore.pop_first() {
        let mut open = vec![first];
        let mut cells = 0;
        while let Some((x, y)) = open.pop() {
            cells += 1;
            for dy in -ORE_GAP..=ORE_GAP {
                for dx in -ORE_GAP..=ORE_GAP {
                    let (Some(x), Some(y)) = (x.checked_add_signed(dx as i16), y.checked_add_signed(dy as i16)) else { continue };
                    if let Some(amount) = ore.remove(&(x, y)) {
                        bales += amount;
                        open.push((x, y));
                    }
                }
            }
        }
        slots += field_workers(cells, bales, load);
    }
    slots
}

/// One site a refinery could stand on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Candidate {
    /// The foundation's top-left cell.
    pub site: (i32, i32),
    /// The foundation's middle cell.
    pub center: (i32, i32),
    /// Unserved ore near the middle, including discounted outpost trips where enabled.
    pub value: i64,
    /// Reference elevation for the open-site check. An outpost uses
    /// the site's own level. A construction yard uses its base level.
    pub yard_level: i32,
}

/// The middle cell of a building of type `ty` whose top-left cell is `cell`.
pub(crate) fn middle(cell: (u16, u16), ty: &crate::rules::object_type::ObjectType) -> (u16, u16) {
    let (width, height) = ty.foundation.dimensions();
    (
        cell.0.saturating_add(u16::from(width) / 2),
        cell.1.saturating_add(u16::from(height) / 2),
    )
}

/// A house's yards and refineries, and the ore around its yards that its
/// refineries do not serve yet.
pub(crate) struct OreSites {
    /// Build anchors and the preferred base elevation, if any.
    yards: Vec<((i32, i32), Option<i32>)>,
    refineries: Vec<(i32, i32)>,
    /// The middles of all its buildings.
    buildings: Vec<(i32, i32)>,
    /// 2D prefix sums (`(height + 1) * (width + 1)`) of ore-land cells in
    /// `[x0..x0+width) × [y0..y0+height)` so foundation overlap checks are O(1).
    ore_land_sums: Vec<u32>,
    /// Total unserved ore value across the entire read bounding box.
    total_unserved: i64,
    x0: i32,
    y0: i32,
    width: i32,
    height: i32,
    /// Per row, `width + 1` running sums of the unserved ore value.
    sums: Vec<i64>,
}

#[inline]
fn level(terrain: &ResolvedTerrainGrid, x: i32, y: i32) -> i32 {
    if let (Ok(ux), Ok(uy)) = (u16::try_from(x), u16::try_from(y))
        && let Some((lvl, _)) = terrain.ground_fields_at(ux, uy)
    {
        return i32::from(lvl as i8);
    }
    i32::from(crate::sim::cell_rect::get_cellclass_fallback(Some(terrain), x, y).signed_level())
}

impl OreSites {
    /// The ore around `owner`'s standing construction yards; `None` without one.
    pub(crate) fn read(world: &OreWorld<'_>, owner: InternedId) -> Option<Self> {
        let mut yards = Vec::new();
        let mut extensions = Vec::new();
        let mut refineries = Vec::new();
        let mut buildings = Vec::new();
        for slot in world.entities.live_slots() {
            if slot.owner() != owner || !slot.category().is_structure() {
                continue;
            }
            let status = slot.status();
            if status.in_limbo() || status.is_dying() || !slot.hot().is_alive() {
                continue;
            }
            let Some(entity) = slot.entity() else {
                continue;
            };
            let Some(ty) = world.interner.object_type(entity.type_ref(), world.rules) else {
                continue;
            };
            let middle = middle((entity.position.rx(), entity.position.ry()), ty);
            let cell = (i32::from(middle.0), i32::from(middle.1));
            buildings.push(cell);
            // Captured tech buildings can extend the build area. Placement still
            // checks the exact footprint and the live build-area providers.
            if ty.construction_yard || (ty.base_normal && ty.needs_engineer) {
                // A captured outpost may overlook the field from a cliff.
                // Its build radius extends to legal ground on either side.
                let base_level = ty.construction_yard.then(|| level(world.terrain, cell.0, cell.1));
                yards.push((cell, base_level));
            } else if ty.base_normal {
                extensions.push(cell);
            }
            if crate::sim::commander_bridge::is_refinery(world.rules, ty) {
                refineries.push(cell);
            }
        }
        // A lost construction yard need not end the build radius of the
        // buildings left behind. Cover remote providers once, keeping the
        // existing yard search cheap in a dense main base. The final
        // footprint and adjacency checks still decide legality.
        for (x, y) in extensions {
            if !yards.iter().any(|&((cx, cy), _)| {
                (cx - x).abs().max((cy - y).abs()) <= SITE_REACH / 2
            }) {
                yards.push(((x, y), Some(level(world.terrain, x, y))));
            }
        }
        if yards.is_empty() {
            return None;
        }
        let margin = SITE_REACH + ORE_RADIUS + 4;
        let map_w = i32::from(world.terrain.width());
        let map_h = i32::from(world.terrain.height());
        let x0 = yards
            .iter()
            .map(|(c, _)| c.0)
            .min()?
            .saturating_sub(margin)
            .max(0);
        let y0 = yards
            .iter()
            .map(|(c, _)| c.1)
            .min()?
            .saturating_sub(margin)
            .max(0);
        let x1 = (yards.iter().map(|(c, _)| c.0).max()? + margin).min(map_w - 1);
        let y1 = (yards.iter().map(|(c, _)| c.1).max()? + margin).min(map_h - 1);
        if x1 < x0 || y1 < y0 {
            return None;
        }
        let (width, height) = (x1 - x0 + 1, y1 - y0 + 1);
        let w_usize = usize::try_from(width).ok()?;
        let h_usize = usize::try_from(height).ok()?;
        let cell_count = w_usize.checked_mul(h_usize)?;
        let row_stride = w_usize.checked_add(1)?;
        let sum_count = row_stride.checked_mul(h_usize)?;
        let ore_sum_count = row_stride.checked_mul(h_usize.checked_add(1)?)?;
        let claim = i64::from(CLAIM_RADIUS) * i64::from(CLAIM_RADIUS);
        let claimed = |x: i32, y: i32| {
            refineries.iter().any(|&(rx, ry)| {
                let dx = i64::from(rx) - i64::from(x);
                let dy = i64::from(ry) - i64::from(y);
                dx * dx + dy * dy <= claim
            })
        };
        // `RefineryNeedsOre=`: the zones its harvesters start from.
        let home_zones: Option<(&ZoneMap, Vec<ZoneId>)> = world.harvest_zones.map(|map| {
            let mut zones = Vec::new();
            for &((x, y), _) in &yards {
                for dy in -YARD_ZONE_RADIUS..=YARD_ZONE_RADIUS {
                    for dx in -YARD_ZONE_RADIUS..=YARD_ZONE_RADIUS {
                        let (Ok(cx), Ok(cy)) = (u16::try_from(x + dx), u16::try_from(y + dy))
                        else {
                            continue;
                        };
                        let zone = map.zone_at(cx, cy, MovementLayer::Ground);
                        if zone != ZONE_INVALID && !zones.contains(&zone) {
                            zones.push(zone);
                        }
                    }
                }
            }
            (map, zones)
        });
        let reached = |x: i32, y: i32| {
            home_zones.as_ref().is_none_or(|(map, zones)| {
                let (Ok(x), Ok(y)) = (u16::try_from(x), u16::try_from(y)) else {
                    return false;
                };
                zones.contains(&map.zone_at(x, y, MovementLayer::Ground))
            })
        };
        let ore_land = crate::rules::terrain_rules::LandType::Tiberium.as_index();
        let registry = world.rules.overlay_registry();
        // Lazy per-overlay bale-value cache for stock 0..256 overlay IDs so
        // ore cells skip repeated registry lookups and cold terrain reads.
        let mut overlay_lut: [Option<Option<i32>>; 256] = [None; 256];
        let mut value = vec![0i64; cell_count];
        let mut ore_land_sums = vec![0u32; ore_sum_count];
        let mut total_unserved = 0i64;
        let single_yard = yards.len() == 1;
        for ly in 0..h_usize {
            let y = y0 + ly as i32;
            let uy = y as u16;
            let val_row = ly * w_usize;
            let prev_ore_row = ly * row_stride;
            let cur_ore_row = (ly + 1) * row_stride;
            if !single_yard
                && !yards
                    .iter()
                    .any(|&((_, yy), _)| (y - yy).abs() <= margin)
            {
                ore_land_sums.copy_within(prev_ore_row..prev_ore_row + row_stride, cur_ore_row);
                continue;
            }
            let mut row_ore = 0u32;
            for lx in 0..w_usize {
                let x = x0 + lx as i32;
                let in_yard_box = single_yard
                    || yards
                        .iter()
                        .any(|&((yx, yy), _)| (x - yx).abs() <= margin && (y - yy).abs() <= margin);
                if in_yard_box {
                    let ux = x as u16;
                    let is_ore = world
                        .terrain
                        .hot_cell_at(ux, uy)
                        .is_some_and(|hot| hot.land_type == ore_land);
                    if is_ore {
                        row_ore += 1;
                        let worth = world
                            .overlays
                            .and_then(|grid| {
                                let overlay = *grid.cell(ux, uy);
                                let overlay_id = overlay.overlay_id?;
                                let bale_value = if usize::from(overlay_id) < overlay_lut.len() {
                                    *overlay_lut[usize::from(overlay_id)].get_or_insert_with(|| {
                                        let tid = registry
                                            .tiberium_type_for_overlay(
                                                &world.rules.tiberium_types,
                                                overlay_id,
                                            )
                                            .ok()
                                            .flatten()?;
                                        Some(world.rules.tiberium_types.get(tid)?.value)
                                    })
                                } else {
                                    let tid = registry
                                        .tiberium_type_for_overlay(
                                            &world.rules.tiberium_types,
                                            overlay_id,
                                        )
                                        .ok()
                                        .flatten()?;
                                    Some(world.rules.tiberium_types.get(tid)?.value)
                                }?;
                                let nominal = bale_value
                                    .wrapping_mul(i32::from(overlay.overlay_data).wrapping_add(1));
                                Some(i64::from(nominal.max(0)))
                            })
                            .unwrap_or(0);
                        if worth > 0 && !claimed(x, y) && reached(x, y) {
                            value[val_row + lx] = worth;
                            total_unserved += worth;
                        }
                    }
                }
                ore_land_sums[cur_ore_row + lx + 1] =
                    ore_land_sums[prev_ore_row + lx + 1] + row_ore;
            }
        }
        for &(sx, sy) in world.spawners {
            let (x, y) = (i32::from(sx), i32::from(sy));
            if (x0..=x1).contains(&x) && (y0..=y1).contains(&y) && !claimed(x, y) {
                // A mine stands on its cell: one next to it a harvester gets to.
                let mine_reached = home_zones.is_none()
                    || [(-1, 0), (1, 0), (0, -1), (0, 1)]
                        .into_iter()
                        .any(|(dx, dy)| reached(x + dx, y + dy));
                if mine_reached {
                    value[((y - y0) * width + (x - x0)) as usize] += SPAWNER_VALUE;
                    total_unserved += SPAWNER_VALUE;
                }
            }
        }
        if total_unserved <= 0 {
            return None;
        }
        let mut sums = vec![0i64; sum_count];
        for ly in 0..h_usize {
            let row = ly * row_stride;
            let val_row = ly * w_usize;
            let mut acc = 0i64;
            for lx in 0..w_usize {
                acc += value[val_row + lx];
                sums[row + lx + 1] = acc;
            }
        }
        Some(Self {
            yards,
            refineries,
            buildings,
            ore_land_sums,
            total_unserved,
            x0,
            y0,
            width,
            height,
            sums,
        })
    }

    #[inline]
    fn foundation_touches_ore(&self, site: (i32, i32), width: i32, height: i32) -> bool {
        let rx0 = (site.0 - self.x0).clamp(0, self.width) as usize;
        let ry0 = (site.1 - self.y0).clamp(0, self.height) as usize;
        let rx1 = (site.0 + width - self.x0).clamp(0, self.width) as usize;
        let ry1 = (site.1 + height - self.y0).clamp(0, self.height) as usize;
        if rx0 >= rx1 || ry0 >= ry1 {
            return false;
        }
        let stride = (self.width + 1) as usize;
        let count = self.ore_land_sums[ry1 * stride + rx1] + self.ore_land_sums[ry0 * stride + rx0]
            - self.ore_land_sums[ry1 * stride + rx0]
            - self.ore_land_sums[ry0 * stride + rx1];
        count > 0
    }

    /// The unserved ore within `ORE_RADIUS` of `center`.
    pub(crate) fn value_at(&self, center: (i32, i32)) -> i64 {
        let mut total = 0;
        let stride = (self.width + 1) as usize;
        for (idx, &half) in ORE_CIRCLE_HALF.iter().enumerate() {
            let dy = idx as i32 - ORE_RADIUS;
            let y = center.1 + dy - self.y0;
            if !(0..self.height).contains(&y) {
                continue;
            }
            let left = (center.0 - half - self.x0).max(0);
            let right = (center.0 + half - self.x0).min(self.width - 1);
            if right < left {
                continue;
            }
            let row = y as usize * stride;
            total += self.sums[row + right as usize + 1] - self.sums[row + left as usize];
        }
        total
    }

    // A captured build anchor may only reach the edge of a field. Count
    // longer trips at half value if they serve the same ground and shorten
    // the haul. This never expands the area claimed for a future MCV.
    fn outpost_value(&self, center: (i32, i32), zones: &ZoneMap) -> i64 {
        const OUTER: i32 = 12;
        let (cx, cy) = center;
        let nearby = |&(x, y): &(i32, i32)| {
            (cx - x).abs() <= BUILD_NEAR
                && (cy - y).abs() <= BUILD_NEAR
                && (cx - x).pow(2) + (cy - y).pow(2) <= BUILD_NEAR.pow(2)
        };
        if !self
            .yards
            .iter()
            .any(|(pos, level)| level.is_none() && nearby(pos))
        {
            return 0;
        }
        let zone_at = |x: i32, y: i32| zones.zone_at(x as u16, y as u16, MovementLayer::Ground);
        let zone = zone_at(cx, cy);
        // An existing dock on the far bank cannot serve this site. A
        // blocked center gives no evidence that it is on a different bank.
        let serves = |&(x, y): &(i32, i32)| {
            let other = zone_at(x, y);
            other == ZONE_INVALID || other == zone
        };
        if zone == ZONE_INVALID || self.refineries.iter().any(|pos| nearby(pos) && serves(pos)) {
            return 0;
        }
        let mut local = 0;
        let mut extra = 0;
        for y in (cy - OUTER).max(self.y0)..=(cy + OUTER).min(self.y0 + self.height - 1) {
            let row = (y - self.y0) as usize * (self.width + 1) as usize;
            for x in (cx - OUTER).max(self.x0)..=(cx + OUTER).min(self.x0 + self.width - 1) {
                let i = row + (x - self.x0) as usize;
                let worth = self.sums[i + 1] - self.sums[i];
                if worth == 0 {
                    continue;
                }
                let d2 = (cx - x).pow(2) + (cy - y).pow(2);
                if d2 > OUTER.pow(2) || zone_at(x, y) != zone {
                    continue;
                }
                if d2 <= ORE_RADIUS.pow(2) {
                    local += worth;
                } else if self
                    .refineries
                    .iter()
                    .filter(|pos| serves(pos))
                    .all(|&(rx, ry)| {
                        let old = i64::from(rx - x).pow(2) + i64::from(ry - y).pow(2);
                        old.isqrt() > i64::from(d2.isqrt() + 3)
                    })
                {
                    extra += worth;
                }
            }
        }
        if local > 0 && extra > 0 {
            local + extra / 2
        } else {
            0
        }
    }

    /// The sites for a `foundation` (width, height) whose middle lies within
    /// `SITE_REACH` of a yard on a matching level and whose worth is at least
    /// `min_value`, the best first (the most unserved ore, then the nearest
    /// compatible yard), at most `MOST_TRIES`.
    pub(crate) fn candidates(
        &self,
        terrain: &ResolvedTerrainGrid,
        foundation: (i32, i32),
        min_value: i64,
        goal: Option<(u16, u16)>,
        outpost_zones: Option<&ZoneMap>,
    ) -> Vec<Candidate> {
        if self.total_unserved < min_value {
            return Vec::new();
        }
        let (width, height) = foundation;
        let map_w = i32::from(terrain.width());
        let map_h = i32::from(terrain.height());
        let w_usize = self.width as usize;
        let h_usize = self.height as usize;
        let near_words = (w_usize * h_usize).div_ceil(64);
        let mut near_bits = vec![0u64; near_words];
        for &(bx, by) in &self.buildings {
            for (idx, &half) in BUILD_NEAR_HALF.iter().enumerate() {
                let ly = by + (idx as i32 - BUILD_NEAR) - self.y0;
                if !(0..self.height).contains(&ly) {
                    continue;
                }
                let lx0 = (bx - half - self.x0).max(0) as usize;
                let lx1 = (bx + half - self.x0).min(self.width - 1);
                if lx1 < lx0 as i32 {
                    continue;
                }
                let lx1 = lx1 as usize;
                let row_base = ly as usize * w_usize;
                let mut bit = row_base + lx0;
                let end = row_base + lx1;
                while bit <= end {
                    let word = bit / 64;
                    let lo = bit % 64;
                    let hi = (end - word * 64).min(63);
                    let span = hi - lo + 1;
                    let mask = if span == 64 {
                        u64::MAX
                    } else {
                        ((1u64 << span) - 1) << lo
                    };
                    near_bits[word] |= mask;
                    bit = (word + 1) * 64;
                }
            }
        }
        let mut found: Vec<(i64, Candidate)> = Vec::new();
        let multi_yard = self.yards.len() > 1;
        // Flat dedup index over `[x0..x0+width) × [y0..y0+height)` when
        // multiple yards' SITE_REACH boxes can overlap.
        let mut site_idx: Vec<u32> = if multi_yard {
            vec![u32::MAX; w_usize * h_usize]
        } else {
            Vec::new()
        };
        let mut extra_dedup: Vec<((i32, i32), usize)> = Vec::new();
        for &(yard, base_level) in &self.yards {
            for dy in -SITE_REACH..=SITE_REACH {
                let cy = yard.1 + dy;
                let sy = cy - height / 2;
                if sy < 0 || sy.saturating_add(height) > map_h {
                    continue;
                }
                let ly = cy - self.y0;
                if !(0..self.height).contains(&ly) {
                    continue;
                }
                let near_row = ly as usize * w_usize;
                for dx in -SITE_REACH..=SITE_REACH {
                    let cx = yard.0 + dx;
                    let sx = cx - width / 2;
                    if sx < 0 || sx.saturating_add(width) > map_w || (sx, sy) == (0, 0) {
                        continue;
                    }
                    let lx = cx - self.x0;
                    if !(0..self.width).contains(&lx) {
                        continue;
                    }
                    let bit = near_row + lx as usize;
                    if (near_bits[bit / 64] & (1u64 << (bit % 64))) == 0 {
                        continue;
                    }
                    // Richer fields elsewhere must not use up the outpost's
                    // candidate budget. A saved destination may be off-map.
                    if let Some((x, y)) = goal {
                        let gx = i64::from(sx) - i64::from(x);
                        let gy = i64::from(sy) - i64::from(y);
                        if gx * gx + gy * gy > 12 * 12 {
                            continue;
                        }
                    }
                    let center = (cx, cy);
                    let site = (sx, sy);
                    let mut value = self.value_at(center);
                    if value > 0
                        && goal.is_none()
                        && let Some(zones) = outpost_zones
                    {
                        // Other anchors may reach ore across the water. Do
                        // not add it to the field served from this bank.
                        value = value.max(self.outpost_value(center, zones));
                    }
                    if value < min_value {
                        continue;
                    }
                    // Apply the same local limit before ranking production
                    // and placement sites. A distant field keeps its own slots.
                    if let Some(zones) = outpost_zones
                        && self.refineries.iter().filter(|&&(x, y)| {
                            crate::sim::commander_bridge::shared_refinery_area(
                                zones, (cx as u16, cy as u16), (x as u16, y as u16),
                            )
                        }).nth(1).is_some()
                    {
                        continue;
                    }
                    if self.foundation_touches_ore(site, width, height) {
                        continue;
                    }
                    let site_level = level(terrain, site.0, site.1);
                    let yard_level = base_level.unwrap_or(site_level);
                    if (site_level - yard_level).abs() >= 3 {
                        continue;
                    }
                    let dist_sq = i64::from(dx) * i64::from(dx) + i64::from(dy) * i64::from(dy);
                    if multi_yard {
                        let slot = if site.0 >= self.x0
                            && site.0 < self.x0 + self.width
                            && site.1 >= self.y0
                            && site.1 < self.y0 + self.height
                        {
                            let idx = ((site.1 - self.y0) * self.width + (site.0 - self.x0)) as usize;
                            Some(idx)
                        } else {
                            None
                        };
                        if let Some(idx) = slot {
                            let existing = site_idx[idx];
                            if existing != u32::MAX {
                                let (prev_dist, prev) = &mut found[existing as usize];
                                if dist_sq < *prev_dist {
                                    *prev_dist = dist_sq;
                                    prev.yard_level = yard_level;
                                }
                                continue;
                            }
                        } else if let Some(&(_, existing)) =
                            extra_dedup.iter().find(|&&(s, _)| s == site)
                        {
                            let (prev_dist, prev) = &mut found[existing];
                            if dist_sq < *prev_dist {
                                *prev_dist = dist_sq;
                                prev.yard_level = yard_level;
                            }
                            continue;
                        }
                        let new_idx = found.len();
                        found.push((
                            dist_sq,
                            Candidate {
                                site,
                                center,
                                value,
                                yard_level,
                            },
                        ));
                        if let Some(idx) = slot {
                            site_idx[idx] = new_idx as u32;
                        } else {
                            extra_dedup.push((site, new_idx));
                        }
                    } else {
                        found.push((
                            dist_sq,
                            Candidate {
                                site,
                                center,
                                value,
                                yard_level,
                            },
                        ));
                    }
                }
            }
        }
        found.sort_by(|a, b| {
            b.1.value
                .cmp(&a.1.value)
                .then(a.0.cmp(&b.0))
                .then(a.1.site.1.cmp(&b.1.site.1))
                .then(a.1.site.0.cmp(&b.1.site.0))
        });
        found.truncate(MOST_TRIES);
        found.into_iter().map(|(_, candidate)| candidate).collect()
    }
}

#[cfg(all(test, tests_sim_a_b))]
#[path = "ai_ore_sites_tests.rs"]
mod tests;
