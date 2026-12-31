//! Phobos' move script actions (`ScriptExt::Mission_Move` and its
//! `Mission_Move_List`/`Mission_Move_List1Random` wrappers).
//!
//! Phobos selects a destination object with its own `FindBestObject`: a
//! leader scan over every object, keeping the closest or farthest object of a
//! Target Type or one `[AITargetTypes]` entry, optionally among allies. It does
//! not use `Coordinate_Move`; it writes the team focus and each member's Move
//! destination itself, then completes the line when `MoveMissionEndStatus`
//! says the team has reached it. The persistent close-enough and end-mode
//! values are `TeamExt` state, not per-action state.

use crate::sim::team_script_vm::passes::TeamRosterVm;
use super::{RuleSet, Simulation, TeamTarget, team_leader, team_phobos_move_mission};
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::sim::combat::{PhobosTargetType, TargetKind, ThreatOrder};
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::InternedId;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::team_script_vm::team_ai::team_member_initiated;
use crate::sim::timer::CdTimer;
use crate::sim::world::FrameEffects;

/// One Phobos move action line. `list` reads the argument as an
/// `[AITargetTypes]` index; `random` narrows it to one entry; `pick_allies`
/// chooses the friendly variants.
#[derive(Clone, Copy)]
pub(crate) struct MoveProfile {
    order: ThreatOrder,
    list: bool,
    random: bool,
    pick_allies: bool,
}

/// Phobos `[ScriptTypes]` actions 10050..=10061.
pub(super) const fn is_phobos_move(action_id: i32) -> bool {
    matches!(action_id, 10050..=10061)
}

fn move_profile(action_id: i32) -> Option<MoveProfile> {
    use ThreatOrder::{Farthest, Nearest};
    let (order, list, random, pick_allies) = match action_id {
        10050 => (Nearest, false, false, false), // MoveToEnemyCloser
        10051 => (Nearest, true, false, false),  // MoveToTypeEnemyCloser
        10052 => (Nearest, true, true, false),   // RandomMoveToTypeEnemyCloser
        10053 => (Nearest, false, false, true),  // MoveToAlliesCloser
        10054 => (Nearest, true, false, true),   // MoveToTypeAlliesCloser
        10055 => (Nearest, true, true, true),    // RandomMoveToTypeAlliesCloser
        10056 => (Farthest, false, false, false), // MoveToEnemyFarther
        10057 => (Farthest, true, false, false), // MoveToTypeEnemyFarther
        10058 => (Farthest, true, true, false),  // RandomMoveToTypeEnemyFarther
        10059 => (Farthest, false, false, true), // MoveToAlliesFarther
        10060 => (Farthest, true, false, true),  // MoveToTypeAlliesFarther
        10061 => (Farthest, true, true, true),   // RandomMoveToTypeAlliesFarther
        _ => return None,
    };
    Some(MoveProfile {
        order,
        list,
        random,
        pick_allies,
    })
}

/// What one `Mission_Move` visit gets before it writes the focus: a target, a
/// no-target completion, a list line that must stay put, or a random-list line
/// whose failed draw steps at once.
pub(crate) enum MoveAcquire {
    Target(u64),
    NoTarget,
    Stay,
    Finish,
}

/// Phobos' move actions over the world.
pub(crate) trait SimTeamPhobosMove {
    fn team_action_phobos_modify_target_distance(
        &mut self,
        team_id: u64,
        argument: i32,
        rules: &RuleSet,
    );

    fn team_action_phobos_set_move_mission_end_mode(&mut self, team_id: u64, argument: i32);

    fn team_action_phobos_move(
        &mut self,
        team_id: u64,
        action_id: i32,
        argument: i32,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    );

    fn phobos_move_acquire(
        &mut self,
        team_id: u64,
        leader: u64,
        first_owner: Option<InternedId>,
        argument: i32,
        profile: MoveProfile,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
    ) -> MoveAcquire;

    fn phobos_move_random_list_index(
        &mut self,
        list_index: i32,
        pick_allies: bool,
        first_owner: InternedId,
        rules: &RuleSet,
    ) -> Option<usize>;

    fn phobos_move_kick_out_location(
        &mut self,
        target_id: u64,
        passenger_id: u64,
        rules: &RuleSet,
    ) -> Option<(i16, i16)>;

    fn phobos_move_clear_member(&mut self, member: u64, rules: &RuleSet);

    fn phobos_move_set_destination(
        &mut self,
        member: u64,
        destination: Option<TeamTarget>,
        rules: &RuleSet,
        keep_queue: bool,
    );

    fn phobos_move_queue(&mut self, member: u64, mission: MissionType, rules: &RuleSet);

    fn phobos_move_queue_starting(&mut self, member: u64, mission: MissionType, rules: &RuleSet);

    fn phobos_move_mission_end_status(
        &mut self,
        team_id: u64,
        focus: TeamTarget,
        has_leader: bool,
        mode: i32,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool;
}

impl SimTeamPhobosMove for Simulation {
    /// `ScriptExt::SetCloseEnoughDistance` (action 12001): a positive
    /// argument is a cell count; a non-positive one restores
    /// `[General] CloseEnough=` / `LeptonsPerCell`.
    fn team_action_phobos_modify_target_distance(
        &mut self,
        team_id: u64,
        argument: i32,
        rules: &RuleSet,
    ) {
        let distance = if argument > 0 {
            f64::from(argument)
        } else {
            f64::from(rules.general.close_enough) / 256.0
        };
        if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
            team.phobos_move_close_enough = Some(
                crate::util::native_x87::NativeF64Bits::from_bits(distance.to_bits()),
            );
            team.advance_pending = true;
        }
    }

    /// `ScriptExt::SetMoveMissionEndMode` (action 12002): only 0..=2 is
    /// stored; an invalid argument leaves the previous mode untouched.
    fn team_action_phobos_set_move_mission_end_mode(&mut self, team_id: u64, argument: i32) {
        if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
            if (0..=2).contains(&argument) {
                team.phobos_move_mission_end_mode = argument;
            }
            team.advance_pending = true;
        }
    }

    fn team_action_phobos_move(
        &mut self,
        team_id: u64,
        action_id: i32,
        argument: i32,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let Some(profile) = move_profile(action_id) else {
            return;
        };
        if !rules.phobos() {
            return;
        }
        let frame = self.session().binary_frame() as i32;

        // `Mission_Move` 13–27: an in-progress pause keeps the line. Both
        // 30-frame starts further down are guarded by `Completed()` on a timer
        // that was never started (`StartTime=-1`), so those arms are dormant;
        // `12000` only stores the attempt count and does not start it either.
        // They are kept in source order like the attack action.
        let no_wait_loop = {
            let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) else {
                return;
            };
            if team.phobos_wait_no_target_counter > 0 {
                if team.phobos_wait_no_target_timer.in_progress(frame) {
                    return;
                }
                team.phobos_wait_no_target_timer = CdTimer::default();
                team.phobos_wait_no_target_counter = 0;
                if team.phobos_wait_no_target_attempts > 0 {
                    team.phobos_wait_no_target_attempts -= 1;
                }
                true
            } else {
                false
            }
        };

        let Some(team) = self.team_script_vm().vm().teams.get(&team_id) else {
            return;
        };
        let members: Vec<(usize, u64)> = team
            .members
            .iter()
            .copied()
            .enumerate()
            .map(|(position, member)| (position + 1, member.id))
            .collect();
        let first_unit = members.first().map(|(_, id)| *id);
        let first_owner =
            first_unit.and_then(|id| self.entities().get(id).map(|entity| entity.owner()));
        let aircraft_without_ammo = members.iter().any(|(_, id)| {
            self.entities()
                .get_with_core(*id)
                .is_some_and(|(entity, core)| {
                    let status = core.status();
                    core.is_alive()
                        && !status.in_limbo()
                        && entity.category().is_aircraft()
                        && !in_air(entity, status.on_bridge(), self.resolved_terrain())
                        && self
                            .interner()
                            .object_type(entity.type_ref(), rules)
                            .is_some_and(|object| {
                                object.airport_bound
                                    && entity.ammo().map_or(0, |ammo| ammo.current()) < object.ammo
                            })
                })
        });

        let leader = team_leader(
            self.object_placement_scope_depth(),
            self.entities(),
            self.interner(),
            self.team_script_vm().vm(),
            team_id,
            rules,
        );
        let leader_available = leader.is_some_and(|id| {
            self.entities()
                .get_with_core(id)
                .is_some_and(|(entity, core)| {
                    unit_available(self.entities(), entity, core.status(), core.health())
                })
        });
        if !leader_available || aircraft_without_ammo {
            // `Mission_Move` 63–95: clear the saved pick, a positive close
            // enough value and any pending wait, then step to the next line.
            if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
                team.phobos_attack_item = None;
                if close_enough(team) > 0.0 {
                    team.phobos_move_close_enough = None;
                }
                if team.phobos_wait_no_target_attempts != 0 {
                    team.phobos_wait_no_target_timer = CdTimer::default();
                    team.phobos_wait_no_target_counter = 0;
                    team.phobos_wait_no_target_attempts = 0;
                }
                team.advance_pending = true;
            }
            return;
        }
        let Some(leader) = leader else {
            return;
        };

        let focus = self
            .team_script_vm()
            .vm()
            .teams
            .get(&team_id)
            .and_then(|team| match team.focus {
                Some(TeamTarget::Object(id)) if self.entities().get(id).is_some() => {
                    Some(TeamTarget::Object(id))
                }
                _ => None,
            });
        if let Some(focus) = focus {
            let mode = self
                .team_script_vm()
                .vm()
                .teams
                .get(&team_id)
                .map_or(0, |team| team.phobos_move_mission_end_mode);
            if self.phobos_move_mission_end_status(
                team_id,
                focus,
                true,
                mode,
                rules,
                registry,
                frame_effects,
            ) {
                if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
                    team.phobos_move_mission_end_mode = 0;
                    team.phobos_attack_item = None;
                    if close_enough(team) >= 0.0 {
                        team.phobos_move_close_enough = None;
                    }
                    team.advance_pending = true;
                }
            }
            return;
        }

        let acquire = self.phobos_move_acquire(
            team_id,
            leader,
            first_owner,
            argument,
            profile,
            rules,
            registry,
        );
        match acquire {
            MoveAcquire::Stay => return,
            MoveAcquire::Finish => {
                if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
                return;
            }
            MoveAcquire::NoTarget => {
                // `Mission_Move` 171–207. `Completed()` on the never-started
                // timer is false, so both 30-frame arms below are skipped.
                if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
                    if !no_wait_loop && team.phobos_wait_no_target_timer.completed(frame) {
                        team.phobos_wait_no_target_counter = 30;
                        team.phobos_wait_no_target_timer = CdTimer::started(frame, 30);
                    }
                    team.phobos_attack_item = None;
                    if team.phobos_wait_no_target_attempts != 0
                        && team.phobos_wait_no_target_timer.completed(frame)
                    {
                        team.phobos_wait_no_target_counter = 30;
                        team.phobos_wait_no_target_timer = CdTimer::started(frame, 30);
                        return;
                    }
                    if close_enough(team) >= 0.0 {
                        team.phobos_move_close_enough = None;
                    }
                    team.advance_pending = true;
                }
                return;
            }
            MoveAcquire::Target(target_id) => {
                let Some(target) = self.entities().get(target_id) else {
                    return;
                };
                let target_cell = (target.position.rx(), target.position.ry());
                let target_water = self
                    .resolved_terrain()
                    .and_then(|terrain| terrain.cell(target_cell.0, target_cell.1))
                    .is_some_and(|cell| {
                        cell.land_type == crate::rules::terrain_rules::LandType::Water.as_index()
                    });
                // The focus is a team-level Techno pointer; the destination
                // below is set per member. The naval arm reads the target
                // cell; only the ordinary arm runs the kick-out search.
                if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
                    team.focus = Some(TeamTarget::Object(target_id));
                    team.phobos_wait_no_target_attempts = 0;
                    team.phobos_wait_no_target_timer = CdTimer::default();
                    team.phobos_wait_no_target_counter = 0;
                }
                for (_, member) in members {
                    let Some((entity, core)) = self.entities().get_with_core(member) else {
                        continue;
                    };
                    let status = core.status();
                    let Some(object) = self.interner().object_type(entity.type_ref(), rules) else {
                        continue;
                    };
                    if !unit_available(self.entities(), entity, status, core.health()) {
                        continue;
                    }
                    let underwater_land_target = object.underwater && object.land_targeting == 1;
                    let aircraft_ready = entity.category().is_aircraft()
                        && entity.ammo().is_some_and(|ammo| ammo.current() > 0)
                        && !in_air(entity, status.on_bridge(), self.resolved_terrain());
                    if underwater_land_target && !target_water {
                        self.phobos_move_clear_member(member, rules);
                        // `QueueMission(Mission::Area_Guard, true)`, not a
                        // forced mission: the queued order starts at once.
                        self.phobos_move_queue_starting(member, MissionType::AreaGuard, rules);
                        continue;
                    }
                    self.phobos_move_clear_member(member, rules);
                    let _ = self.mission_assign_exact(
                        member,
                        MissionId::from_known(MissionType::Guard),
                        frame as u32,
                    );
                    self.phobos_move_queue(member, MissionType::Move, rules);
                    let destination = self
                        .phobos_move_kick_out_location(target_id, member, rules)
                        .unwrap_or_else(|| (target_cell.0 as i16, target_cell.1 as i16));
                    self.phobos_move_set_destination(
                        member,
                        Some(TeamTarget::Cell {
                            x: destination.0,
                            y: destination.1,
                        }),
                        rules,
                        true,
                    );
                    if aircraft_ready {
                        self.phobos_move_queue(member, MissionType::Move, rules);
                    }
                }
                self.apply_call_follow_ups(rules, frame_effects);
            }
        }
    }

    /// `Mission_Move` 99–169: pick a target, or report the list/no-target
    /// outcome that the caller handles in source order.
    fn phobos_move_acquire(
        &mut self,
        team_id: u64,
        leader: u64,
        first_owner: Option<InternedId>,
        argument: i32,
        profile: MoveProfile,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
    ) -> MoveAcquire {
        let mut list_index = None;
        if profile.list {
            if profile.random {
                let saved = self
                    .team_script_vm()
                    .vm()
                    .teams
                    .get(&team_id)
                    .and_then(|team| team.phobos_attack_item);
                if saved.is_none() {
                    if argument < 0 {
                        // No list index and no saved pick: the wrapper's outer
                        // condition never runs, selected stays false.
                        return MoveAcquire::Finish;
                    }
                    let Ok(index) = usize::try_from(argument) else {
                        return MoveAcquire::Finish;
                    };
                    let Some(first_owner) = first_owner else {
                        return MoveAcquire::Finish;
                    };
                    let Some(names) = rules.ai_target_types().get(index) else {
                        return MoveAcquire::Finish;
                    };
                    // An existing but empty list still calls `Mission_Move`,
                    // whose no-target arm clears the one-shot close distance.
                    // The same holds when no live object matches the list.
                    if names.is_empty() {
                        return MoveAcquire::NoTarget;
                    }
                    let Some(chosen) = self.phobos_move_random_list_index(
                        argument,
                        profile.pick_allies,
                        first_owner,
                        rules,
                    ) else {
                        return MoveAcquire::NoTarget;
                    };
                    if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
                        team.phobos_attack_item = Some(chosen);
                    }
                    list_index = Some(index);
                } else {
                    // A saved pick only scans while the action argument still
                    // names an existing `[AITargetTypes]` entry. Otherwise
                    // `Mission_Move_List1Random` neither calls `Mission_Move`
                    // nor completes: `selected` is already true.
                    let Ok(index) = usize::try_from(argument) else {
                        return MoveAcquire::Stay;
                    };
                    if rules.ai_target_types().get(index).is_none() {
                        return MoveAcquire::Stay;
                    }
                    list_index = Some(index);
                }
            } else {
                // `Mission_Move_List` clears the saved random entry before
                // checking the list.
                if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
                    team.phobos_attack_item = None;
                }
                let Ok(index) = usize::try_from(argument) else {
                    return MoveAcquire::Stay;
                };
                let Some(names) = rules.ai_target_types().get(index) else {
                    return MoveAcquire::Stay;
                };
                if names.is_empty() {
                    return MoveAcquire::Stay;
                }
                list_index = Some(index);
            }
        }
        let target = if profile.list && list_index.is_some() {
            None
        } else {
            PhobosTargetType::from_argument(argument)
        };
        let mission = team_phobos_move_mission(
            self.team_script_vm().vm(),
            team_id,
            target,
            list_index,
            profile.order,
            profile.pick_allies,
            first_owner,
            self.houses(),
        );
        let found = self.direct_greatest_threat(rules, registry, leader, mission);
        match found {
            Some(TargetKind::Entity(id)) => MoveAcquire::Target(id),
            _ => MoveAcquire::NoTarget,
        }
    }

    /// `Mission_Move_List1Random` 465–510: collect the list indexes of live
    /// objects that match the first unit's ally relation, then draw one
    /// Scenario range. Duplicate indexes remain duplicated because a type can
    /// occur on several objects.
    fn phobos_move_random_list_index(
        &mut self,
        list_index: i32,
        pick_allies: bool,
        first_owner: InternedId,
        rules: &RuleSet,
    ) -> Option<usize> {
        let names = rules
            .ai_target_types()
            .get(usize::try_from(list_index).ok()?)?;
        if names.is_empty() {
            return None;
        }
        let mut valid = Vec::new();
        for (_, entity, core) in self.entities().iter_with_core() {
            if !unit_available(self.entities(), entity, core.status(), core.health()) {
                continue;
            }
            let allied =
                self.house_alliances()
                    .is_allied(self.interner(), first_owner, entity.owner());
            if pick_allies != allied {
                continue;
            }
            let Some(object) = self.interner().object_type(entity.type_ref(), rules) else {
                continue;
            };
            if let Some(index) = names
                .iter()
                .position(|name| name.eq_ignore_ascii_case(&object.id))
            {
                valid.push(index);
            }
        }
        if valid.is_empty() {
            return None;
        }
        let draw = self.scenario_random_u32(0, (valid.len() - 1) as u32);
        valid.get(draw as usize).copied()
    }

    /// `TechnoExt::PassengerKickOutLocation` (`Ext/Techno/Body.cpp` 244–284):
    /// each radius asks `MapClass::NearByLocation @ 0x0056DC20` for a
    /// passable `extraDistance` square anchored half a square before the
    /// target's map cell, refusing overlay cells and bridges, then keeps the
    /// candidate only when the target's `IsCellOccupied` answers `Move::OK`.
    /// An empty nearby answer ends the search; an occupied one widens it to
    /// ten, and the last candidate is kept if every attempt is occupied. The
    /// caller supplies the target's own cell when this returns `None`.
    fn phobos_move_kick_out_location(
        &mut self,
        target_id: u64,
        passenger_id: u64,
        rules: &RuleSet,
    ) -> Option<(i16, i16)> {
        let target = self.entities().get(target_id)?;
        let passenger = self.entities().get(passenger_id)?;
        let passenger_object = self.interner().object_type(passenger.type_ref(), rules)?;
        let (speed_type, movement_zone) =
            if passenger.category().is_aircraft() {
                (
                    crate::rules::locomotor_type::SpeedType::Track,
                    crate::rules::locomotor_type::MovementZone::Normal,
                )
            } else {
                (passenger_object.speed_type, passenger_object.movement_zone)
            };
        let target_cell = (target.position.rx(), target.position.ry());
        let mut last_candidate = None;
        for extra in 1..=10i32 {
            let seed = (
                i32::from(target_cell.0) - extra / 2,
                i32::from(target_cell.1) - extra / 2,
            );
            let Some(cell) = crate::sim::find_nearby_cell::nearby_passable_cell(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.occupancy(),
                self.raw_cell_occupation(),
                self.entities(),
                self.terrain_objects(),
                self.zone_grid(),
                self.path_grid(),
                self.resolved_terrain(),
                self.overlay_grid(),
                self.session().binary_frame(),
                seed,
                crate::sim::find_nearby_cell::NearbyArgs {
                    passability: crate::sim::find_nearby_cell::PassabilityArgs {
                        speed_type,
                        required_zone_id: None,
                        movement_zone,
                        bridge_aware_zone: false,
                    },
                    footprint: crate::sim::find_nearby_cell::NearbyFootprint::new(extra, extra),
                    allow_bridge_cells: false,
                    check_height: false,
                    require_burrowable: false,
                    check_occupancy: false,
                    target_cell: None,
                    options: crate::sim::find_nearby_cell::NearbySearchOptions {
                        reject_any_overlay: true,
                    },
                },
            ) else {
                return None;
            };
            let candidate = (cell.0 as i16, cell.1 as i16);
            last_candidate = Some(candidate);
            if self
                .entry_reads(rules)
                .mover_can_enter(
                    target_id,
                    candidate,
                    crate::sim::movement::infantry_entry::InfantryEntryArgs::REPAIR,
                    crate::sim::movement::infantry_entry::EntryQueryMode::SkipLocomotor,
                )
                .is_ok_and(|code| code == 0)
            {
                return Some(candidate);
            }
        }
        // `PassengerKickOutLocation` returns the last nearby cell after the
        // ten attempts even when `IsCellOccupied` still refuses it.
        last_candidate
    }

    /// `Mission_Move` 84–169: every live member gets a cleared previous order,
    /// `ForceMission(Guard)` and a queued Move, except an underwater member
    /// that cannot target the destination's land cell, which goes to Area
    /// Guard. The destination is the closest free seat the Phobos kick-out
    /// search finds, or the target's cell when none is found.
    fn phobos_move_clear_member(&mut self, member: u64, rules: &RuleSet) {
        self.team_member_clear_target(member, rules);
        self.phobos_move_set_destination(member, None, rules, false);
    }

    fn phobos_move_set_destination(
        &mut self,
        member: u64,
        destination: Option<TeamTarget>,
        rules: &RuleSet,
        keep_queue: bool,
    ) {
        if keep_queue {
            self.team_member_set_destination_keeping_queue(member, destination, rules);
        } else {
            self.team_member_set_destination(member, destination, rules);
        }
    }

    fn phobos_move_queue(&mut self, member: u64, mission: MissionType, rules: &RuleSet) {
        self.team_member_queue_mission(member, mission, rules);
    }

    fn phobos_move_queue_starting(&mut self, member: u64, mission: MissionType, rules: &RuleSet) {
        self.team_member_queue_mission_starting(member, mission, rules);
    }

    /// `ScriptExt::MoveMissionEndStatus` (`Ext/Script/Body.cpp` 735–835). Mode
    /// 2 starts true and is cleared by any member outside `closeEnough`; mode
    /// 1 starts false and is set by any member inside; mode 0 follows the
    /// team leader (and any initiated member). Aircraft below the target keep
    /// moving, aircraft with no ammo enter idle.
    fn phobos_move_mission_end_status(
        &mut self,
        team_id: u64,
        focus: TeamTarget,
        has_leader: bool,
        mode: i32,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let TeamTarget::Object(focus_id) = focus else {
            return false;
        };
        if mode < 0 || (mode != 2 && mode != 1 && !has_leader) {
            return false;
        }
        let Some(focus_entity) = self.entities().get(focus_id) else {
            return false;
        };
        let focus_cell_x = focus_entity.position.rx();
        let focus_cell_y = focus_entity.position.ry();
        let Some(team) = self.team_script_vm().vm().teams.get(&team_id) else {
            return false;
        };
        let close = if close_enough(team) > 0.0 {
            close_enough(team) * 256.0
        } else {
            f64::from(rules.general.close_enough)
        };
        let members: Vec<(usize, u64)> = team
            .members
            .iter()
            .copied()
            .enumerate()
            .map(|(position, member)| (position + 1, member.id))
            .collect();
        let mut force_next = mode == 2;
        for (position, member) in members {
            let Some((entity, core)) = self.entities().get_with_core(member) else {
                continue;
            };
            let status = core.status();
            if !unit_available(self.entities(), entity, status, core.health())
                || entity.temporal().chain_head().is_some()
                || status.is_warped_out()
            {
                continue;
            }
            let distance = f64::from(
                crate::sim::combat::object_distance_to(
                    member,
                    &TargetKind::Cell(focus_cell_x, focus_cell_y),
                    self.entities(),
                    self.terrain_objects(),
                    self.projectiles(),
                    self.resolved_terrain(),
                )
                .unwrap_or(i32::MAX),
            );
            let aircraft = entity.category().is_aircraft();
            let ammo = entity.ammo().map_or(0, |ammo| ammo.current());
            let outside = distance > close;
            match mode {
                2 => {
                    if outside {
                        force_next = false;
                        if aircraft && ammo > 0 {
                            self.phobos_move_queue(member, MissionType::Move, rules);
                        }
                    } else if aircraft && ammo <= 0 {
                        crate::sim::world::enter_idle_mode(
                            self,
                            member,
                            rules,
                            registry,
                            frame_effects,
                        );
                    }
                }
                1 => {
                    if outside {
                        if aircraft && ammo > 0 {
                            self.phobos_move_queue(member, MissionType::Move, rules);
                        }
                    } else {
                        force_next = true;
                        if aircraft && ammo <= 0 {
                            crate::sim::world::enter_idle_mode(
                                self,
                                member,
                                rules,
                                registry,
                                frame_effects,
                            );
                        }
                    }
                }
                _ => {
                    if outside {
                        if aircraft && ammo > 0 {
                            self.phobos_move_queue(member, MissionType::Move, rules);
                        }
                    } else {
                        if team_member_initiated(
                            self.team_script_vm().vm(),
                            team_id,
                            position,
                            member,
                        ) {
                            force_next = true;
                        }
                        if aircraft && ammo <= 0 {
                            crate::sim::world::enter_idle_mode(
                                self,
                                member,
                                rules,
                                registry,
                                frame_effects,
                            );
                        }
                    }
                }
            }
        }
        force_next
    }
}

fn unit_available(
    entities: &crate::sim::entity_store::EntityStore,
    entity: &GameEntity,
    status: crate::sim::entity_store::HotStatus,
    health: crate::sim::combat::Health,
) -> bool {
    status.is_live_on_map(health.is_alive())
        && !status.in_limbo()
        && health.current() > 0
        && entities
            .passenger_role(entity.stable_id())
            .transporter()
            .is_none()
}

fn in_air(
    entity: &GameEntity,
    on_bridge: bool,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> bool {
    crate::sim::movement::air_movement::current_fly_height(entity, on_bridge, terrain) > 0
}

fn close_enough(team: &crate::sim::team_script_vm::TeamScriptState) -> f64 {
    team.phobos_move_close_enough
        .map_or(-1.0, |bits| f64::from_bits(bits.bits()))
}
