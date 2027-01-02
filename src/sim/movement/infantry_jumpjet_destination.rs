//! InfantryClass::Set_Destination's choice between a Jumpjet and a walking
//! controller. The Foot keeps both complete locomotors through IPiggyback.

use super::foot_path::{chebyshev, coord_cell};
use super::{air_movement, ground_pose, motion_query};
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::locomotor_type::{LocomotorKind, MovementZone};
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::cell_rect::cell_is_in_playfield_height_aware_in_query;
use crate::sim::components::NavTargetRef;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::foot_coordinate::foot_navigation_coordinate;
use crate::sim::movement::foot_path::estimate_zone_cost_in_query;
use crate::sim::movement::locomotor_owner::try_end_piggyback;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::pathfinding::zone::ZoneGrid;
use crate::sim::pathfinding::zone::ZoneQueryCell;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::map_size_diamond;
use crate::sim::world::owner_is_human;

/// Infantry 0x0051AD17..0x0051B1CA, after the Enter radio arm and before
/// the Foot setter. None passes a null destination to the Foot.
pub(super) fn prepare_jumpjet_infantry_destination(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    miners: &crate::sim::miner::MinerStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    teams: &dyn TeamRoster,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    requested: NavTargetRef,
    hover_attack: bool,
    rules: &RuleSet,
) -> Result<Option<NavTargetRef>, String> {
    let blocks_landing = entities.flight_attitude(id).blocks_landing();
    let actor = entities.get(id).ok_or("missing infantry")?;
    let loco = actor
        .locomotor
        .as_ref()
        .ok_or("missing infantry locomotor")?;
    let kind = loco.active_kind();
    if motion_query::is_moving(actor, blocks_landing) == Some(true) {
        if kind != LocomotorKind::Walk {
            return Ok(Some(requested));
        }
        // 51ADBE..51AE57: the new order goes on the front. For this
        // call use GetOccupiedCellClass2 (5F6A10), or NULL on a bridge.
        let entity = entities.get_mut(id).unwrap();
        let note = entity.note_names();
        entity.navigation.prepend_nav_list(requested, note);
        let here = coord_cell(foot_navigation_coordinate(
            &*entities,
            resolved_terrain,
            id,
        )?);
        let terrain = resolved_terrain.ok_or("Walk order needs map cells")?;
        let cells = NativeCellQuery::canonical(terrain);
        let cell = cells.lookup(here);
        let (x, y) = cells.coord(cell);
        return Ok((cells.flags(cell) & 0x100 == 0).then(|| NavTargetRef::cell(x as u16, y as u16)));
    }

    // A fresh Walk cannot end a piggyback. HoverAttack (51AFB5) always
    // flies even when the grounded-distance query would choose walking.
    let fly = if hover_attack {
        true
    } else if kind == LocomotorKind::Jumpjet || loco.piggyback().is_some() {
        infantry_should_use_jumpjet(
            playfield_bounds,
            playfield_size_height,
            &*entities,
            voxel_anims,
            interner,
            terrain_objects,
            session,
            teams,
            houses,
            zone_grid,
            resolved_terrain,
            id,
            requested,
            rules,
        )?
    } else {
        return Ok(Some(requested));
    };
    if kind == LocomotorKind::Jumpjet && !fly {
        try_end_piggyback(
            occupancy,
            entities,
            miners,
            call_follow_ups,
            interner,
            houses,
            resolved_terrain,
            session.binary_frame(),
            id,
            rules,
        );
        let frame = session.binary_frame();
        if let Some(loco) = entities.get_mut(id).and_then(|e| e.locomotor.as_mut()) {
            loco.begin_piggyback(LocomotorKind::Walk, frame);
        }
    } else if kind != LocomotorKind::Jumpjet && fly {
        try_end_piggyback(
            occupancy,
            entities,
            miners,
            call_follow_ups,
            interner,
            houses,
            resolved_terrain,
            session.binary_frame(),
            id,
            rules,
        );
    }
    Ok(Some(requested))
}

/// InfantryClass::ShouldUseJumpjetForDestination (0x005221D0).
/// HouseClass::IonSensitivesShouldBeOffline (0x0053A130) returns false.
fn infantry_should_use_jumpjet(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    teams: &dyn TeamRoster,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    requested: NavTargetRef,
    rules: &RuleSet,
) -> Result<bool, String> {
    let (actor, status) = entities
        .get_with_status(id)
        .ok_or("missing JumpJet infantry")?;
    let terrain = resolved_terrain.ok_or("JumpJet walk decision needs map cells")?;
    let cells = NativeCellQuery::canonical(terrain);
    let to = ground_pose::target_get_coords(
        requested.into(),
        entities,
        voxel_anims,
        terrain_objects,
        Some(&cells),
    )
    .ok_or("JumpJet infantry destination has no coordinates")?;
    let from = coord_cell(foot_navigation_coordinate(entities, resolved_terrain, id)?);
    let to = coord_cell(to);
    if air_movement::current_fly_height(actor, status.on_bridge(), Some(terrain)) > 0 {
        return Ok(true);
    }
    if owner_is_human(session, houses, actor.owner())
        && cells.is_near_tube_northwest(cells.lookup(from))
    {
        return Ok(false);
    }
    let bounds = playfield_bounds.ok_or("JumpJet walk decision needs playfield bounds")?;
    let size = map_size_diamond(playfield_bounds, playfield_size_height)
        .ok_or("JumpJet walk decision needs map size")?;
    let zones = zone_grid.ok_or("JumpJet walk decision needs movement zones")?;
    let goal_deck = cells.flags(cells.lookup(to)) & 0x100 != 0;
    let reachable = zones
        .can_reach_native(
            &cells,
            ZoneQueryCell::Copied(from),
            ZoneQueryCell::Copied(to),
            MovementZone::Infantry,
            status.on_bridge(),
            goal_deck,
            false,
            bounds,
            size,
        )
        .ok_or("JumpJet walk decision needs native Infantry zone")?;
    if !reachable {
        return Ok(true);
    }
    let distance = chebyshev(from, to);
    if distance <= 1 {
        return Ok(false);
    }
    let in_playfield = |(x, y): (i16, i16)| {
        cell_is_in_playfield_height_aware_in_query(
            (i32::from(x), i32::from(y)),
            Some(bounds),
            Some(terrain),
            Some(&cells),
        )
    };
    if distance >= 4 || !in_playfield(from) || !in_playfield(to) {
        return Ok(true);
    }
    Ok(estimate_zone_cost_in_query(
        playfield_bounds,
        entities,
        interner,
        teams,
        houses,
        zone_grid,
        resolved_terrain,
        id,
        ZoneQueryCell::Copied(from),
        ZoneQueryCell::Copied(to),
        status.on_bridge(),
        goal_deck,
        rules,
        Some(MovementZone::Infantry),
    )? > 7)
}
