//! Transport actions 8, 9 and 43: unload, deploy and wait until loaded.

use super::*;

impl Simulation {
    /// Script action 43 (`0x006E9C22..0x006E9C5C`, inline), wait until
    /// fully loaded: the action is finished once no member's type has
    /// `Passengers=` above its passenger count (`+0x114`), also with no
    /// member (`0x006E953E`); it reads no other member state. The two retail
    /// Ivan teams (an HTK and three Crazy Ivans) never fill its five seats,
    /// so they wait here for good.
    pub(super) fn team_action_wait_until_loaded(
        interner: &StringInterner,
        substrate: &ObjectSubstrate,
        team_script_vm: &mut TeamScriptVm,
        team_id: u64,
        rules: &RuleSet,
    ) {
        let Some(team) = team_script_vm.teams.get(&team_id) else {
            return;
        };
        let loading = team.members().any(|member| {
            substrate.entities.get(member).is_some_and(|entity| {
                interner
                    .object_type(entity.type_ref(), rules)
                    .is_some_and(|object| {
                        i64::from(object.passengers)
                            > i64::from(entity.passenger_role().passenger_count())
                    })
            })
        });
        if !loading && let Some(team) = team_script_vm.teams.get_mut(&team_id) {
            team.advance_pending = true;
        }
    }

    /// Script action 8 (`0x006EF110`, `first` unread), unload. Each member
    /// joins up as in `Regroup` (`0x006EF13B..0x006EF1ED`); each live joined
    /// one carrying a passenger (`+0x118`) keeps the action waiting, and
    /// unless a building stands in the cell holding its GetCoords
    /// (`Look_up_building_in_cell @ 0x0047C520`) or its mission (`vt+0x184`)
    /// is Unload, drops its destination and target and queues Unload
    /// (`0x006EF23A..0x006EF2A2`); each passenger it lets out rejoins the
    /// team (`0x0073DC19`, [`crate::sim::transport_unload`]). Once none
    /// carries one, each member, in list order (`0x006EF2BD..0x006EF43F`), is
    /// a transport when its type's `Passengers=` is above 0 (and, with
    /// [`team_air_transports`], it is an aircraft), another member when
    /// that is 0 (or it is not an aircraft there), else neither:
    /// - a transport of a `TransportsReturnOnUnload=` TeamType leaves the
    ///   team (`Remove_Member(member, -1, 0)`), drops its target, heads for
    ///   its ArchiveTarget on Move (commencing at once when ready) and drops
    ///   the archive;
    /// - otherwise `argument` decides who leaves the team, dropping target
    ///   and destination: 1 the other members, 2 the transports, 3 both, any
    ///   other value none.
    ///
    /// The action is then finished.
    pub(super) fn team_action_unload(
        &mut self,
        team_id: u64,
        argument: i32,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        if !self.team_script_vm.vm().teams.contains_key(&team_id) {
            return;
        }
        // The walk reads a copy: a member's join or move can change the list.
        let members = self.team_script_vm.vm_mut().copy_members(team_id);
        'walk: {
            let mut unloaded = true;
            for (position, &member) in members.iter().enumerate() {
                team_member_join_up(
                    &self.substrate.occupancy,
                    &mut self.substrate.entities,
                    &self.substrate.miners,
                    &mut self.substrate.call_follow_ups,
                    &self.substrate.voxel_anims,
                    &self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.object_placement_scope,
                    &self.house_alliances,
                    self.team_script_vm.vm_mut(),
                    &self.houses,
                    &self.map,
                    team_id,
                    position,
                    member,
                    rules,
                );
                self.apply_call_follow_ups(rules, frame_effects);
                let Some(entity) = self.substrate.entities.get(member) else {
                    continue;
                };
                if !member_is_live_joined(
                    entity,
                    team_member_initiated(self.team_script_vm.vm(), team_id, position, member),
                    self.object_placement_scope_active(),
                ) || entity.passenger_role().passenger_count() == 0
                {
                    continue;
                }
                unloaded = false;
                let coords = object_get_coords(entity, self.map.resolved_terrain.as_ref());
                let on_building = self
                    .substrate
                    .occupancy
                    .first_building_on_layer(
                        (coords.x / 256) as u16,
                        (coords.y / 256) as u16,
                        MovementLayer::Ground,
                    )
                    .is_some();
                if on_building
                    || entity.mission.effective() == MissionId::from_known(MissionType::Unload)
                {
                    continue;
                }
                team_member_set_destination(
                    &self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &self.substrate.voxel_anims,
                    &self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.house_alliances,
                    &self.houses,
                    self.map.resolved_terrain.as_ref(),
                    self.map.overlay_grid.as_ref(),
                    member,
                    None,
                    rules,
                );
                self.apply_call_follow_ups(rules, frame_effects);
                team_member_clear_target(
                    &self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &self.substrate.voxel_anims,
                    &self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.house_alliances,
                    &self.houses,
                    self.map.resolved_terrain.as_ref(),
                    self.map.overlay_grid.as_ref(),
                    member,
                    rules,
                );
                self.apply_call_follow_ups(rules, frame_effects);
                team_member_queue_mission(
                    &self.substrate.occupancy,
                    &mut self.substrate.entities,
                    &self.substrate.miners,
                    &self.interner,
                    &self.houses,
                    self.map.resolved_terrain.as_ref(),
                    self.session.binary_frame(),
                    member,
                    MissionType::Unload,
                    rules,
                );
            }
            if !unloaded {
                break 'walk;
            }
            let transport_class =
                team_air_transports(&self.interner, self.team_script_vm.vm(), team_id, rules)
                    .then_some(EntityCategory::Aircraft);
            let vm = self.team_script_vm.vm();
            let returns = vm
                .teams
                .get(&team_id)
                .is_some_and(|team| vm.transports_return_on_unload(team));
            for &member in &members {
                let Some(entity) = self.substrate.entities.get(member) else {
                    continue;
                };
                let passengers = self
                    .object_type(entity.type_ref(), rules)
                    .map_or(0, |object| object.passengers);
                let transport = passengers != 0
                    && transport_class.is_none_or(|class| entity.category() == class);
                if transport && passengers < 0 {
                    continue;
                }
                if transport && returns {
                    team_remove_member(
                        self.object_placement_scope_depth(),
                        &mut self.substrate.entities,
                        &mut self.substrate.call_follow_ups,
                        &self.session,
                        self.team_script_vm.vm_mut(),
                        &self.houses,
                        &mut self.trigger_runtime,
                        team_id,
                        member,
                        false,
                    );
                    self.apply_call_follow_ups(rules, frame_effects);
                    team_member_clear_target(
                        &self.substrate.entities,
                        &mut self.substrate.call_follow_ups,
                        &self.substrate.voxel_anims,
                        &self.interner,
                        &self.terrain_objects,
                        &self.session,
                        &self.house_alliances,
                        &self.houses,
                        self.map.resolved_terrain.as_ref(),
                        self.map.overlay_grid.as_ref(),
                        member,
                        rules,
                    );
                    self.apply_call_follow_ups(rules, frame_effects);
                    let archive = self
                        .substrate
                        .entities
                        .get(member)
                        .and_then(GameEntity::archive_target)
                        .map(TeamTarget::from);
                    team_member_set_destination(
                        &self.substrate.entities,
                        &mut self.substrate.call_follow_ups,
                        &self.substrate.voxel_anims,
                        &self.interner,
                        &self.terrain_objects,
                        &self.session,
                        &self.house_alliances,
                        &self.houses,
                        self.map.resolved_terrain.as_ref(),
                        self.map.overlay_grid.as_ref(),
                        member,
                        archive,
                        rules,
                    );
                    self.apply_call_follow_ups(rules, frame_effects);
                    team_member_queue_mission(
                        &self.substrate.occupancy,
                        &mut self.substrate.entities,
                        &self.substrate.miners,
                        &self.interner,
                        &self.houses,
                        self.map.resolved_terrain.as_ref(),
                        self.session.binary_frame(),
                        member,
                        MissionType::Move,
                        rules,
                    );
                    team_member_commence(
                        &mut self.substrate,
                        &self.interner,
                        &self.houses,
                        self.map.resolved_terrain.as_ref(),
                        self.session.binary_frame(),
                        member,
                        rules,
                    );
                    self.substrate.team_member_clear_archive_target(member);
                } else if (transport && matches!(argument, 2 | 3))
                    || (!transport && matches!(argument, 1 | 3))
                {
                    team_remove_member(
                        self.object_placement_scope_depth(),
                        &mut self.substrate.entities,
                        &mut self.substrate.call_follow_ups,
                        &self.session,
                        self.team_script_vm.vm_mut(),
                        &self.houses,
                        &mut self.trigger_runtime,
                        team_id,
                        member,
                        false,
                    );
                    self.apply_call_follow_ups(rules, frame_effects);
                    team_member_clear_target(
                        &self.substrate.entities,
                        &mut self.substrate.call_follow_ups,
                        &self.substrate.voxel_anims,
                        &self.interner,
                        &self.terrain_objects,
                        &self.session,
                        &self.house_alliances,
                        &self.houses,
                        self.map.resolved_terrain.as_ref(),
                        self.map.overlay_grid.as_ref(),
                        member,
                        rules,
                    );
                    self.apply_call_follow_ups(rules, frame_effects);
                    team_member_set_destination(
                        &self.substrate.entities,
                        &mut self.substrate.call_follow_ups,
                        &self.substrate.voxel_anims,
                        &self.interner,
                        &self.terrain_objects,
                        &self.session,
                        &self.house_alliances,
                        &self.houses,
                        self.map.resolved_terrain.as_ref(),
                        self.map.overlay_grid.as_ref(),
                        member,
                        None,
                        rules,
                    );
                    self.apply_call_follow_ups(rules, frame_effects);
                }
            }
            if let Some(team) = self.team_script_vm.vm_mut().teams.get_mut(&team_id) {
                team.advance_pending = true;
            }
        }
        self.team_script_vm.vm_mut().restore_member_ids(members);
    }

    /// Script action 9 (`TeamClass::Script_Deploy @ 0x006ED4D0`, `first`
    /// unread), deploy. Each member joins up as in `Regroup`
    /// (`0x006ED4EF..0x006ED5A1`); then each live joined one (or aircraft):
    /// - a unit whose type `DeploysInto=` a building (`+0x404`) keeps the
    ///   action waiting (`0x006ED667`). Unless its mission (`vt+0x184`) is
    ///   Unload, it is lifted out of its cell (Mark(UP)) and the building is
    ///   asked whether it may stand with its origin at the unit's own cell
    ///   (`vt+0x1B8`, no (-1, -1) as Deploy and TryToDeploy take), for no
    ///   house (`BuildingTypeClass::CanPlaceAt`, `vt+0xA8`, `0x006ED6B3`).
    ///   If not, the site is cleared for the unit's house
    ///   (`Flush_For_Placement @ 0x0045EE70`, `0x006ED6E0`) and the unit is
    ///   put back; if so, it is put back, drops its destination and target
    ///   and queues Unload (`0x006ED6F3..0x006ED73A`), whose Mission_Unload
    ///   deploys it ([`crate::sim::mcv_deploy`]).
    /// - otherwise a unit of an `IsSimpleDeployer=` type (`+0xE13`) or an
    ///   infantryman of a `Deployer=` type (`0x005224E0`, `+0xEC8`) queues
    ///   Unload unless that is its mission (`0x006ED71B..0x006ED73A`).
    ///
    /// With no unit left waiting, the action is finished (`0x006ED74E`); a
    /// team with no members finishes it at once (`0x006ED4E1`). A deployed
    /// unit leaves the team as it becomes the building.
    pub fn team_action_deploy(
        &mut self,
        team_id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        if !self.team_script_vm.vm().teams.contains_key(&team_id) {
            return;
        }
        // The walk reads a copy: a member's join or move can change the list.
        let members = self.team_script_vm.vm_mut().copy_members(team_id);
        let mut deployed = true;
        for (position, &member) in members.iter().enumerate() {
            team_member_join_up(
                &self.substrate.occupancy,
                &mut self.substrate.entities,
                &self.substrate.miners,
                &mut self.substrate.call_follow_ups,
                &self.substrate.voxel_anims,
                &self.interner,
                &self.terrain_objects,
                &self.session,
                &self.object_placement_scope,
                &self.house_alliances,
                self.team_script_vm.vm_mut(),
                &self.houses,
                &self.map,
                team_id,
                position,
                member,
                rules,
            );
            self.apply_call_follow_ups(rules, frame_effects);
            let Some(entity) = self.substrate.entities.get(member) else {
                continue;
            };
            if !member_is_live_joined(
                entity,
                team_member_initiated(self.team_script_vm.vm(), team_id, position, member),
                self.object_placement_scope_active(),
            ) {
                continue;
            }
            let Some(object) = self.object_type(entity.type_ref(), rules) else {
                continue;
            };
            let unit = entity.category() == EntityCategory::Unit;
            let building = unit
                .then(|| crate::sim::mcv_deploy::deploys_into(&self.interner, entity, rules))
                .flatten();
            let deployer = (unit && object.is_simple_deployer)
                || (entity.category() == EntityCategory::Infantry && object.deployer);
            let unloading =
                entity.mission.effective() == MissionId::from_known(MissionType::Unload);
            let cell = (entity.position.rx() as i16, entity.position.ry() as i16);
            let owner = entity.owner();
            if let Some(building) = building {
                deployed = false;
                if unloading {
                    continue;
                }
                foot_mark_remove(
                    self.playfield_bounds(),
                    &mut self.substrate,
                    &self.interner,
                    &mut self.lifecycle_test_events,
                    &mut self.map.zone_grid,
                    &mut self.map.path_grid,
                    &self.map.structure_navigation_cells,
                    &mut self.map.resolved_terrain,
                    &mut self.map.overlay_grid,
                    member,
                    rules,
                    registry,
                );
                let placeable = crate::sim::build_site::can_place_building_at(
                    self.playfield_bounds(),
                    self.object_placement_scope_depth(),
                    &self.substrate.occupancy,
                    &self.substrate.raw_cell_occupation,
                    &self.substrate.entities,
                    &self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.debug_tools,
                    &self.houses,
                    self.map.resolved_terrain.as_ref(),
                    self.map.overlay_grid.as_ref(),
                    rules,
                    registry,
                    building,
                    cell,
                    None,
                    None,
                    None,
                );
                if !placeable {
                    let _ = crate::sim::build_site::flush_for_placement(
                        self.playfield_bounds(),
                        self.playfield_size_height(),
                        &self.substrate.occupancy,
                        &self.substrate.entities,
                        &mut self.substrate.call_follow_ups,
                        &self.interner,
                        &self.terrain_objects,
                        &self.house_alliances,
                        &self.houses,
                        self.map.overlay_grid.as_ref(),
                        rules,
                        building,
                        cell,
                        owner,
                    );
                    self.apply_call_follow_ups(rules, frame_effects);
                }
                foot_mark_put(
                    self.playfield_bounds(),
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &self.interner,
                    &self.session,
                    &self.fog,
                    &mut self.lifecycle_test_events,
                    &mut self.houses,
                    &mut self.map.zone_grid,
                    &mut self.map.path_grid,
                    &self.map.structure_navigation_cells,
                    &mut self.map.resolved_terrain,
                    &mut self.map.overlay_grid,
                    &mut self.power_states,
                    &self.trigger_runtime,
                    member,
                    rules,
                    registry,
                );
                if placeable {
                    team_member_set_destination(
                        &self.substrate.entities,
                        &mut self.substrate.call_follow_ups,
                        &self.substrate.voxel_anims,
                        &self.interner,
                        &self.terrain_objects,
                        &self.session,
                        &self.house_alliances,
                        &self.houses,
                        self.map.resolved_terrain.as_ref(),
                        self.map.overlay_grid.as_ref(),
                        member,
                        None,
                        rules,
                    );
                    self.apply_call_follow_ups(rules, frame_effects);
                    team_member_clear_target(
                        &self.substrate.entities,
                        &mut self.substrate.call_follow_ups,
                        &self.substrate.voxel_anims,
                        &self.interner,
                        &self.terrain_objects,
                        &self.session,
                        &self.house_alliances,
                        &self.houses,
                        self.map.resolved_terrain.as_ref(),
                        self.map.overlay_grid.as_ref(),
                        member,
                        rules,
                    );
                    self.apply_call_follow_ups(rules, frame_effects);
                    team_member_queue_mission(
                        &self.substrate.occupancy,
                        &mut self.substrate.entities,
                        &self.substrate.miners,
                        &self.interner,
                        &self.houses,
                        self.map.resolved_terrain.as_ref(),
                        self.session.binary_frame(),
                        member,
                        MissionType::Unload,
                        rules,
                    );
                }
            } else if deployer && !unloading {
                team_member_queue_mission(
                    &self.substrate.occupancy,
                    &mut self.substrate.entities,
                    &self.substrate.miners,
                    &self.interner,
                    &self.houses,
                    self.map.resolved_terrain.as_ref(),
                    self.session.binary_frame(),
                    member,
                    MissionType::Unload,
                    rules,
                );
            }
        }
        if deployed && let Some(team) = self.team_script_vm.vm_mut().teams.get_mut(&team_id) {
            team.advance_pending = true;
        }
        self.team_script_vm.vm_mut().restore_member_ids(members);
    }
}
