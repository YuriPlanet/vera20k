//! Base expansion and coastal MCV relocation (`ExpandBases=yes`).
//!
//! Survey the live map, ore fields, water zones and standing yards each turn.
//! The commander keeps the refinery reservation for an arriving expansion.
//!
//! Two jobs:
//! 1. **Coastal Naval Yard relocation**: when the enemy cannot be reached by
//!    land (`!land_reach`), the house has no Naval Yard yet, and no standing
//!    Construction Yard can place a Naval Yard within `AINavalYardAdjacency=`,
//!    build a second MCV and drive it to the nearest deployable coastal cell so
//!    it can build a Naval Yard and amphibious transports. A computer house
//!    cannot order its own Construction Yard to pack up.
//! 2. **Remote ore expansion**: on land maps when home ore runs low and the
//!    economy and army are healthy (`frame >= 15000`, `money >= 3500`,
//!    `own_army >= 8000`, `yards < 2`, non-Slave-Miner faction), build a second
//!    MCV, drive it to the safest rich remote ore field, and deploy a second
//!    Construction Yard so new Refineries place right beside the fresh ore.

use super::{ArmyState, Orders, Reach, army_way, reach_at, reach_of, reaches, turns_before_end};
use crate::rules::locomotor_type::MovementZone;
use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_rules::LandType;
use crate::rules::vera_ai::BrainTuning;
use crate::sim::build_site::{LiftedUnit, can_place_building_at};
use crate::sim::intern::InternedId;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::pathfinding::zone::{ZONE_INVALID, ZoneId};
use crate::sim::vera_commander::model::{self, Kind, Profiles, distance_sq};
use crate::sim::vera_commander::route::Dangers;
use crate::sim::vera_commander::view::{Memory, Own, View};
use crate::sim::world::Simulation;

/// Minimum frame before building a second MCV to expand for ore on land maps.
const ORE_EXPAND_MIN_FRAME: u32 = 15_000;
/// Minimum credits before committing $3,000 to an ore expansion MCV.
const ORE_EXPAND_MIN_MONEY: i32 = 3_500;
/// Minimum standing army worth before expanding on land maps.
const ORE_EXPAND_MIN_ARMY: i64 = 8_000;
/// Home ore cell count below which a remote ore expansion is considered.
const HOME_ORE_LOW_CELLS: u32 = 60;
/// `ExpandEarly=`: the first eligible frame, the minimum army value,
/// how long a raid on its base holds it back, and the
/// most construction yards it takes.
pub(crate) const EARLY_EXPAND_FRAME: u32 = 7_200;
pub(crate) const EARLY_EXPAND_ARMY: i64 = 3_000;
pub(crate) const EARLY_EXPAND_RAID_FRAMES: u32 = 1_200;
pub(crate) const EARLY_EXPAND_YARDS: usize = 3;
/// Minimum distance in cells from existing yards/refineries for a remote ore field.
const REMOTE_ORE_MIN_DIST: i32 = 26;
/// Minimum live ore cells within radius 10 for a remote field to be worth expanding to.
const REMOTE_ORE_MIN_CELLS: u32 = 24;
/// Minimum clearance from known enemy buildings/defenses for a safe expansion.
const EXPAND_ENEMY_CLEARANCE: i32 = 22;
/// Maximum drive distance when shifting a starting MCV (0 yards) toward water
/// on frame 0 so it stays near its starting ore field.
const START_MCV_COAST_MAX_DIST: i32 = 16;

/// `ShoreCheck=`: water reaches the enemy when it comes this near the
/// enemy's base, as for the army's reach by water.
const ENEMY_WATER_CELLS: i32 = 14;
/// `ShoreCheck=`: how near an end of a broken bridge a repair hut it
/// has seen stands for the hut to be the bridge's.
const BRIDGE_HUT_CELLS: i32 = 16;

/// `ShoreCheck=`: whether a way by land from `from` to the enemy base at
/// `to` is open or can be opened, as far as it knows: by ground that only
/// walls or crushable things block (they can be broken), or across broken
/// bridges its engineers can mend. Engineers walk, so a bridge counts only
/// when a repair hut it has seen within `BRIDGE_HUT_CELLS` of an end stands
/// on its own side or across a bridge it can already repair.
pub(crate) fn land_way_can_open(
    sim: &Simulation,
    view: &View,
    from: (u16, u16),
    to: (u16, u16),
) -> bool {
    let Some(map) = sim
        .zone_grid()
        .and_then(|grid| grid.map_for(MovementZone::Destroyer))
    else {
        return false;
    };
    // The ground zones within `radius` cells of `cell`.
    let zones_near = |cell: (u16, u16), radius: i32| -> Vec<ZoneId> {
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
    };
    let home = zones_near(from, 4);
    let enemy = zones_near(to, 5);
    if home.is_empty() || enemy.is_empty() {
        return false;
    }
    // The zones the broken bridges it may mend join, as a small union-find.
    let mut parent: std::collections::BTreeMap<ZoneId, ZoneId> = std::collections::BTreeMap::new();
    fn root(parent: &std::collections::BTreeMap<ZoneId, ZoneId>, mut zone: ZoneId) -> ZoneId {
        while let Some(&up) = parent.get(&zone)
            && up != zone
        {
            zone = up;
        }
        zone
    }
    // Whether one of `zones` is joined to its home ground.
    let at_home = |parent: &std::collections::BTreeMap<ZoneId, ZoneId>, zones: &[ZoneId]| {
        zones.iter().any(|&zone| {
            let zone = root(parent, zone);
            home.iter().any(|&h| root(parent, h) == zone)
        })
    };
    let near = |a: (u16, u16), b: (u16, u16), cells: i32| distance_sq(a, b) <= cells * cells;
    // Each broken bridge with the ground zones by its two ends.
    let mut broken: Vec<((u16, u16), (u16, u16), Vec<ZoneId>, Vec<ZoneId>)> = sim
        .bridge_state()
        .map(|bridges| {
            bridges
                .endpoint_records()
                .iter()
                .filter(|record| !record.active)
                .map(|record| {
                    let (a, b) = (record.endpoint_a, record.endpoint_b);
                    (a, b, zones_near(a, 2), zones_near(b, 2))
                })
                .collect()
        })
        .unwrap_or_default();
    // The ground zones by each repair hut it has seen.
    let huts: Vec<((u16, u16), Vec<ZoneId>)> = view
        .huts
        .iter()
        .map(|&(_, hut)| (hut, zones_near(hut, 2)))
        .collect();
    // A bridge mended from its side joins the land beyond to that side, from
    // where the next one may be mended; each bridge joins once.
    loop {
        let found = broken.iter().position(|(a, b, _, _)| {
            huts.iter().any(|(hut, zones)| {
                (near(*hut, *a, BRIDGE_HUT_CELLS) || near(*hut, *b, BRIDGE_HUT_CELLS))
                    && at_home(&parent, zones)
            })
        });
        let Some(index) = found else {
            break;
        };
        let (_, _, mut ends, zones_b) = broken.swap_remove(index);
        ends.extend(zones_b);
        let Some((&first, rest)) = ends.split_first() else {
            continue;
        };
        for &zone in rest {
            let (x, y) = (root(&parent, first), root(&parent, zone));
            if x != y {
                parent.insert(x.max(y), x.min(y));
            }
        }
    }
    home.iter().any(|&h| {
        let h = root(&parent, h);
        enemy.iter().any(|&e| root(&parent, e) == h)
    })
}

/// Whether any standing Construction Yard of `owner` can currently place a
/// Naval Yard via the engine's exact placement check.
pub(crate) fn yard_can_build_naval(sim: &Simulation, rules: &RuleSet, owner: InternedId) -> bool {
    if sim
        .houses()
        .get(&owner)
        .is_none_or(|house| house.build_const_order().is_empty())
    {
        return false;
    }
    crate::sim::commander_bridge::naval_base_placement(sim, rules, owner).is_some()
}

// A land bridge does not solve repeated failures to place the first shipyard.
fn blocked_shipyard(sim: &Simulation, rules: &RuleSet, view: &View) -> bool {
    sim.houses().get(&view.owner).is_some_and(|h| h.base_plan().nodes().iter().any(|n|
        !n.filled && n.retry_count >= 2 && rules.building_type_at(n.type_or_control)
            .is_some_and(|ty| ty.naval && ty.factory_type().is_some())))
}

/// Counts live ore (`LandType::Tiberium`) cells within `radius` cells of `center`.
pub(crate) fn count_ore_near(sim: &Simulation, center: (u16, u16), radius: u16) -> u32 {
    let Some(terrain) = sim.resolved_terrain() else {
        return 0;
    };
    let ore = LandType::Tiberium.as_index();
    let r = i32::from(radius);
    let r_sq = r * r;
    let x0 = center.0.saturating_sub(radius);
    let y0 = center.1.saturating_sub(radius);
    let x1 = center
        .0
        .saturating_add(radius)
        .min(terrain.width().saturating_sub(1));
    let y1 = center
        .1
        .saturating_add(radius)
        .min(terrain.height().saturating_sub(1));
    let mut count = 0u32;
    for y in y0..=y1 {
        for x in x0..=x1 {
            let dx = i32::from(x) - i32::from(center.0);
            let dy = i32::from(y) - i32::from(center.1);
            if dx * dx + dy * dy <= r_sq && terrain.cell(x, y).is_some_and(|c| c.land_type == ore) {
                count += 1;
            }
        }
    }
    count
}

// A spare truck needs to earn back the refinery, not a second truck.
// Use actual remaining bales and the local resource's rules value, so a
// small rich patch can still qualify. Do not count ore across a channel.
fn pays_for_refinery(
    sim: &Simulation,
    rules: &RuleSet,
    reach: Reach,
    center: (u16, u16),
    refinery: &ObjectType,
) -> bool {
    let (Some(grid), Some(overlays)) = (sim.zone_grid(), sim.overlay_grid()) else {
        return false;
    };
    let Some(map) = grid.map_for(reach.zone()) else {
        return false;
    };
    let registry = rules.overlay_registry();
    let mut value = 0i64;
    for y in center.1.saturating_sub(10)
        ..=center
            .1
            .saturating_add(10)
            .min(overlays.height().saturating_sub(1))
    {
        for x in center.0.saturating_sub(10)
            ..=center
                .0
                .saturating_add(10)
                .min(overlays.width().saturating_sub(1))
        {
            if distance_sq(center, (x, y)) > 100 || !reach.stands(map, x, y) {
                continue;
            }
            let cell = overlays.cell(x, y);
            let Some(id) = cell.overlay_id else { continue };
            let Some(ore) = registry
                .tiberium_type_for_overlay(&rules.tiberium_types, id)
                .ok()
                .flatten()
                .and_then(|slot| rules.tiberium_types.get(slot))
            else {
                continue;
            };
            value += i64::from(ore.value.max(0)) * i64::from(cell.overlay_data);
            if value >= i64::from(refinery.cost.max(1)) {
                return true;
            }
        }
    }
    false
}

/// Resolves the Construction Yard `ObjectType` that `mcv_type` deploys into.
pub(crate) fn mcv_deploy_building<'r>(
    sim: &Simulation,
    rules: &'r RuleSet,
    mcv_type: InternedId,
) -> Option<&'r ObjectType> {
    let mcv = sim.interner().object_type(mcv_type, rules)?;
    let target = mcv.deploys_into.as_deref()?;
    rules.object_in_category(ObjectCategory::Building, target)
}

/// Resolves the first Construction Yard `ObjectType` for `owner`'s standing yards
/// or buildable MCVs (used when checking candidate deploy sites before an MCV
/// exists yet).
pub(super) fn house_yard_type<'r>(
    sim: &Simulation,
    rules: &'r RuleSet,
    view: &View,
) -> Option<&'r ObjectType> {
    if let Some(yard) = view.own.iter().find(|object| {
        object.kind.building()
            && sim
                .interner()
                .object_type(object.type_id, rules)
                .is_some_and(|ty| ty.construction_yard)
    }) {
        return sim.interner().object_type(yard.type_id, rules);
    }
    if let Some(mcv) = view.own.iter().find(|object| object.kind == Kind::Mcv) {
        return mcv_deploy_building(sim, rules, mcv.type_id);
    }
    let house = sim.houses().get(&view.owner)?;
    let country_bit = rules.country_owner_mask(sim.interner().resolve(house.house_type_id()));
    let mcv = crate::sim::ai_buildable::first_owner_compatible(
        rules,
        &rules.general.base_unit_types,
        ObjectCategory::Vehicle,
        country_bit,
    )?;
    rules.object_in_category(ObjectCategory::Building, mcv.deploys_into.as_deref()?)
}

/// Exact origin convention of `mcv_deploy::try_to_deploy` (`(x - 1, y - 1)`).
fn mcv_deploy_origin(cell: (u16, u16)) -> (i16, i16) {
    ((cell.0 as i16).wrapping_sub(1), (cell.1 as i16).wrapping_sub(1))
}

/// Whether `building_ty` can deploy centered on `cell` (lifting `mcv_id` if present).
pub(crate) fn can_deploy_at(
    sim: &Simulation,
    rules: &RuleSet,
    building_ty: &ObjectType,
    cell: (u16, u16),
    lifted: Option<&LiftedUnit>,
) -> bool {
    can_place_building_at(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        sim.occupancy(),
        sim.raw_cell_occupation(),
        sim.entities(),
        sim.interner(),
        sim.terrain_objects(),
        sim.session(),
        sim.debug_tools(),
        sim.houses(),
        sim.resolved_terrain(),
        sim.overlay_grid(),
        rules,
        None,
        building_ty,
        mcv_deploy_origin(cell),
        None,
        None,
        lifted,
    )
}

/// Give a starting yard one deployment cycle before dispatching the
/// starting force. A packed yard later in the game keeps its route.
/// If the initial footprint is obstructed, only its occupants step out.
pub(crate) fn open_yard(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
) -> bool {
    if view.frame >= 90 || view.own.iter().any(|u| u.kind.building()) {
        return false;
    }
    let Some(truck) = view.own.iter().find(|u| u.kind == Kind::Mcv && !u.in_team && !u.docked)
    else { return false };
    let Some(yard) = mcv_deploy_building(sim, rules, truck.type_id).filter(|t| t.construction_yard)
    else { return false };
    if state.orders.get(&truck.id).is_some_and(|order| order.kind != super::DEPLOY_MCV) {
        return false;
    }
    if can_deploy_at(sim, rules, yard, truck.cell, Some(&LiftedUnit::of(sim, truck.id))) {
        // Leave site selection to manage_mcv so an island start can
        // still move into shipyard range.
        for unit in &view.own {
            if unit.kind != Kind::Mcv && !unit.in_team && !unit.docked {
                orders.hold(unit.id);
            }
        }
        return true;
    }
    let origin = mcv_deploy_origin(truck.cell);
    let inside = |cell: (u16, u16)| yard.foundation.contains_cell_offset(
        ((cell.0 as i16).wrapping_sub(origin.0), (cell.1 as i16).wrapping_sub(origin.1)),
    );
    let mut exits = Vec::new();
    for unit in &view.own {
        if unit.id == truck.id || unit.docked || unit.in_team || !inside(unit.cell)
            || profiles.get(unit.type_id).is_none_or(|p| p.flies || p.speed <= 0)
        {
            continue;
        }
        let Some(reach) = reach_of(sim, profiles, unit) else { continue };
        let away = (-4i16..=4).flat_map(|x| (-4i16..=4).map(move |y| (x, y)))
            .filter_map(|(x, y)| Some((unit.cell.0.checked_add_signed(x)?, unit.cell.1.checked_add_signed(y)?)))
            .filter(|&at| !inside(at) && !exits.contains(&at)
                && !view.own.iter().any(|u| u.cell == at) && reaches(sim, reach, at, 0))
            .min_by_key(|&at| distance_sq(unit.cell, at));
        if let Some(at) = away {
            exits.push(at);
            orders.move_to_exact(state, unit, at);
            orders.hold(unit.id);
            orders.hold(truck.id);
        }
    }
    !exits.is_empty()
}

/// Finds the nearest reachable cell within `min_radius..=max_radius` of `target`
/// where `building_ty` can deploy cleanly.
pub(crate) fn deployable_mcv_cell(
    sim: &Simulation,
    rules: &RuleSet,
    reach: Option<Reach>,
    mcv_id: Option<u64>,
    building_ty: &ObjectType,
    target: (u16, u16),
    min_radius: i32,
    max_radius: i32,
) -> Option<(u16, u16)> {
    yard_site(sim, rules, reach, mcv_id, building_ty, target, min_radius..=max_radius, None, |_|true)
}

// Leave the one-cell clearance OpenSiteTest requires around the future
// yard, and the normal terrain and occupancy checks still apply.
fn room_for_refinery(
    sim: &Simulation, rules: &RuleSet, yard: &ObjectType, refinery: &ObjectType,
    cell: (u16, u16), lifted: Option<&LiftedUnit>,
) -> bool {
    let (x, y) = mcv_deploy_origin(cell);
    let (w, h) = yard.foundation.dimensions();
    let (rw, rh) = refinery.foundation.dimensions();
    let (w, h, rw, rh) = (w as i16, h as i16, rw as i16, rh as i16);
    let Some(terrain) = sim.resolved_terrain() else { return false };
    let fits = |x: i16, y: i16| {
        x >= 0 && y >= 0
            && can_deploy_at(sim, rules, refinery, ((x+1) as u16, (y+1) as u16), lifted)
            && (x-1..=x+rw).all(|cx| (y-1..=y+rh).all(|cy| {
                let at = (cx as u16, cy as u16);
                if (x..x+rw).contains(&cx) && (y..y+rh).contains(&cy) {
                    terrain.cell(at.0, at.1).is_some_and(|c| c.land_type != LandType::Tiberium.as_index())
                } else {
                    sim.occupancy().first_building_on_layer(at.0, at.1, MovementLayer::Ground).is_none()
                        && !sim.terrain_objects().cell_index().contains_key(&at)
                }
            }))
    };
    (1-rw..w).any(|dx| fits(x+dx, y-rh-1) || fits(x+dx, y+h+1))
        || (1-rh..h).any(|dy| fits(x-rw-1, y+dy) || fits(x+w+1, y+dy))
}

#[allow(clippy::too_many_arguments)]
fn yard_site(
    sim: &Simulation, rules: &RuleSet, reach: Option<Reach>, mcv_id: Option<u64>,
    building_ty: &ObjectType, target: (u16,u16), radius: std::ops::RangeInclusive<i32>,
    refinery: Option<&ObjectType>,
    usable: impl Fn((u16,u16))->bool,
) -> Option<(u16,u16)> {
    let (min_radius, max_radius) = (*radius.start(), *radius.end());
    let terrain = sim.resolved_terrain()?;
    let width = terrain.width();
    let height = terrain.height();
    let lifted = mcv_id.map(|id| LiftedUnit::of(sim, id));
    let mut best: Option<(i32, u16, u16)> = None;
    let min_sq = min_radius * min_radius;
    let max_sq = max_radius * max_radius;
    let x0 = i32::from(target.0).saturating_sub(max_radius).max(1) as u16;
    let y0 = i32::from(target.1).saturating_sub(max_radius).max(1) as u16;
    let x1 = (i32::from(target.0) + max_radius).min(i32::from(width.saturating_sub(2))) as u16;
    let y1 = (i32::from(target.1) + max_radius).min(i32::from(height.saturating_sub(2))) as u16;
    for y in y0..=y1 {
        for x in x0..=x1 {
            let cell = (x, y);
            let d_sq = distance_sq(cell, target);
            if d_sq < min_sq || d_sq > max_sq || !usable(cell) {
                continue;
            }
            if best.is_some_and(|(best_d, _, _)| d_sq >= best_d) {
                continue;
            }
            if let Some(reach) = reach
                && !reaches(sim, reach, cell, 1)
            {
                continue;
            }
            if can_deploy_at(sim, rules, building_ty, cell, lifted.as_ref())
                && refinery.is_none_or(|r| room_for_refinery(sim, rules, building_ty, r, cell, lifted.as_ref()))
            {
                best = Some((d_sq, y, x));
            }
        }
    }
    best.map(|(_, y, x)| (x, y))
}

/// Shipyard footprint dimensions `(width + 2, height + 2)` matching
/// `naval_base_placement::find_naval_base_placement`.
fn shipyard_footprint(sim: &Simulation, rules: &RuleSet, owner: InternedId) -> Option<(i32, i32)> {
    let house = sim.houses().get(&owner)?;
    let country = house.country().unwrap_or_else(|| house.house_type_id());
    let shipyard = crate::sim::ai_buildable::first_buildable_from_array(
        rules,
        &rules.shipyard_types,
        sim.interner().resolve(country),
        house.side_index(),
        sim.session().game_options().super_weapons,
    )?;
    let (w, h) = shipyard.foundation.dimensions();
    Some((i32::from(w).wrapping_add(2), i32::from(h).wrapping_add(2)))
}

fn water_zone_at(sim: &Simulation, cell: (u16, u16)) -> Option<u32> {
    sim.zone_grid()
        .and_then(|grid| grid.map_for(MovementZone::Water))
        .map(|map| map.zone_at(cell.0, cell.1, MovementLayer::Ground))
        .filter(|&zone| zone != ZONE_INVALID)
}

/// Returns the nearest valid Naval Yard water site within `AINavalYardAdjacency=`
/// (with 2 cells of safety margin for cell-center/elevation distance) of `land_cell`.
fn shipyard_water_near(
    sim: &Simulation,
    rules: &RuleSet,
    land_cell: (u16, u16),
    footprint: (i32, i32),
) -> Option<(u16, u16)> {
    let adj = rules.ai_naval_yard_adjacency.saturating_sub(2).max(1);
    let candidate = crate::sim::commander_bridge::nearby_floating_cell(
        sim,
        (i32::from(land_cell.0), i32::from(land_cell.1)),
        footprint.0,
        footprint.1,
    )?;
    (candidate != (0, 0) && distance_sq(land_cell, candidate) <= adj * adj).then_some(candidate)
}

/// Fast O(1)-grid water prefilter: whether any `MovementZone::Water` cell lies
/// inside `(center ± radius)` sampled at `step`.
fn box_has_water(
    water_map: &crate::sim::pathfinding::zone::ZoneMap,
    width: u16,
    height: u16,
    center: (u16, u16),
    radius: i32,
    step: u16,
) -> bool {
    let x0 = i32::from(center.0).saturating_sub(radius).max(0) as u16;
    let y0 = i32::from(center.1).saturating_sub(radius).max(0) as u16;
    let x1 = (i32::from(center.0) + radius).min(i32::from(width.saturating_sub(1))) as u16;
    let y1 = (i32::from(center.1) + radius).min(i32::from(height.saturating_sub(1))) as u16;
    let step = step.max(1);
    let mut y = y0;
    loop {
        let mut x = x0;
        loop {
            if water_map.zone_at(x, y, MovementLayer::Ground) != ZONE_INVALID {
                return true;
            }
            if x >= x1 {
                break;
            }
            x = x.saturating_add(step).min(x1);
        }
        if y >= y1 {
            break;
        }
        y = y.saturating_add(step).min(y1);
    }
    false
}

/// Finds the nearest reachable deployable land cell within `max_radius` of
/// `anchor` from which a Construction Yard can place a Naval Yard on water.
///
/// Uses a fast `MovementZone::Water` early-exit and outward concentric rings on
/// a fixed even map lattice (`x % 2 == 0, y % 2 == 0`) so bridge-cut land maps
/// bail in microseconds and moving MCVs never suffer stride-sampling jitter.
#[allow(
    clippy::too_many_arguments,
    reason = "explicit world inputs keep the coastal search stateless and deterministic"
)]
pub(crate) fn coastal_mcv_site(
    sim: &Simulation,
    view: &View,
    rules: &RuleSet,
    reach: Option<Reach>,
    mcv_id: Option<u64>,
    building_ty: &ObjectType,
    anchor: (u16, u16),
    max_radius: i32,
    enemy_home: Option<(u16, u16)>,
    enemy_water_only: bool,
) -> Option<(u16, u16)> {
    let terrain = sim.resolved_terrain()?;
    let footprint = shipyard_footprint(sim, rules, view.owner)?;
    let width = terrain.width();
    let height = terrain.height();
    let adj = rules.ai_naval_yard_adjacency.saturating_sub(2).max(1);
    let water_map = sim
        .zone_grid()
        .and_then(|grid| grid.map_for(MovementZone::Water));
    if let Some(water_map) = water_map
        && !box_has_water(water_map, width, height, anchor, max_radius + adj + 4, 4)
    {
        return None;
    }

    let lifted = mcv_id.map(|id| LiftedUnit::of(sim, id));

    // Prefer water reachable toward the enemy if a water zone near the enemy
    // base or start place is known; fall back to any navigable water footprint
    // (`ShoreCheck=`: to water that comes near the enemy's base).
    let enemy_cell = enemy_home.or_else(|| view.rival_start());
    let mut water_reaches_enemy: Vec<(u32, bool)> = Vec::new();
    let mut zone_reaches_enemy = |zone: u32| -> bool {
        match water_reaches_enemy.iter().find(|(z, _)| *z == zone) {
            Some(&(_, known)) => known,
            None => {
                let known = enemy_cell.is_some_and(|enemy| {
                    reaches(
                        sim,
                        Reach::new(MovementZone::Water, zone),
                        enemy,
                        ENEMY_WATER_CELLS,
                    )
                });
                water_reaches_enemy.push((zone, known));
                known
            }
        }
    };
    let enemy_water_zone = enemy_cell
        .and_then(|enemy_start| {
            let water_cell = crate::sim::commander_bridge::nearby_floating_cell(
                sim,
                (i32::from(enemy_start.0), i32::from(enemy_start.1)),
                footprint.0,
                footprint.1,
            )?;
            water_zone_at(sim, water_cell)
        })
        .filter(|&zone| !enemy_water_only || zone_reaches_enemy(zone));

    let max_sq = max_radius * max_radius;
    let min_x = 2i32;
    let min_y = 2i32;
    let max_x = i32::from(width.saturating_sub(3));
    let max_y = i32::from(height.saturating_sub(3));
    let origin_x = (i32::from(anchor.0) & !1).clamp(min_x, max_x);
    let origin_y = (i32::from(anchor.1) & !1).clamp(min_y, max_y);

    let mut best_matching: Option<(i32, u16, u16)> = None;
    let mut best_any: Option<(i32, u16, u16)> = None;
    let mut ring = 0i32;
    while ring <= max_radius + 2 {
        // Once we found a matching site whose squared distance is strictly
        // closer than the minimum possible distance of this ring, stop early.
        if let Some((best_d, _, _)) = best_matching
            && ring > 2
            && (ring - 2) * (ring - 2) > best_d
        {
            break;
        }
        let mut consider = |cx: i32, cy: i32| {
            if cx < min_x || cx > max_x || cy < min_y || cy > max_y {
                return;
            }
            let cell = (cx as u16, cy as u16);
            let d_sq = distance_sq(cell, anchor);
            if d_sq > max_sq {
                return;
            }
            let better_match = best_matching.is_none_or(|(d, _, _)| d_sq < d);
            let better_any = best_matching.is_none() && best_any.is_none_or(|(d, _, _)| d_sq < d);
            if !better_match && !better_any {
                return;
            }
            if let Some(water_map) = water_map
                && !box_has_water(water_map, width, height, cell, adj + 2, 3)
            {
                return;
            }
            if reach.is_some_and(|r| !reaches(sim, r, cell, 1))
                || !can_deploy_at(sim, rules, building_ty, cell, lifted.as_ref())
            {
                return;
            }
            let Some(water_cell) = shipyard_water_near(sim, rules, cell, footprint) else {
                return;
            };
            let water_zone = water_zone_at(sim, water_cell);
            if enemy_water_only && !water_zone.is_some_and(|z| zone_reaches_enemy(z)) {
                return;
            }
            if let Some(zone) = enemy_water_zone
                && water_zone == Some(zone)
            {
                if better_match {
                    best_matching = Some((d_sq, cell.1, cell.0));
                }
            } else if better_any {
                best_any = Some((d_sq, cell.1, cell.0));
            }
        };

        if ring == 0 {
            consider(origin_x, origin_y);
        } else {
            let top = origin_y - ring;
            let bottom = origin_y + ring;
            let left = origin_x - ring;
            let right = origin_x + ring;
            let mut x = left;
            while x <= right {
                consider(x, top);
                consider(x, bottom);
                x += 2;
            }
            let mut y = top + 2;
            while y <= bottom - 2 {
                consider(left, y);
                consider(right, y);
                y += 2;
            }
        }
        ring += 2;
    }
    best_matching.or(best_any).map(|(_, y, x)| (x, y))
}

#[derive(Clone, Copy)]
pub(super) enum OreRoute {
    Land(Option<Reach>),
    Landed(Reach),
    Ferry { home: Reach, hover: Reach, through_walls: Option<Reach> },
}

// A mobile weapon can cover the field before there is any enemy
// building to mark it. Do the same survey for a paid MCV and the
// mainland bid competing with its ferry. Recheck when the guard moves.
fn contested_field(sim: &Simulation, rules: &RuleSet, view: &View, field: (u16,u16), yard: &ObjectType) -> bool {
    let vehicle = yard.undeploys_into.as_deref().and_then(|id|rules.object(id));
    let armor = crate::rules::armor::armor_index(&vehicle.unwrap_or(yard).armor).index();
    view.contacts().any(|e| {
        if !e.kind.fights() || e.hp <= 0 { return false; }
        let d = distance_sq(field,e.cell);
        let Some(actor) = sim.entities().get(e.id) else { return false };
        let Some(ty) = sim.interner().object_type(e.type_id,rules) else { return false };
        (0..2).any(|slot| {
            let Some(w) = crate::sim::combat::combat_weapon::weapon_for_index(
                ty, actor.veterancy.rank(), slot,
            ).and_then(|r| r.weapon(rules)) else { return false };
            !w.never_use && w.damage > 0 && w.range_leptons > 0
                && d <= ((w.range_leptons / 256).min(64) + 4).pow(2)
                && rules.weapon_projectile(w).is_some_and(|p| p.ag)
                && rules.weapon_warhead(w).is_some_and(|wh| !wh.mind_control
                    && wh.verses_f64.get(armor).is_some_and(|&v|v>0.0))
        })
    })
}

// Once the craft leaves, the MCV's own land component identifies a
// landing. A mainland yard or rival across the water still cannot serve it.
fn ground_route(sim: &Simulation, view: &View, profiles: &Profiles, reach: Option<Reach>) -> OreRoute {
    if let Some(r) = reach {
        let mut yards = view.own.iter().filter(|u|
            profiles.get(u.type_id).is_some_and(|p| p.construction_yard)).peekable();
        if yards.peek().is_some() && !yards.any(|u| reaches(sim, r, u.cell, 4)) {
            return OreRoute::Landed(r);
        }
    }
    OreRoute::Land(reach)
}

/// Finds the best safe, reachable remote ore field and returns a deployable
/// cell right beside it (`4..=10` cells from the ore center).
#[allow(
    clippy::too_many_arguments,
    reason = "explicit world inputs keep the ore expansion search stateless and deterministic"
)]
pub(super) fn expansion_ore_site(
    sim: &Simulation,
    view: &View,
    memory: &Memory,
    rules: &RuleSet,
    state: &ArmyState,
    route: OreRoute,
    mcv_id: Option<u64>,
    building_ty: &ObjectType,
    enemy_home: Option<(u16, u16)>,
) -> Option<(u16, u16)> {
    let house = sim.houses().get(&view.owner)?;
    let refinery = crate::sim::ai_buildable::first_buildable_from_array(
        rules, &rules.build_refinery_types,
        sim.interner().resolve(house.country().unwrap_or_else(|| house.house_type_id())),
        house.side_index(), sim.session().game_options().super_weapons,
    ).filter(|t| t.refinery && t.undeploys_into.is_none());
    let own_anchors: Vec<(u16, u16)> = view
        .own
        .iter()
        .filter(|object| {
            object.kind.building()
                && sim
                    .interner()
                    .object_type(object.type_id, rules)
                    .is_some_and(|ty| ty.construction_yard || model::is_refinery(rules, ty))
        })
        .map(|object| object.cell)
        .collect();
    // Do not pay for an MCV for the field a legal refinery already
    // reaches from a captured tech building. Check the actual site, not just
    // ownership of a nearby building.
    let open = std::cell::OnceCell::new();
    // An empty survey means there is no remote field left. The
    // harvester and bridge planners use the same remaining bales.
    let mut best: Option<(i32, u16, u16)> = None;
    // An already paid-for yard can serve a smaller gap. Keep the stricter
    // test for ordering another vehicle and never duplicate a direct site.
    let exploring = mcv_id.is_some() && !matches!(route, OreRoute::Ferry { .. });
    let separation = if exploring { 16 } else { REMOTE_ORE_MIN_DIST };
    for &ore_cell in &state.ore {
        // Select the travel mode before ranking. A nearer mainland field
        // must not hide a separate island, or count as serving one.
        let reach = match route {
            OreRoute::Land(reach) => reach,
            OreRoute::Landed(r) => {
                if !reaches(sim, r, ore_cell, 0) {
                    continue;
                }
                Some(r)
            }
            OreRoute::Ferry { home, hover, through_walls } => {
                let Some(land) = reach_at(sim, MovementZone::Normal, ore_cell) else { continue };
                if land == home || through_walls.is_some_and(|r| reaches(sim, r, ore_cell, 0))
                    || !reaches(sim, hover, ore_cell, 0)
                {
                    continue;
                }
                Some(land)
            }
        };
        if own_anchors.iter().any(|&anchor| {
            distance_sq(ore_cell, anchor) < separation * separation
                && reach.is_none_or(|r| reaches(sim,r,anchor,3))
        }) {
            continue;
        }
        if count_ore_near(sim, ore_cell, 10) < REMOTE_ORE_MIN_CELLS
            && !(exploring && reach.zip(refinery).is_some_and(|(r, ty)| {
                pays_for_refinery(sim, rules, r, ore_cell, ty)
            }))
        {
            continue;
        }
        if let Some(reach) = reach
            && !reaches(sim, reach, ore_cell, 6)
        {
            continue;
        }
        let enemy_near = memory.objects.values().any(|obj| {
            let distance = distance_sq(obj.cell, ore_cell);
            obj.building && (!exploring || !obj.lost)
                && distance < EXPAND_ENEMY_CLEARANCE * EXPAND_ENEMY_CLEARANCE
                && (matches!(route, OreRoute::Land(_))
                    || (!obj.lost && reach.is_some_and(|r| reaches(sim, r, obj.cell, 3))))
        });
        if enemy_near || (matches!(route, OreRoute::Land(_))
            && contested_field(sim, rules, view, ore_cell, building_ty)) {
            continue;
        }
        let home_d = distance_sq(ore_cell, view.base_center);
        if let Some(enemy) = enemy_home
            && matches!(route, OreRoute::Land(_))
        {
            let enemy_d = distance_sq(ore_cell, enemy);
            if i64::from(home_d) * 3 > i64::from(enemy_d) * 4 && (!exploring
                || view.contacts().any(|e| (e.kind.fights() || e.kind==Kind::Defense)
                    && distance_sq(e.cell,ore_cell)<24*24)) {
                continue;
            }
        }
        if best.is_some_and(|(d, _, _)| home_d >= d) {
            continue;
        }
        let direct = open.get_or_init(|| {
            if !view.own.iter().any(|unit| unit.kind.building()
                && sim.interner().object_type(unit.type_id, rules)
                    .is_some_and(|ty| ty.base_normal && ty.needs_engineer)) {
                return None;
            }
            let house = sim.houses().get(&view.owner)?;
            let ty = crate::sim::ai_buildable::first_buildable_from_array(
                rules, &rules.build_refinery_types,
                sim.interner().resolve(house.country().unwrap_or_else(|| house.house_type_id())),
                house.side_index(),
                sim.session().game_options().super_weapons,
            )?;
            let mut centers = Vec::new();
            crate::sim::commander_bridge::refinery_field_site(
                sim, rules, view.owner, ty, 4000, Some(&mut centers),
            )?;
            Some(centers)
        });
        if direct.as_ref().is_some_and(|centers| {
            crate::sim::commander_bridge::refinery_serves_ore(centers, ore_cell)
        }) {
            continue;
        }
        if let Some(site) =
            yard_site(sim, rules, reach, mcv_id, building_ty, ore_cell, 4..=10, refinery, |at| {
                !exploring || own_anchors.iter().all(|&c| distance_sq(at,c)>=12*12
                    || reach.is_some_and(|r| !reaches(sim, r, c, 3)))
            })
        {
            if !matches!(route, OreRoute::Land(_))
                && (matches!(route, OreRoute::Ferry { hover, .. } if !reaches(sim, hover, site, 0))
                    || !reach.is_some_and(|r| reaches(sim, r, site, 0))
                    || view.contacts().any(|e| (e.kind.fights() || e.kind == Kind::Defense || !e.cargo.is_empty())
                        && distance_sq(e.cell, site) <= 144))
            {
                continue;
            }
            best = Some((home_d, site.1, site.0));
        }
    }
    best.map(|(_, y, x)| (x, y))
}

/// Return the planned yard site only on the last leg of an ore expansion.
pub(crate) fn arriving(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    state: &ArmyState,
) -> Option<((u16, u16), Kind)> {
    view.own.iter().find_map(|unit| {
        if unit.in_team || !matches!(unit.kind, Kind::Mcv | Kind::Transport) {
            return None;
        }
        let order = state.orders.get(&unit.id)?;
        if order.kind != super::MOVE {
            return None;
        }
        let goal = super::decode_cell_key(order.target);
        // Start a ferry's reserved refinery on the final approach. The
        // live destination and actual MCV cargo are still required.
        let radius = if unit.kind == Kind::Transport { 24 } else { 12 };
        if distance_sq(unit.cell, goal) > radius * radius {
            return None;
        }
        // New orders take effect after this decision. On later turns use the
        // live destination, regardless of how long the crossing has taken.
        if order.frame > view.frame
            || (order.frame < view.frame
                && sim.entities().get(unit.id)?.navigation.nav_com()
                    != Some(crate::sim::components::NavTargetRef::cell(goal.0, goal.1)))
        {
            return None;
        }
        if unit.kind == Kind::Transport {
            return super::island_ore::aboard(sim, profiles, unit)
                .then(|| super::island_ore::site(sim, rules, view, memory, state))
                .flatten()
                .filter(|&site| distance_sq(goal, site) <= 4 && distance_sq(unit.cell, site) <= radius * radius)
                .map(|at| (at, unit.kind));
        }
        let yard = mcv_deploy_building(sim, rules, unit.type_id)?;
        let reach = reach_of(sim, profiles, unit);
        let enemy = enemy_home_hint(sim, rules, view, memory);
        expansion_ore_site(
            sim,
            view,
            memory,
            rules,
            state,
            ground_route(sim, view, profiles, reach),
            Some(unit.id),
            yard,
            enemy,
        )
        .filter(|&site| final_leg(unit.cell, goal, site))
        .map(|at| (at, unit.kind))
    })
}

// The field already passed the distance check against standing yards.
// Its deployment cell may be closer to home than the field itself.
fn final_leg(cell: (u16, u16), goal: (u16, u16), site: (u16, u16)) -> bool {
    distance_sq(cell, site) <= 12 * 12 && distance_sq(goal, site) <= 4
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn advance_refinery_waits_for_the_final_leg_to_the_actual_yard_site() {
    let site = (32, 10);
    assert!(!final_leg((12, 10), (15, 10), site));
    assert!(!final_leg((19, 10), (32, 10), site));
    assert!(!final_leg((21, 10), (24, 10), site));
    assert!(final_leg((20, 10), (32, 10), site));
    assert!(final_leg((31, 10), (32, 10), site));
}

/// Best estimate of the enemy base location from remembered buildings or start places.
pub(crate) fn enemy_home_hint(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    memory: &Memory,
) -> Option<(u16, u16)> {
    memory
        .objects
        .values()
        .filter(|object| object.building)
        .filter(|object| {
            sim.interner()
                .object_type(object.type_id, rules)
                .is_some_and(|ty| !ty.wall && !ty.insignificant)
        })
        .min_by_key(|object| distance_sq(object.cell, view.base_center))
        .map(|object| object.cell)
        .or_else(|| view.rival_start())
}

/// `ExpandEarly=`: whether it may expand early now. It has its first
/// refineries and a war factory, it is past `EARLY_EXPAND_FRAME`, its army
/// is worth `EARLY_EXPAND_ARMY`, no raid on its base came in the last
/// `EARLY_EXPAND_RAID_FRAMES` and it is neither defending nor making a last
/// stand.
pub(crate) fn early_expansion(
    frame: u32,
    refineries: u32,
    first_refineries: u32,
    war_factories: i32,
    own_army_value: i64,
    raid_frame: Option<u32>,
    defending: bool,
) -> bool {
    frame >= EARLY_EXPAND_FRAME
        && refineries >= first_refineries
        && war_factories > 0
        && own_army_value >= EARLY_EXPAND_ARMY
        && raid_frame.is_none_or(|raid| frame.saturating_sub(raid) >= EARLY_EXPAND_RAID_FRAMES)
        && !defending
}

/// `ExpandEarly=` (while [`early_expansion`] holds): whether it wants an MCV
/// for a safe remote ore field regardless of credits and home ore,
/// up to `EARLY_EXPAND_YARDS` construction yards. The field follows the
/// `ExpandBases=` rules ([`expansion_ore_site`]).
#[allow(
    clippy::too_many_arguments,
    reason = "mirrors the commander think inputs explicitly"
)]
pub(crate) fn wants_early_expansion_mcv(
    sim: &Simulation,
    view: &View,
    memory: &Memory,
    rules: &RuleSet,
    state: &ArmyState,
    land_reach: bool,
    yard_count: usize,
    has_mcv: bool,
    slave_miner_economy: bool,
) -> bool {
    if has_mcv
        || yard_count == 0
        || yard_count >= EARLY_EXPAND_YARDS
        || !land_reach
        || slave_miner_economy
    {
        return false;
    }
    let Some(building_ty) = house_yard_type(sim, rules, view) else {
        return false;
    };
    let reach = reach_at(sim, MovementZone::Normal, view.base_center);
    let enemy_home = enemy_home_hint(sim, rules, view, memory);
    expansion_ore_site(
        sim,
        view,
        memory,
        rules,
        state,
        OreRoute::Land(reach),
        None,
        building_ty,
        enemy_home,
    )
    .is_some()
}

/// Grinders named by this vehicle, directly or in a prerequisite group.
fn mcv_grinders<'a>(
    rules: &'a RuleSet,
    mcv: &'a ObjectType,
    include_groups: bool,
) -> impl Iterator<Item = &'a ObjectType> {
    use crate::rules::prerequisite::Prerequisite;
    super::super::mcv_prerequisite_lists(rules, mcv)
        .flatten()
        .filter(move |entry| include_groups || matches!(entry, Prerequisite::Building(_)))
        .flat_map(|&entry| super::super::prerequisite_buildings(rules, entry))
        .filter_map(|index| rules.building_type_at(index))
        .filter(|building| building.grinding)
}

fn ready_for_inland_expansion(sim: &Simulation, rules: &RuleSet, view: &View) -> bool {
    let Some(mcv) = super::super::house_mcv(sim, rules, view.owner) else {
        return false;
    };
    let mut grinders = mcv_grinders(rules, mcv, true).peekable();
    if grinders.peek().is_none() {
        return false;
    }
    // Keep planning the other prerequisites once a matching grinder
    // stands. An alternative can also unlock the vehicle without one.
    grinders.any(|building| {
        sim.interner().get(&building.id).is_some_and(|id| {
            view.own.iter().any(|unit| unit.kind.building() && unit.type_id == id)
        })
    }) || crate::sim::commander_bridge::PlayerBuildRoster::of(sim, rules, view.owner)
        .can_build(sim, rules, mcv)
}

fn inland_anchor(sim: &Simulation, rules: &RuleSet, view: &View) -> Option<(u16, u16)> {
    view.own
        .iter()
        .filter(|u| {
            u.kind.building()
                && sim
                    .interner()
                    .object_type(u.type_id, rules)
                    .is_some_and(|ty| ty.construction_yard)
        })
        .min_by_key(|u| u.id)
        .map(|u| u.cell)
}

fn inland_site(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    building_ty: &ObjectType,
    reach: Option<Reach>,
    mcv: Option<u64>,
    yard: (u16, u16),
) -> Option<(u16, u16)> {
    deployable_mcv_cell(sim, rules, reach, mcv, building_ty, yard, 12, 20)
        .filter(|&at| !view.contacts().any(|e| distance_sq(e.cell, at) < 12 * 12))
}

/// Whether the commander wants to train an extra MCV from its War Factory
/// (either to reach water for a Naval Yard or to expand to a remote ore field).
#[allow(
    clippy::too_many_arguments,
    reason = "mirrors the commander think inputs explicitly"
)]
pub(crate) fn wants_expansion_mcv(
    sim: &Simulation,
    view: &View,
    memory: &Memory,
    rules: &RuleSet,
    state: &ArmyState,
    land_reach: bool,
    naval_yards: i32,
    war_factories: i32,
    yard_count: usize,
    has_mcv: bool,
    slave_miner_economy: bool,
    money: i32,
    own_army_value: i64,
    tuning: &BrainTuning,
) -> bool {
    let enemy_home = enemy_home_hint(sim, rules, view, memory);
    if has_mcv || yard_count == 0 || yard_count >= 2 || war_factories == 0 {
        return false;
    }
    let Some(building_ty) = house_yard_type(sim, rules, view) else {
        return false;
    };
    let reach = reach_at(sim, MovementZone::Normal, view.base_center);

    // Slave Miners can move, but they do not extend a crowded build area.
    if tuning.next_gen && slave_miner_economy && money >= 6000 && own_army_value >= 4000
        && view.own.iter().filter(|u| u.kind.building()).count() >= 10
        && ready_for_inland_expansion(sim, rules, view)
        && let Some(yard) = inland_anchor(sim, rules, view)
        && inland_site(sim, rules, view, building_ty,
            reach_at(sim, MovementZone::Normal, yard), None, yard).is_some()
    {
        return true;
    }

    // 1. Coastal MCV: enemy is across water, no Naval Yard yet, standing yard
    //    cannot reach water, and a reachable coastal deploy site exists
    //    (`ShoreCheck=`: and no way by land to the enemy can be opened; with
    //    `RepairableReach=` its land reach already counts walls and bridges).
    let blocked = tuning.next_gen && money >= 6000 && own_army_value >= 4000
        && blocked_shipyard(sim, rules, view);
    if naval_yards == 0
        && (blocked || !land_reach && !yard_can_build_naval(sim, rules, view.owner))
        && (money >= 2_000 || view.frame >= 3_000)
        && (blocked || !tuning.shore_check
            || tuning.repairable_reach
            || enemy_home.is_some_and(|home| !land_way_can_open(sim, view, view.base_center, home)))
        && coastal_mcv_site(
            sim,
            view,
            rules,
            reach,
            None,
            building_ty,
            view.base_center,
            45,
            enemy_home,
            tuning.shore_check,
        )
        .is_some()
    {
        return true;
    }

    // 2. Remote ore expansion MCV: land map, non-Slave-Miner faction, mid/late
    //    game with surplus cash and strong army, home ore running low, and a
    //    safe rich remote ore field exists.
    if land_reach
        && !slave_miner_economy
        && view.frame >= ORE_EXPAND_MIN_FRAME
        && money >= ORE_EXPAND_MIN_MONEY
        && own_army_value >= ORE_EXPAND_MIN_ARMY
    {
        let home_ore: u32 = view
            .own
            .iter()
            .filter(|object| {
                object.kind.building()
                    && sim
                        .interner()
                        .object_type(object.type_id, rules)
                        .is_some_and(|ty| ty.construction_yard)
            })
            .map(|yard| count_ore_near(sim, yard.cell, 20))
            .sum();
        if home_ore < HOME_ORE_LOW_CELLS
            && expansion_ore_site(
                sim,
                view,
                memory,
                rules,
                state,
                OreRoute::Land(reach),
                None,
                building_ty,
                enemy_home,
            )
            .is_some()
        {
            return true;
        }
    }
    false
}

// Anchor the extension to a standing yard. The house center can drift
// when mobile refineries deploy and pack up during the drive.
fn inland_stop(
    yard: (u16, u16),
    here: (u16, u16),
    prior: Option<(u16, u16)>,
    usable: impl Fn((u16, u16)) -> bool,
) -> Option<(u16, u16)> {
    [Some(here), prior].into_iter().flatten().find(|&site| {
        (12 * 12..=20 * 20).contains(&distance_sq(yard, site)) && usable(site)
    })
}

/// Steers owned MCVs to coastal or remote-ore deploy sites and deploys them
/// via `Command::DeployMcv`.
#[allow(
    clippy::too_many_arguments,
    reason = "mirrors army::think inputs explicitly without adding ArmyState fields"
)]
pub(super) fn manage_mcv(
    sim: &Simulation,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    rules: &RuleSet,
    tuning: &BrainTuning,
    dangers: Option<&Dangers>,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    enemy_home: Option<(u16, u16)>,
    land_reach: bool,
    log: &mut Vec<String>,
) {
    if !tuning.expand_bases {
        return;
    }
    let yards: Vec<&Own> = view
        .own
        .iter()
        .filter(|object| {
            object.kind.building()
                && profiles
                    .get(object.type_id)
                    .is_some_and(|p| p.construction_yard)
        })
        .collect();
    let mcvs: Vec<&Own> = view
        .own
        .iter()
        .filter(|object| object.kind == Kind::Mcv && !object.in_team && !object.docked && !orders.held(object.id))
        .collect();
    let naval_yards = view
        .own
        .iter()
        .filter(|object| {
            object.kind.building()
                && profiles
                    .get(object.type_id)
                    .is_some_and(|p| p.naval_factory)
        })
        .count();
    let needs_coastal_yard =
        !land_reach && naval_yards == 0 && !yard_can_build_naval(sim, rules, view.owner);
    let retry_coast = tuning.next_gen && !needs_coastal_yard && naval_yards == 0
        && !yards.is_empty() && blocked_shipyard(sim, rules, view);

    let has_buildings = view.own.iter().any(|object| object.kind.building());

    // Steer and deploy each owned MCV.
    for mcv in mcvs {
        let Some(building_ty) = mcv_deploy_building(sim, rules, mcv.type_id) else {
            continue;
        };
        let reach = reach_of(sim, profiles, mcv);
        let lifted = LiftedUnit::of(sim, mcv.id);
        let can_here = can_deploy_at(sim, rules, building_ty, mcv.cell, Some(&lifted));
        // A failed shore search must leave the regular expansion plan intact.
        let needs_coastal_yard = needs_coastal_yard || (retry_coast
            && coastal_mcv_site(sim, view, rules, reach, Some(mcv.id), building_ty,
                mcv.cell, 45, enemy_home, tuning.shore_check).is_some());
        let here_reaches_water = shipyard_footprint(sim, rules, view.owner)
            .is_some_and(|fp| shipyard_water_near(sim, rules, mcv.cell, fp).is_some());
        let mut ore_trip = false;
        let inland = || {
            if yards.is_empty() || !tuning.next_gen {
                return None;
            }
            let vehicle = sim.interner().object_type(mcv.type_id, rules)?;
            // A shared group can also contain a conventional lab. Only
            // extend the mobile-refinery policy to groups in that economy.
            let mobile = view.own.iter().any(|unit| {
                profiles.get(unit.type_id).is_some_and(|p| {
                    p.mobile_refinery || p.deploys_into_refinery
                })
            });
            if mcv_grinders(rules, vehicle, mobile).next().is_none() {
                return None;
            }
            let yard = inland_anchor(sim, rules, view)?;
            // A route turn is also an acceptable stop if it meets every
            // extension requirement. Otherwise recompute from the fixed yard.
            let prior = state.orders.get(&mcv.id)
                .filter(|o| o.kind == super::MOVE && view.frame.saturating_sub(o.frame) < 900)
                .map(|o| super::decode_cell_key(o.target));
            let safe = |site| !view.contacts().any(|e| distance_sq(e.cell, site) < 12 * 12);
            inland_stop(yard, mcv.cell, prior, |site| {
                safe(site) && reach.is_none_or(|r| reaches(sim, r, site, 0))
                    && can_deploy_at(sim, rules, building_ty, site, Some(&lifted))
            }).or_else(|| {
                inland_site(sim, rules, view, building_ty, reach, Some(mcv.id), yard)
            })
        };
        // A failed naval search must not consume the truck or prevent a
        // normal ore assignment. A new base after losing every yard is urgent.
        let starting = yards.is_empty() && !has_buildings;
        let coast = if !needs_coastal_yard {
            None
        } else if starting && can_here && here_reaches_water {
            Some(mcv.cell)
        } else {
            coastal_mcv_site(
                sim, view, rules, reach, Some(mcv.id), building_ty, mcv.cell,
                if starting { START_MCV_COAST_MAX_DIST } else { 45 },
                enemy_home, tuning.shore_check,
            )
        };
        // The ferry leaves immediately. The new land component is the
        // durable indication that this truck still needs its island site.
        let route = ground_route(sim, view, profiles, reach);
        let landing = if tuning.next_gen && matches!(route, OreRoute::Landed(_)) {
            expansion_ore_site(sim, view, memory, rules, state, route,
                Some(mcv.id), building_ty, enemy_home)
        } else { None };
        let (dest, reason) = if let Some(site) = landing {
            ore_trip = true;
            (Some(site), "island ore expansion")
        } else if let Some(site) = coast {
            (Some(site), "coastal naval yard")
        } else if yards.is_empty() {
            let nearby = |radius| deployable_mcv_cell(
                sim, rules, reach, Some(mcv.id), building_ty, mcv.cell, 0, radius,
            );
            (nearby(12).or_else(|| nearby(28)), "home base rebuild")
        } else if let Some(site) = inland() {
            ore_trip = true;
            (Some(site), "extend build area")
        } else if let Some(site) = expansion_ore_site(
            sim, view, memory, rules, state, ground_route(sim, view, profiles, reach),
            Some(mcv.id), building_ty, enemy_home,
        ) {
            ore_trip = true;
            (Some(site), "remote ore expansion")
        } else if tuning.next_gen {
            // A crate or a finished factory can supply a vehicle between
            // surveys. Keep it available for a fresh field or a ferry.
            continue;
        } else {
            (deployable_mcv_cell(sim, rules, reach, Some(mcv.id), building_ty,
                mcv.cell, 0, 10), "backup construction yard")
        };

        let Some(dest) = dest else {
            continue;
        };
        let d_sq = distance_sq(mcv.cell, dest);
        let ready_to_deploy = can_here
            && (d_sq == 0
                || (!ore_trip && (coast.is_none() || here_reaches_water) && d_sq <= 6 * 6));
        if ready_to_deploy {
            if super::super::logging_enabled() {
                log.push(format!(
                    "mcv {} deploys at {:?} ({})",
                    mcv.id, mcv.cell, reason
                ));
            }
            orders.deploy_mcv(state, mcv);
            continue;
        }
        let step = dangers
            .and_then(|dangers| army_way(sim, profiles, dangers, &[mcv], mcv.cell, dest))
            .and_then(|way| turns_before_end(&way).first().copied())
            .unwrap_or(dest);
        if super::super::logging_enabled()
            && view.frame % 300 < tuning.think_frames.max(1) as u32
        {
            log.push(format!(
                "mcv {} moves toward {:?} ({})",
                mcv.id, dest, reason
            ));
        }
        if ore_trip && step == dest {
            orders.move_to_exact(state, mcv, dest);
        } else {
            orders.move_to(state, &[mcv], step);
        }
    }
}

#[cfg(all(test, tests_sim_commander))]
#[path = "expand_tests.rs"]
mod tests;
