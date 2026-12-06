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

impl Simulation {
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
        let Some(team) = self.team_script_vm.teams.get(&team_id) else {
            return;
        };
        let had_target = team.mission_target.is_some();
        if !had_target {
            let target =
                self.acquire_phobos_attack_target(team_id, argument, profile, rules, registry);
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
        // Phobos starts a 30-frame no-target wait before it finishes; VERA
        // finishes on the same visit instead of carrying a second timer. A
        // repeat action that loses its target therefore ends here unless
        // `team_coordinate_attack` already found the next one this frame.
        let finished = out_of_ammo || team.mission_target.is_none();
        if finished && let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
            team.advance_pending = true;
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
    }

    fn acquire_phobos_attack_target(
        &mut self,
        team_id: u64,
        argument: i32,
        profile: AttackProfile,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
    ) -> Option<TargetKind> {
        let (leader, owner) = {
            let leader = team_leader(
                self.object_placement_scope_depth(),
                &self.substrate.entities,
                &self.interner,
                &self.team_script_vm,
                team_id,
                rules,
            )?;
            let owner = self.substrate.entities.get(leader)?.owner();
            (leader, owner)
        };
        let (target_type, target_item) = if profile.list {
            let index = usize::try_from(argument).ok()?;
            let list = rules.ai_target_types().get(index)?;
            if list.is_empty() {
                return None;
            }
            let item = if profile.random {
                Some(self.pick_phobos_attack_type(index, owner, rules)?)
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
            target_item,
        );
        team_mission_threat(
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
        )
    }

    /// `Mission_Attack_List1Random`: collect the list entries that have a live,
    /// available enemy on the map, then draw one entry. Phobos stores the
    /// picked list index on the team; keeping it only for this acquisition is
    /// enough here because a miss finishes the line, as Phobos does.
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
                || candidate.owner() == owner
                || crate::sim::combat::combat_weapon::is_ally_by_object(
                    Some(&self.house_alliances),
                    &self.interner,
                    owner,
                    candidate.owner(),
                )
            {
                continue;
            }
            let Some(object) = self.interner.object_type(candidate.type_ref(), rules) else {
                continue;
            };
            if let Some(index) = list
                .iter()
                .position(|name| name.eq_ignore_ascii_case(&object.id))
                && !valid.contains(&index)
            {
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
