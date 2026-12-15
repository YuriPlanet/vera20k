//! A team's mission target: `TeamClass::Assign_Mission_Target`, the
//! fire-once completion and `Scan_Limit`.

use super::*;

/// `Assign_Mission_Target @ 0x006E9050`: a changed mission target
/// releases the members that aimed or moved at the old one (Guard, then
/// their destination and target cleared); the move target follows the
/// mission target unless it had moved off it; a cell target off the
/// playfield (`0x00578540`) sets leaving-map and clears every member's
/// destination, one on it clears leaving-map.
/// Sim-scale deviation (notes wait for the world caller): the members'
/// setters apply in member order when the world caller's call returns,
/// after the team's own writes; each later member's preflight answers
/// before the earlier members' setters ran.
pub fn team_assign_mission_target(
    playfield_bounds_owner: Option<PlayfieldBounds>,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    miners: &crate::sim::miner::MinerStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    teams: &mut TeamScriptVm,
    houses: &Houses,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    team_id: u64,
    target: Option<TeamTarget>,
    rules: &RuleSet,
) {
    let Some(team) = teams.teams.get(&team_id) else {
        return;
    };
    let old = team.mission_target;
    // A non-cell reassignment to the exact target already held as both mission
    // target and focus changes neither member orders nor team state.
    if !matches!(target, Some(TeamTarget::Cell { .. })) && old == target && team.focus == target {
        return;
    }
    let release_old = old.filter(|old| {
        !target.is_some_and(|new| {
            NavTargetRef::from(old.target_kind())
                .same_pointer(new.target_kind().into(), resolved_terrain)
        })
    });
    let mut members = if release_old.is_some() {
        Some(teams.copy_members(team_id))
    } else {
        None
    };
    'walk: {
        if let (Some(old), Some(members_slice)) = (release_old, members.as_deref()) {
            for &member in members_slice {
                let Some(entity) = entities.get(member) else {
                    continue;
                };
                let aimed = entities.attack_target_of(member).is_some_and(|attack| {
                    NavTargetRef::from(attack)
                        .same_pointer(old.target_kind().into(), resolved_terrain)
                });
                let moving = entity.navigation.nav_com().is_some_and(|nav| {
                    nav.same_pointer(old.target_kind().into(), resolved_terrain)
                });
                if aimed || moving {
                    team_member_queue_mission(
                        occupancy,
                        &mut *entities,
                        miners,
                        interner,
                        houses,
                        resolved_terrain,
                        session.binary_frame(),
                        member,
                        MissionType::Guard,
                        rules,
                    );
                    if moving {
                        team_member_set_destination(
                            &*entities,
                            &mut *call_follow_ups,
                            voxel_anims,
                            interner,
                            terrain_objects,
                            session,
                            alliances,
                            houses,
                            resolved_terrain,
                            overlays,
                            member,
                            None,
                            rules,
                        );
                    }
                    if aimed {
                        team_member_clear_target(
                            &*entities,
                            &mut *call_follow_ups,
                            voxel_anims,
                            interner,
                            terrain_objects,
                            session,
                            alliances,
                            houses,
                            resolved_terrain,
                            overlays,
                            member,
                            rules,
                        );
                    }
                }
            }
        }
        let playfield_bounds = playfield_bounds_owner;
        let Some(team) = teams.teams.get_mut(&team_id) else {
            break 'walk;
        };
        if team.focus.is_none()
            || team
                .focus
                .zip(team.mission_target)
                .is_some_and(|(focus, old)| {
                    NavTargetRef::from(focus.target_kind())
                        .same_pointer(old.target_kind().into(), resolved_terrain)
                })
        {
            team.focus = target;
        }
        team.mission_target = target;
        if let Some(cell @ TeamTarget::Cell { x, y }) = target {
            let in_playfield = resolved_terrain.map_or_else(
                || {
                    crate::sim::cell_rect::cell_is_in_playfield_height_aware(
                        (i32::from(x), i32::from(y)),
                        playfield_bounds,
                        None,
                    )
                },
                |terrain| {
                    let cells = NativeCellQuery::canonical(terrain);
                    crate::sim::cell_rect::retained_cell_is_in_playfield(
                        cell.target_kind()
                            .cell_identity(terrain)
                            .expect("a Cell target has a Cell identity"),
                        playfield_bounds,
                        &cells,
                    )
                },
            );
            team.leaving_map = !in_playfield;
            // On the playfield the byte stays clear until an infantry
            // member's next turn there sets it again. No member is woken for
            // that: a pure post-movement plan carries the write
            // (`parallel_fire::PostTurnPlan::PureInfantry`), and a sleeping
            // infantryman's counted visit makes it (`world::idle_sleep`).
            if !in_playfield {
                let members_slice = members.get_or_insert_with(|| teams.copy_members(team_id));
                for &member in members_slice.iter() {
                    team_member_set_destination(
                        &*entities,
                        &mut *call_follow_ups,
                        voxel_anims,
                        interner,
                        terrain_objects,
                        session,
                        alliances,
                        houses,
                        resolved_terrain,
                        overlays,
                        member,
                        None,
                        rules,
                    );
                }
            }
        }
    }
    if let Some(members) = members {
        teams.restore_member_ids(members);
    }
}

/// FireAt's FireOnce team branch (`0x006FF905..0x006FF91C`): release
/// the team's mission target through `Assign_Mission_Target @ 0x006E9050`,
/// then mark its script action complete (`+0x80`). The cursor advances
/// at the next ordinary Team AI visit, not during the shot. Membership,
/// focus, member orders and the pending flag retain their existing owners.
/// Native execution: `tools/projectile_oracle/fire_once.py`.
pub(crate) fn team_fire_once_complete(
    playfield_bounds: Option<PlayfieldBounds>,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    miners: &crate::sim::miner::MinerStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    teams: &mut TeamScriptVm,
    houses: &Houses,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    firer: u64,
    rules: &RuleSet,
) {
    let Some(team_id) = teams.member_team.get(&firer).copied() else {
        return;
    };
    team_assign_mission_target(
        playfield_bounds,
        occupancy,
        entities,
        miners,
        call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        teams,
        houses,
        terrain,
        overlays,
        team_id,
        None,
        rules,
    );
    // Sim-scale deviation (notes wait for the world caller): FireAt rereads
    // Foot+0x5D4 after the member setters return, here before their notes
    // apply.
    let vm = &mut *teams;
    if let Some(team_id) = vm.member_team.get(&firer)
        && let Some(team) = vm.teams.get_mut(team_id)
    {
        team.advance_pending = true;
    }
}

/// `TeamClass::Scan_Limit @ 0x006EC3A0`, from a Drive or Ship member's
/// path tail (`0x004B2EB6`) when it stopped holding a target it cannot
/// fire at: the team drops its mission target, and each member, in list
/// order, its target (`vt+0x3C8`), then sets that member's Foot scan-limit
/// byte (`+0x688`, `0x006EC3BD`). A refused class target assignment does
/// not suppress the following latch write.
/// Sim-scale deviation (notes wait for the world caller): the members'
/// Target setters apply after every latch write, in member order.
pub(crate) fn team_scan_limit(
    playfield_bounds: Option<PlayfieldBounds>,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    miners: &crate::sim::miner::MinerStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    teams: &mut TeamScriptVm,
    houses: &Houses,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    team_id: u64,
    rules: &RuleSet,
) {
    team_assign_mission_target(
        playfield_bounds,
        occupancy,
        entities,
        miners,
        call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        teams,
        houses,
        terrain,
        overlays,
        team_id,
        None,
        rules,
    );
    let members = teams.copy_members(team_id);
    for &member in &members {
        team_member_clear_target(
            &*entities,
            &mut *call_follow_ups,
            voxel_anims,
            interner,
            terrain_objects,
            session,
            alliances,
            houses,
            terrain,
            overlays,
            member,
            rules,
        );
        crate::sim::teams::team_member_stopped_cannot_fire(entities, member);
    }
    teams.restore_member_ids(members);
}
