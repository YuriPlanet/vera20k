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

use super::{
    RuleSet, Simulation, TeamTarget, team_assign_mission_target, team_leader, team_mission_threat,
    team_out_of_ammo, team_phobos_attack_mission,
};
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::sim::combat::{TargetKind, ThreatOrder};
use crate::sim::intern::InternedId;
use crate::sim::timer::CdTimer;
use crate::sim::world::FrameEffects;

/// One Phobos attack action line. `order` is the `calcThreatMode` pair reduced
/// to the keep direction VERA's scan understands; `list` reads the argument as
/// an `[AITargetTypes]` index, and `random` narrows it to one entry.
#[derive(Clone, Copy)]
struct AttackProfile {
    order: ThreatOrder,
    repeat: bool,
    list: bool,
    random: bool,
}

/// Phobos' `[ScriptTypes]` action IDs this module owns: its attack actions
/// 10000..=10017 and the `WaitIfNoTarget` setup action 12000.
pub(super) const fn is_phobos_script_action(action_id: i32) -> bool {
    is_phobos_attack(action_id) || action_id == 12000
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
enum PhobosAttackAcquire {
    Target(Option<TargetKind>),
    Stay,
    /// Step the action. `clear_wait` mirrors `Mission_Attack`'s no-leader arm,
    /// which clears the retries and pick; `Mission_Attack_List1Random`'s
    /// failed draw steps without touching either.
    Finish {
        clear_wait: bool,
    },
}

impl Simulation {
    /// `ScriptExt::WaitIfNoTarget` (action 12000): leave the retry count for
    /// the next attack action. A non-positive argument means unlimited
    /// retries, a positive one the number of 30-frame waits.
    pub(super) fn team_action_phobos_wait_if_no_target(&mut self, team_id: u64, argument: i32) {
        let Some(team) = self.team_script_vm.teams.get_mut(&team_id) else {
            return;
        };
        team.phobos_wait_no_target_attempts = if argument <= 0 { -1 } else { argument };
        team.advance_pending = true;
    }

    pub(super) fn team_action_phobos_attack(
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
        let frame = self.session.binary_frame() as i32;
        // `Mission_Attack_List` resets the saved random pick before it calls
        // `Mission_Attack`, so a plain list action never inherits one.
        if profile.list
            && !profile.random
            && let Some(team) = self.team_script_vm.teams.get_mut(&team_id)
        {
            team.phobos_attack_item = None;
        }
        // `Mission_Attack`'s head: a no-target pause left by the previous
        // visit keeps the same script line. When its 30 frames expire, clear
        // the pause and spend one retry.
        let no_wait_loop = {
            let Some(team) = self.team_script_vm.teams.get_mut(&team_id) else {
                return;
            };
            if team.phobos_wait_no_target_counter > 0 {
                if team.phobos_wait_no_target_timer.remaining(frame) != 0 {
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
        let Some(team) = self.team_script_vm.teams.get(&team_id) else {
            return;
        };
        let had_target = team.mission_target.is_some();
        let mut acquired = false;
        if !had_target {
            let outcome =
                self.acquire_phobos_attack_target(team_id, argument, profile, rules, registry);
            match outcome {
                PhobosAttackAcquire::Finish { clear_wait } => {
                    // `Mission_Attack`'s no-leader arm clears the waits and
                    // the pick; a failed random draw steps without doing so.
                    if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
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
                    team_assign_mission_target(
                        self.playfield_bounds(),
                        &self.substrate.occupancy,
                        &mut self.substrate.entities,
                        &mut self.substrate.call_follow_ups,
                        &self.substrate.voxel_anims,
                        &self.interner,
                        &self.terrain_objects,
                        &self.session,
                        &self.house_alliances,
                        &mut self.team_script_vm,
                        &self.houses,
                        self.map.resolved_terrain.as_ref(),
                        self.map.overlay_grid.as_ref(),
                        team_id,
                        target.map(TeamTarget::from),
                        rules,
                    );
                    self.apply_call_follow_ups(rules, frame_effects);
                }
            }
        }
        let Some(team) = self.team_script_vm.teams.get(&team_id) else {
            return;
        };
        let out_of_ammo = team_out_of_ammo(
            &self.substrate.entities,
            &self.interner,
            &self.team_script_vm,
            team_id,
            rules,
        );
        let has_target = team.mission_target.is_some();
        {
            let Some(team) = self.team_script_vm.teams.get_mut(&team_id) else {
                return;
            };
            if out_of_ammo {
                // `Mission_Attack`'s no-leader/no-ammo arm clears any wait
                // and the random-list pick.
                team.phobos_wait_no_target_attempts = 0;
                team.phobos_wait_no_target_counter = 0;
                team.phobos_wait_no_target_timer = CdTimer::default();
                team.phobos_attack_item = None;
            }
            if acquired {
                // Phobos disables pending waits as soon as it selects a target.
                team.phobos_wait_no_target_attempts = 0;
                team.phobos_wait_no_target_counter = 0;
                team.phobos_wait_no_target_timer = CdTimer::default();
            }
            if !has_target && !out_of_ammo {
                // `Mission_Attack`'s no-target arm: start the 30-frame timer,
                // drop the random-list pick, and stay on the line while
                // `WaitIfNoTarget` left retries.
                if !no_wait_loop && team.phobos_wait_no_target_timer.expired(frame) {
                    team.phobos_wait_no_target_counter = 30;
                    team.phobos_wait_no_target_timer = CdTimer::started(frame, 30);
                }
                team.phobos_attack_item = None;
                if team.phobos_wait_no_target_attempts != 0 {
                    team.phobos_wait_no_target_counter = 30;
                    team.phobos_wait_no_target_timer = CdTimer::started(frame, 30);
                    return;
                }
            }
            let finished = out_of_ammo || !has_target;
            if finished {
                team.advance_pending = true;
                if !profile.repeat {
                    team.phobos_attack_item = None;
                }
            }
        }
        self.team_coordinate_attack(team_id, rules, frame_effects);
        if profile.repeat
            && had_target
            && let Some(team) = self.team_script_vm.teams.get_mut(&team_id)
            && team.mission_target.is_none()
        {
            // `team_coordinate_attack` clears the target when it dies. A
            // repeat action keeps looking instead of stepping to the next
            // line.
            team.advance_pending = false;
        }
        if !profile.repeat
            && let Some(team) = self.team_script_vm.teams.get_mut(&team_id)
            && team.mission_target.is_none()
        {
            team.phobos_attack_item = None;
        }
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
                &self.substrate.entities,
                &self.interner,
                &self.team_script_vm,
                team_id,
                rules,
            );
            leader.and_then(|leader| {
                let owner = self.substrate.entities.get(leader)?.owner();
                Some((leader, owner))
            })
        }) else {
            // `Mission_Attack`'s no-leader arm clears the waits and the pick,
            // then steps the action.
            return PhobosAttackAcquire::Finish { clear_wait: true };
        };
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
                    .team_script_vm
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
            (Some(index), item)
        } else {
            (None, None)
        };
        let mask = if profile.list {
            // `EvaluateObjectWithMask` returns true for any type-list entry
            // before it reads the mask, so let the scan walk every object.
            0
        } else {
            argument.max(0) as u32
        };
        let mission = team_phobos_attack_mission(
            &self.team_script_vm,
            team_id,
            mask,
            profile.order,
            target_type,
        );
        let target = team_mission_threat(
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
            &self.team_script_vm,
            &self.houses,
            &mut self.scan_batch,
            self.map.zone_grid.as_ref(),
            self.map.path_grid.as_deref(),
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            &self.power_states,
            leader,
            mission,
            rules,
            registry,
        );
        if target.is_some()
            && profile.random
            && let Some(team) = self.team_script_vm.teams.get_mut(&team_id)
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
        for candidate in self.substrate.entities.values_sorted() {
            if !candidate.is_alive()
                || candidate.in_limbo()
                || candidate.passenger_role().transporter().is_some()
                || candidate.owner() == owner
            {
                continue;
            }
            let allied = crate::sim::combat::combat_weapon::is_ally_by_object(
                Some(&self.house_alliances),
                &self.interner,
                owner,
                candidate.owner(),
            );
            if allied
                && !candidate
                    .seldom
                    .mind_control
                    .controller()
                    .and_then(|controller| self.substrate.entities.get(controller))
                    .is_some_and(|controller| {
                        !crate::sim::combat::combat_weapon::is_ally_by_object(
                            Some(&self.house_alliances),
                            &self.interner,
                            owner,
                            controller.owner(),
                        )
                    })
            {
                continue;
            }
            let Some(object) = self.interner.object_type(candidate.type_ref(), rules) else {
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
        let pick = self.scenario_rng.next_range_u32_inclusive(0, len - 1) as usize;
        valid.get(pick).copied()
    }
}

#[cfg(all(test, tests_sim_t_z))]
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
}
