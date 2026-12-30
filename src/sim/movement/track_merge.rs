//! A diagonal approach and a shallow bend share their initial geometry.
//! When the second cell was busy at departure, a driver can still take
//! the bend if that cell becomes free before the paths diverge.
use super::super::{drive_track, foot_path::coord_cell, ground_pose, track_fresh, track_head};
use super::{
    Houses, ObjectSubstrate, PlayfieldBounds, RuleSet, ScenarioSession, Simulation, StringInterner,
    TeamRoster, TerrainObjectStore, TrackFamily, TrackProcess, TrackProgress, WorldMap, head,
    set_head,
};
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::movement::path_batch::PathBatch;
use crate::sim::vision::FogState;
use crate::sim::world::gated::DebugTools;
use crate::util::direction::{DIRECTION_DELTAS, direction_from_facing};

const DIAGONAL: u8 = 2;
const BEND: u8 = 6;
// The bend includes the starting point. The diagonal starts one point
// later. Keep the extra payment at the common point, preserving the total
// cost of driving the complete bend.
const JOIN: u16 = 21;
pub(super) fn at_fork(raw: u8, cursor: i32) -> bool {
    raw == DIAGONAL && cursor == i32::from(JOIN) - 1
}

pub(super) fn try_file_merge(
    playfield_bounds: Option<PlayfieldBounds>,
    placement_depth: u32,
    substrate: &mut ObjectSubstrate,
    map: &WorldMap,
    batch: Option<&PathBatch>,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    fog: &FogState,
    alliances: &HouseAlliances,
    teams: &dyn TeamRoster,
    houses: &Houses,
    firestorm: &FirestormHouses,
    id: u64,
    call: &mut TrackProcess,
    mut state: TrackProgress,
    d: u8,
    xy: [i32; 2],
    facing: Option<u8>,
    rules: &RuleSet,
) -> Result<bool, String> {
    let family = TrackFamily::Drive;
    let actor_in_tube = substrate.entities.active_tube(id).is_some();
    let (Some(batch), Some((actor, core)), Some(from), Some(grid), Some(terrain)) = (
        batch,
        substrate.entities.get_with_core(id),
        call.chain_target_facing(),
        map.path_grid.as_deref(),
        map.resolved_terrain.as_ref(),
    ) else {
        return Ok(false);
    };
    if !at_fork(DIAGONAL, state.cursor())
        || state.reversed()
        || !core.status().is_live_on_map(core.is_alive())
        || core.status().on_bridge()
        || !drive_track::turn_track_at(state.turn_index() as usize)
            .is_some_and(|t| t.normal_track == DIAGONAL)
        || ground_pose::position_world_xy(&actor.position) != xy
        || d >= 8
        || !batch.merging(&substrate.entities, actor, DIRECTION_DELTAS[d as usize])
        || actor
            .navigation
            .path_replay()
            .remaining_directions()
            .first()
            != Some(&d)
        || actor_in_tube
        || core.status().is_dying()
        || core.attack_target().target().is_some()
        || actor.seldom.tether.partner().is_some()
        || interner
            .object_type(actor.type_ref(), rules)
            .is_none_or(|t| t.is_train)
    {
        return Ok(false);
    }
    let Some(selection) = drive_track::select_drive_track(from, d * 32, false) else {
        return Ok(false);
    };
    let index = selection.turn_track_index;
    let Some(turn) = drive_track::turn_track_at(index) else {
        return Ok(false);
    };
    if turn.normal_track != BEND
        || !matches!(d.wrapping_sub(direction_from_facing(from)) & 7, 1 | 7)
    {
        return Ok(false);
    }
    let old = head(actor, family);
    let next = track_head::offset_head(old, d);
    let p = drive_track::raw_track_points(BEND)[usize::from(JOIN)];
    let (dx, dy, f) = drive_track::transform_track_point(p.x, p.y, p.facing, turn.flags);
    let at = [
        next.x.wrapping_add(i32::from(dx)),
        next.y.wrapping_add(i32::from(dy)),
    ];
    if xy != at || facing != Some(f) {
        return Ok(false);
    }
    let target = coord_cell(next);
    let plain = |(x, y): (i16, i16)| {
        let tile = grid.cell(u16::try_from(x).ok()?, u16::try_from(y).ok()?)?;
        (tile.ground_walkable
            && tile.slope_type == 0
            && !tile.bridge_walkable
            && !tile.has_structural_bridge()
            && tile.tube_index.is_none()
            && !tile.transition
            && track_fresh::track_overlay(Some(terrain), map.overlay_grid.as_ref(), (x, y))
                .is_none())
        .then_some(tile.ground_level)
    };
    let Some(level) = plain(target) else {
        return Ok(false);
    };
    if plain(coord_cell(old)) != Some(level) {
        return Ok(false);
    }
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    let height = ground_pose::query_object_cell_height(&cells, old, false);
    let entry = track_fresh::track_can_enter(
        playfield_bounds,
        placement_depth,
        &substrate.occupancy,
        &substrate.raw_cell_occupation,
        &substrate.entities,
        &substrate.slave_managers,
        interner,
        terrain_objects,
        session,
        debug_tools,
        fog,
        alliances,
        teams,
        houses,
        Some(terrain),
        map.overlay_grid.as_ref(),
        firestorm,
        id,
        rules,
        target,
        d,
        height,
    )?;
    if entry != 0 || !call.accept_chain(&mut state, index as i32) {
        return Ok(false);
    }
    state.install_chain_entry(index as i32, JOIN);
    substrate.latch_foot_68b(id);
    let actor = substrate
        .entities
        .get_mut(id)
        .ok_or("lost merging vehicle")?;
    actor
        .locomotor
        .as_mut()
        .ok_or("lost merging driver")?
        .store_track_progress(family, state);
    set_head(actor, family, Some(next));
    actor.navigation.path_runtime_mut().clear_scold_latch();
    actor.navigation.path_replay_mut().accept(target, 1);
    Simulation::track_apply_occupation(
        substrate,
        &map.path_grid,
        &map.resolved_terrain,
        id,
        family,
        true,
        rules.ares_form(),
    );
    Ok(true)
}

#[cfg(all(test, tests_sim_movement))]
mod tests {
    use super::*;
    #[test]
    fn both_merge_directions_share_the_paid_diagonal_and_heading() {
        for diagonal in [1_u8, 3, 5, 7] {
            let straight = drive_track::turn_track_at(usize::from(diagonal) * 9).unwrap();
            assert_eq!(straight.normal_track, DIAGONAL);
            for d in [diagonal - 1, (diagonal + 1) & 7] {
                let turn = drive_track::turn_track_at(usize::from(diagonal * 8 + d)).unwrap();
                assert_eq!(turn.normal_track, BEND);
                let (dx, dy) = DIRECTION_DELTAS[usize::from(d)];
                let point = |raw: u8, cursor: usize, flags: u8| {
                    let p = drive_track::raw_track_points(raw)[cursor];
                    let (x, y, f) = drive_track::transform_track_point(p.x, p.y, p.facing, flags);
                    (i32::from(x), i32::from(y), f)
                };
                for i in 0..=usize::from(JOIN) {
                    let a = point(DIAGONAL, i, straight.flags);
                    let (x, y, f) = point(BEND, i + 1, turn.flags);
                    assert_eq!(a == (x + 256 * dx, y + 256 * dy, f), i < usize::from(JOIN));
                }
                let handoff = drive_track::raw_track_meta(BEND)
                    .unwrap()
                    .occupation_handoff_point_index;
                assert!(i32::from(handoff) > i32::from(JOIN));
            }
        }
    }
}
