//! Phobos' attack script actions (`ScriptExt::Mission_Attack` and its
//! `Mission_Attack_List`/`Mission_Attack_List1Random` wrappers).
//!
//! Phobos replaces the stock attack missions with a leader scan over every
//! object and a target-zone test (`TechnoExt::AllowedTargetByZone`). These
//! actions therefore enter the same scan as Hunt and stock action 0/57, so
//! `TargetZoneScanType=` applies to them as well.
//!
//! The body keeps Phobos' action table and its keep orders. The scan
//! itself is the shared `Greatest_Threat` owner: the `PhobosAttack` mission
//! carries the type list, the selected random entry and the keep order, while
//! candidate eligibility, the zone test and the mission target lifecycle stay
//! with their existing owners.

use super::{RuleSet, Simulation, TeamTarget, team_leader, team_phobos_attack_mission};
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::sim::combat::{PhobosTargetType, TargetKind, ThreatOrder};
use crate::sim::intern::InternedId;
use crate::sim::team_script_vm::passes::SimTeamAttack;
use crate::sim::team_script_vm::passes::TeamRosterVm;
use crate::sim::timer::CdTimer;
use crate::sim::world::FrameEffects;

/// One Phobos attack action line. `order` is the `calcThreatMode` pair reduced
/// to the keep direction VERA's scan understands; `list` reads the argument as
/// an `[AITargetTypes]` index, and `random` narrows it to one entry.
#[derive(Clone, Copy)]
pub(crate) struct AttackProfile {
    order: ThreatOrder,
    repeat: bool,
    list: bool,
    random: bool,
}

/// Phobos' `[ScriptTypes]` action IDs this module owns: its ammo wait
/// 73/10101, its attack actions 10000..=10017, its move actions 10050..=10061,
/// the `WaitIfNoTarget` setup
/// action 12000, the move tuners 12001/12002, and the global
/// `OnlyTargetHouseEnemy` force action 14004.
pub(super) const fn is_phobos_script_action(action_id: i32) -> bool {
    is_phobos_attack(action_id)
        || super::phobos_move::is_phobos_move(action_id)
        || matches!(action_id, 73 | 10101 | 12000..=12002 | 14004)
}

/// Phobos' `[ScriptTypes]` action IDs 10000..=10017. The values are the
/// `calcThreatMode`/`repeatAction` pairs from `Ext/Script/Body.cpp`.
pub(super) const fn is_phobos_attack(action_id: i32) -> bool {
    matches!(action_id, 10000..=10017)
}

fn attack_profile(action_id: i32) -> Option<AttackProfile> {
    use ThreatOrder::{Farthest, Greatest, Least, Nearest};
    let (order, repeat, list, random) = match action_id {
        10000 => (Nearest, true, false, false),  // RepeatAttackCloser
        10001 => (Nearest, false, false, false), // SingleAttackCloser
        10002 => (Nearest, true, true, false),   // RepeatAttackTypeCloser
        10003 => (Nearest, false, true, false),  // SingleAttackTypeCloser
        10004 => (Nearest, true, true, true),    // RandomAttackTypeCloser
        10005 => (Farthest, true, false, false), // RepeatAttackFarther
        10006 => (Farthest, false, false, false), // SingleAttackFarther
        10007 => (Farthest, true, true, false),  // RepeatAttackTypeFarther
        10008 => (Farthest, false, true, false), // SingleAttackTypeFarther
        10009 => (Farthest, true, true, true),   // RandomAttackTypeFarther
        10010 => (Greatest, true, false, false), // RepeatAttackCloserThreat
        10011 => (Greatest, false, false, false), // SingleAttackCloserThreat
        10012 => (Greatest, true, true, false),  // RepeatAttackTypeCloserThreat
        10013 => (Greatest, false, true, false), // SingleAttackTypeCloserThreat
        10014 => (Least, true, false, false),    // RepeatAttackFartherThreat
        10015 => (Least, false, false, false),   // SingleAttackFartherThreat
        10016 => (Least, true, true, false),     // RepeatAttackTypeFartherThreat
        10017 => (Least, false, true, false),    // SingleAttackTypeFartherThreat
        _ => return None,
    };
    Some(AttackProfile {
        order,
        repeat,
        list,
        random,
    })
}

/// What one `Mission_Attack` visit gets from the shared scan: a target (or no
/// target to wait on), a line that must stay put because `Mission_Attack_List`
/// found no list to read, and a random-list line that Phobos steps at once.
pub(crate) enum PhobosAttackAcquire {
    Target(Option<TargetKind>),
    Stay,
    /// Step the action. `clear_wait` mirrors `Mission_Attack`'s no-leader arm,
    /// which clears the retries and pick; `Mission_Attack_List1Random`'s
    /// failed draw steps without touching either.
    Finish {
        clear_wait: bool,
    },
}

/// Phobos' attack actions over the world.
pub(crate) trait SimTeamPhobosAttack {
    fn phobos_team_flags(&self, team_id: u64, rules: &RuleSet) -> (bool, bool, bool);

    fn team_action_phobos_wait_if_no_target(&mut self, team_id: u64, argument: i32);

    fn team_action_phobos_force_only_target_house_enemy(&mut self, team_id: u64, argument: i32);

    fn team_action_phobos_attack(
        &mut self,
        team_id: u64,
        action_id: i32,
        argument: i32,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    );

    fn phobos_focus_available(&self, target: Option<TeamTarget>) -> bool;

    fn phobos_existing_target_valid(
        &self,
        team_id: u64,
        target: Option<TeamTarget>,
        rules: &RuleSet,
    ) -> bool;

    fn phobos_reset_aircraft_after_target_kill(
        &mut self,
        team_id: u64,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    );

    fn phobos_adjust_member_missions(
        &mut self,
        team_id: u64,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
        force_next_on_underwater: bool,
    ) -> bool;

    fn acquire_phobos_attack_target(
        &mut self,
        team_id: u64,
        argument: i32,
        profile: AttackProfile,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
    ) -> PhobosAttackAcquire;

    fn pick_phobos_attack_type(
        &mut self,
        list_index: usize,
        owner: InternedId,
        rules: &RuleSet,
    ) -> Option<usize>;
}

impl SimTeamPhobosAttack for Simulation {
    /// `Mission_Attack`'s team-level flags (`Mission.Attack.cpp` 116–143):
    /// any live infantry is a spy/agent or engineer, every live member is
    /// unarmed, and any airport-bound landed aircraft is below its type's
    /// `Ammo=`. The last one is not `team_out_of_ammo`'s all-members test.
    fn phobos_team_flags(&self, team_id: u64, rules: &RuleSet) -> (bool, bool, bool) {
        let Some(team) = self.team_script_vm().vm().teams.get(&team_id) else {
            return (false, true, false);
        };
        let members: Vec<u64> = team.members.iter().map(|member| member.id).collect();
        let mut agent_mode = false;
        let mut pacifist = true;
        let mut aircraft_without_ammo = false;
        for member in members {
            let Some((entity, core)) = self.entities().get_with_core(member) else {
                continue;
            };
            let status = core.status();
            let Some(object) = self.interner().object_type(entity.type_ref(), rules) else {
                continue;
            };
            if !status.is_live_on_map(core.is_alive())
                || status.in_limbo()
                || entity.house_tracking_latches().is_absorbed()
                || entity.sinking().is_active()
            {
                continue;
            }
            if object.category == crate::rules::object_type::ObjectCategory::Infantry
                && ((object.agent && object.infiltrate) || object.engineer)
            {
                agent_mode = true;
            }
            if crate::sim::combat::combat_weapon::is_armed(
                entity,
                object,
                self.entities(),
                rules,
                self.interner(),
            ) {
                pacifist = false;
            }
            if object.category == crate::rules::object_type::ObjectCategory::Aircraft
                && object.airport_bound
                && entity.position.z() == 0
                && entity
                    .ammo()
                    .is_some_and(|ammo| ammo.current() < object.ammo)
            {
                aircraft_without_ammo = true;
            }
        }
        (agent_mode, pacifist, aircraft_without_ammo)
    }

    /// `ScriptExt::WaitIfNoTarget` (action 12000): leave the retry count for
    /// the next attack action. A non-positive argument means unlimited
    /// retries, a positive one the stored count. Phobos' `WaitNoTargetTimer`
    /// starts in its never-started state and `Completed()` is false for that
    /// state, so the action never actually creates a 30-frame wait; VERA
    /// reproduces that Phobos behavior.
    fn team_action_phobos_wait_if_no_target(&mut self, team_id: u64, argument: i32) {
        let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) else {
            return;
        };
        team.phobos_wait_no_target_attempts = if argument <= 0 { -1 } else { argument };
        team.advance_pending = true;
    }

    /// Phobos `ScriptExt::ForceGlobalOnlyTargetHouseEnemy` (action 14004):
    /// write the house-wide override for Phobos attack actions. `-1` (or any
    /// other invalid argument) disables it; `2` draws its boolean once.
    fn team_action_phobos_force_only_target_house_enemy(&mut self, team_id: u64, argument: i32) {
        let Some(owner) = self
            .team_script_vm()
            .vm()
            .teams
            .get(&team_id)
            .map(|team| team.owner())
        else {
            return;
        };
        let mode = (0..=2).contains(&argument).then_some(argument);
        let random_value = mode == Some(2) && self.scenario_random_u32(0, 1) != 0;
        self.set_house_force_only_target_house_enemy(owner, mode, random_value);
        if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
            team.advance_pending = true;
        }
    }

    fn team_action_phobos_attack(
        &mut self,
        team_id: u64,
        action_id: i32,
        argument: i32,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let Some(profile) = attack_profile(action_id) else {
            return;
        };
        if !rules.phobos() {
            return;
        }
        // `Mission_Attack` 58–113: a member killed the focus. Repeat keeps the
        // line and selects again; a non-repeat action completes.
        if self
            .team_script_vm_mut()
            .vm_mut()
            .take_phobos_last_kill_was_team_target(team_id)
        {
            if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
                team.focus = None;
                team.mission_target = None;
                if !profile.repeat {
                    team.phobos_attack_item = None;
                    team.advance_pending = true;
                }
            }
            if !profile.repeat {
                self.phobos_reset_aircraft_after_target_kill(team_id, rules, frame_effects);
                return;
            }
        }
        let frame = self.session().binary_frame() as i32;
        // `Mission_Attack_List` resets the saved random pick before it calls
        // `Mission_Attack`, so a plain list action never inherits one.
        if profile.list
            && !profile.random
            && let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id)
        {
            team.phobos_attack_item = None;
        }
        // `Mission_Attack`'s head: an in-progress pause left by a previous
        // visit keeps the same script line. Phobos' `TimerStruct::Completed`
        // is false for the never-started timer, and nothing starts it, so this
        // arm and both no-target arms below are skipped; 12000 never pauses.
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
        let mut had_target = team.focus.is_some();
        if had_target {
            let target = team.focus;
            if !self.phobos_focus_available(target) {
                // `Mission_Attack`'s head clears an unavailable focus and
                // selects again in the same visit.
                if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
                    team.focus = None;
                    team.mission_target = None;
                }
                had_target = false;
            } else if !self.phobos_existing_target_valid(team_id, target, rules) {
                // `Mission_Attack` 333–450: an immune, friendly or
                // non-targetable focus is cleared and the visit ends; the next
                // visit selects a new one.
                if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
                    team.focus = None;
                    team.mission_target = None;
                }
                return;
            }
        }
        let mut acquired = false;
        if !had_target {
            let outcome =
                self.acquire_phobos_attack_target(team_id, argument, profile, rules, registry);
            match outcome {
                PhobosAttackAcquire::Finish { clear_wait } => {
                    // `Mission_Attack`'s no-leader arm clears the waits and
                    // the pick; a failed random draw steps without doing so.
                    if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
                        if clear_wait {
                            team.phobos_wait_no_target_attempts = 0;
                            team.phobos_wait_no_target_counter = 0;
                            team.phobos_wait_no_target_timer = CdTimer::default();
                            team.phobos_attack_item = None;
                        }
                        team.advance_pending = true;
                    }
                    return;
                }
                PhobosAttackAcquire::Stay => {
                    // `Mission_Attack_List` does nothing while the list is
                    // missing or empty; the line is retried next frame.
                    return;
                }
                PhobosAttackAcquire::Target(target) => {
                    acquired = target.is_some();
                    self.team_assign_mission_target(
                        team_id,
                        target.map(TeamTarget::from).map(TeamTarget::target_kind),
                        rules,
                    );
                    self.apply_call_follow_ups(rules, frame_effects);
                }
            }
        }
        let Some(team) = self.team_script_vm().vm().teams.get(&team_id) else {
            return;
        };
        let has_target = team.focus.is_some() || team.mission_target.is_some();
        {
            let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) else {
                return;
            };
            if acquired {
                // Phobos disables pending waits as soon as it selects a target.
                team.phobos_wait_no_target_attempts = 0;
                team.phobos_wait_no_target_counter = 0;
                team.phobos_wait_no_target_timer = CdTimer::default();
            }
            if !has_target {
                // `Mission_Attack` 233–247, in source order. `Completed()` is
                // false for the never-started timer, so both 30-frame arms
                // skip: 12000 stores `WaitNoTargetAttempts` but never starts a
                // pause. This retains Phobos' bug rather than inventing one.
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
            }
            if !has_target {
                team.advance_pending = true;
                if !profile.repeat {
                    team.phobos_attack_item = None;
                }
            }
        }
        self.team_coordinate_attack(team_id, rules, frame_effects);
        if rules.phobos() {
            if self.phobos_adjust_member_missions(team_id, rules, frame_effects, had_target) {
                if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
                    // Phobos' underwater arm forces the action to finish on the
                    // next line; the shared attack target was already cleared
                    // for that member.
                    team.advance_pending = true;
                }
                return;
            }
        }
        if profile.repeat
            && had_target
            && let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id)
            && team.focus.is_none()
            && team.mission_target.is_none()
        {
            // `team_coordinate_attack` clears the target when it dies. A
            // repeat action keeps looking instead of stepping to the next
            // line.
            team.advance_pending = false;
        }
        if !profile.repeat
            && let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id)
            && team.focus.is_none()
            && team.mission_target.is_none()
        {
            team.phobos_attack_item = None;
        }
    }

    /// `ScriptExt::IsUnitAvailable(pFocus, true)` at the head of
    /// `Mission_Attack`; a cell focus is available by construction.
    fn phobos_focus_available(&self, target: Option<TeamTarget>) -> bool {
        let Some(TeamTarget::Object(id)) = target else {
            return true;
        };
        self.entities()
            .get_with_core(id)
            .is_some_and(|(entity, core)| {
                let status = core.status();
                status.is_live_on_map(core.is_alive())
                    && !status.in_limbo()
                    && core.health().current() > 0
                    && entity.passenger_role().transporter().is_none()
                    && !entity.house_tracking_latches().is_absorbed()
                    && !entity.sinking().is_active()
            })
    }

    /// `Mission_Attack` 333–450: a retained focus must still be a live,
    /// targetable, non-friend object. Phobos clears it on `IsUnitAvailable`,
    /// `Immune`, `CheckUnitTargetingCapability` or a friendly (unless mind
    /// controlled) target, then selects again next visit.
    fn phobos_existing_target_valid(
        &self,
        team_id: u64,
        target: Option<TeamTarget>,
        rules: &RuleSet,
    ) -> bool {
        let Some(target) = target else {
            return false;
        };
        let TeamTarget::Object(id) = target else {
            return true;
        };
        let Some((entity, core)) = self.entities().get_with_core(id) else {
            return false;
        };
        let status = core.status();
        let Some(object) = self.interner().object_type(entity.type_ref(), rules) else {
            return false;
        };
        let (agent_mode, _, _) = self.phobos_team_flags(team_id, rules);
        if !status.is_live_on_map(core.is_alive())
            || status.in_limbo()
            || core.health().current() <= 0
            || entity.passenger_role().transporter().is_some()
            || entity.house_tracking_latches().is_absorbed()
            || entity.sinking().is_active()
            || object.immune
        {
            return false;
        }
        let Some((leader, owner)) = ({
            let leader = team_leader(
                self.object_placement_scope_depth(),
                self.entities(),
                self.interner(),
                self.team_script_vm().vm(),
                team_id,
                rules,
            );
            leader.and_then(|leader| {
                let owner = self.entities().get(leader)?.owner();
                Some((leader, owner))
            })
        }) else {
            return false;
        };
        let mind_controlled_by_enemy = entity
            .seldom
            .mind_control
            .controller()
            .and_then(|controller| self.entities().get(controller))
            .is_some_and(|controller| {
                !crate::sim::combat::combat_weapon::is_ally_by_object(
                    Some(self.house_alliances()),
                    self.interner(),
                    owner,
                    controller.owner(),
                )
            });
        if !mind_controlled_by_enemy
            && crate::sim::combat::combat_weapon::is_ally_by_object(
                Some(self.house_alliances()),
                self.interner(),
                owner,
                entity.owner(),
            )
        {
            return false;
        }
        let Some(leader_entity) = self.entities().get(leader) else {
            return false;
        };
        let Some(leader_obj) = self.interner().object_type(leader_entity.type_ref(), rules) else {
            return false;
        };
        let target_in_air = crate::sim::movement::air_movement::current_fly_height(
            entity,
            status.on_bridge(),
            self.resolved_terrain(),
        ) > 0;
        if agent_mode && !target_in_air {
            return true;
        }
        // `CheckUnitTargetingCapability`: the leader's primary or secondary
        // weapon must have an AA projectile against an airborne focus, or an
        // AG (non-AA-only) projectile against a ground focus.
        [0, 1].into_iter().any(|index| {
            crate::sim::combat::combat_weapon::get_weapon(
                leader_entity,
                leader_obj,
                index,
                self.entities(),
                rules,
                self.interner(),
            )
            .and_then(|weapon| {
                weapon
                    .projectile
                    .as_deref()
                    .and_then(|id| rules.projectile(id))
            })
            .is_some_and(|projectile| {
                if target_in_air {
                    projectile.aa
                } else {
                    projectile.ag && !projectile.aa_only
                }
            })
        })
    }

    /// `Mission_Attack` 79–98: after a member's kill ends a non-repeat action,
    /// every aircraft drops its target and returns to Guard. VERA has no
    /// separate `LastTarget` link to clear.
    fn phobos_reset_aircraft_after_target_kill(
        &mut self,
        team_id: u64,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let Some(team) = self.team_script_vm().vm().teams.get(&team_id) else {
            return;
        };
        let members: Vec<u64> = team.members().collect();
        for member in members {
            let Some(entity) = self.entities().get(member) else {
                continue;
            };
            if !entity.category().is_aircraft() {
                continue;
            }
            self.team_member_clear_target(member, rules);
            self.team_member_queue_mission(member, crate::sim::mission::MissionType::Guard, rules);
        }
        self.apply_call_follow_ups(rules, frame_effects);
    }

    /// `Mission_Attack` 218–290: after `Coordinate_Attack` gives every member
    /// the focus, Phobos overrides the missions its own branches need:
    /// underwater units refused a land cell go to Area Guard, landed aircraft
    /// with ammo set an attack destination, spies enter, C4 infantry sabotage
    /// and engineers capture. The generic coordinator keeps the shared target
    /// ownership; this pass only changes the member's mission for the same
    /// target.
    fn phobos_adjust_member_missions(
        &mut self,
        team_id: u64,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
        force_next_on_underwater: bool,
    ) -> bool {
        let Some(team) = self.team_script_vm().vm().teams.get(&team_id) else {
            return false;
        };
        let Some(TeamTarget::Object(target_id)) = team.focus else {
            return false;
        };
        let members: Vec<u64> = team.members().collect();
        let Some(target) = self.entities().get(target_id) else {
            return false;
        };
        let target_water = self.resolved_terrain().is_some_and(|terrain| {
            terrain
                .cell(target.position.rx(), target.position.ry())
                .is_some_and(|cell| {
                    cell.land_type == crate::rules::terrain_rules::LandType::Water.as_index()
                })
        });
        let mut force_next = false;
        for member in members {
            let Some((entity, core)) = self.entities().get_with_core(member) else {
                continue;
            };
            let status = core.status();
            let Some(object) = self.interner().object_type(entity.type_ref(), rules) else {
                continue;
            };
            if !status.is_live_on_map(core.is_alive())
                || status.in_limbo()
                || entity.house_tracking_latches().is_absorbed()
                || entity.sinking().is_active()
            {
                continue;
            }
            let target = TeamTarget::Object(target_id);
            if object.underwater && object.land_targeting == 1 && !target_water {
                self.team_member_clear_target(member, rules);
                self.team_member_set_destination(member, None, rules);
                self.team_member_queue_mission(
                    member,
                    crate::sim::mission::MissionType::AreaGuard,
                    rules,
                );
                force_next |= force_next_on_underwater;
                continue;
            }
            if object.category == crate::rules::object_type::ObjectCategory::Aircraft
                && entity.ammo().is_some_and(|ammo| ammo.current() > 0)
                && entity.position.z() == 0
            {
                self.team_member_set_destination(member, Some(target), rules);
                self.team_member_queue_mission(
                    member,
                    crate::sim::mission::MissionType::Attack,
                    rules,
                );
                continue;
            }
            if object.category == crate::rules::object_type::ObjectCategory::Infantry {
                if object.infiltrate && object.agent {
                    self.team_member_queue_mission(
                        member,
                        crate::sim::mission::MissionType::Enter,
                        rules,
                    );
                    continue;
                }
                if crate::sim::combat::veterancy::holds_c4(entity.veterancy.rank_kind(), object) {
                    self.team_member_queue_mission(
                        member,
                        crate::sim::mission::MissionType::Sabotage,
                        rules,
                    );
                    continue;
                }
            }
            if object.engineer {
                self.team_member_queue_mission(
                    member,
                    crate::sim::mission::MissionType::Capture,
                    rules,
                );
            }
        }
        self.apply_call_follow_ups(rules, frame_effects);
        force_next
    }

    fn acquire_phobos_attack_target(
        &mut self,
        team_id: u64,
        argument: i32,
        profile: AttackProfile,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
    ) -> PhobosAttackAcquire {
        let Some((leader, owner)) = ({
            let leader = team_leader(
                self.object_placement_scope_depth(),
                self.entities(),
                self.interner(),
                self.team_script_vm().vm(),
                team_id,
                rules,
            );
            leader.and_then(|leader| {
                let owner = self.entities().get(leader)?.owner();
                Some((leader, owner))
            })
        }) else {
            // `Mission_Attack`'s no-leader arm clears the waits and the pick,
            // then steps the action.
            return PhobosAttackAcquire::Finish { clear_wait: true };
        };
        let (agent_mode, pacifist, aircraft_without_ammo) = self.phobos_team_flags(team_id, rules);
        if (pacifist && !agent_mode) || aircraft_without_ammo {
            // `Mission_Attack` 154–165: no-ammo and pacifist teams clear the
            // waits and the drawn list entry and step, without coordinating
            // an attack.
            return PhobosAttackAcquire::Finish { clear_wait: true };
        }
        let (target_type, target_item) = if profile.list {
            let index = match usize::try_from(argument) {
                Ok(index) => index,
                Err(_) if profile.random => {
                    return PhobosAttackAcquire::Finish { clear_wait: false };
                }
                Err(_) => return PhobosAttackAcquire::Stay,
            };
            let Some(list) = rules.ai_target_types().get(index) else {
                return if profile.random {
                    PhobosAttackAcquire::Finish { clear_wait: false }
                } else {
                    PhobosAttackAcquire::Stay
                };
            };
            if list.is_empty() {
                return if profile.random {
                    PhobosAttackAcquire::Finish { clear_wait: false }
                } else {
                    PhobosAttackAcquire::Stay
                };
            }
            let item = if profile.random {
                let stored = self
                    .team_script_vm()
                    .vm()
                    .teams
                    .get(&team_id)
                    .and_then(|team| team.phobos_attack_item)
                    .filter(|item| list.get(*item).is_some());
                Some(match stored {
                    Some(item) => item,
                    None => match self.pick_phobos_attack_type(index, owner, rules) {
                        Some(item) => item,
                        None => return PhobosAttackAcquire::Finish { clear_wait: false },
                    },
                })
            } else {
                None
            };
            (None, Some((index, item)))
        } else {
            // The action argument is Phobos' Target Type (1–37), not a native
            // mask. An invalid value selects nothing, as its `switch` falls
            // through to false.
            (PhobosTargetType::from_argument(argument), None)
        };
        let (list_index, target_item) = target_item.unwrap_or((0, None));
        let mission = team_phobos_attack_mission(
            self.team_script_vm().vm(),
            team_id,
            target_type,
            profile.list.then_some(list_index),
            profile.order,
            agent_mode,
            owner,
            self.houses(),
        );
        let target = self.direct_greatest_threat(rules, registry, leader, mission);
        if target.is_some()
            && profile.random
            && let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id)
        {
            team.phobos_attack_item = target_item;
        }
        PhobosAttackAcquire::Target(target)
    }

    /// `Mission_Attack_List1Random`: collect the list entries that have a live,
    /// available enemy on the map, then draw one entry. The caller stores the
    /// pick on the team until the action line ends.
    fn pick_phobos_attack_type(
        &mut self,
        list_index: usize,
        owner: InternedId,
        rules: &RuleSet,
    ) -> Option<usize> {
        let list = rules.ai_target_types().get(list_index)?;
        let mut valid = Vec::new();
        for (_, candidate, core) in self.entities().iter_with_core() {
            let status = core.status();
            if !status.is_live_on_map(core.is_alive())
                || core.health().current() <= 0
                || status.in_limbo()
                || candidate.house_tracking_latches().is_absorbed()
                || candidate.sinking().is_active()
                || candidate.passenger_role().transporter().is_some()
                || candidate.owner() == owner
            {
                continue;
            }
            let allied = crate::sim::combat::combat_weapon::is_ally_by_object(
                Some(self.house_alliances()),
                self.interner(),
                owner,
                candidate.owner(),
            );
            if allied
                && !candidate
                    .seldom
                    .mind_control
                    .controller()
                    .and_then(|controller| self.entities().get(controller))
                    .is_some_and(|controller| {
                        !crate::sim::combat::combat_weapon::is_ally_by_object(
                            Some(self.house_alliances()),
                            self.interner(),
                            owner,
                            controller.owner(),
                        )
                    })
            {
                continue;
            }
            let Some(object) = self.interner().object_type(candidate.type_ref(), rules) else {
                continue;
            };
            if let Some(index) = list
                .iter()
                .position(|name| name.eq_ignore_ascii_case(&object.id))
            {
                // Phobos pushes one index per live object, so a list entry
                // with more instances is drawn more often.
                valid.push(index);
            }
        }
        if valid.is_empty() {
            return None;
        }
        let len = u32::try_from(valid.len()).ok()?;
        let pick = self.scenario_random_u32(0, len - 1) as usize;
        valid.get(pick).copied()
    }
}

#[cfg(all(test, tests_sim_teams))]
mod tests {
    use super::*;

    #[test]
    fn phobos_attack_actions_keep_their_calc_and_repeat_pairs() {
        use crate::rules::ini_parser::IniFile;

        let rules =
            RuleSet::from_ini(&IniFile::from_str("[AITargetTypes]\n0=HTNK, MTNK\n")).unwrap();
        assert_eq!(
            rules.ai_target_types(),
            &[vec!["HTNK".to_owned(), "MTNK".to_owned()]]
        );

        let closer = attack_profile(10000).unwrap();
        assert_eq!(closer.order, ThreatOrder::Nearest);
        assert!(closer.repeat && !closer.list && !closer.random);

        let farther = attack_profile(10005).unwrap();
        assert_eq!(farther.order, ThreatOrder::Farthest);
        assert!(farther.repeat);

        let random = attack_profile(10009).unwrap();
        assert_eq!(random.order, ThreatOrder::Farthest);
        assert!(random.list && random.random);

        let closer_threat = attack_profile(10010).unwrap();
        assert_eq!(closer_threat.order, ThreatOrder::Greatest);
        assert!(closer_threat.repeat && !closer_threat.list);

        let farther_type = attack_profile(10017).unwrap();
        assert_eq!(farther_type.order, ThreatOrder::Least);
        assert!(farther_type.list && !farther_type.repeat && !farther_type.random);

        assert!(is_phobos_attack(10000));
        assert!(is_phobos_attack(10017));
        assert!(!is_phobos_attack(10018));
        assert!(!is_phobos_attack(9999));
    }

    /// `ScriptExt::IsUnitAvailable(..., true)` rejects an absorbed or sinking
    /// object in both the focus and member checks and in the random-list
    /// candidate scan.
    #[test]
    fn phobos_unit_availability_rejects_absorbed_and_sinking_objects() {
        let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            "[InfantryTypes]\n0=E1\n[E1]\nStrength=100\nArmor=none\nSpeed=4\nSight=4\n",
        ))
        .unwrap();
        let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 0, 16);
        let id = sim
            .spawn_object("E1", "Americans", 5, 5, 0, &rules)
            .expect("infantryman");
        let available = |sim: &Simulation| {
            let (entity, core) = sim.entities().get_with_core(id).unwrap();
            (
                super::super::phobos_move::unit_available(entity, core.status(), core.health()),
                sim.phobos_focus_available(Some(TeamTarget::Object(id))),
            )
        };
        assert_eq!(available(&sim), (true, true));
        {
            let tp = sim.test_parts_mut();
            tp.substrate
                .entities
                .get_mut(id)
                .unwrap()
                .set_absorbed_for_test(true);
        }
        assert_eq!(available(&sim), (false, false), "Absorbed hides the unit");
        {
            let tp = sim.test_parts_mut();
            let entity = tp.substrate.entities.get_mut(id).unwrap();
            entity.set_absorbed_for_test(false);
            entity.sinking_mut().set_active_for_test(true);
        }
        assert_eq!(available(&sim), (false, false), "IsSinking hides the unit");
    }
}
