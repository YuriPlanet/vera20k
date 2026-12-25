//! VERA: where a dropship with a loadout sets down.
//!
//! The Move step sends its team to a start or a waypoint. Once something
//! stands there, or nothing can, the aircraft looks for a cell beside it
//! (`Find_Attack_Cell @ 0x00418E20` in Mission_Move, and the ground layer's
//! refusal at `0x004CD3B6`) and `Coordinate_Move` sends it back
//! (`0x006EBE92`), over and over: the dropship circles with its units aboard
//! and lands only by luck. No retail map has such a team, so VERA picks a
//! place with room instead, and another when that one is taken.

use super::passes::TeamRosterVm;
use super::reinforcements::is_loadout_dropship;
use crate::map::default_dropship;
use crate::rules::locomotor_type::{MovementZone, SpeedType};
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::{
    CellPassabilityArgs, canonical_cell_ref, cell_is_in_playfield_height_aware,
    cell_passability_map, check_cell_passability,
};
use crate::sim::components::NavTargetRef;
use crate::sim::find_nearby_cell::{
    NearbyArgs, NearbyFootprint, PassabilityArgs, nearby_passable_cell,
};
use crate::sim::movement::air_movement::current_fly_height;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::team_script_vm::actions::canonical_team_cell;
use crate::sim::team_script_vm::{TeamTarget, script_action_at};
use crate::sim::world::{FrameEffects, Simulation};
use crate::util::direction::DIRECTION_DELTAS;

/// The script action that lets the passengers out.
const UNLOAD: i32 = 8;
/// Cells from the start to the places looked at first: a construction yard
/// deployed on the start leaves them free.
const REACH: i32 = 6;
/// The nearest a place may be to the start, for the same reason.
const CLEAR_OF_START: i32 = 4;

/// The Move step of a dropship team toward `waypoint`, before
/// `Coordinate_Move`: keep its landing place, or give it one with room. Only
/// the step that comes before the Unload lands.
pub(super) fn keep_dropship_landing_open(
    sim: &mut Simulation,
    team_id: u64,
    waypoint: i32,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    let Some(own) = landing_dropship_team(sim, team_id, rules) else {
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
    let cell = if held_open(sim, held, ship) {
        // A map's own dropship lands where the map says while it can. The
        // engine's own aims beside the start, where the player's MCV stands,
        // and leaves a cramped place only for one with room.
        if !own || held != asked && !beside_building(sim, held) {
            return;
        }
        let roomy = roomy_landing_near(sim, asked, ship);
        if held == asked {
            roomy.or_else(|| free_cell_near(sim, asked))
        } else {
            roomy
        }
    } else {
        roomy_landing_near(sim, asked, ship).or_else(|| free_cell_near(sim, asked))
    };
    let Some(cell) = cell.filter(|&cell| cell != held) else {
        return;
    };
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

/// Whether `team_id` is one dropship with units aboard that unloads next, and
/// then whether it is the engine's own ([`default_dropship`]).
fn landing_dropship_team(sim: &Simulation, team_id: u64, rules: &RuleSet) -> Option<bool> {
    if !sim.session().dropship_loadouts().enabled() {
        return None;
    }
    let vm = sim.team_script_vm().vm();
    let team = vm.teams.get(&team_id)?;
    let next = script_action_at(vm.definitions.script(team.script_id), team.cursor + 1)?;
    if next.action_id != UNLOAD {
        return None;
    }
    let team_type = team.team_type_id?;
    let definition = vm.definitions.team_type(team_type)?;
    let task_force = vm.definitions.task_force(definition.task_force_id)?;
    let [entry] = task_force.entries.as_slice() else {
        return None;
    };
    let loaded = team.members().any(|member| {
        sim.entities()
            .get(member)
            .is_some_and(|entity| entity.passenger_role().passenger_count() > 0)
    });
    (loaded && is_loadout_dropship(*entry, sim.interner(), rules))
        .then(|| default_dropship::is_team_type(sim.interner().resolve(team_type)))
}

/// Whether `ship` can still set down on `cell`, by the test its own landing
/// makes (`FootClass::IsLandZoneClear @ 0x004DDC60`) without the one for
/// other aircraft on their way there. A ship already down keeps its cell.
fn held_open(sim: &Simulation, cell: (i16, i16), ship: u64) -> bool {
    if !ground_free(sim, cell, |occupant| occupant == ship) {
        return false;
    }
    let Some(terrain) = sim.resolved_terrain() else {
        return true;
    };
    let landed = sim
        .entities()
        .get_with_status(ship)
        .is_some_and(|(entity, status)| {
            (entity.position.rx() as i16, entity.position.ry() as i16) == cell
                && current_fly_height(entity, status.on_bridge(), Some(terrain)) == 0
        });
    landed
        || cell_is_in_playfield_height_aware(
            (i32::from(cell.0), i32::from(cell.1)),
            sim.playfield_bounds(),
            Some(terrain),
        ) && check_cell_passability(
            &canonical_cell_ref(terrain, terrain.native_cell_identity(cell)),
            CellPassabilityArgs {
                speed_type: SpeedType::Track,
                ignore_infantry: false,
                ignore_vehicles: false,
                zone: None,
                movement_zone: MovementZone::Normal,
                level: None,
                is_bridge: true,
            },
            &cell_passability_map(
                sim.raw_cell_occupation(),
                sim.zone_grid(),
                Some(terrain),
                sim.overlay_grid(),
            ),
        )
        .admits()
}

/// Whether a building stands beside `cell`, where passengers step out.
fn beside_building(sim: &Simulation, cell: (i16, i16)) -> bool {
    DIRECTION_DELTAS.iter().any(|&(dx, dy)| {
        let beside = (
            cell.0.wrapping_add(dx as i16),
            cell.1.wrapping_add(dy as i16),
        );
        sim.occupancy()
            .first_building_on_layer(beside.0 as u16, beside.1 as u16, MovementLayer::Ground)
            .is_some()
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
/// that ground units can walk to `start` from.
fn roomy_landing_near(sim: &Simulation, start: (i16, i16), ship: u64) -> Option<(i16, i16)> {
    let from = sim.entities().get(ship).map(|entity| {
        (
            i32::from(entity.position.rx()),
            i32::from(entity.position.ry()),
        )
    })?;
    let start = (i32::from(start.0), i32::from(start.1));
    let square = |a: (i32, i32), b: (i32, i32)| (a.0 - b.0).pow(2) + (a.1 - b.1).pow(2);
    DIRECTION_DELTAS
        .iter()
        .filter_map(|&(dx, dy)| {
            // The search answers the footprint's first corner.
            let seed = (
                start.0 + dx as i32 * REACH - 1,
                start.1 + dy as i32 * REACH - 1,
            );
            let corner = free_ground(sim, start, seed, 3)?;
            Some((corner.0 + 1, corner.1 + 1))
        })
        .filter(|&(x, y)| {
            (x - start.0).abs().max((y - start.1).abs()) >= CLEAR_OF_START
                && (-1..=1).all(|dy| {
                    (-1..=1).all(|dx| {
                        let cell = ((x + dx) as i16, (y + dy) as i16);
                        ground_free(sim, cell, |occupant| occupant == ship)
                    })
                })
        })
        .min_by_key(|&cell| (square(cell, start), square(cell, from), cell.1, cell.0))
        .map(|(x, y)| (x as i16, y as i16))
}

/// The free cell nearest to `start`, on ground without room for more.
fn free_cell_near(sim: &Simulation, start: (i16, i16)) -> Option<(i16, i16)> {
    let start = (i32::from(start.0), i32::from(start.1));
    free_ground(sim, start, start, 1).map(|(x, y)| (x as i16, y as i16))
}

/// The first corner of `side` by `side` free cells near `seed`, connected to
/// `start` by land.
fn free_ground(
    sim: &Simulation,
    start: (i32, i32),
    seed: (i32, i32),
    side: i32,
) -> Option<(i32, i32)> {
    let zone = sim
        .zone_grid()
        .zip(sim.resolved_terrain())
        .and_then(|(zones, terrain)| {
            let cell = (start.0 as u16, start.1 as u16);
            zones.get_zone_id_native(terrain, cell, MovementZone::Normal, false)
        });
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
}
