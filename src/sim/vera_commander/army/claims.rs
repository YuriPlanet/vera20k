//! Fill Battle Bunkers, claim safe civilian buildings, then reinforce the
//! civilian buildings already held. The commander reevaluates threats from
//! the current survey on each decision.

use super::bridges::deck_at;
use super::{ArmyState, Profiles, View, distance_sq};
use crate::rules::ruleset::RuleSet;
use crate::sim::vera_commander::model::Kind;
use crate::sim::world::Simulation;

/// Cap on a civilian garrison outside enemy contact.
pub(super) const TOPUP_MOST: usize = 2;
/// An enemy within this many cells keeps a lone soldier from claiming a building.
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
    /// An enemy is within the garrison's search radius.
    pub hot: bool,
    /// An enemy is within [`CLAIM_SAFE`] cells.
    pub threatened: bool,
    /// It stands on one of the ways into the base, by its refinery or a
    /// tech building, at a bridge's head.
    pub gate: bool,
    pub key: bool,
    pub bridge: bool,
    /// Squared cells from the base center.
    pub distance: i32,
}

/// Return site indexes and open slots. Priority goes to bunkers, then
/// empty civilian buildings near approaches, key buildings or bridges.
/// Reinforce held buildings last, starting with those under threat.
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

/// Include individual positions even when a formation has a single
/// strategic contact. The area query saturates the squared radius for
/// modded weapons with extreme ranges.
fn enemy_near(view: &View, cell: (u16, u16), cells: i32) -> bool {
    !view
        .nearby(std::iter::once((cell, cells.max(0))), |enemy| {
            enemy.kind.fights() && enemy.kind != Kind::Air
        })
        .is_empty()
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
pub(super) fn sites(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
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
                hot: own && civilian && enemy_near(view, cell, in_reach),
                threatened: !own && enemy_near(view, cell, CLAIM_SAFE),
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

/// Do not send a distant volunteer through the reach of a known gun.
pub(super) fn under_fire(view: &View, profiles: &Profiles, u: &super::Own, cell: (u16, u16)) -> bool {
    let Some(foot) = profiles.get(u.type_id) else { return true };
    view.contacts().any(|e| profiles.get(e.type_id).is_some_and(|gun| {
        let range = gun.ground_range.clamp(0, 64);
        range > 0 && gun.rate_vs(foot) > 0
            && super::distance_to_way_sq(e.cell, u.cell, cell) <= range * range
    }))
}
