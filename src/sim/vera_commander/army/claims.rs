//! The order in which its infantry at home mans the garrisons near its base
//! with `ClaimEachGarrison=` (docs/en/vera-ai.md, "Guards its base"): its
//! own Battle Bunkers first, filled; then one infantryman into each empty
//! civilian building, the most useful first; then a few more into the
//! civilian buildings it holds. Everything is read afresh from the view and
//! the commander's memory each think: nothing is kept between thinks.

use super::bridges::deck_at;
use super::{ArmyState, Memory, Profiles, View, distance_sq};
use crate::rules::ruleset::RuleSet;
use crate::sim::vera_commander::model::Kind;
use crate::sim::world::Simulation;

/// The most infantry it puts in a civilian building it holds, unless enemy
/// units came within the building's reach lately.
pub(super) const TOPUP_MOST: usize = 2;
/// Frames an enemy sighting counts as lately.
pub(super) const LATELY_FRAMES: u32 = 900;
/// How near an empty civilian building, in cells, enemy units seen lately
/// keep a lone claimer from walking to it.
pub(super) const CLAIM_SAFE: i32 = 10;
/// How near one of the ways into the base, in cells, a building blocks it.
pub(super) const GATE_NEAR: i32 = 6;
/// How near its refinery or tech building, in cells, a building covers it.
pub(super) const KEY_NEAR: i32 = 8;
/// How near a bridge's deck, in cells, a building holds its head.
pub(super) const BRIDGE_NEAR: i32 = 4;

/// One building infantry fires out of, within reach of the base.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Site {
    pub id: u64,
    pub cell: (u16, u16),
    /// Its own; else an empty civilian building one occupant claims.
    pub own: bool,
    /// Its own building that is no civilian one (a Battle Bunker): it keeps
    /// its occupants when badly damaged, so it is filled.
    pub bunker: bool,
    pub inside: usize,
    pub most: usize,
    /// Enemy units stood within its occupants' reach lately.
    pub hot: bool,
    /// Enemy units stood within [`CLAIM_SAFE`] cells lately.
    pub threatened: bool,
    /// It stands on one of the ways into the base, by its refinery or a
    /// tech building, at a bridge's head.
    pub gate: bool,
    pub key: bool,
    pub bridge: bool,
    /// Squared cells from the base center.
    pub distance: i32,
}

/// The sites to man in order, each with the infantry it still takes: own
/// Battle Bunkers to the full, nearest first; one claimer for each empty
/// civilian building no enemy was seen near lately, those on a way in, then
/// by its refinery or tech buildings, then at a bridge's head first, nearest
/// first among equals; last its own civilian buildings, up to
/// [`TOPUP_MOST`] occupants, or to the full where enemy units came within
/// reach lately, those first.
pub(super) fn claim_order(sites: &[Site]) -> Vec<(usize, usize)> {
    let mut bunkers: Vec<usize> = Vec::new();
    let mut claims: Vec<usize> = Vec::new();
    let mut topups: Vec<usize> = Vec::new();
    for (index, site) in sites.iter().enumerate() {
        if site.own && site.bunker {
            bunkers.push(index);
        } else if !site.own {
            if !site.threatened {
                claims.push(index);
            }
        } else {
            topups.push(index);
        }
    }
    bunkers.sort_by_key(|&index| (sites[index].distance, sites[index].id));
    claims.sort_by_key(|&index| {
        let site = &sites[index];
        (!site.gate, !site.key, !site.bridge, site.distance, site.id)
    });
    topups.sort_by_key(|&index| (!sites[index].hot, sites[index].distance, sites[index].id));
    let mut order = Vec::new();
    for index in bunkers {
        order.push((index, sites[index].most.saturating_sub(sites[index].inside)));
    }
    for index in claims {
        order.push((index, 1));
    }
    for index in topups {
        let site = &sites[index];
        let most = if site.hot {
            site.most
        } else {
            site.most.min(TOPUP_MOST)
        };
        order.push((index, most.saturating_sub(site.inside)));
    }
    order.retain(|&(_, free)| free > 0);
    order
}

/// Whether enemy land or naval combat units were seen within `cells`
/// of `cell` in the last [`LATELY_FRAMES`].
pub(super) fn enemy_near_lately(
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    cell: (u16, u16),
    cells: i32,
) -> bool {
    // A mod can set a weapon range whose square exceeds i32.
    let radius_sq = i64::from(cells.max(0)).pow(2);
    memory.objects.values().any(|enemy| {
        view.frame.saturating_sub(enemy.seen) < LATELY_FRAMES
            && i64::from(distance_sq(enemy.cell, cell)) <= radius_sq
            && profiles
                .get(enemy.type_id)
                .is_some_and(|profile| profile.kind.fights() && profile.kind != Kind::Air)
    })
}

/// Whether a bridge's deck lies within [`BRIDGE_NEAR`] cells of `cell`.
fn at_bridge_head(sim: &Simulation, cell: (u16, u16)) -> bool {
    let (x, y) = (i32::from(cell.0), i32::from(cell.1));
    (-BRIDGE_NEAR..=BRIDGE_NEAR).any(|dx| {
        (-BRIDGE_NEAR..=BRIDGE_NEAR).any(|dy| {
            let (Ok(cx), Ok(cy)) = (u16::try_from(x + dx), u16::try_from(y + dy)) else {
                return false;
            };
            dx * dx + dy * dy <= BRIDGE_NEAR * BRIDGE_NEAR && deck_at(sim, (cx, cy))
        })
    })
}

/// The sites within `reach` cells of the base center: its own buildings
/// infantry fires out of and the empty civilian buildings it sees.
#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
pub(super) fn sites(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    state: &ArmyState,
    reach: i32,
) -> Vec<Site> {
    let keys: Vec<(u16, u16)> = view
        .own
        .iter()
        .filter(|object| {
            object.kind.building()
                && profiles
                    .get(object.type_id)
                    .is_some_and(|profile| profile.refinery || profile.capturable_tech)
        })
        .map(|object| object.cell)
        .collect();
    let own_sites = view
        .own
        .iter()
        .filter(|object| object.kind.building())
        .map(|object| (object.id, object.cell));
    own_sites
        .chain(view.neutral_garrisons.iter().copied())
        .filter(|&(_, cell)| distance_sq(cell, view.base_center) <= reach * reach)
        .filter_map(|(id, cell)| {
            let building = sim.entities().get(id)?;
            let profile = profiles.get(building.type_ref())?;
            if !profile.occupy_fire {
                return None;
            }
            let object = sim.interner().object_type(building.type_ref(), rules)?;
            let own = building.owner() == view.owner;
            let civilian =
                crate::sim::commander_bridge::garrison_passes_ownership(sim, building, object);
            let in_reach =
                crate::sim::commander_bridge::occupied_reach_cells(object, rules).saturating_add(1);
            Some(Site {
                id,
                cell,
                own,
                bunker: own && !civilian,
                inside: usize::try_from(building.passenger_role().occupants().count()).unwrap_or(0),
                most: usize::try_from(profile.occupants_most).unwrap_or(0),
                hot: own && enemy_near_lately(view, memory, profiles, cell, in_reach),
                threatened: !own && enemy_near_lately(view, memory, profiles, cell, CLAIM_SAFE),
                gate: state
                    .gates
                    .iter()
                    .any(|&gate| distance_sq(gate, cell) <= GATE_NEAR * GATE_NEAR),
                key: keys
                    .iter()
                    .any(|&key| distance_sq(key, cell) <= KEY_NEAR * KEY_NEAR),
                bridge: !own && at_bridge_head(sim, cell),
                distance: distance_sq(cell, view.base_center),
            })
        })
        .collect()
}

#[cfg(all(test, tests_sim_commander))]
#[path = "claims_tests.rs"]
mod tests;
