//! Attack actions 0, 1, 15, 46, 47 and 59, plus `Coordinate_Attack`.

use super::*;

impl Simulation {
    /// Script1 / Team6EC9A0, dispatched at6E9605 in the supported retail
    /// gamemd. On the first visit, Scenario68BCE0 resolves the waypoint to
    /// its canonical Cell; Cell47C5A0 may replace it with a blocking object.
    /// Its nearest-object query uses the structural-bridge list (Cell140
    /// bit100), otherwise ground; the existing Aircraft/terrain fast paths
    /// remain ground-list queries.
    /// Later visits retain that target. An absent target or wholly spent
    /// team clears it and finishes; otherwise the existing CoordinateAttack
    /// owner orders the members. No RNG or timer write in this handler.
    /// Source: original6EC9A0..6ECA64 and6E9605..6E961D in Steam gamemd.exe.
    /// Cell47C5A0's Terrain result retains the same Object identity as a
    /// Techno, so PointerExpired6EAE97..6EAEA4 clears it after destruction.
    /// Retained Dummy Cell identity remains a separate TeamTarget residual.
    pub(super) fn team_action_attack_waypoint(
        &mut self,
        team_id: u64,
        waypoint: i32,
        first: bool,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        if first {
            let target = team_waypoint_blocker(
                &self.substrate.occupancy,
                &self.substrate.entities,
                &self.terrain_objects,
                &self.session,
                self.map.resolved_terrain.as_ref(),
                waypoint,
            )
            .map(|(target, blocker)| match blocker {
                Some(BlockingObject::Entity(object) | BlockingObject::Terrain(object)) => {
                    TeamTarget::Object(object)
                }
                None => target,
            });
            team_assign_mission_target(
                self.playfield_bounds(),
                &self.substrate.occupancy,
                &mut self.substrate.entities,
                &self.substrate.miners,
                &mut self.substrate.call_follow_ups,
                &self.substrate.voxel_anims,
                &self.interner,
                &self.terrain_objects,
                &self.session,
                &self.house_alliances,
                self.team_script_vm.vm_mut(),
                &self.houses,
                self.map.resolved_terrain.as_ref(),
                self.map.overlay_grid.as_ref(),
                team_id,
                target,
                rules,
            );
            self.apply_call_follow_ups(rules, frame_effects);
        }
        let Some(team) = self.team_script_vm.vm().teams.get(&team_id) else {
            return;
        };
        if team.mission_target.is_none()
            || team_out_of_ammo(
                &self.substrate.entities,
                &self.interner,
                self.team_script_vm.vm(),
                team_id,
                rules,
            )
        {
            team_assign_mission_target(
                self.playfield_bounds(),
                &self.substrate.occupancy,
                &mut self.substrate.entities,
                &self.substrate.miners,
                &mut self.substrate.call_follow_ups,
                &self.substrate.voxel_anims,
                &self.interner,
                &self.terrain_objects,
                &self.session,
                &self.house_alliances,
                self.team_script_vm.vm_mut(),
                &self.houses,
                self.map.resolved_terrain.as_ref(),
                self.map.overlay_grid.as_ref(),
                team_id,
                None,
                rules,
            );
            self.apply_call_follow_ups(rules, frame_effects);
            if let Some(team) = self.team_script_vm.vm_mut().teams.get_mut(&team_id) {
                team.advance_pending = true;
            }
            return;
        }
        self.team_coordinate_attack(team_id, rules, frame_effects);
    }

    /// Script15 / Team6ECE60, dispatched at6E9637 (table6E9FB0).
    /// Original gamemd6ECE60..6ECF0C: first assign the waypoint Cell, then
    /// retry its ground-only Cell47C5A0 until an Object appears. Later visits
    /// retain that Object; PointerExpired leaves NULL, which advances without
    /// another waypoint query. No outer ammo gate, RNG, timer or detach here.
    /// The shared CoordinateAttack owns Infiltrate infantry's Capture order.
    pub(super) fn team_action_spy_waypoint(
        &mut self,
        team_id: u64,
        waypoint: i32,
        first: bool,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        if first {
            let target = self
                .session
                .waypoint_cell(waypoint)
                .map(|cell| canonical_team_cell(self.map.resolved_terrain.as_ref(), cell));
            team_assign_mission_target(
                self.playfield_bounds(),
                &self.substrate.occupancy,
                &mut self.substrate.entities,
                &self.substrate.miners,
                &mut self.substrate.call_follow_ups,
                &self.substrate.voxel_anims,
                &self.interner,
                &self.terrain_objects,
                &self.session,
                &self.house_alliances,
                self.team_script_vm.vm_mut(),
                &self.houses,
                self.map.resolved_terrain.as_ref(),
                self.map.overlay_grid.as_ref(),
                team_id,
                target,
                rules,
            );
            self.apply_call_follow_ups(rules, effects);
        }
        let Some(team) = self.team_script_vm.vm().teams.get(&team_id) else {
            return;
        };
        match team.mission_target {
            Some(target @ TeamTarget::Cell { .. }) => {
                let cell = target
                    .target_kind()
                    .tarcom_cell(self.map.resolved_terrain.as_ref())
                    .expect("a retained Cell has a coordinate");
                let Some(BlockingObject::Entity(object) | BlockingObject::Terrain(object)) =
                    find_blocking_object(
                        &self.substrate.occupancy,
                        &self.substrate.entities,
                        &self.terrain_objects,
                        cell,
                        MovementLayer::Ground,
                    )
                else {
                    return;
                };
                team_assign_mission_target(
                    self.playfield_bounds(),
                    &self.substrate.occupancy,
                    &mut self.substrate.entities,
                    &self.substrate.miners,
                    &mut self.substrate.call_follow_ups,
                    &self.substrate.voxel_anims,
                    &self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.house_alliances,
                    self.team_script_vm.vm_mut(),
                    &self.houses,
                    self.map.resolved_terrain.as_ref(),
                    self.map.overlay_grid.as_ref(),
                    team_id,
                    Some(TeamTarget::Object(object)),
                    rules,
                );
                self.apply_call_follow_ups(rules, effects);
            }
            Some(TeamTarget::Object(_)) => {}
            None => {
                team_assign_mission_target(
                    self.playfield_bounds(),
                    &self.substrate.occupancy,
                    &mut self.substrate.entities,
                    &self.substrate.miners,
                    &mut self.substrate.call_follow_ups,
                    &self.substrate.voxel_anims,
                    &self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.house_alliances,
                    self.team_script_vm.vm_mut(),
                    &self.houses,
                    self.map.resolved_terrain.as_ref(),
                    self.map.overlay_grid.as_ref(),
                    team_id,
                    None,
                    rules,
                );
                self.apply_call_follow_ups(rules, effects);
                if let Some(team) = self.team_script_vm.vm_mut().teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
                return;
            }
        }
        self.team_coordinate_attack(team_id, rules, effects);
    }
}

/// Shared Scenario68BCE0 -> Cell47C5A0 selection for Script1 and59.
/// Structural bridge bit100 selects the native bridge blocker list;
/// each action owns its distinct admission of the returned object.
fn team_waypoint_blocker(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    waypoint: i32,
) -> Option<(TeamTarget, Option<BlockingObject>)> {
    let cell = session.waypoint_cell(waypoint)?;
    let target = canonical_team_cell(resolved_terrain, cell);
    let TeamTarget::Cell { x, y } = target else {
        unreachable!("canonical_team_cell returns a Cell target")
    };
    let layer = resolved_terrain.map_or(MovementLayer::Ground, |terrain| {
        let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
        if cells.flags(cells.lookup(cell)) & 0x100 != 0 {
            MovementLayer::Bridge
        } else {
            MovementLayer::Ground
        }
    });
    Some((
        target,
        find_blocking_object(
            occupancy,
            entities,
            terrain_objects,
            (x as u16, y as u16),
            layer,
        ),
    ))
}

impl Simulation {
    /// Script59 / Team6ECA70, distinct from Script1: the first waypoint
    /// query admits only a BuildingRTTI6 returned by shared Cell47C5A0.
    /// Empty ground, terrain and another Foot finish the action. Subsequent
    /// visits retain the target without another waypoint query. Target plus
    /// any unlimited/positive-ammo member invokes the sole CoordinateAttack;
    /// otherwise AssignMissionTarget(NULL) and +80 advance, in that order.
    /// Steam gamemd, original6ECA70..6ECB45 instructions and
    /// team_attack_waypoint_building's bounded control corpus.
    pub(super) fn team_action_attack_waypoint_building(
        &mut self,
        team_id: u64,
        waypoint: i32,
        first: bool,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        if first {
            let target = team_waypoint_blocker(
                &self.substrate.occupancy,
                &self.substrate.entities,
                &self.terrain_objects,
                &self.session,
                self.map.resolved_terrain.as_ref(),
                waypoint,
            )
            .and_then(|(_, blocker)| {
                let Some(BlockingObject::Entity(id)) = blocker else {
                    return None;
                };
                self.substrate
                    .entities
                    .get(id)
                    .filter(|entity| entity.category() == EntityCategory::Structure)
                    .map(|_| TeamTarget::Object(id))
            });
            team_assign_mission_target(
                self.playfield_bounds(),
                &self.substrate.occupancy,
                &mut self.substrate.entities,
                &self.substrate.miners,
                &mut self.substrate.call_follow_ups,
                &self.substrate.voxel_anims,
                &self.interner,
                &self.terrain_objects,
                &self.session,
                &self.house_alliances,
                self.team_script_vm.vm_mut(),
                &self.houses,
                self.map.resolved_terrain.as_ref(),
                self.map.overlay_grid.as_ref(),
                team_id,
                target,
                rules,
            );
            self.apply_call_follow_ups(rules, effects);
        }
        let Some(team) = self.team_script_vm.vm().teams.get(&team_id) else {
            return;
        };
        if team.mission_target.is_some()
            && !team_out_of_ammo(
                &self.substrate.entities,
                &self.interner,
                self.team_script_vm.vm(),
                team_id,
                rules,
            )
        {
            self.team_coordinate_attack(team_id, rules, effects);
            return;
        }
        team_assign_mission_target(
            self.playfield_bounds(),
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &self.substrate.miners,
            &mut self.substrate.call_follow_ups,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            self.team_script_vm.vm_mut(),
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            team_id,
            None,
            rules,
        );
        self.apply_call_follow_ups(rules, effects);
        if let Some(team) = self.team_script_vm.vm_mut().teams.get_mut(&team_id) {
            team.advance_pending = true;
        }
    }

    /// Script action 0 (`0x006ED090`, `first` unread), attack quarry: a team
    /// with members and no mission target takes as one its leader's
    /// `Greatest_Threat` (`vt+0x3C4`) for the quarry ([`quarry_mask`]) around
    /// the leader's location, limited to its house's enemy when the TeamType
    /// sets `OnlyTargetHouseEnemy=`. The action finishes when the team still
    /// has no mission target, or when every member carries ammunition
    /// (`Ammo=` above 0) and has none left; either way the team then attacks
    /// ([`Self::team_coordinate_attack`]).
    pub(super) fn team_action_attack_quarry(
        &mut self,
        team_id: u64,
        quarry: i32,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let Some(team) = self.team_script_vm.vm().teams.get(&team_id) else {
            return;
        };
        if team.mission_target.is_none()
            && let Some(leader) = team_leader(
                self.object_placement_scope_depth(),
                &self.substrate.entities,
                &self.interner,
                self.team_script_vm.vm(),
                team_id,
                rules,
            )
        {
            let target = team_quarry_threat(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &mut self.substrate,
                &self.bombs,
                &self.interner,
                &self.type_tech_levels,
                &self.terrain_objects,
                &self.session,
                &mut self.scenario_rng,
                &self.fog,
                &self.house_alliances,
                &self.active_wave_links,
                self.team_script_vm.vm(),
                &self.houses,
                &mut self.scan_batch,
                self.map.zone_grid.as_ref(),
                self.map.path_grid.as_deref(),
                self.map.resolved_terrain.as_ref(),
                self.map.overlay_grid.as_ref(),
                &self.power_states,
                team_id,
                leader,
                quarry,
                rules,
                registry,
            );
            team_assign_mission_target(
                self.playfield_bounds(),
                &self.substrate.occupancy,
                &mut self.substrate.entities,
                &self.substrate.miners,
                &mut self.substrate.call_follow_ups,
                &self.substrate.voxel_anims,
                &self.interner,
                &self.terrain_objects,
                &self.session,
                &self.house_alliances,
                self.team_script_vm.vm_mut(),
                &self.houses,
                self.map.resolved_terrain.as_ref(),
                self.map.overlay_grid.as_ref(),
                team_id,
                target.map(TeamTarget::from),
                rules,
            );
            self.apply_call_follow_ups(rules, frame_effects);
        }
        let Some(team) = self.team_script_vm.vm().teams.get(&team_id) else {
            return;
        };
        let finished = team.mission_target.is_none()
            || team_out_of_ammo(
                &self.substrate.entities,
                &self.interner,
                self.team_script_vm.vm(),
                team_id,
                rules,
            );
        if finished && let Some(team) = self.team_script_vm.vm_mut().teams.get_mut(&team_id) {
            team.advance_pending = true;
        }
        self.team_coordinate_attack(team_id, rules, frame_effects);
    }
}

/// Every member carries ammunition (`Ammo=` above 0, type `+0x684`) and
/// has none left (`+0x2FC`, [`member_ammo`]), as a team without members
/// does. Actions 0 (`0x006ED17C..0x006ED19A`), 1
/// (`0x006ECA11..0x006ECA3E`),59 (`0x006ECAF6..0x006ECB1A`) and46
/// (`0x006EE396..0x006EE3BC`) walk the members from the first and stop
/// attacking only then.
fn team_out_of_ammo(
    entities: &EntityStore,
    interner: &StringInterner,
    teams: &TeamScriptVm,
    team_id: u64,
    rules: &RuleSet,
) -> bool {
    teams.teams.get(&team_id).is_none_or(|team| {
        team.members().all(|member| {
            entities.get(member).is_some_and(|entity| {
                interner
                    .object_type(entity.type_ref(), rules)
                    .is_some_and(|object| object.ammo > 0 && member_ammo(entity, object) <= 0)
            })
        })
    })
}

impl Simulation {
    /// Script action 46 (`0x006EE310`), attack enemy building: on its first
    /// frame a team with no mission target and a member takes as one the
    /// building [`Self::team_find_target_building`] picks for its first
    /// member (`+0x54`). With a mission target the team attacks it
    /// ([`Self::team_coordinate_attack`]) until it is out of ammunition
    /// ([`Self::team_out_of_ammo`]); then, or without a mission target, it
    /// drops the mission target and the action finishes.
    ///
    /// `Coordinate_Attack` gives an `Engineer=` member Attack. No arm on that
    /// path turns it into Capture: Infantry Mission_Attack (`0x0051F3E0`)
    /// converts only a `C4=` man (to Sabotage, `sim::c4_plant`) and a
    /// computer's `Infiltrate=`, `Occupier=` or `Assaulter=` man (to
    /// Capture), Foot Mission_Attack (`0x004D4DC0`) and its Approach
    /// (`0x004D5690`) have no engineer arm, and an infantryman may enter the
    /// building's cell, as its NavCom or Target, only on Enter, Capture, Eaten or
    /// Sabotage, or an engineer on Guard, AreaGuard or Patrol, never on
    /// Attack (`0x0051C2E1..0x0051C41C`). A computer's engineer captures
    /// only once hit on Guard, as it idles after an unload and after each
    /// retarget (`0x006E9050`): the hit queues Hunt (`0x00518BF2`),
    /// Mission_Hunt's engineer arm sends it in on Capture, and
    /// `Coordinate_Attack` leaves a member on Capture.
    pub(super) fn team_action_attack_enemy_building(
        &mut self,
        team_id: u64,
        argument: i32,
        first: bool,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let Some(team) = self.team_script_vm.vm().teams.get(&team_id) else {
            return;
        };
        // `0x006EE317..0x006EE383`.
        let unit = team
            .members()
            .next()
            .filter(|_| first && team.mission_target.is_none());
        if let Some(unit) = unit
            && let Some(building) = team_find_target_building(
                &self.substrate.entities,
                &self.interner,
                &self.house_alliances,
                self.team_script_vm.vm(),
                &self.houses,
                self.map.resolved_terrain.as_ref(),
                team_id,
                unit,
                argument,
            )
        {
            team_assign_mission_target(
                self.playfield_bounds(),
                &self.substrate.occupancy,
                &mut self.substrate.entities,
                &self.substrate.miners,
                &mut self.substrate.call_follow_ups,
                &self.substrate.voxel_anims,
                &self.interner,
                &self.terrain_objects,
                &self.session,
                &self.house_alliances,
                self.team_script_vm.vm_mut(),
                &self.houses,
                self.map.resolved_terrain.as_ref(),
                self.map.overlay_grid.as_ref(),
                team_id,
                Some(TeamTarget::Object(building)),
                rules,
            );
            self.apply_call_follow_ups(rules, frame_effects);
        }
        let Some(team) = self.team_script_vm.vm().teams.get(&team_id) else {
            return;
        };
        if team.mission_target.is_some()
            && !team_out_of_ammo(
                &self.substrate.entities,
                &self.interner,
                self.team_script_vm.vm(),
                team_id,
                rules,
            )
        {
            self.team_coordinate_attack(team_id, rules, frame_effects);
            return;
        }
        // `0x006EE3BE..0x006EE3C8`.
        team_assign_mission_target(
            self.playfield_bounds(),
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &self.substrate.miners,
            &mut self.substrate.call_follow_ups,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            self.team_script_vm.vm_mut(),
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            team_id,
            None,
            rules,
        );
        self.apply_call_follow_ups(rules, frame_effects);
        if let Some(team) = self.team_script_vm.vm_mut().teams.get_mut(&team_id) {
            team.advance_pending = true;
        }
    }

    /// Script action 47 (`0x006EE3F0`, `first` unread), move to enemy
    /// building: each frame a team with no mission target and a member looks
    /// for the building [`Self::team_find_target_building`] picks for its
    /// first member (`+0x54`); with one, the mission target becomes the
    /// passable cell nearest it in that member's zone, as action 58 finds it
    /// ([`Self::team_building_approach_cell`]), or none. A team with a member
    /// that is still without one finishes the action. Either way the team
    /// moves ([`Self::team_coordinate_move`]).
    pub(super) fn team_action_move_to_enemy_building(
        &mut self,
        team_id: u64,
        argument: i32,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let Some(team) = self.team_script_vm.vm().teams.get(&team_id) else {
            return;
        };
        let unit = team
            .members()
            .next()
            .filter(|_| team.mission_target.is_none());
        if let Some(unit) = unit {
            // `0x006EE411..0x006EE591`.
            if let Some(building) = team_find_target_building(
                &self.substrate.entities,
                &self.interner,
                &self.house_alliances,
                self.team_script_vm.vm(),
                &self.houses,
                self.map.resolved_terrain.as_ref(),
                team_id,
                unit,
                argument,
            ) {
                let target = team_building_approach_cell(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate.occupancy,
                    &self.substrate.raw_cell_occupation,
                    &self.substrate.entities,
                    &self.interner,
                    &self.terrain_objects,
                    self.map.zone_grid.as_ref(),
                    self.map.path_grid.as_deref(),
                    self.map.resolved_terrain.as_ref(),
                    self.map.overlay_grid.as_ref(),
                    self.session.binary_frame(),
                    unit,
                    building,
                    rules,
                )
                //TeamMoveToBuilding6EE583 selects the Cell pointer.
                .map(|(x, y)| {
                    canonical_team_cell(self.map.resolved_terrain.as_ref(), (x as i16, y as i16))
                });
                team_assign_mission_target(
                    self.playfield_bounds(),
                    &self.substrate.occupancy,
                    &mut self.substrate.entities,
                    &self.substrate.miners,
                    &mut self.substrate.call_follow_ups,
                    &self.substrate.voxel_anims,
                    &self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.house_alliances,
                    self.team_script_vm.vm_mut(),
                    &self.houses,
                    self.map.resolved_terrain.as_ref(),
                    self.map.overlay_grid.as_ref(),
                    team_id,
                    target,
                    rules,
                );
                self.apply_call_follow_ups(rules, frame_effects);
            }
            // `0x006EE59A..0x006EE5A3`.
            if let Some(team) = self.team_script_vm.vm_mut().teams.get_mut(&team_id)
                && team.mission_target.is_none()
            {
                team.advance_pending = true;
            }
        }
        self.team_coordinate_move(team_id, rules, registry, frame_effects);
    }
}

impl Simulation {
    /// `Coordinate_Attack @ 0x006EB490`: the team attacks its move target,
    /// which falls back to its mission target. A cell target, for a team
    /// whose leader is not an aircraft, gives way to the object blocking the
    /// cell (`Find_Blocking_Object`). On frames where `Frame % 8 == 4` the
    /// leader asks GetFireError of the target with the weapon it would
    /// select; ILLEGAL makes the step restart the action (`+0x81`). Without
    /// a target or members the action finishes.
    ///
    /// Each live member not yet joined joins up as in `Regroup`. Each live
    /// joined member (or aircraft) that is not attacking, entering,
    /// capturing or sabotaging breaks radio contact and takes Attack with
    /// no target and no destination; on action 15 an `Infiltrate=`
    /// infantryman takes Capture at the target instead. A member left
    /// without a target then takes the team's. The action finishes once no
    /// member is still at it: a live joined member other than an aircraft
    /// with a primary weapon and no ammunition, or, for a `Droppod=` team, a
    /// member in limbo. game.exe (`0x006B9BB0`) has neither the leader check
    /// nor the `Droppod=` limbo test.
    pub(super) fn team_coordinate_attack(
        &mut self,
        team_id: u64,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let Some(team) = self.team_script_vm.vm_mut().teams.get_mut(&team_id) else {
            return;
        };
        if team.focus.is_none() {
            team.focus = team.mission_target;
        }
        let mut focus = team.focus;
        let has_members = !team.members.is_empty();
        let leader = team_leader(
            self.object_placement_scope_depth(),
            &self.substrate.entities,
            &self.interner,
            self.team_script_vm.vm(),
            team_id,
            rules,
        );
        // CoordinateAttack6EB51A..6EB593 retains any Cell47C5A0 Object,
        // including Terrain. Shared Object identity lets the existing
        // PointerExpired6EAE97..6EAEA4 clear it. Source: gamemd instructions.
        if let Some(TeamTarget::Cell { x, y }) = focus
            && has_members
            && leader
                .and_then(|leader| self.substrate.entities.get(leader))
                .is_some_and(|entity| entity.category() != EntityCategory::Aircraft)
            && let Some(BlockingObject::Entity(object) | BlockingObject::Terrain(object)) =
                find_blocking_object(
                    &self.substrate.occupancy,
                    &self.substrate.entities,
                    &self.terrain_objects,
                    (x as u16, y as u16),
                    MovementLayer::Ground,
                )
            && let Some(team) = self.team_script_vm.vm_mut().teams.get_mut(&team_id)
        {
            focus = Some(TeamTarget::Object(object));
            team.focus = focus;
        }
        // `0x006EB59A..0x006EB5D2`. Without a target the action finishes
        // below, and a restart after the step's advance changes nothing.
        // game.exe's Coordinate_Attack (`0x006B9BB0`) has no such check.
        if !rules.ra2()
            && team_attack_check_due(&self.scan_batch, self.session.binary_frame(), team_id)
            && let (Some(leader), Some(target)) = (leader, focus)
            && selected_weapon_fire_error(
                &self.substrate.occupancy,
                &self.substrate.entities,
                &self.bombs,
                &self.substrate.voxel_anims,
                &self.interner,
                &self.terrain_objects,
                &self.session,
                &self.fog,
                &self.house_alliances,
                &self.active_wave_links,
                &self.houses,
                self.map.resolved_terrain.as_ref(),
                self.map.overlay_grid.as_ref(),
                &self.power_states,
                rules,
                leader,
                target.target_kind(),
                true,
            ) == FireError::Illegal
            && let Some(team) = self.team_script_vm.vm_mut().teams.get_mut(&team_id)
        {
            team.retarget = true;
        }
        let vm = self.team_script_vm.vm();
        let Some(team) = vm.teams.get(&team_id) else {
            return;
        };
        let Some(target) = focus.filter(|_| has_members) else {
            if let Some(team) = self.team_script_vm.vm_mut().teams.get_mut(&team_id) {
                team.advance_pending = true;
            }
            return;
        };
        let action = team.current_action(vm);
        // game.exe skips a member not live and joined whatever the team.
        let droppod = !rules.ra2()
            && team
                .team_type_id
                .and_then(|id| vm.definitions.team_type_ini(id))
                .is_some_and(|metadata| metadata.droppod());
        // The walk reads a copy: a member's join or move can change the list.
        let members = self.team_script_vm.vm_mut().copy_members(team_id);
        'walk: {
            let mut busy = false;
            // The walk reads the team and the member once, and again only
            // after a call that can change them.
            for (position, &member) in members.iter().enumerate() {
                let Some(team) = self.team_script_vm.vm().teams.get(&team_id) else {
                    break 'walk;
                };
                let Some(mut entity) = self.substrate.entities.get(member) else {
                    continue;
                };
                let mut initiated = team.member_initiated(position, member);
                if member_awaits_join_up(entity, initiated, self.object_placement_scope_active()) {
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
                    let Some(joining) = self.substrate.entities.get(member) else {
                        continue;
                    };
                    entity = joining;
                    initiated =
                        team_member_initiated(self.team_script_vm.vm(), team_id, position, member);
                }
                if !member_is_live_joined(entity, initiated, self.object_placement_scope_active()) {
                    busy |= droppod && entity.lifecycle.in_limbo();
                    continue;
                }
                let infiltrates = action == 15
                    && entity.category() == EntityCategory::Infantry
                    && self
                        .object_type(entity.type_ref(), rules)
                        .is_some_and(|object| object.infiltrate);
                let mission = entity.mission.effective().raw();
                if infiltrates {
                    team_member_queue_mission(
                        &self.substrate.occupancy,
                        &mut self.substrate.entities,
                        &self.substrate.miners,
                        &self.interner,
                        &self.houses,
                        self.map.resolved_terrain.as_ref(),
                        self.session.binary_frame(),
                        member,
                        MissionType::Capture,
                        rules,
                    );
                    team_member_assign_target(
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
                        target,
                        rules,
                    );
                    self.apply_call_follow_ups(rules, frame_effects);
                    let Some(capturing) = self.substrate.entities.get(member) else {
                        continue;
                    };
                    entity = capturing;
                } else if ![
                    MissionType::Attack,
                    MissionType::Enter,
                    MissionType::Capture,
                    MissionType::Sabotage,
                ]
                .iter()
                .any(|&kept| mission == kept as i32)
                {
                    crate::sim::radio::transmit_object_message_to_contact(
                        &mut self.substrate,
                        &self.interner,
                        &self.house_alliances,
                        &self.houses,
                        &self.ares_tunnels,
                        &self.terrain_objects,
                        self.map.resolved_terrain.as_ref(),
                        self.session.binary_frame(),
                        &mut self.lifecycle_test_events,
                        member,
                        crate::sim::radio::RadioMessage::Break,
                        rules,
                    );
                    team_member_queue_mission(
                        &self.substrate.occupancy,
                        &mut self.substrate.entities,
                        &self.substrate.miners,
                        &self.interner,
                        &self.houses,
                        self.map.resolved_terrain.as_ref(),
                        self.session.binary_frame(),
                        member,
                        MissionType::Attack,
                        rules,
                    );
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
                    let Some(attacking) = self.substrate.entities.get(member) else {
                        continue;
                    };
                    entity = attacking;
                }
                if entity.attack_target.target().is_none() {
                    team_member_assign_target(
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
                        target,
                        rules,
                    );
                    self.apply_call_follow_ups(rules, frame_effects);
                    let Some(aimed) = self.substrate.entities.get(member) else {
                        continue;
                    };
                    entity = aimed;
                }
                let spent_aircraft = entity.category() == EntityCategory::Aircraft
                    && self
                        .object_type(entity.type_ref(), rules)
                        .is_some_and(|object| {
                            crate::sim::combat::combat_weapon::primary_for_tier(
                                object,
                                entity.veterancy.rank(),
                            )
                            .is_some()
                                && member_ammo(entity, object) <= 0
                        });
                busy |= !spent_aircraft;
            }
            if !busy && let Some(team) = self.team_script_vm.vm_mut().teams.get_mut(&team_id) {
                team.advance_pending = true;
            }
        }
        self.team_script_vm.vm_mut().restore_member_ids(members);
    }
}
