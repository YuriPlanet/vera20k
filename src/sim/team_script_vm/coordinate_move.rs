//! A team's move to its target: `TeamClass::Coordinate_Move` and the
//! leader's quarry threat the script actions ask for.

use crate::sim::team_script_vm::passes::SimTeamAi;
use crate::sim::team_script_vm::passes::TeamRosterVm;
use super::*;
use crate::sim::components::DriveCoord;

/// A team's coordinated move over the world.
pub(crate) trait SimTeamCoordinateMove {
    fn team_coordinate_move(
        &mut self,
        team_id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    );

    fn team_quarry_threat(
        &mut self,
        team_id: u64,
        leader: u64,
        quarry: i32,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
    ) -> Option<crate::sim::combat::TargetKind>;
}

impl SimTeamCoordinateMove for Simulation {
    /// `Coordinate_Move @ 0x006EBAD0`: moves the team to its move target
    /// (falling back to its mission target; nothing without either). Each
    /// live member not yet joined joins or heads for the centre as in
    /// `Regroup`; each live joined member not unloading is near the target
    /// within stray (doubled when flying high), unless it is below ground or
    /// an aircraft aloft off the target's cell while the next action is not
    /// 3: a near member ends its finished Move and idles, a far one is sent
    /// (an `Aggressive=` team's fighting member keeps fighting). The action
    /// finishes when some such member exists and all have arrived with no
    /// destination left, none is unloading, and the team is formed.
    ///
    /// A member whose locomotor still reports moving at its destination
    /// keeps that destination and holds the action. A hovering
    /// `DeployToLand=` Siege Chopper does so natively too: State 2 holds it
    /// with the moving byte set (`0x0054BE09..0x0054BE2F`), and only a
    /// `BalloonHover=` member is let off. Ares bug 895814 reports the stall
    /// in the game.
    ///
    /// `Lagging_Units @ 0x006EBF50` is not consulted: it answers false
    /// unless `+0x7C` is set, which only `0x006EC119` would do, from no
    /// reachable path.
    fn team_coordinate_move(
        &mut self,
        team_id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let vm = self.team_script_vm_mut().vm_mut();
        let Some(team) = vm.teams.focused_team(team_id, true) else {
            return;
        };
        let Some(focus) = team.focus else {
            return;
        };
        let aggressive = team
            .team_type_id
            .and_then(|id| vm.definitions.team_type(id))
            .is_some_and(|definition| definition.aggressive);
        let next_action = script_action_at(
            vm.definitions.script(team.script_id),
            team.cursor.wrapping_add(1),
        )
        .map_or(-1, |action| action.action_id);
        let mut base_stray = team_stray(vm, team_id, rules);
        // The walk reads a copy: a member's join or move can change the list.
        let members = vm.copy_members(team_id);
        // Hoist `focus`'s endpoint coordinate/foundation across members when
        // resolving it cannot stamp the shared cell Dummy (any Entity or an
        // allocated real Cell), invalidating if a mutating action runs.
        let focus_is_cacheable = match focus {
            TeamTarget::Object(_) => true,
            TeamTarget::Cell { x, y } => self
                .resolved_terrain()
                .is_some_and(|terrain| terrain.native_fixed_cell_index(x, y).is_some()),
        };
        let mut cached_focus: Option<Option<(DriveCoord, Option<(i32, i32)>)>> = None;
        let mut hover_memo = None;
        'walk: {
            let mut finished = true;
            let mut found = false;
            // The walk reads the team and the member once, and again only
            // after a call that can change them.
            for (position, &member) in members.iter().enumerate() {
                let vm = self.team_script_vm().vm();
                let Some(team) = vm.teams.get(&team_id) else {
                    break 'walk;
                };
                let blocks_landing = self.entities().flight_attitude(member).blocks_landing();
                let Some((mut entity, mut core, mut mission)) =
                    self.entities().get_with_core_and_mission(member)
                else {
                    continue;
                };
                let mut initiated = team.member_initiated(position, member);
                let mut stray = base_stray;
                if member_awaits_join_up(
                    core.status(),
                    core.health(),
                    initiated,
                    self.object_placement_scope_active(),
                ) {
                    let sent = self.team_member_join_up(team_id, position, member, rules);
                    self.apply_call_follow_ups(rules, frame_effects);
                    cached_focus = None;
                    if sent {
                        finished = false;
                    }
                    let Some(joined) = self.entities().get_with_core_and_mission(member) else {
                        continue;
                    };
                    (entity, core, mission) = joined;
                    initiated = team_member_initiated(
                        self.team_script_vm().vm(),
                        team_id,
                        position,
                        member,
                    );
                    base_stray = team_stray(self.team_script_vm().vm(), team_id, rules);
                    stray = base_stray;
                }
                let status = core.status();
                let unload = MissionType::Unload as i32;
                let unloading = mission.effective().raw() == unload
                    || mission.queued().raw() == unload;
                if unloading {
                    finished = false;
                }
                if unloading
                    || !member_is_live_joined(
                        entity,
                        status,
                        core.health(),
                        initiated,
                        self.object_placement_scope_active(),
                    )
                {
                    continue;
                }
                let terrain = self.resolved_terrain();
                if crate::sim::movement::air_movement::is_high_flying(
                    entity,
                    status,
                    terrain,
                    Some((rules, self.interner())),
                ) {
                    stray = stray.wrapping_mul(2);
                }
                found = true;
                let aircraft = entity.category().is_aircraft();
                let distance = if focus_is_cacheable {
                    let endpoint = *cached_focus.get_or_insert_with(|| {
                        self.resolve_target_distance_endpoint(terrain, focus.target_kind())
                    });
                    match endpoint {
                        Some((to, foundation)) => {
                            let from = object_get_coords(entity, status.on_bridge(), terrain);
                            crate::util::native_x87::object_distance(
                                [from.x, from.y, from.z],
                                [to.x, to.y, to.z],
                                foundation,
                            )
                        }
                        None => 0,
                    }
                } else {
                    team_member_distance(
                        self.entities(),
                        self.voxel_anims(),
                        self.terrain_objects(),
                        terrain,
                        entity,
                        Some(focus),
                    )
                };
                let mut near = distance <= stray;
                if near
                    && crate::sim::movement::air_movement::current_fly_height(
                        entity,
                        status.on_bridge(),
                        terrain,
                    ) < 0
                    && next_action != 3
                {
                    near = false;
                }
                if near && aircraft && position_world_coord(&entity.position).z > 0 {
                    //6EBD25..6EBD33: GetCoords+48 -> one Map565730 lookup.
                    let same_cell = self.resolved_terrain().map_or_else(
                        || {
                            NavTargetRef::cell(entity.position.rx(), entity.position.ry())
                                .same_pointer(focus.target_kind().into(), None)
                        },
                        |terrain| {
                            let cells = NativeCellQuery::canonical(terrain);
                            let coord =
                                object_get_coords(entity, status.on_bridge(), Some(terrain));
                            let current = cells.lookup_world(coord.x, coord.y);
                            focus.target_kind().cell_identity(terrain) == Some(current)
                        },
                    );
                    if !same_cell && next_action != 3 {
                        near = false;
                    }
                }
                if near {
                    if mission.effective() == MissionId::from_known(MissionType::Move) {
                        let still_moving = entity.navigation.nav_com().is_some_and(|nav| {
                            team_member_distance(
                                self.entities(),
                                self.voxel_anims(),
                                self.terrain_objects(),
                                self.resolved_terrain(),
                                entity,
                                Some(nav_target(nav)),
                            ) > rules.general.close_enough
                                || crate::sim::movement::motion_query::is_moving(
                                    entity, blocks_landing,
                                ) == Some(true)
                        });
                        if !still_moving && core.attack_target().target().is_none() {
                            self.team_member_set_destination(member, None, rules);
                            self.apply_call_follow_ups(rules, frame_effects);
                            crate::sim::world::enter_idle_mode(
                                self,
                                member,
                                rules,
                                registry,
                                frame_effects,
                            );
                            cached_focus = None;
                            let Some(idle) = self.entities().get(member) else {
                                continue;
                            };
                            entity = idle;
                        }
                    }
                } else {
                    if aggressive && core.attack_target().target().is_some() {
                        if !entity.tesla_charger_active() {
                            continue;
                        }
                        //6EBDF3..6EBE0D recalls an automatic coil charger: the
                        //class setter clears its target before Move/Commence.
                        self.team_member_clear_target(member, rules);
                        self.apply_call_follow_ups(rules, frame_effects);
                        cached_focus = None;
                        let Some((recalled, _, new_mission)) =
                            self.entities().get_with_core_and_mission(member)
                        else {
                            continue;
                        };
                        entity = recalled;
                        mission = new_mission;
                    }
                    if mission.effective() != MissionId::from_known(MissionType::Move) {
                        self.team_member_queue_mission(member, MissionType::Move, rules);
                        self.team_member_commence(member, rules);
                        cached_focus = None;
                        let Some(moving) = self.entities().get(member) else {
                            continue;
                        };
                        entity = moving;
                    }
                    if entity.navigation.nav_com().is_none() {
                        self.team_member_set_destination(member, Some(focus), rules);
                        self.apply_call_follow_ups(rules, frame_effects);
                        cached_focus = None;
                        let Some(sent) = self.entities().get(member) else {
                            continue;
                        };
                        entity = sent;
                    }
                    let balloon_hover =
                        balloon_hovers(&mut hover_memo, self.interner(), entity.type_ref(), rules);
                    let resend = entity.navigation.nav_com().is_some_and(|nav| {
                        !nav.same_pointer(focus.target_kind().into(), self.resolved_terrain())
                            && (balloon_hover
                                || (aircraft
                                    && self.resolved_terrain().map_or_else(
                                        || {
                                            nav.same_pointer(
                                                NavTargetRef::cell(
                                                    entity.position.rx(),
                                                    entity.position.ry(),
                                                ),
                                                None,
                                            )
                                        },
                                        |terrain| {
                                            //6EBE92: Object+1BC performs two lookups.
                                            let cells = NativeCellQuery::canonical(terrain);
                                            let current =
                                            crate::sim::movement::ground_pose::query_object_cell(
                                                &cells,
                                                position_world_coord(&entity.position),
                                            );
                                        crate::sim::combat::TargetKind::from(nav)
                                            .cell_identity(terrain)
                                            == Some(current)
                                    },
                                )))
                    }) || (entity.navigation.nav_com().is_none() && balloon_hover);
                    finished = false;
                    if resend {
                        self.team_member_set_destination(member, Some(focus), rules);
                        self.apply_call_follow_ups(rules, frame_effects);
                        cached_focus = None;
                        let Some(resent) = self.entities().get(member) else {
                            continue;
                        };
                        entity = resent;
                    }
                }
                let nav = entity.navigation.nav_com();
                //6EBEC1 repeats Object+1BC after the destination setter, even
                //with a NULL NavCom; its ordered Dummy lookups still take effect.
                let aircraft_on_it = aircraft
                    && self.resolved_terrain().map_or_else(
                        || {
                            nav.is_some_and(|nav| {
                                nav.same_pointer(
                                    NavTargetRef::cell(entity.position.rx(), entity.position.ry()),
                                    None,
                                )
                            })
                        },
                        |terrain| {
                            let cells = NativeCellQuery::canonical(terrain);
                            let current = crate::sim::movement::ground_pose::query_object_cell(
                                &cells,
                                position_world_coord(&entity.position),
                            );
                            nav.is_some_and(|nav| {
                                crate::sim::combat::TargetKind::from(nav).cell_identity(terrain)
                                    == Some(current)
                            })
                        },
                    );
                if nav.is_some() {
                    let balloon_hover =
                        balloon_hovers(&mut hover_memo, self.interner(), entity.type_ref(), rules);
                    if !aircraft_on_it && !(balloon_hover && distance < stray) {
                        finished = false;
                    }
                }
            }
            if found
                && finished
                && let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id)
                && team.formed
            {
                team.advance_pending = true;
            }
        }
        self.team_script_vm_mut()
            .vm_mut()
            .restore_member_ids(members);
    }

    /// The leader's `Greatest_Threat` (vt+0x3C4) for a script argument's
    /// quarry, as actions 0 and 57 call it (`0x006ED120..0x006ED15E`,
    /// `0x006F0210..0x006F0253`), around a copy of the leader's Location
    /// with [`team_quarry_mission`].
    fn team_quarry_threat(
        &mut self,
        team_id: u64,
        leader: u64,
        quarry: i32,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
    ) -> Option<crate::sim::combat::TargetKind> {
        let mission = team_quarry_mission(self.team_script_vm().vm(), team_id, quarry);
        self.direct_greatest_threat(rules, registry, leader, mission)
    }
}

/// Whether `type_ref`'s type has `BalloonHover=`. `memo` keeps the last
/// type asked: the move walk asks twice for a member it sends on, and the
/// members of a team mostly share a type.
fn balloon_hovers(
    memo: &mut Option<(InternedId, bool)>,
    interner: &StringInterner,
    type_ref: InternedId,
    rules: &RuleSet,
) -> bool {
    if let Some((asked, hovers)) = *memo
        && asked == type_ref
    {
        return hovers;
    }
    let hovers = interner
        .object_type(type_ref, rules)
        .is_some_and(|object| object.balloon_hover);
    *memo = Some((type_ref, hovers));
    hovers
}

/// What [`Simulation::team_quarry_threat`] asks for: `Quarry_To_Threat`'s mask
/// of `quarry` and the team's TeamType's `OnlyTargetHouseEnemy=`
/// (`+0xF7`).
pub(in crate::sim::team_script_vm) fn team_quarry_mission(
    teams: &TeamScriptVm,
    team_id: u64,
    quarry: i32,
) -> ScanMission {
    let vm = teams;
    let only_target_house_enemy = vm
        .teams
        .get(&team_id)
        .and_then(|team| team.team_type_id)
        .and_then(|id| vm.definitions.team_type_ini(id))
        .is_some_and(|metadata| metadata.only_target_house_enemy);
    ScanMission::Quarry {
        mask: quarry_mask(quarry),
        only_target_house_enemy,
    }
}

/// The Phobos attack counterpart of [`team_quarry_mission`]: its own keep
/// order, target type or `[AITargetTypes]` filter and leader-wide agent mode.
/// `OnlyTargetHouseEnemy=` resolves to the leader house's current enemy; with
/// no enemy the filter is off, as in Phobos (`EnemyHouseIndex >= 0`).
pub fn team_phobos_attack_mission(
    teams: &TeamScriptVm,
    team_id: u64,
    target: Option<crate::sim::combat::PhobosTargetType>,
    list: Option<usize>,
    order: crate::sim::combat::ThreatOrder,
    agent_mode: bool,
    leader_owner: crate::sim::intern::InternedId,
    houses: &crate::sim::houses::Houses,
) -> ScanMission {
    let enabled = teams
        .teams
        .get(&team_id)
        .and_then(|team| team.team_type_id)
        .and_then(|id| teams.definitions.team_type_ini(id))
        .is_some_and(|metadata| metadata.only_target_house_enemy);
    // Phobos `Mission_Attack` 185–190: a house-wide force overrides the
    // TeamType flag for every Phobos attack action.
    let force = houses.get(&leader_owner).and_then(|house| {
        house
            .force_only_target_house_enemy_mode()
            .map(|_| house.force_only_target_house_enemy())
    });
    let enabled = force.unwrap_or(enabled);
    let only_target_house_enemy = enabled
        .then(|| {
            houses
                .get(&leader_owner)
                .and_then(|house| house.enemy_house())
        })
        .flatten();
    ScanMission::PhobosAttack {
        target,
        list,
        only_target_house_enemy,
        order,
        agent_mode,
    }
}

/// Phobos `Mission.Move.cpp` 185–190: the TeamType's
/// `OnlyTargetHouseEnemy=` and the house-wide 14004 force choose the first
/// unit's `EnemyHouseIndex`. The force itself is read from the team owner,
/// while the enemy index is read from the first unit, as native does.
pub(in crate::sim::team_script_vm) fn team_phobos_move_mission(
    teams: &TeamScriptVm,
    team_id: u64,
    target: Option<crate::sim::combat::PhobosTargetType>,
    list: Option<usize>,
    order: crate::sim::combat::ThreatOrder,
    pick_allies: bool,
    first_unit_owner: Option<crate::sim::intern::InternedId>,
    houses: &crate::sim::houses::Houses,
) -> ScanMission {
    let enabled = teams
        .teams
        .get(&team_id)
        .and_then(|team| team.team_type_id)
        .and_then(|id| teams.definitions.team_type_ini(id))
        .is_some_and(|metadata| metadata.only_target_house_enemy);
    let force = teams
        .teams
        .get(&team_id)
        .and_then(|team| houses.get(&team.owner))
        .and_then(|house| {
            house
                .force_only_target_house_enemy_mode()
                .map(|_| house.force_only_target_house_enemy())
        });
    let enabled = force.unwrap_or(enabled);
    let only_target_house_enemy = (!pick_allies && enabled)
        .then(|| {
            first_unit_owner
                .and_then(|owner| houses.get(&owner))
                .and_then(|house| house.enemy_house())
        })
        .flatten();
    ScanMission::PhobosMove {
        target,
        list,
        only_target_house_enemy,
        order,
        pick_allies,
    }
}
