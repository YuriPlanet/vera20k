//! VERA: where a dropship with a loadout sets down.
//!
//! The Move step sends its team to a start or a waypoint. Once a building
//! stands there the Fly landing heads for a cell beside it
//! (`0x004CEA1B..0x004CEB35`) and `Coordinate_Move` sends it back
//! (`0x006EBE92`), over and over: the dropship circles with its units aboard
//! and lands only by luck. No retail map has such a team, so VERA picks a
//! place with room instead, and another when that one is taken.

use super::passes::TeamRosterVm;
use super::reinforcements::is_loadout_dropship;
use crate::map::default_dropship;
use crate::rules::locomotor_type::{MovementZone, SpeedType};
use crate::rules::ruleset::RuleSet;
use crate::sim::components::NavTargetRef;
use crate::sim::find_nearby_cell::{
    NearbyArgs, NearbyFootprint, PassabilityArgs, nearby_passable_cell,
};
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::team_script_vm::TeamTarget;
use crate::sim::team_script_vm::actions::canonical_team_cell;
use crate::sim::world::{FrameEffects, Simulation};
use crate::util::direction::DIRECTION_DELTAS;

/// Cells from the start to the places looked at first: a construction yard
/// deployed on the start leaves them free.
const REACH: i32 = 6;
/// The nearest a place may be to the start, for the same reason.
const CLEAR_OF_START: i32 = 4;

/// The Move step of a dropship team toward `waypoint`, before
/// `Coordinate_Move`: keep its landing place, or give it one with room.
pub(super) fn keep_dropship_landing_open(
    sim: &mut Simulation,
    team_id: u64,
    waypoint: i32,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    let Some(own) = dropship_team(sim, team_id, rules) else {
        return;
    };
    let Some(asked) = sim.session().waypoint_cell(waypoint) else {
        return;
    };
    let Some(team) = sim.team_script_vm().vm().teams.get(&team_id) else {
        return;
    };
    let members: Vec<u64> = team.members().collect();
    let Some(&ship) = members.first() else {
        return;
    };
    let held = match team.focus.or(team.mission_target) {
        Some(TeamTarget::Cell { x, y }) => (x, y),
        _ => asked,
    };
    // The engine's own dropship never aims at the start itself, where the
    // player's MCV stands.
    if !(own && held == asked) && landing_open(sim, held, ship) {
        return;
    }
    let Some(cell) = open_landing_near(sim, asked, ship) else {
        return;
    };
    if cell == held {
        return;
    }
    let target = canonical_team_cell(sim.resolved_terrain(), cell);
    sim.team_assign_mission_target(team_id, Some(target.target_kind()), rules);
    sim.apply_call_follow_ups(rules, effects);
    // It may be on its way to a cell the landing chose.
    for member in members {
        let elsewhere = sim.entities().get(member).is_some_and(|entity| {
            entity.navigation.nav_com().is_some_and(|nav| {
                !NavTargetRef::same_pointer(
                    nav,
                    target.target_kind().into(),
                    sim.resolved_terrain(),
                )
            })
        });
        if elsewhere {
            sim.team_member_set_destination(member, Some(target), rules);
            sim.apply_call_follow_ups(rules, effects);
        }
    }
}

/// Whether `team_id` is one dropship bringing a loadout, and then whether
/// it is the engine's own ([`default_dropship`]).
fn dropship_team(sim: &Simulation, team_id: u64, rules: &RuleSet) -> Option<bool> {
    if !sim.session().dropship_loadouts().enabled() {
        return None;
    }
    let vm = sim.team_script_vm().vm();
    let team_type = vm.teams.get(&team_id)?.team_type_id?;
    let definition = vm.definitions.team_type(team_type)?;
    let task_force = vm.definitions.task_force(definition.task_force_id)?;
    let [entry] = task_force.entries.as_slice() else {
        return None;
    };
    is_loadout_dropship(*entry, sim.interner(), rules)
        .then(|| default_dropship::is_team_type(sim.interner().resolve(team_type)))
}

/// Whether `ship` can still set down on `cell`: nothing else stands on it
/// and no building beside it, where its passengers step out.
fn landing_open(sim: &Simulation, cell: (i16, i16), ship: u64) -> bool {
    ground_free(sim, cell, |occupant| occupant == ship)
        && DIRECTION_DELTAS.iter().all(|&(dx, dy)| {
            let beside = (
                cell.0.wrapping_add(dx as i16),
                cell.1.wrapping_add(dy as i16),
            );
            sim.occupancy()
                .first_building_on_layer(beside.0 as u16, beside.1 as u16, MovementLayer::Ground)
                .is_none()
        })
}

fn ground_free(sim: &Simulation, cell: (i16, i16), own: impl Fn(u64) -> bool) -> bool {
    sim.occupancy()
        .get(cell.0 as u16, cell.1 as u16)
        .is_none_or(|occupants| {
            occupants
                .iter_layer(MovementLayer::Ground)
                .all(|occupant| own(occupant.entity_id))
        })
}

/// The free 3x3 cells nearest to `start`, the ones on `ship`'s side first,
/// that ground units can walk to `start` from. Without any, the free cell
/// nearest to `start`.
fn open_landing_near(sim: &Simulation, start: (i16, i16), ship: u64) -> Option<(i16, i16)> {
    let from = sim.entities().get(ship).map(|entity| {
        (
            i32::from(entity.position.rx()),
            i32::from(entity.position.ry()),
        )
    })?;
    let start = (i32::from(start.0), i32::from(start.1));
    let zone = sim
        .zone_grid()
        .zip(sim.resolved_terrain())
        .and_then(|(zones, terrain)| {
            let cell = (start.0 as u16, start.1 as u16);
            zones.get_zone_id_native(terrain, cell, MovementZone::Normal, false)
        });
    let search = |seed: (i32, i32), side: i32| {
        let mut args = NearbyArgs::plain(
            PassabilityArgs {
                speed_type: SpeedType::Track,
                required_zone_id: zone,
                movement_zone: MovementZone::Normal,
                bridge_aware_zone: false,
            },
            NearbyFootprint::new(side, side),
        );
        args.allow_bridge_cells = false;
        args.check_height = true;
        args.check_occupancy = true;
        nearby_passable_cell(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.occupancy(),
            sim.raw_cell_occupation(),
            sim.entities(),
            sim.terrain_objects(),
            sim.zone_grid(),
            sim.path_grid(),
            sim.resolved_terrain(),
            sim.overlay_grid(),
            sim.session().binary_frame(),
            seed,
            args,
        )
        .map(|(x, y)| (i32::from(x), i32::from(y)))
    };
    let square = |a: (i32, i32), b: (i32, i32)| (a.0 - b.0).pow(2) + (a.1 - b.1).pow(2);
    let roomy = DIRECTION_DELTAS
        .iter()
        .filter_map(|&(dx, dy)| {
            // The search answers the footprint's first corner.
            let seed = (
                start.0 + dx as i32 * REACH - 1,
                start.1 + dy as i32 * REACH - 1,
            );
            let corner = search(seed, 3)?;
            Some((corner.0 + 1, corner.1 + 1))
        })
        .filter(|&(x, y)| {
            (x - start.0).abs().max((y - start.1).abs()) >= CLEAR_OF_START
                && (-1..=1).all(|dy| {
                    (-1..=1).all(|dx| {
                        ground_free(sim, ((x + dx) as i16, (y + dy) as i16), |id| id == ship)
                    })
                })
        })
        .min_by_key(|&cell| (square(cell, start), square(cell, from), cell.1, cell.0));
    roomy
        .or_else(|| search(start, 1))
        .map(|(x, y)| (x as i16, y as i16))
}
