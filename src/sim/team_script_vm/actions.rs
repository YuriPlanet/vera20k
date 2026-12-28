//! The script step of `TeamClass::AI @ 0x006E9140` (`0x006E9364..
//! 0x006E9455`), the actions it dispatches through the jump table at
//! `0x006E9F74`, and the routines they share: `Coordinate_Move @
//! 0x006EBAD0`, `Coordinate_Attack @ 0x006EB490` and `Assign_Mission_Target
//! @ 0x006E9050`.
//!
//! Native evidence: the instruction-level spec
//! `vera20k-dev/research/chain5/chain5_actions_native.md` and the saved
//! disassembly (`asm/teamai.asm`, `a11.asm`, `a54.asm`, `a58.asm`,
//! `findown.asm`, `coordmove.asm`, `assignmt.asm`); for actions 0 and 53
//! and `Coordinate_Attack`, `vera20k-dev/research/chain6/
//! attack_actions_leads.md` with `coordinate_attack.asm`,
//! `gather_enemy_base.asm` and `asm/team_action_attack_quarry_6ED090.asm`.
//! Native execution: `tools/team_recruit_oracle.py`'s `guard`, `regroup`
//! (with its draw), `own_building` and `target_building` rows replay in
//! `recruit_oracle_tests`, and its `load`, `wait_loaded`, `unload` and
//! `deploy` rows (actions 14, 43, 8 and 9) in `transport_tests`.
//!
//! RESIDUALS:
//! - Every stock action, 0 to 64, is ported, and Ares' 67 and 68 in an Ares
//!   game ([`action_is_ported`]). As natively, a higher action and action 2
//!   finish nothing, so the team stays on that step for good. Where native
//!   indexes a type array out of bounds, or would build a team from a
//!   TeamType VERA holds no definition for (action 18), the team stays on
//!   the step instead and records the first as its refusal.
//! - Script22's LAN/WOL path remains refused: Map580BC0 reads process-current
//!   shroud586360; native LAN guest setup5E0841..5E0931 installs its local
//!   participant at index0, then688109 makes that House PlayerPtr. Feeding
//!   this local plane into shared Scenario RNG would make network results
//!   client-dependent. A deterministic network visibility contract is still
//!   required; this is not an unreachable native branch or a whole22 port.
//!   Such teams retain their members and Max slot. Native would request one
//!   Scenario range for a nonempty pool, with no private timer or detach;
//!   the refused handler currently performs none of those effects.
//! - `Coordinate_Attack` orders an unloading unit to attack without asking
//!   Unit vt+0x4E4 (`0x00736D50`), which keeps it unloading when its type is
//!   `DeployToFire=`, or when a computer unit's `DeploysInto=` building is
//!   `TickTank=` (`+0x16C4`), its target is a unit and Cell `0x00487C10`
//!   answers true for its own cell. Infantry's and Aircraft's `0x0041C060`
//!   answer false. No retail type sets either key, so every retail member
//!   answers false. That includes the "Soviet SChop" teams' Siege Choppers,
//!   which action 9 sets unloading just before the team's attack actions:
//!   natively, as in VERA, those actions queue Attack over the Unload, and
//!   each takes it once it is down, undeployed (a descending jumpjet is
//!   moving, and `UnitClass::Is_Ready_To_Commence @ 0x00744270` holds the
//!   queued mission meanwhile).
//!   Trigger: a member of a modded type deploying when its team attacks.
//!   Effect: it stops deploying and attacks.

use crate::sim::team_script_vm::passes::SimTeamSuperActions;
use crate::sim::team_script_vm::passes::SimTeamAi;
use crate::sim::team_script_vm::passes::SimTeamFollowFriendlies;
use crate::sim::team_script_vm::passes::TeamRosterVm;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::rules::object_type::ObjectCategory;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::fire_error::FireError;
use crate::sim::combat::{ScanMission, quarry_mask};
use crate::sim::components::NavTargetRef;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::InternedId;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::BlockingObject;
use crate::sim::movement::ground_pose::{object_get_coords, position_world_coord};
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::world::FrameEffects;
use crate::sim::world::Simulation;
use super::super_actions::ChronoshiftTarget;

#[path = "actions/phobos_attack.rs"]
mod phobos_attack;
#[path = "actions/phobos_move.rs"]
mod phobos_move;
#[path = "actions/transport.rs"]
mod transport;
#[path = "actions/attack.rs"]
mod attack;
pub(crate) use attack::SimTeamAttack;
pub(crate) use phobos_attack::SimTeamPhobosAttack;
pub(crate) use phobos_move::SimTeamPhobosMove;
pub(crate) use transport::SimTeamTransport;

use super::team_ai::{member_awaits_join_up, member_is_live_joined};
use super::{TeamScriptAction, TeamScriptRefusal, TeamScriptState, TeamTarget, script_action_at};
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint, PassabilityArgs};
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::world::house_threat_at_cell;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::find_blocking_object;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::teams::orders::team_member_clear_target;
use crate::sim::teams::orders::team_member_queue_mission;
use crate::sim::teams::orders::team_member_set_destination;
use crate::sim::team_script_vm::team_ai::team_member_distance;
use crate::sim::team_script_vm::team_ai::team_member_initiated;
use crate::sim::team_script_vm::team_ai::team_own_turn;
use crate::sim::team_script_vm::team_ai::team_stray;
use crate::sim::team_script_vm::team_ai::team_target_cell_of_coord;
use crate::sim::team_script_vm::team_ai::team_target_coord;
use crate::sim::team_script_vm::team_ai::team_update_period;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::entity_object_type;
use crate::sim::world::house_base_coordinate;
use crate::sim::world::house_by_country_index;
use crate::sim::world::lifecycle::object_placement_scope_active;
use crate::sim::world::selected_weapon_fire_error;

#[path = "mission_target.rs"]
mod mission_target;
#[path = "scout_houses.rs"]
mod scout_houses;
pub(crate) use scout_houses::SimTeamScoutHouses;
pub use mission_target::team_assign_mission_target;
pub(crate) use mission_target::{team_fire_once_complete, team_scan_limit};
#[path = "coordinate_move.rs"]
mod coordinate_move;
pub(crate) use coordinate_move::SimTeamCoordinateMove;
pub use coordinate_move::team_phobos_attack_mission;
pub(super) use coordinate_move::team_phobos_move_mission;
#[cfg(all(test, tests_sim_teams))]
pub(super) use coordinate_move::team_quarry_mission;

/// Whether the dispatch has a port of `action_id`'s handler. Mode-specific
/// residuals can still refuse a path (Script22 currently admits single player).
/// `ares` is [`RuleSet::ares`](crate::rules::ruleset::RuleSet::ares).
pub const fn action_is_ported(action_id: i32, ares: bool) -> bool {
    matches!(action_id, 0..=64) || (ares && matches!(action_id, 67 | 68))
}

/// A member's NavCom as a team target, for `Distance`.
pub(super) fn nav_target(nav: NavTargetRef) -> TeamTarget {
    match nav {
        NavTargetRef::Cell { rx, ry } => TeamTarget::Cell {
            x: rx as i16,
            y: ry as i16,
        },
        NavTargetRef::Object { id } => TeamTarget::Object(id),
    }
}

/// The script line a team is on, and the actions that file's own code runs, over the world.
pub(crate) trait SimTeamActions {
    #[cfg(test)]
    fn team_step_script(
        &mut self,
        team_id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool;

    fn team_step_script_in(
        &mut self,
        team_id: u64,
        patrol_period: i32,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool;

    #[cfg(test)]
    fn team_run_action(
        &mut self,
        team_id: u64,
        action: TeamScriptAction,
        first: bool,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    );

    fn team_run_action_in(
        &mut self,
        team_id: u64,
        action: TeamScriptAction,
        first: bool,
        patrol_period: i32,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    );

    fn team_action_change_team(&mut self, team_id: u64, argument: i32);

    fn team_action_play_animation(
        &mut self,
        team_id: u64,
        first: bool,
        argument: i32,
        rules: &crate::rules::ruleset::RuleSet,
    );

    fn team_action_talk_bubble(
        &mut self,
        team_id: u64,
        first: bool,
        argument: i32,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    );

    fn team_action_move_to_waypoint(
        &mut self,
        team_id: u64,
        waypoint: i32,
        first: bool,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    );

    fn team_action_force_facing(&mut self, team_id: u64, argument: i32);

    fn team_action_patrol_waypoint(
        &mut self,
        team_id: u64,
        waypoint: i32,
        first: bool,
        patrol_period: i32,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    );

    fn team_patrol_scan(
        &mut self,
        team_id: u64,
        leader: u64,
        waypoint_target: TeamTarget,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool;

    fn team_patrol_orders(
        &mut self,
        team_id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    );

    fn team_action_do_mission(
        &mut self,
        team_id: u64,
        mission: i32,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    );

    fn team_action_load_onto_transport(&mut self, team_id: u64, rules: &RuleSet);

    fn team_action_regroup_at_base(
        &mut self,
        team_id: u64,
        argument: i32,
        first: bool,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    );

    fn team_action_gather_at_enemy_base(
        &mut self,
        team_id: u64,
        argument: i32,
        first: bool,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    );

    fn team_assign_gather_cell(
        &mut self,
        team_id: u64,
        seed: (i32, i32),
        speed_type: Option<crate::rules::locomotor_type::SpeedType>,
        rules: &RuleSet,
    );

    fn team_action_move_to_own_building(
        &mut self,
        team_id: u64,
        argument: i32,
        first: bool,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    );
}

impl SimTeamActions for Simulation {
    /// `0x006E9364..0x006E9455`: a finished action (`+0x80`) steps the script
    /// and runs the next one at once with `first` set: each member drops its
    /// archive target, unless the TeamType is `TransportsReturnOnUnload=`
    /// and the member carries passengers; a script run past its end
    /// destroys the team; the mission target and move target are cleared.
    /// Otherwise the move target falls back to the mission target. Stock
    /// actions outside `0..=0x40` do nothing; a game Ares plays in also
    /// admits 67 and 68, and a Phobos game admits its attack actions 10000..=10017,
    /// its move actions 10050..=10061, the move tuners 12001/12002,
    /// `WaitIfNoTarget` (12000) and `ForceGlobalOnlyTargetHouseEnemy` (14004).
    /// Phobos also handles WaitUntilFullAmmo (73 and 10101).
    /// Returns `true` when the script step destroyed the team or ran an action
    /// outside the pure-order allowlist so [`super::parallel_team::TeamPassPrep`]
    /// invalidates its precomputed centers and recruit buckets.
    #[cfg(test)]
    fn team_step_script(
        &mut self,
        team_id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        self.team_step_script_in(
            team_id,
            rules.general.patrol_scan_frames(),
            rules,
            registry,
            frame_effects,
        )
    }

    /// [`Self::team_step_script`] with Script16's period
    /// (`ftol([AI] PatrolScan= * 900)`) found once for the team pass.
    fn team_step_script_in(
        &mut self,
        team_id: u64,
        patrol_period: i32,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let vm = self.team_script_vm_mut().vm_mut();
        let Some(team) = vm.teams.get(&team_id) else {
            return false;
        };
        let mut first = false;
        if team.advance_pending {
            let team = vm.teams.get_mut(&team_id).expect("live script team");
            team.advance_pending = false;
            first = true;
            team.cursor = team.cursor.wrapping_add(1);
            let cursor = team.cursor;
            let keep_archive = team
                .team_type_id
                .and_then(|id| vm.definitions.team_type_ini(id))
                .is_some_and(|metadata| metadata.transports_return_on_unload());
            let count = vm
                .definitions
                .script(team.script_id)
                .map_or(0, |script| script.actions.len() as u32);
            let members = vm.copy_members(team_id);
            let was_empty = members.is_empty();
            for &member in &members {
                let carries = keep_archive
                    && self
                        .entities()
                        .get(member)
                        .and_then(|entity| self.object_type(entity.type_ref(), rules))
                        .is_some_and(|object| object.passengers > 0);
                if !carries {
                    self.team_member_set_archive_target(member, None);
                }
            }
            self.team_script_vm_mut()
                .vm_mut()
                .restore_member_ids(members);
            if (cursor as u32) >= count {
                self.destroy_team(team_id, rules);
                let had_follow_ups = self.has_call_follow_ups();
                self.apply_call_follow_ups(rules, frame_effects);
                return !was_empty || had_follow_ups;
            }
            self.team_assign_mission_target(team_id, None, rules);
            self.apply_call_follow_ups(rules, frame_effects);
            if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
                team.focus = None;
            }
        } else if team.focus.is_none() && team.mission_target.is_some() {
            vm.teams.focused_team(team_id, false);
        }
        if self
            .team_script_vm()
            .vm()
            .teams
            .get(&team_id)
            .is_some_and(|team| team.retarget)
        {
            self.team_script_vm_mut()
                .vm_mut()
                .teams
                .get_mut(&team_id)
                .expect("live team requesting restart")
                .retarget = false;
            first = true;
            self.team_assign_mission_target(team_id, None, rules);
            self.apply_call_follow_ups(rules, frame_effects);
            if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
                team.focus = None;
            }
        }
        let vm = self.team_script_vm().vm();
        let Some(team) = vm.teams.get(&team_id) else {
            return false;
        };
        let action = script_action_at(vm.definitions.script(team.script_id), team.cursor)
            .unwrap_or(TeamScriptAction {
                action_id: -1,
                argument: 0,
            },
        );
        // The vehicle seek flag is only consumed by the Ares form of
        // Foot entry. Without it, action 67 would enter buildings like 64.
        if action.action_id == 67 && !rules.ares_form() {
            return false;
        }
        if !action_is_ported(action.action_id, rules.ares())
            && !(rules.phobos() && phobos_attack::is_phobos_script_action(action.action_id))
        {
            return false;
        }
        self.team_run_action_in(
            team_id,
            action,
            first,
            patrol_period,
            rules,
            registry,
            frame_effects,
        );
        !matches!(
            action.action_id,
            0 | 1 | 2 | 3 | 4 | 5 | 6 | 10 | 16 | 22 | 46 | 47 | 48 | 53 | 54 | 58 | 59 | 10000
                ..=10017 | 12000
        )
    }

    /// The jump table's cases.
    #[cfg(test)]
    fn team_run_action(
        &mut self,
        team_id: u64,
        action: TeamScriptAction,
        first: bool,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        self.team_run_action_in(
            team_id,
            action,
            first,
            rules.general.patrol_scan_frames(),
            rules,
            registry,
            frame_effects,
        );
    }

    /// [`Self::team_run_action`] with Script16's period found once for the
    /// team pass.
    fn team_run_action_in(
        &mut self,
        team_id: u64,
        action: TeamScriptAction,
        first: bool,
        patrol_period: i32,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let current_frame = self.session().binary_frame() as i32;
        // The Ares action bodies below follow how the Rules were read.
        let ares = rules.ares_form();
        match action.action_id {
            10000..=10017 => self.team_action_phobos_attack(
                team_id,
                action.action_id,
                action.argument,
                rules,
                registry,
                frame_effects,
            ),
            10050..=10061 => self.team_action_phobos_move(
                team_id,
                action.action_id,
                action.argument,
                rules,
                registry,
                frame_effects,
            ),
            73 | 10101 => {
                phobos_wait_until_full_ammo(self, team_id, action.action_id, rules, frame_effects);
            }
            12000 => self.team_action_phobos_wait_if_no_target(team_id, action.argument),
            12001 => {
                self.team_action_phobos_modify_target_distance(team_id, action.argument, rules)
            }
            12002 => self.team_action_phobos_set_move_mission_end_mode(team_id, action.argument),
            14004 => {
                self.team_action_phobos_force_only_target_house_enemy(team_id, action.argument)
            }
            48 => self.team_action_scout_houses(team_id, rules, registry, frame_effects),
            0 => self.team_action_attack_quarry(
                team_id,
                action.argument,
                rules,
                registry,
                frame_effects,
            ),
            1 => self.team_action_attack_waypoint(
                team_id,
                action.argument,
                first,
                rules,
                frame_effects,
            ),
            15 => {
                self.team_action_spy_waypoint(team_id, action.argument, first, rules, frame_effects)
            }
            59 => self.team_action_attack_waypoint_building(
                team_id,
                action.argument,
                first,
                rules,
                frame_effects,
            ),
            // `0x006E95AB`: returns; the team stays on the action.
            2 => {}
            3 => self.team_action_move_to_waypoint(
                team_id,
                action.argument,
                first,
                rules,
                registry,
                frame_effects,
            ),
            // TeamClass::AI Script4, 6E95B3..6E95EA: signed packed128
            // coordinates, Map5657A0, AssignMissionTarget, CoordinateMove.
            // The shared owners retain member orders, timers and cleanup;
            // this handler has no private RNG draw, timer or detach call.
            4 => {
                if first {
                    let target = canonical_team_cell(
                        self.resolved_terrain(),
                        (
                            (action.argument % 128) as i16,
                            (action.argument / 128) as i16,
                        ),
                    );
                    self.team_assign_mission_target(team_id, Some(target.target_kind()), rules);
                    self.apply_call_follow_ups(rules, frame_effects);
                }
                self.team_coordinate_move(team_id, rules, registry, frame_effects);
            }
            // TeamClass::AI Script22 at6E9583: first visit uses centre or
            // head, Map580BC0 and AssignMissionTarget; every visit moves.
            // Its script argument is unused. Shared movement owns timers
            // and detach/EOF cleanup; only the search can request RNG.
            22 => {
                if self.session().local_team_scout_view().is_none() {
                    refuse_team_script_action(
                        self.team_script_vm_mut().vm_mut(),
                        team_id,
                        action.action_id,
                    );
                    return;
                }
                if first {
                    let origin = self
                        .team_script_vm()
                        .vm()
                        .teams
                        .get(&team_id)
                        .and_then(|team| {
                            team.zone
                                .or_else(|| team.members().next().map(TeamTarget::Object))
                        });
                    let Some(viewer) = self.session().current_house() else {
                        return;
                    };
                    let target = origin
                        .and_then(|origin| self.nearby_shrouded_cell(origin.target_kind(), viewer))
                        .map(|target| {
                            TeamTarget::from(crate::sim::combat::TargetKind::from(target))
                        });
                    self.team_assign_mission_target(
                        team_id,
                        target.map(TeamTarget::target_kind),
                        rules,
                    );
                    self.apply_call_follow_ups(rules, frame_effects);
                }
                self.team_coordinate_move(team_id, rules, registry, frame_effects);
            }
            // TeamClass::AI Script7/23, table6E9F90/6E9FD0 ->6E98C9/6E98E5:
            // FlagWin4FC9E0/FlagLose4FCBD0(PlayerPtr, false), then Team+80=1.
            // Original gamemd instructions: no first-visit/argument gate,
            // RNG draw, private timer or detach; House owns SavourDelay+298.
            7 | 23 => {
                let kind = if action.action_id == 7 {
                    crate::sim::house_state::HouseOutcomeKind::Victory
                } else {
                    crate::sim::house_state::HouseOutcomeKind::Defeat
                };
                self.flag_player_outcome(kind, false, rules, frame_effects);
                if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }
            // `0x006E97CE`: the guard timer starts on the first frame at
            // `argument * 15` frames; each frame the team regroups (the result
            // is ignored) and moves on once the timer has run out.
            5 => {
                if first
                    && let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id)
                {
                    team.guard_timer = crate::sim::timer::CdTimer::started(
                        current_frame,
                        guard_frames(action.argument),
                    );
                }
                self.team_regroup(team_id, rules, frame_effects);
                if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id)
                    && team.guard_over(current_frame)
                {
                    team.advance_pending = true;
                }
            }
            // `0x006E98AE`: jump to line `argument` (1-based) through the
            // step, which adds one (`ScriptClass::Seek @ 0x006915A0`).
            6 => {
                if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
                    team.cursor = action.argument.wrapping_sub(2);
                    team.advance_pending = true;
                }
            }
            8 => self.team_action_unload(team_id, action.argument, rules, frame_effects),
            9 => self.team_action_deploy(team_id, rules, registry, frame_effects),
            10 => self.team_action_follow_friendlies(team_id, rules, registry, frame_effects),
            11 => self.team_action_do_mission(team_id, action.argument, rules, frame_effects),
            // gamemd.exe TeamClass::AI Script13,6E9FA8 ->6E9879..98AD:
            // each member's class virtual520(argument), next link read AFTER
            // the callback, then +80=1. Refused animations still advance.
            13 => {
                let mut member = self
                    .team_script_vm()
                    .vm()
                    .teams
                    .get(&team_id)
                    .and_then(|team| team.members().next());
                while let Some(current) = member {
                    self.foot_play_idle_animation(current, action.argument, rules);
                    self.apply_call_follow_ups(rules, frame_effects);
                    member = self
                        .team_script_vm()
                        .vm()
                        .teams
                        .get(&team_id)
                        .and_then(|team| team.next_member_after(current));
                }
                if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }
            14 => {
                self.team_action_load_onto_transport(team_id, rules);
                self.apply_call_follow_ups(rules, frame_effects);
            }
            16 => self.team_action_patrol_waypoint(
                team_id,
                action.argument,
                first,
                patrol_period,
                rules,
                registry,
                frame_effects,
            ),
            17 => {
                // Steam gamemd:6E972C..6E977F destroys the current Script,
                // constructs one from ScriptType::Array8B41CC[argument],
                // then Reset691590 sets its cursor to-1. It does NOT set
                // Team+80. Native Current691500 consequently returns -1 on
                // subsequent visits until another owner advances the Team.
                // Preserve mission/focus, members, guard timer and RNG. The
                // original constructor/destructor's instance registry has
                // no independent Rust identity: this VM owns the attachment.
                // tools/team_recruit_oracle.py --change-script executes the
                // caller, constructor/reset and the following script visit.
                let replacement = usize::try_from(action.argument)
                    .ok()
                    .and_then(|index| {
                        self.team_script_vm()
                            .vm()
                            .definitions
                            .script_order()
                            .get(index)
                    })
                    .copied();
                if let Some(replacement) = replacement {
                    if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
                        team.script_id = replacement;
                        team.cursor = -1;
                    }
                } else {
                    // Native directly indexes the array and can fault. Keep
                    // the attachment on malformed authored input instead.
                    log::warn!(
                        "Team {team_id} Script17 names invalid ScriptType ordinal {}",
                        action.argument
                    );
                }
            }
            // Original gamemd.exe TeamClass::AI Script34, table6E9FFC ->
            //6E9ACF..6E9B6A: Zone+34 GetCoords, Ground578080, then Map565730
            // bridge flags100/400. Keep subcell XY even for an object Zone.
            // FocusOn6D2420 copies the coordinate; Team+80 completes now,
            // independently of the camera's progress. No House/first gate.
            34 => {
                let coord = self
                    .team_script_vm()
                    .vm()
                    .teams
                    .get(&team_id)
                    .and_then(|team| team.zone)
                    .and_then(|zone| {
                        team_target_coord(
                            self.entities(),
                            self.voxel_anims(),
                            self.terrain_objects(),
                            self.resolved_terrain(),
                            zone,
                        )
                    });
                if let (Some(coord), Some(terrain)) = (coord, self.resolved_terrain()) {
                    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
                    let ground =
                        crate::sim::movement::ground_pose::query_ground_height(&cells, coord)
                            .expect("authored camera ground query requires a valid native slope");
                    let cell = cells.lookup_world(coord.x, coord.y);
                    let on_bridge = cells.flags(cell) & 0x100 != 0
                        || cells.flags(cells.lookup_world(coord.x, coord.y)) & 0x400 != 0;
                    let z = if on_bridge {
                        crate::sim::movement::ground_pose::deck_surface_z(&cells, cell, ground)
                    } else {
                        ground
                    };
                    self.publish_trigger_effects(vec![
                        crate::sim::trigger_runtime::TriggerEffect::CameraAtCoord {
                            coord: [coord.x, coord.y, z],
                            velocity: Some(action.argument),
                        },
                    ]);
                }
                if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }
            37 => {
                //Steam gamemd:6E954D..6E957A caches Foot+5D8 before
                //vtD4 Limbo and vtF8 UnInit, then marks+80 to advance.
                //Neither direct deletion nor a damage/RecordKill path is
                //this action's call. Reuse the complete class lifecycle.
                let mut context =
                    crate::sim::world::UninitContext::new(rules).with_effects(frame_effects);
                let mut member = self
                    .team_script_vm()
                    .vm()
                    .teams
                    .get(&team_id)
                    .and_then(|team| team.members().next());
                while let Some(current) = member {
                    let next = self
                        .team_script_vm()
                        .vm()
                        .teams
                        .get(&team_id)
                        .and_then(|team| team.next_member_after(current));
                    let _ = self.techno_limbo_with_context(current, context.reborrow());
                    self.uninit_with_context(current, context.reborrow());
                    member = next;
                }
                if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }
            64 | 67 if action.action_id == 64 || rules.ares() => {
                //6E9F0D -> each member's vt34C/Foot4DFE00. Cache the next
                //member before its seek callback; successful entrants leave
                //the Team via the shared6EA870 owner with no_idle=true.
                let mut member = self
                    .team_script_vm()
                    .vm()
                    .teams
                    .get(&team_id)
                    .and_then(|team| team.members().next());
                while let Some(current) = member {
                    let next = self
                        .team_script_vm()
                        .vm()
                        .teams
                        .get(&team_id)
                        .and_then(|team| team.next_member_after(current));
                    // Installed Ares dispatcher1003A110 sets Ext+B0 for67,
                    // clears it for64, then calls the same Foot vt+34C.
                    if ares {
                        self.team_member_set_vehicle_seek(current, action.action_id != 64);
                    }
                    let entered = self.foot_enter_nearest_occupiable(current, rules);
                    self.apply_call_follow_ups(rules, frame_effects);
                    if entered {
                        self.team_remove_member(team_id, current, true);
                        self.apply_call_follow_ups(rules, frame_effects);
                    }
                    member = next;
                }
                if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }
            // Retail TeamClass::AI6E9140's active table6E9F74 sends
            // Script12/38 to6E982B/6E9530 -> SetGlobal689670;39/40 at
            //6E9BA1/6E9BBE call SetLocal689910. All complete Team+80
            // even for a rejected or unchanged value. The shared trigger
            // owner retains dirty admission, linked timers and RNG order.
            12 | 38 | 39 | 40 => {
                self.set_scenario_variable(
                    matches!(action.action_id, 12 | 38),
                    action.argument,
                    matches!(action.action_id, 12 | 39),
                );
                if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }
            42 => self.team_action_force_facing(team_id, action.argument),
            // gamemd.exe Team19@6E984B/41@6E9BDB: each member's
            // Panic+518/UnPanic+51C in list order, then advance+80=1.
            // The callbacks do not unlink; the next action waits for the
            // next Team visit. Fear/stance remain with the Infantry owner.
            19 | 41 => {
                let members: Vec<u64> = self
                    .team_script_vm()
                    .vm()
                    .teams
                    .get(&team_id)
                    .map(|team| team.members().collect())
                    .unwrap_or_default();
                for member in members {
                    self.team_member_panic(member, action.action_id == 19, rules);
                }
                if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }
            // Steam gamemd: Script20 at6E9683..6E96BC caches
            // Foot+5D8 before each ChangeOwner(vt+3D4), resolving the
            // Country through502D30 for every member, then sets Team+80.
            // The class owner can unlink a transferred member; neither
            // Team.House nor a Player@ start-slot selector is changed here.
            20 => {
                let mut member = self
                    .team_script_vm()
                    .vm()
                    .teams
                    .get(&team_id)
                    .and_then(|team| team.members().next());
                while let Some(current) = member {
                    let next = self
                        .team_script_vm()
                        .vm()
                        .teams
                        .get(&team_id)
                        .and_then(|team| team.next_member_after(current));
                    let owner = u16::try_from(action.argument).ok().and_then(|country| {
                        house_by_country_index(
                            self.interner(),
                            self.houses(),
                            crate::rules::ruleset::CountryIdx(country),
                            rules,
                        )
                    });
                    // An unresolved Country is ignored safely. Native null-
                    // House handling is outside the admitted SOV01 route.
                    if let Some(owner) = owner {
                        self.change_owner_with_rules(
                            current,
                            owner,
                            rules,
                            registry,
                            frame_effects,
                        );
                    }
                    member = next;
                }
                if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }
            // `0x006E9650`: each member, in list order, scatters from the
            // team code's zero coordinate (`0x00B0E968`, written only by its
            // static initializer `0x006E8A30`), forced and not no-kidding
            // (`vt+0x174(&zero, 1, 0)`); the action is finished at once.
            21 => {
                let members: Vec<u64> = self
                    .team_script_vm()
                    .vm()
                    .teams
                    .get(&team_id)
                    .map(|team| team.members().collect())
                    .unwrap_or_default();
                for member in members {
                    if let Err(cause) = self.scatter(
                        member,
                        None,
                        crate::sim::movement::ScatterFlags::new(true, false),
                        rules,
                        registry,
                        frame_effects,
                    ) {
                        log::debug!("team member {member} did not scatter: {cause}");
                    }
                }
                if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }
            // `TeamClass::AI` case 25 (`0x006E9901..0x006E9912`): PlayAtPos
            // `0x00750920` of the raw argument, centred (`0x2000`), volume
            // 1.0, no handle, then Team+80=1. The argument is a SOUNDMD
            // ordinal the process catalog resolves.
            25 => {
                self.emit_sound(crate::sim::world::SimSoundEvent::VocCenteredIndex {
                        index: action.argument,
                    });
                frame_effects.flush_sound(|| self.client_world(), rules);
                if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }
            // Case 26 (`0x006E9921..0x006E992F`): the full-screen movie
            // `0x005BF260(argument, -1, 1, 1, 1)`, then Team+80=1. Trigger
            // action 10 makes the same call inside a bracket this case skips:
            // mouse hide/show, `0x006842F0` display mode and the `0x0072DDB0`
            // shell surfaces. VERA's one movie owner presents both alike
            // (presentation only).
            26 => {
                self.publish_trigger_effects(vec![
                    crate::sim::trigger_runtime::TriggerEffect::FullscreenMovie {
                        index: action.argument,
                    },
                ]);
                if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }
            // Case 27 (`0x006E993E..0x006E9949`): Theme Queue_Song
            // `0x00720B20` of the argument, then Team+80=1. Trigger action
            // 20's ordinal form takes the same Theme request.
            27 => {
                self.publish_trigger_effects(vec![
                    crate::sim::trigger_runtime::TriggerEffect::MusicTheme {
                        request: crate::sim::trigger_runtime::ThemeRequest::Index(action.argument),
                    },
                ]);
                if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }
            // Original gamemd,6E9FEC ->6E99E1..6E99FD
            // (tools/native_inspect): House+250=4, then Team+80=1.
            // Argument/first are unused; the existing House Strategy timer
            // decides when FireSale/Hunt runs. No direct RNG/timer/detach.
            30 => {
                let owner = self
                    .team_script_vm()
                    .vm()
                    .teams
                    .get(&team_id)
                    .map(TeamScriptState::owner);
                if let Some(owner) = owner {
                    self.set_house_strategy_emergency_four(owner);
                }
                if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }
            31 => {
                // TeamClass::AI, original gamemd 6E99FD..6E9A6C:
                // ReceiveDamage(&HealthCopy, 0, C4Warhead, NULL, 1, 0, NULL)
                // for living, marked, non-limbo members, until a pass calls
                // no receiver. Damage/death weapons finish before reading
                // the successor. Remove_Member6EA997 clears that link, so
                // restart from the live head rather than caching stale ids.
                let warhead = self.intern(&rules.bridge_warheads.c4_name);
                loop {
                    let mut called_receiver = false;
                    let mut member = self
                        .team_script_vm()
                        .vm()
                        .teams
                        .get(&team_id)
                        .and_then(|team| team.members().next());
                    while let Some(current) = member {
                        let health = self
                            .entities()
                            .get_with_core(current)
                            .and_then(|(_, core)| {
                                let status = core.status();
                                (core.health().current() > 0
                                    && status.is_object_alive()
                                    && status.cell_marked()
                                    && !status.in_limbo())
                                .then_some(core.health().current())
                            });
                        if let Some(health) = health {
                            self.commit_direct_damage_receiver(
                                rules,
                                registry,
                                crate::sim::combat::EntityDamageEvent::direct_receiver(
                                    current,
                                    health,
                                    0,
                                    crate::sim::combat::RAD_NO_ATTACKER,
                                    None,
                                    warhead,
                                    crate::sim::combat::ReceiverCallFlags {
                                        ignore_defenses: true,
                                        arg6: false,
                                    },
                                ),
                                frame_effects,
                            );
                            called_receiver = true;
                        }
                        member = self
                            .team_script_vm()
                            .vm()
                            .teams
                            .get(&team_id)
                            .and_then(|team| team.next_member_after(current));
                    }
                    if !called_receiver {
                        break;
                    }
                }
                if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }
            // Case 32 (`0x006E9A74..0x006E9A9F`), named Ion Storm Start but
            // the Lightning Storm in YR, like trigger action 44: unless
            // IsActive `0x0053A100`, Start `0x00539EB0` with the argument as
            // duration, LightningDeferment (Rules `+0x1794`), the zero cell
            // `[0x00B0E948]` and no house. Then Team+80=1 either way.
            32 => {
                if !crate::sim::superweapon::lightning_storm::raging(self.lightning_storm()) {
                    self.lightning_storm_start(
                        rules,
                        action.argument,
                        rules.general.lightning_deferment,
                        (0, 0),
                        None,
                    );
                }
                if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }
            // Case 33 (`0x006E9AAE..0x006E9AC0`), like trigger action 45: a
            // raging storm gets Stop `0x0053A090`'s end request. Then
            // Team+80=1 either way.
            33 => {
                if crate::sim::superweapon::lightning_storm::raging(self.lightning_storm()) {
                    self.lightning_storm_request_end();
                }
                if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }
            43 => self.team_action_wait_until_loaded(team_id, rules),
            46 => self.team_action_attack_enemy_building(
                team_id,
                action.argument,
                first,
                rules,
                frame_effects,
            ),
            47 => self.team_action_move_to_enemy_building(
                team_id,
                action.argument,
                rules,
                registry,
                frame_effects,
            ),
            // `0x006E94BA`, and `0x006E9CE1` which also records success
            // (`+0x84`), counted when the team is destroyed.
            24 | 49 => {
                if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
                    team.advance_pending = true;
                    team.succeeded |= action.action_id == 49;
                }
            }
            // Original6E9CF7..6E9D12: signed operand goes straight to each
            // member's existing Techno+F0, head first, without an alive gate.
            50 => {
                if first {
                    let members: Vec<u64> = self
                        .team_script_vm()
                        .vm()
                        .teams
                        .get(&team_id)
                        .map(|team| team.members().collect())
                        .unwrap_or_default();
                    for member in members {
                        self.team_flash_member(member, action.argument);
                    }
                    if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
                        team.advance_pending = true;
                    }
                }
            }
            51 => self.team_action_play_animation(team_id, first, action.argument, rules),
            52 => {
                self.team_action_talk_bubble(team_id, first, action.argument, rules, frame_effects)
            }
            53 => self.team_action_gather_at_enemy_base(
                team_id,
                action.argument,
                first,
                rules,
                registry,
                frame_effects,
            ),
            54 => self.team_action_regroup_at_base(
                team_id,
                action.argument,
                first,
                rules,
                registry,
                frame_effects,
            ),
            55 => self.team_action_iron_curtain(
                team_id,
                action.argument,
                rules,
                registry,
                frame_effects,
            ),
            56 => self.team_action_chronoshift(
                team_id,
                ChronoshiftTarget::Building(action.argument),
                rules,
                registry,
                frame_effects,
            ),
            57 => self.team_action_chronoshift(
                team_id,
                ChronoshiftTarget::Quarry(action.argument),
                rules,
                registry,
                frame_effects,
            ),
            58 => self.team_action_move_to_own_building(
                team_id,
                action.argument,
                first,
                rules,
                registry,
                frame_effects,
            ),
            // `0x006E9DF9..0x006E9E3D` (60),
            // `0x006E9E3E..0x006E9E82` (61), `0x006E9E83..0x006E9EC7` (62)
            // and `0x006E9EC8..` (63): each member, in list order, seeks a
            // grinder (vt+0x33C), tank bunker (Foot vt+0x344),
            // a Bio Reactor (vt+0x340, [`crate::sim::building_entry::foot_enter_bio_reactor`]) or
            // an occupiable building (vt+0x348,
            // [`crate::sim::building_entry::foot_enter_battle_bunker`]); one that finds one leaves
            // the team (`Remove_Member(member, -1, 1)`, `0x006E9E69`,
            // `0x006E9EAE`, `0x006E9EF3`). The action is finished at once,
            // also with no member (`0x006E953E`).
            60..=63 => {
                let members: Vec<u64> = self
                    .team_script_vm()
                    .vm()
                    .teams
                    .get(&team_id)
                    .map(|team| team.members().collect())
                    .unwrap_or_default();
                for member in members {
                    let found = match action.action_id {
                        60 => self.foot_enter_grinder(member, rules),
                        61 => self.foot_enter_tank_bunker(member, rules, frame_effects),
                        62 => self.foot_enter_bio_reactor(member, rules),
                        _ => self.foot_enter_battle_bunker(member, rules),
                    };
                    self.apply_call_follow_ups(rules, frame_effects);
                    if found {
                        self.team_remove_member(team_id, member, true);
                        self.apply_call_follow_ups(rules, frame_effects);
                    }
                }
                if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }
            // A game not read the Ares way takes the refusal arm below.
            68 if ares => {
                // Installed TeamClass_Update hook6E9443 ->1003A310 ->
                // dispatch10039C30/action6810039D7C: linked members use
                // their own current Type's Convert.Script pointer. The
                // argument is ignored, and even an empty team completes.
                let members: Vec<_> = self
                    .team_script_vm()
                    .vm()
                    .teams
                    .get(&team_id)
                    .map(|team| team.members().collect())
                    .unwrap_or_default();
                for member in members {
                    let target = self.entities().get(member).and_then(|actor| {
                        entity_object_type(self.interner(), actor, rules)
                            .and_then(|object| object.script_conversion())
                            .cloned()
                    });
                    if let Some(target) = target {
                        self.convert_techno_type(member, &target, rules, frame_effects);
                    }
                }
                if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
                    //10039D55: advance next visit, not recursively this tick.
                    team.advance_pending = true;
                }
            }
            18 => {
                self.team_action_change_team(team_id, action.argument);
                self.apply_call_follow_ups(rules, frame_effects);
            }
            // Case 28 (`0x006E9958..0x006E99C7`): head first, each member's
            // GetCoords (`vt+0x48`) as a cell (signed /256 into shorts) is
            // reduced around (Map `0x0057B790`); then Team+80=1, also for an
            // empty team. A reduction cannot unlink a member.
            28 => {
                let members: Vec<u64> = self
                    .team_script_vm()
                    .vm()
                    .teams
                    .get(&team_id)
                    .map(|team| team.members().collect())
                    .unwrap_or_default();
                for member in members {
                    let Some(cell) =
                        self.entities()
                            .get_with_status(member)
                            .map(|(entity, status)| {
                                let coord = object_get_coords(
                                    entity,
                                    status.on_bridge(),
                                    self.resolved_terrain(),
                                );
                                ((coord.x / 256) as i16 as u16, (coord.y / 256) as i16 as u16)
                            })
                    else {
                        continue;
                    };
                    if let Err(error) = self.reduce_tiberium_around(cell, rules, registry) {
                        log::error!("Team {team_id} Script28 stopped reducing ore: {error}");
                        break;
                    }
                }
                if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }
            // Case 29 (`0x006E99C8..0x006E99E0`): the team's House+1EE
            // Production latch, as trigger action 3 sets it; then Team+80=1.
            29 => {
                let owner = self
                    .team_script_vm()
                    .vm()
                    .teams
                    .get(&team_id)
                    .map(TeamScriptState::owner);
                if let Some(owner) = owner {
                    self.enable_house_scripted_production(owner);
                }
                if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }
            // Cases 35 and 36 (`0x006E9B6B`, `0x006E9B86`): Reset_Shroud
            // `0x00577BB0` or RevealEntireMap `0x00577F30`, both with no
            // House; then Team+80=1.
            35 | 36 => {
                let context =
                    crate::sim::world::UninitContext::new(rules).with_effects(frame_effects);
                if action.action_id == 35 {
                    self.reset_shroud_keeping_counters(context);
                } else {
                    self.reveal_entire_map(None, context);
                }
                if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }
            // Cases 44 and 45 (`0x006E9462..0x006E94C8`,
            // `0x006E94C9..0x006E952F`): head first, each Unit member
            // (WhatAmI 1) whose Type ID is TRUCKB (44) or TRUCKA (45),
            // compared by `_strcmpi`, gets the other one's Type
            // (UnitTypeClass::FindIndexByName `0x00747370`), a bare store of
            // Unit+6C4; then Team+80=1. These literals are gamemd's own.
            44 | 45 => {
                let (from, to) = if action.action_id == 44 {
                    ("TRUCKB", "TRUCKA")
                } else {
                    ("TRUCKA", "TRUCKB")
                };
                let members: Vec<u64> = self
                    .team_script_vm()
                    .vm()
                    .teams
                    .get(&team_id)
                    .map(|team| team.members().collect())
                    .unwrap_or_default();
                for member in members {
                    let matches = self.entities().get(member).is_some_and(|entity| {
                        entity.category().is_unit()
                            && self
                                .interner()
                                .resolve(entity.type_ref())
                                .eq_ignore_ascii_case(from)
                    });
                    // Native reads the slot before the array when the type is
                    // missing; a rules set without it changes nothing.
                    if matches
                        && let Some(destination) =
                            rules.object_in_category(ObjectCategory::Vehicle, to)
                    {
                        self.store_techno_type(member, destination, rules);
                    }
                }
                if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }
            action_id => {
                debug_assert!(
                    !action_is_ported(action_id, rules.ares())
                        || (rules.phobos() && phobos_attack::is_phobos_script_action(action_id))
                );
                refuse_team_script_action(self.team_script_vm_mut().vm_mut(), team_id, action_id);
            }
        }
    }

    /// Team script action 18, Change Team: case 18 of `TeamClass::AI`
    /// (`0x006E96BD..0x006E972B`). It constructs a team
    /// (`TeamClass::TeamClass @ 0x006E8A90`, no `Max=` gate) of
    /// `TeamTypeClass::Array[argument]` (`0x00A8ECA4`) for this team's House;
    /// then, head first, each member leaves this team (`Remove_Member @
    /// 0x006EA870(member, -1, 0)`, so it takes its idle mode) and joins the
    /// new one (`Add_Member @ 0x006EA500(member, 0)`), and this team is
    /// deleted (`vt+0x20(1)`, the destructor recording its AI trigger
    /// outcome) without setting Team+80. A member the new team's `Can_Add`
    /// refuses is left in no team. The new team runs on the next update.
    /// Native indexes the array with no bounds check; VERA keeps a team whose
    /// argument names no TeamType it can build (past the array, or a
    /// TeamType without a definition) on this step instead.
    /// Each join waits as a
    /// [`CallFollowUp::TeamAdd`](crate::sim::world::CallFollowUp::TeamAdd)
    /// note behind its removal's idle entry, and the delete as a
    /// [`CallFollowUp::DestroyTeam`](crate::sim::world::CallFollowUp::DestroyTeam)
    /// note behind every join, so the destructor's Tag test
    /// (`0x006E8E75..0x006E8EAB`) reads the references the joins dropped (a
    /// human House's member keeps this team's Tag when it leaves,
    /// `0x006EA892..0x006EA8B5`). The notes apply at `team_run_action`'s
    /// drain. Sim-scale deviation (native joins each member before the next
    /// removal) with the same outcome: a removal reads only this team and
    /// its own object, and `Can_Add` still reads the mission the idle entry
    /// queued and the members joined before it.
    fn team_action_change_team(&mut self, team_id: u64, argument: i32) {
        let Some(owner) = self
            .team_script_vm()
            .vm()
            .teams
            .get(&team_id)
            .map(TeamScriptState::owner)
        else {
            return;
        };
        let new_team = usize::try_from(argument)
            .ok()
            .and_then(|index| self.trigger_runtime().team_type_at(index))
            .and_then(|id| self.interner().get(id))
            .and_then(|team_type| self.construct_team_unlimited(team_type, owner));
        let Some(new_team) = new_team else {
            if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id)
                && team.refusal.is_none()
            {
                team.refusal = Some(TeamScriptRefusal::InvalidArgument {
                    action_id: 18,
                    argument,
                });
                log::warn!("Team {team_id} Script18 cannot build TeamType ordinal {argument}");
            }
            return;
        };
        while let Some(member) = self
            .team_script_vm()
            .vm()
            .teams
            .get(&team_id)
            .and_then(|team| team.members().next())
        {
            self.team_remove_member(team_id, member, false);
            if self
                .team_script_vm()
                .vm()
                .teams
                .get(&team_id)
                .and_then(|team| team.members().next())
                == Some(member)
            {
                // The owner refused to unlink it; native cannot reach this.
                break;
            }
            self.queue_team_add(new_team, member);
        }
        self.queue_destroy_team(team_id);
    }

    /// Team script action 51: play an animation at every team member.
    ///
    /// gamemd `TeamClass` action 51 at `0x006EF610`, reached from the action
    /// chain at `0x006E9D29..0x006E9D3E`. The argument's low 16 bits select a
    /// registered AnimType (pointer table `0x008B4154`, count `0x008B4160`) and
    /// an index outside that table finishes without spawning. Head first, every
    /// member gets its own `AnimClass` (`0x00421EA0`: delay 0, the argument's
    /// high 16 bits as its loop count, draw flags `0x600`) at the member's
    /// GetCoords (vtable `+0x48`), attached to the member (`0x00424B50`), and
    /// the action finishes on the same visit. A non-first visit only finishes.
    fn team_action_play_animation(
        &mut self,
        team_id: u64,
        first: bool,
        argument: i32,
        rules: &crate::rules::ruleset::RuleSet,
    ) {
        if first {
            let index = argument & 0xffff;
            let type_name = rules.anim_type_runtime_key_by_index(index);
            if let Some(type_name) = type_name {
                let type_id = self.intern(&type_name);
                let members: Vec<u64> = self
                    .team_script_vm()
                    .vm()
                    .teams
                    .get(&team_id)
                    .map(|team| team.members().collect())
                    .unwrap_or_default();
                for member in members {
                    let Some(world) = self.anim_owner_coords(member) else {
                        continue;
                    };
                    let (rx, ry, sub_x, sub_y, level) = world.to_cell_sub_z();
                    let descriptor = crate::sim::components::AnimClassSpawnDescriptor {
                        loop_count: (argument >> 16) & 0xffff,
                        draw_flags: 0x600,
                        owner: Some(member),
                        ..crate::sim::components::AnimClassSpawnDescriptor::new(
                            type_id, rx, ry, sub_x, sub_y, level,
                        )
                    };
                    let _ = self.spawn_anim_at_world(rules, descriptor, world);
                }
            }
        }
        if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
            team.advance_pending = true;
        }
    }

    /// Team script action 52: a talk bubble over the team's first member.
    ///
    /// gamemd `TeamClass::AI`'s action chain at `0x006E9D42..0x006E9D5B`: on
    /// the step's first visit it calls `TalkBubble::SetObjectAndFrame @
    /// 0x0070F120` with the team's first member (`+0x54`) and the argument as
    /// the frame, then finishes the step (`+0x80 = 1`). A later visit returns
    /// at `0x006E95AB` without finishing.
    fn team_action_talk_bubble(
        &mut self,
        team_id: u64,
        first: bool,
        argument: i32,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        if !first {
            return;
        }
        let actor = self
            .team_script_vm()
            .vm()
            .teams
            .get(&team_id)
            .and_then(|team| team.members().next());
        self.talk_bubble_set_object_and_frame(
            actor,
            argument,
            crate::sim::world::UninitContext::new(rules).with_effects(frame_effects),
        );
        if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
            team.advance_pending = true;
        }
    }

    /// Script3 / original6EC7D0. The established leader and CoordinateMove
    /// owners are shared with the other move actions. FNPC uses native MZ0
    /// and no zone constraint, a1x1 footprint and the frame-counter pick.
    fn team_action_move_to_waypoint(
        &mut self,
        team_id: u64,
        waypoint: i32,
        first: bool,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        if first {
            let Some(leader) = team_leader(
                self.object_placement_scope_depth(),
                self.entities(),
                self.interner(),
                self.team_script_vm().vm(),
                team_id,
                rules,
            ) else {
                return;
            };
            let Some(mut cell) = self.session().waypoint_cell(waypoint) else {
                log::warn!("Team {team_id} script3 names invalid waypoint {waypoint}");
                return;
            };
            let target = canonical_team_cell(self.resolved_terrain(), cell);
            self.team_assign_mission_target(team_id, Some(target.target_kind()), rules);
            self.apply_call_follow_ups(rules, effects);
            if !team_is_moving_outside_playfield(
                self.playfield_bounds(),
                self.session(),
                self.team_script_vm().vm(),
                self.resolved_terrain(),
                team_id,
            ) {
                use crate::sim::movement::infantry_entry::{EntryQueryMode, InfantryEntryArgs};
                let entry = self
                    .entry_reads(rules)
                    .mover_can_enter(
                        leader,
                        cell,
                        InfantryEntryArgs::REPAIR,
                        EntryQueryMode::SkipLocomotor,
                    )
                    .expect("Team script3 uses its member's shared class entry receiver");
                if entry != 0 {
                    let speed = self
                        .entities()
                        .get(leader)
                        .and_then(|entity| self.object_type(entity.type_ref(), rules))
                        .expect("Team leader has its resolved TechnoType")
                        .speed_type;
                    cell = nearby_passable_cell(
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
                        (i32::from(cell.0), i32::from(cell.1)),
                        NearbyArgs::plain(
                            PassabilityArgs {
                                speed_type: speed,
                                required_zone_id: None,
                                movement_zone: crate::rules::locomotor_type::MovementZone::Normal,
                                bridge_aware_zone: false,
                            },
                            NearbyFootprint::SINGLE,
                        ),
                    )
                    .map_or((0, 0), |(x, y)| (x as i16, y as i16));
                }
            }
            let target =
                (cell != (0, 0)).then(|| canonical_team_cell(self.resolved_terrain(), cell));
            self.team_assign_mission_target(team_id, target.map(TeamTarget::target_kind), rules);
            self.apply_call_follow_ups(rules, effects);
        }
        super::dropship_landing::keep_dropship_landing_open(self, team_id, waypoint, rules, effects);
        self.team_coordinate_move(team_id, rules, registry, effects);
    }

    /// Script42 / Team6EDCA0, dispatched at6E9C15. Every member is read
    /// head first without alive/limbo/initiated filtering. A moving locomotor
    /// keeps the action pending; otherwise low16(argument<<13) is compared
    /// with PrimaryFacing::Current and a differing direction goes through
    /// ILocomotion+4C. Completion waits for moving, not the facing timer.
    /// Native Steam gamemd; tools/team_recruit_oracle.py
    /// --force-facing. Missing locomotors fault natively; Rust retains the
    /// pending action and reports the invalid state instead.
    fn team_action_force_facing(&mut self, team_id: u64, argument: i32) {
        let Some(team) = self.team_script_vm().vm().teams.get(&team_id) else {
            return;
        };
        let desired = argument.wrapping_shl(13) as u16;
        let frame = self.session().binary_frame();
        let members: Vec<u64> = team.members().collect();
        let mut finished = true;
        // The walk only turns members' bodies; nothing in it reaches the team.
        for member in members {
            let blocks_landing = self.entities().flight_attitude(member).blocks_landing();
            let Some(entity) = self.entities().get(member) else {
                finished = false;
                continue;
            };
            match crate::sim::movement::motion_query::is_moving(entity, blocks_landing) {
                Some(true) => finished = false,
                Some(false) => {
                    if self.entities().body_facing_current(member, frame) != Some(desired) {
                        self.team_member_turn(member, desired);
                    }
                }
                None => {
                    log::error!("Team {team_id} Script42 member {member} has no active locomotor");
                    finished = false;
                }
            }
        }
        if finished && let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
            team.advance_pending = true;
        }
    }

    /// Script16 / Team6ECCE0..6ECE51, dispatched at6E962A. First takes
    /// the waypoint's Cell; an empty focus does so again only when the
    /// current script argument is in range (A..ZZ in gamemd, A..ZZZ in VERA). On the global
    /// frame modulo ftol([AI]PatrolScan*900), the shared LeadershipRating
    /// leader asks GreatestThreat(1, its Location, false). A found object
    /// replaces the mission target. An empty scan clears a non-waypoint
    /// target; it does not immediately return to the waypoint in that visit.
    /// Object focus uses CoordinateAttack; Cell/NULL uses CoordinateMove.
    /// No RNG draw, timer write or detach in the handler; its shared setters
    /// retain member/radio/target cleanup. Steam gamemd;
    /// original instructions and reader, tools/team_recruit_oracle.py --patrol.
    /// Invalid modded periods whose IDIV faults natively skip scanning here
    /// with an error, retaining normal movement. This safety policy does not
    /// affect retail periods and is not claimed as native parity.
    ///
    /// Two sim-scale deviations from native order (update order and
    /// same-frame effects), both on only with batched target scans
    /// (`Simulation::batch_target_scans`), pending side-by-side play:
    /// - Each team scans where the frame plus its own phase is a multiple of
    ///   the period ([`Self::patrol_scan_due`]), so the teams' scans spread
    ///   over the period instead of all falling on one frame, and, as the
    ///   team updates on its own turn ([`Simulation::team_ai_pass`]), on the
    ///   first own turn from that frame. A team still scans once a period,
    ///   but up to a period less one frame (13 frames with retail's 14)
    ///   sooner or up to 16 later than natively, so it turns on a threat
    ///   that much sooner or later.
    /// - A leader whose scan is due as the team step begins has it answered
    ///   then, beside the other teams' (`techno_ai::scan_batch`), and its
    ///   scan here takes that answer while the leader stands as it did. The
    ///   answer does not see what the step's earlier updates changed, such as
    ///   an order another team gave its members; the next scan, a period
    ///   later, does.
    fn team_action_patrol_waypoint(
        &mut self,
        team_id: u64,
        waypoint: i32,
        first: bool,
        patrol_period: i32,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        // Scenario68BCE0 resolves even a missing/out-of-range waypoint to
        // CellStruct::Empty before asking the existing canonical Map owner.
        let waypoint_target = canonical_team_cell(
            self.resolved_terrain(),
            self.session().waypoint_cell(waypoint).unwrap_or((0, 0)),
        );
        if first {
            self.team_assign_mission_target(team_id, Some(waypoint_target.target_kind()), rules);
            self.apply_call_follow_ups(rules, effects);
        }
        if self
            .team_script_vm()
            .vm()
            .teams
            .get(&team_id)
            .is_some_and(|team| {
                team.focus.is_none()
                    && script_action_at(
                        self.team_script_vm()
                            .vm()
                            .definitions
                            .script(team.script_id),
                        team.cursor,
                    )
                    .is_some_and(|action| {
                        crate::map::waypoints::waypoint_slot(action.argument).is_some()
                    })
            })
        {
            self.team_assign_mission_target(team_id, Some(waypoint_target.target_kind()), rules);
            self.apply_call_follow_ups(rules, effects);
        }
        match patrol_scan_due(
            patrol_period,
            self.target_scans_batched(),
            self.session().binary_frame(),
            team_id,
        ) {
            Some(true) => {
                if let Some(leader) = team_leader(
                    self.object_placement_scope_depth(),
                    self.entities(),
                    self.interner(),
                    self.team_script_vm().vm(),
                    team_id,
                    rules,
                ) {
                    self.team_patrol_scan(team_id, leader, waypoint_target, rules, registry, effects);
                }
            }
            Some(false) => {}
            None => log::error!("Team {team_id} Script16 has an invalid PatrolScan divisor"),
        }
        self.team_patrol_orders(team_id, rules, registry, effects);
    }

    /// Script 16's due scan by `leader`, a target scan with the patrol mask
    /// around the leader's own location: a threat it finds, or with none a
    /// focus that is not the waypoint, becomes the team's mission target.
    /// Returns whether it assigned one; without, the team and the members'
    /// orders stand as they were. A steady patrol runs this step alone
    /// (`team_ai::continue_steady`).
    fn team_patrol_scan(
        &mut self,
        team_id: u64,
        leader: u64,
        waypoint_target: TeamTarget,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let threat = self.direct_greatest_threat(rules, registry, leader, ScanMission::Guard);
        let focus = self
            .team_script_vm()
            .vm()
            .teams
            .get(&team_id)
            .and_then(|team| team.focus);
        // The focus and the waypoint are compared as retained pointers, the
        // shared off-map cell included.
        let assign = threat.is_some()
            || focus.is_none_or(|focus| {
                !NavTargetRef::from(focus.target_kind()).same_pointer(
                    waypoint_target.target_kind().into(),
                    self.resolved_terrain(),
                )
            });
        if assign {
            self.team_assign_mission_target(
                team_id,
                threat.map(TeamTarget::from).map(TeamTarget::target_kind),
                rules,
            );
            self.apply_call_follow_ups(rules, effects);
        }
        assign
    }

    /// Script 16's orders after its scan: the members attack an object focus
    /// and move to any other.
    fn team_patrol_orders(
        &mut self,
        team_id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(team) = self.team_script_vm().vm().teams.get(&team_id) else {
            return;
        };
        match team.focus {
            Some(TeamTarget::Object(_)) => {
                self.team_coordinate_attack(team_id, rules, effects);
            }
            Some(TeamTarget::Cell { .. }) => {
                self.team_coordinate_move(team_id, rules, registry, effects);
            }
            None if team.mission_target.is_some() => {
                self.team_coordinate_move(team_id, rules, registry, effects);
            }
            None => {}
        }
    }

    /// Script action 11 (`0x006ED7E0`, `first` unread): each live member
    /// joins up as in `Regroup`; each live joined member not fighting takes
    /// mission `mission` (clearing its archive target, target and
    /// destination) once idle and not already on it (a Guard order spares an
    /// unloading member); one without a destination more than twice stray
    /// from the centre is first pulled back to the centre's cell, unless the
    /// mission is Area Guard. The action never finishes.
    fn team_action_do_mission(
        &mut self,
        team_id: u64,
        mission: i32,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        if !self.team_script_vm().vm().teams.contains_key(&team_id) {
            return;
        }
        // The walk reads a copy: a member's join or move can change the list.
        let members = self.team_script_vm_mut().vm_mut().copy_members(team_id);
        for (position, &member) in members.iter().enumerate() {
            let Some((zone, mut initiated)) = self
                .team_script_vm()
                .vm()
                .teams
                .get(&team_id)
                .map(|team| (team.zone, team.member_initiated(position, member)))
            else {
                break;
            };
            let Some((mut entity, mut core)) = self.entities().get_with_core(member) else {
                continue;
            };
            if !core.status().is_object_alive() {
                continue;
            }
            if member_awaits_join_up(
                core.status(),
                core.health(),
                initiated,
                self.object_placement_scope_active(),
            ) {
                self.team_member_join_up(team_id, position, member, rules);
                self.apply_call_follow_ups(rules, frame_effects);
                let Some(joined) = self.entities().get_with_core(member) else {
                    continue;
                };
                (entity, core) = joined;
                initiated = team_member_initiated(
                    self.team_script_vm().vm(),
                    team_id,
                    position,
                    member,
                );
            }
            if !member_is_live_joined(
                entity,
                core.status(),
                core.health(),
                initiated,
                self.object_placement_scope_active(),
            ) || core.attack_target().target().is_some()
            {
                continue;
            }
            if entity.navigation.nav_com().is_none() {
                let stray = team_stray(self.team_script_vm().vm(), team_id, rules);
                if team_member_distance(
                    self.entities(),
                    self.voxel_anims(),
                    self.terrain_objects(),
                    self.resolved_terrain(),
                    entity,
                    zone,
                ) > stray.wrapping_mul(2)
                    && mission != MissionType::AreaGuard as i32
                {
                    self.team_member_queue_mission(member, MissionType::Move, rules);
                    self.team_member_set_destination(member, zone, rules);
                    self.apply_call_follow_ups(rules, frame_effects);
                    self.team_member_queue_mission(member, MissionType::Move, rules);
                    let cell = zone.and_then(|zone| {
                        team_target_cell_of_coord(
                            self.entities(),
                            self.voxel_anims(),
                            self.terrain_objects(),
                            self.resolved_terrain(),
                            zone,
                        )
                    });
                    self.team_member_set_destination(member, cell, rules);
                    self.apply_call_follow_ups(rules, frame_effects);
                    continue;
                }
            }
            let Some((entity, hot)) = self.entities().get_with_hot(member) else {
                continue;
            };
            if hot.attack_target().target().is_some() || entity.navigation.nav_com().is_some() {
                continue;
            }
            let current = hot.mission().effective().raw();
            if current == mission
                || (mission == MissionType::Guard as i32 && current == MissionType::Unload as i32)
            {
                continue;
            }
            self.team_member_set_archive_target(member, None);
            self.team_member_queue_mission_id(member, MissionId::from_raw(mission), rules);
            self.team_member_clear_target(member, rules);
            self.apply_call_follow_ups(rules, frame_effects);
            self.team_member_set_destination(member, None, rules);
            self.apply_call_follow_ups(rules, frame_effects);
        }
        self.team_script_vm_mut()
            .vm_mut()
            .restore_member_ids(members);
    }

    /// Script action 14 (`0x006ED200`, `first` unread), load onto transport.
    /// The transport is the first member, in list order, whose type's
    /// `Passengers=` is above its passenger count (`+0x114`) and that is a
    /// vehicle, or an aircraft with [`team_air_transports`]; with none
    /// the action is finished (`0x006ED25A..0x006ED2CA`). While the transport
    /// is in radio contact (`0x0065AE30`) the action waits. Otherwise, while
    /// the team has more than one member (`+0x48`, read before each), each
    /// member joins up as in `Regroup`, and the first live joined one other
    /// than the transport whose mission (`vt+0x184`) is not Enter takes Enter
    /// with its target cleared and the transport as its destination; the
    /// action then returns, so one member is ordered per update
    /// (`0x006ED492..0x006ED4BD`). While any live joined member but the
    /// transport is left, the action waits. Once none is (a passenger leaves
    /// the team as it boards, by its Conceal's Foot `Detach_All`,
    /// `0x004D9744`), a `TransportsReturnOnUnload=` TeamType's transport
    /// archives the cell holding its Location (`0x006ED43F..0x006ED47C`), and
    /// the action is finished. An infantryman's destination setter makes the
    /// transport his radio contact (`0x0051AC25..0x0051AD17`), so the next
    /// member is ordered once he has boarded and his Limbo broke it.
    /// Join-up's notes and the ordered member's target and destination
    /// notes wait for `team_run_action`'s drain after the action. Sim-scale
    /// deviation (native applies them inside the walk) with the same
    /// outcome: the walk reads the team, each member's own mission,
    /// `+0x689` and position, and the transport's radio contacts before it
    /// starts, none of which the notes write. A sent aircraft (live joined
    /// while not initiated) now takes Enter before its destination, which
    /// reads Enter only for a Building (`0x0041AA80`); a transport member
    /// sent to a member centre breaks contact with an infantryman walking
    /// aboard it (`0x00741AD1..0x00741B22`, which clears the contact and
    /// changes no mission) after the walk's Enter order instead of before.
    fn team_action_load_onto_transport(&mut self, team_id: u64, rules: &RuleSet) {
        let transport_class =
            if team_air_transports(self.interner(), self.team_script_vm().vm(), team_id, rules) {
                EntityCategory::Aircraft
            } else {
                EntityCategory::Unit
            };
        if !self.team_script_vm().vm().teams.contains_key(&team_id) {
            return;
        }
        // The walk reads a copy: a member's join or move can change the list.
        let members = self.team_script_vm_mut().vm_mut().copy_members(team_id);
        'walk: {
            let transport = members.iter().copied().find(|&member| {
                self.entities().get(member).is_some_and(|entity| {
                    entity.category() == transport_class
                        && self
                            .interner()
                            .object_type(entity.type_ref(), rules)
                            .is_some_and(|object| {
                                i64::from(entity.passenger_role().passenger_count())
                                    < i64::from(object.passengers)
                            })
                })
            });
            let Some(transport) = transport else {
                if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
                break 'walk;
            };
            if self
                .entities()
                .get(transport)
                .is_some_and(|entity| !entity.seldom.radio_contacts.is_empty())
            {
                break 'walk;
            }
            let mut waiting = false;
            for (position, &member) in members.iter().enumerate() {
                if self
                    .team_script_vm()
                    .vm()
                    .teams
                    .get(&team_id)
                    .is_none_or(|team| team.members.len() <= 1)
                {
                    break;
                }
                self.team_member_join_up(team_id, position, member, rules);
                let Some((entity, hot)) = self.entities().get_with_hot(member) else {
                    continue;
                };
                if member == transport
                    || !member_is_live_joined(
                        entity,
                        hot.status(),
                        hot.health(),
                        team_member_initiated(
                            self.team_script_vm().vm(),
                            team_id,
                            position,
                            member,
                        ),
                        self.object_placement_scope_active(),
                    )
                {
                    continue;
                }
                waiting = true;
                if hot.mission().effective() != MissionId::from_known(MissionType::Enter) {
                    self.team_member_queue_mission(member, MissionType::Enter, rules);
                    self.team_member_clear_target(member, rules);
                    self.team_member_set_destination(
                        member,
                        Some(TeamTarget::Object(transport)),
                        rules,
                    );
                    break 'walk;
                }
            }
            if waiting {
                break 'walk;
            }
            let vm = self.team_script_vm().vm();
            if vm
                .teams
                .get(&team_id)
                .is_some_and(|team| vm.transports_return_on_unload(team))
                && let Some(entity) = self.entities().get(transport)
            {
                // Team6ED44C..6ED47C: raw Location -> ONE Map565730 lookup,
                // then SetArchiveTarget. Object+1BC would query twice.
                let physical = position_world_coord(&entity.position);
                let (x, y) = self.resolved_terrain().map_or(
                    ((physical.x / 256) as i16, (physical.y / 256) as i16),
                    |terrain| {
                        let cells = NativeCellQuery::canonical(terrain);
                        cells.coord(cells.lookup_world(physical.x, physical.y))
                    },
                );
                self.team_member_set_archive_target(
                    transport,
                    Some(crate::sim::combat::TargetKind::Cell(x as u16, y as u16)),
                );
            }
            if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
                team.advance_pending = true;
            }
        }
        self.team_script_vm_mut()
            .vm_mut()
            .restore_member_ids(members);
    }

    /// Script action 54 (`0x006EFA10`), regroup at base: on its first frame
    /// the team's mission target becomes the cell `AISafeDistance=` cells
    /// from the leader's base centre towards its enemy's (a facing drawn
    /// with `RandomRanged(0, 255)` on the Scenario stream without an enemy):
    /// the passable 3x3 area nearest that cell (FNPC), or the off-map cell
    /// `(0, 0)` without one, which the action does not check. Each frame the
    /// team moves there. Ares TeamClass_GatherAtFriendlyBase_Distance
    /// (1003A2A0, hook 0x6EFB69) makes the distance `argument` plus
    /// `[General] AIFriendlyDistance=`, else `AISafeDistance=`.
    fn team_action_regroup_at_base(
        &mut self,
        team_id: u64,
        argument: i32,
        first: bool,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        if first
            && let Some(leader) = team_leader(
                self.object_placement_scope_depth(),
                self.entities(),
                self.interner(),
                self.team_script_vm().vm(),
                team_id,
                rules,
            )
        {
            let Some(entity) = self.entities().get(leader) else {
                return;
            };
            let owner = entity.owner();
            let speed_type = self
                .object_type(entity.type_ref(), rules)
                .map(|object| object.speed_type);
            let enemy = crate::sim::house_state::house_state_for_owner_id(self.houses(), owner)
                .and_then(|house| house.enemy_house());
            let cells = self
                .resolved_terrain()
                .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
            // 6EFAAE/6EFAF7: preserve the shared Map/Dummy query order.
            let [own_x, own_y, _] =
                house_base_coordinate(self.houses(), owner, cells.as_ref(), rules.ra2());
            let own = [own_x, own_y];
            let enemy = enemy.map(|enemy| {
                let [x, y, _] =
                    house_base_coordinate(self.houses(), enemy, cells.as_ref(), rules.ra2());
                [x, y]
            });
            let distance = if rules.ares_form() {
                argument.wrapping_add(
                    rules
                        .ares_general()
                        .ai_friendly_distance(rules.general.ai_safe_distance),
                )
            } else {
                rules.general.ai_safe_distance
            };
            let seed = regroup_seed_cell(own, enemy, distance, || self.scenario_random_i32(0, 255));
            self.team_assign_gather_cell(team_id, seed, speed_type, rules);
            self.apply_call_follow_ups(rules, frame_effects);
        }
        self.team_coordinate_move(team_id, rules, registry, frame_effects);
    }

    /// Script action 53 (`0x006EF700`), gather at the enemy base: on its
    /// first frame the team's mission target becomes the passable 3x3 area
    /// (FNPC) nearest the cell `AISafeDistance=` cells from the enemy's base
    /// centre towards the team's own (the leader's location without a
    /// base), or the off-map cell `(0, 0)` without one, which the action
    /// does not check. Without members, or when the leader's house has no
    /// enemy with a base, the action finishes at once instead. Each later
    /// frame the team moves there. Ares TeamClass_GatherAtEnemyBase_Distance
    /// (1003A270, hook 0x6EF8A1) adds `argument` to `AISafeDistance=`.
    fn team_action_gather_at_enemy_base(
        &mut self,
        team_id: u64,
        argument: i32,
        first: bool,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        if !first {
            self.team_coordinate_move(team_id, rules, registry, frame_effects);
            return;
        }
        let gather = team_leader(
            self.object_placement_scope_depth(),
            self.entities(),
            self.interner(),
            self.team_script_vm().vm(),
            team_id,
            rules,
        )
        .and_then(|leader| {
            let entity = self.entities().get(leader)?;
            let owner = entity.owner();
            let enemy = crate::sim::house_state::house_state_for_owner_id(self.houses(), owner)?
                .enemy_house()?;
            let cells = self
                .resolved_terrain()
                .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
            // 6EF7C0 precedes 6EF812; an empty enemy base returns before
            // querying the own base, including its Map/Dummy side effects.
            let enemy = house_base_coordinate(self.houses(), enemy, cells.as_ref(), rules.ra2());
            if enemy == [0, 0, 0] {
                return None;
            }
            let own = house_base_coordinate(self.houses(), owner, cells.as_ref(), rules.ra2());
            let distance = if rules.ares_form() {
                argument.wrapping_add(rules.general.ai_safe_distance)
            } else {
                rules.general.ai_safe_distance
            };
            let seed = gather_seed_cell(
                [own[0], own[1]],
                [enemy[0], enemy[1]],
                crate::sim::movement::ground_pose::position_world_xy(&entity.position),
                distance,
            )?;
            let speed_type = self
                .object_type(entity.type_ref(), rules)
                .map(|object| object.speed_type);
            Some((seed, speed_type))
        });
        let Some((seed, speed_type)) = gather else {
            if let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
                team.advance_pending = true;
            }
            return;
        };
        self.team_assign_gather_cell(team_id, seed, speed_type, rules);
        self.apply_call_follow_ups(rules, frame_effects);
        self.team_coordinate_move(team_id, rules, registry, frame_effects);
    }

    /// Actions 53 and 54's mission target (`0x006EF947..0x006EF9AB`,
    /// `0x006EFBEE..0x006EFC59`, the same FNPC arguments): the passable 3x3
    /// area nearest `seed` for the leader's `speed_type`, or the cell
    /// `(0, 0)` without one.
    fn team_assign_gather_cell(
        &mut self,
        team_id: u64,
        seed: (i32, i32),
        speed_type: Option<crate::rules::locomotor_type::SpeedType>,
        rules: &RuleSet,
    ) {
        let playfield_bounds = self.playfield_bounds();
        let playfield_size_height = self.playfield_size_height();
        let cell = speed_type
            .and_then(|speed_type| {
                nearby_passable_cell(
                    playfield_bounds,
                    playfield_size_height,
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
                    NearbyArgs::plain(
                        PassabilityArgs {
                            speed_type,
                            required_zone_id: None,
                            movement_zone: crate::rules::locomotor_type::MovementZone::Normal,
                            bridge_aware_zone: false,
                        },
                        NearbyFootprint::new(3, 3),
                    ),
                )
            })
            .unwrap_or((0, 0));
        // Gather53/54: Map5657A0 at6EF99F/6EFC4F precedes the setter.
        let target = canonical_team_cell(self.resolved_terrain(), (cell.0 as i16, cell.1 as i16));
        self.team_assign_mission_target(team_id, Some(target.target_kind()), rules);
    }

    /// Script action 58 (`0x006EE5C0`), move to own building: on its first
    /// frame the team's mission target becomes a passable cell (FNPC, in the
    /// leader's zone) nearest the top-left cell of the leader's house's
    /// building of BuildingType `argument & 0xFFFF` that
    /// `FindOwnBuilding @ 0x006EEEA0` picks by mode `argument >> 16`
    /// (unsigned); with none, the action finishes at once. While the team
    /// has a mission target it moves there (`Coordinate_Move`), finishing
    /// when it has arrived.
    ///
    /// Not ported: the first frame's move for a team already holding a
    /// mission target (`0x006EE5D9`), unreachable because the step clears it
    /// just before.
    fn team_action_move_to_own_building(
        &mut self,
        team_id: u64,
        argument: i32,
        first: bool,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        if first
            && let Some(leader) = team_leader(
                self.object_placement_scope_depth(),
                self.entities(),
                self.interner(),
                self.team_script_vm().vm(),
                team_id,
                rules,
            )
            && let Some(building) = team_find_own_building(
                self.entities(),
                self.houses(),
                self.resolved_terrain(),
                leader,
                argument,
            )
            && let Some(cell) = team_building_approach_cell(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.occupancy(),
                self.raw_cell_occupation(),
                self.entities(),
                self.interner(),
                self.terrain_objects(),
                self.zone_grid(),
                self.path_grid(),
                self.resolved_terrain(),
                self.overlay_grid(),
                self.session().binary_frame(),
                leader,
                building,
                rules,
            )
        {
            // TeamMoveToOwnBuilding6EE7B9 resolves the returned CellStruct.
            let target =
                canonical_team_cell(self.resolved_terrain(), (cell.0 as i16, cell.1 as i16));
            self.team_assign_mission_target(team_id, Some(target.target_kind()), rules);
            self.apply_call_follow_ups(rules, frame_effects);
        }
        let Some(team) = self.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) else {
            return;
        };
        if team.mission_target.is_some() {
            self.team_coordinate_move(team_id, rules, registry, frame_effects);
        } else {
            team.advance_pending = true;
        }
    }
}

/// Keep the existing first-refusal diagnostic for unported action paths.
fn refuse_team_script_action(teams: &mut TeamScriptVm, team_id: u64, action_id: i32) {
    if let Some(team) = teams.teams.get_mut(&team_id)
        && team.refusal.is_none()
    {
        team.refusal = Some(TeamScriptRefusal::UnsupportedAction { action_id });
        log::warn!("TeamClass::AI: team {team_id} stays on unported script action {action_id}");
    }
}

/// Sole IsMovingToWaypointOutsidePlayfield6EC300 port. All Foot and
/// Aircraft consumers use the same Team cursor, Scenario waypoint owner
/// and height-aware Map578460(mode1) lookup, including shared Dummy writes.
fn team_is_moving_outside_playfield(
    playfield_bounds: Option<PlayfieldBounds>,
    session: &ScenarioSession,
    teams: &TeamScriptVm,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    team_id: u64,
) -> bool {
    teams
        .team_step_waypoint(team_id)
        .and_then(|index| session.waypoint_cell(index))
        .is_some_and(|(x, y)| {
            !crate::sim::cell_rect::cell_is_in_playfield_height_aware(
                (i32::from(x), i32::from(y)),
                playfield_bounds,
                terrain,
            )
        })
}

pub(crate) fn member_team_is_moving_outside_playfield(
    playfield_bounds: Option<PlayfieldBounds>,
    session: &ScenarioSession,
    teams: &TeamScriptVm,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    member: u64,
) -> bool {
    teams
        .member_action3_waypoint(member)
        .and_then(|index| session.waypoint_cell(index))
        .is_some_and(|(x, y)| {
            !crate::sim::cell_rect::cell_is_in_playfield_height_aware(
                (i32::from(x), i32::from(y)),
                playfield_bounds,
                terrain,
            )
        })
}

/// Map5657A0 before a Team retains its Cell pointer. Real cells use the
/// selected allocation's coordinates; a miss retains its invalid request
/// as the Dummy token. Later virtual queries read that allocation's live
/// state through the shared target-coordinate owner.
pub fn canonical_team_cell(
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    (x, y): (i16, i16),
) -> TeamTarget {
    let (x, y) = resolved_terrain.map_or((x, y), |terrain| {
        terrain.native_cell_coord(terrain.native_cell_identity((x, y)))
    });
    TeamTarget::Cell { x, y }
}

/// Whether `team_id`'s Script16 scans in this update
/// (`0x006ECD40..0x006ECD63`): the signed global frame (`0x00A8ED84`)
/// modulo `ftol([AI] PatrolScan= * 900)` is zero; `None` for a period
/// whose IDIV faults. With batched target scans (sim-scale deviations,
/// see [`Self::team_action_patrol_waypoint`]) the frame first gains the
/// team's phase, its id modulo the period's size: team ids rise with
/// construction and are saved, so the phase keeps no state of its own.
/// The scan then runs on the team's own turn ([`Self::team_own_turn`])
/// when such a frame fell since its last one: the remainder is below the
/// frames between the turns. A period shorter than that scans on every
/// own turn. The team pass finds `period` once for every team.
pub(super) fn patrol_scan_due(
    period: i32,
    scans_batched: bool,
    binary_frame: u32,
    team_id: u64,
) -> Option<bool> {
    let frame = binary_frame as i32;
    let Some(turns) = team_update_period(scans_batched) else {
        return frame.checked_rem(period).map(|remainder| remainder == 0);
    };
    // Below the period's size, at most 2^31, so it fits.
    let phase = (team_id % u64::from(period.unsigned_abs().max(1))) as i32;
    let remainder = frame.wrapping_add(phase).checked_rem(period)?;
    Some(
        team_own_turn(scans_batched, binary_frame, team_id)
            && (0..turns as i32).contains(&remainder),
    )
}

/// Whether `Coordinate_Attack`'s leader check runs in `team_id`'s update:
/// on frames where the signed `Frame % 8` is 4 (`0x006EB59A..0x006EB5AE`,
/// [`attack_check_frame`]). A team that updates on its own turn (a
/// sim-scale deviation, [`Simulation::team_ai_pass`]) checks on its own
/// turn when such a frame fell since its last one.
pub(super) fn team_attack_check_due(scans_batched: bool, binary_frame: u32, team_id: u64) -> bool {
    let frame = binary_frame as i32;
    let Some(turns) = team_update_period(scans_batched) else {
        return attack_check_frame(frame);
    };
    team_own_turn(scans_batched, binary_frame, team_id)
        && frame.wrapping_sub(4).rem_euclid(8) < turns as i32
}

/// Whether team `team_id`'s TaskForce has an entry of an aircraft type
/// with `Passengers=` above 0 (6EF470), which makes actions 14 and 8 take only
/// aircraft as transports (`0x006ED203..0x006ED258`,
/// `0x006EF2BD..0x006EF323`); otherwise only vehicles. No retail
/// AircraftType has `Passengers=`. Reinforcement65DDAB uses this same
/// decision before separating its Full transport/member chains.
pub(super) fn team_air_transports(
    interner: &StringInterner,
    teams: &TeamScriptVm,
    team_id: u64,
    rules: &RuleSet,
) -> bool {
    let vm = teams;
    vm.teams.get(&team_id).is_some_and(|team| {
        vm.task_force_entries(team).iter().any(|entry| {
            entry.member_type.category == ObjectCategory::Aircraft
                && rules
                    .object_in_category(
                        entry.member_type.category,
                        interner.resolve(entry.member_type.id),
                    )
                    .is_some_and(|object| object.passengers > 0)
        })
    })
}

/// The member with the highest `LeadershipRating=` (signed, the first in
/// list order on a tie) among the live joined members, else the head
/// (`0x006EE621..0x006EE683`, `0x006EFA2B..0x006EFA81`), also the
/// shared GetLeader6EC3D0 called by House50D170.
pub(crate) fn team_leader(
    object_placement_scope_depth: u32,
    entities: &EntityStore,
    interner: &StringInterner,
    teams: &TeamScriptVm,
    team_id: u64,
    rules: &RuleSet,
) -> Option<u64> {
    let team = teams.teams.get(&team_id)?;
    let mut leader = team.members.first()?.id;
    let mut best = -1i32;
    for member in &team.members {
        let Some((entity, core)) = entities.get_with_core(member.id) else {
            continue;
        };
        let rating = interner
            .object_type(entity.type_ref(), rules)
            .map_or(0, |object| object.leadership_rating);
        if member_is_live_joined(
            entity,
            core.status(),
            core.health(),
            member.initiated,
            object_placement_scope_active(object_placement_scope_depth),
        ) && rating > best
        {
            leader = member.id;
            best = rating;
        }
    }
    Some(leader)
}

/// `FindOwnBuilding @ 0x006EEEA0` over the leader's house's buildings
/// (House `+0x68`, in order, with no liveness filter) of BuildingType
/// index `argument & 0xFFFF`, by mode `argument >> 16`
/// ([`own_building_pick`]).
fn team_find_own_building(
    entities: &EntityStore,
    houses: &Houses,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    leader: u64,
    argument: i32,
) -> Option<u64> {
    let index = argument & 0xFFFF;
    let mode = (argument as u32) >> 16;
    let (leader, leader_status) = entities.get_with_status(leader)?;
    let house = crate::sim::house_state::house_state_for_owner_id(houses, leader.owner())?;
    let terrain = resolved_terrain;
    let buildings: Vec<(u64, [i32; 3])> = house
        .base_projection()
        .buildings()
        .iter()
        .filter_map(|&id| {
            let (building, building_status) = entities.get_with_status(id)?;
            (building.seldom.type_facts.base_plan_type_index() == index)
                .then(|| (id, location_xyz(building, building_status.on_bridge(), terrain)))
        })
        .collect();
    own_building_pick(
        &buildings,
        location_xyz(leader, leader_status.on_bridge(), terrain),
        mode,
        |building| building_threat(entities, houses, resolved_terrain, leader.owner(), building),
    )
}

/// Action 58's destination (`0x006EE6A5..0x006EE7C8`): FNPC from the
/// building's top-left cell (Location `/256`, truncating) for the
/// leader's `SpeedType=` and `MovementZone=`, restricted to the leader's
/// zone (`GetZoneID @ 0x0056D230` at its cell and bridge), one cell wide.
fn team_building_approach_cell(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    leader: u64,
    building: u64,
    rules: &RuleSet,
) -> Option<(u16, u16)> {
    let (leader, leader_status) = entities.get_with_status(leader)?;
    let object = interner.object_type(leader.type_ref(), rules)?;
    let building = entities.get(building)?;
    let location = position_world_coord(&building.position);
    let seed = (
        i32::from((location.x / 256) as i16),
        i32::from((location.y / 256) as i16),
    );
    let leader_location = position_world_coord(&leader.position);
    let leader_cell = (
        (leader_location.x / 256) as u16,
        (leader_location.y / 256) as u16,
    );
    let terrain = resolved_terrain?;
    let zone = zone_grid?.get_zone_id_native(
        terrain,
        leader_cell,
        object.movement_zone,
        leader_status.on_bridge(),
    )?;
    nearby_passable_cell(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        raw_occupation,
        entities,
        terrain_objects,
        zone_grid,
        path_grid,
        resolved_terrain,
        overlays,
        binary_frame,
        seed,
        NearbyArgs::plain(
            PassabilityArgs {
                speed_type: object.speed_type,
                required_zone_id: Some(zone),
                movement_zone: object.movement_zone,
                bridge_aware_zone: false,
            },
            NearbyFootprint::SINGLE,
        ),
    )
    .filter(|&cell| cell != (0, 0))
}


/// `Find_Best_Target_Building @ 0x006EEBD0` as actions 46, 47 and 56 call it
/// (`0x006EE32B..0x006EE376`, `0x006EE411..0x006EE45D`, `0x006EFF5D..0x006EFFAF`):
/// `unit` is the first member for 46/47, the selected leader for 56.
/// BuildingType index `argument & 0xFFFF`, mode
/// `(argument >> 16) & 0xFFFF`, the unit's house's enemy (`+0x5600`) and
/// the TeamType's `OnlyTargetHouseEnemy=` (`+0xF7`), over every building
/// in construction order (BuildingClass::Array, [`target_building_pick`]).
pub(super) fn team_find_target_building(
    entities: &EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    teams: &TeamScriptVm,
    houses: &Houses,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    team_id: u64,
    unit: u64,
    argument: i32,
) -> Option<u64> {
    let index = argument & 0xFFFF;
    let mode = (argument as u32) >> 16;
    let (unit_entity, unit_status) = entities.get_with_status(unit)?;
    let owner = unit_entity.owner();
    let enemy = houses.get(&owner).and_then(|house| house.enemy_house());
    let terrain = resolved_terrain;
    let buildings: Vec<TargetBuilding> = entities
        .iter_sorted()
        .filter(|(_, building)| {
            building.category().is_structure()
                && building.seldom.type_facts.base_plan_type_index() == index
        })
        .map(|(id, building)| TargetBuilding {
            id,
            location: location_xyz(building, entities.on_bridge(id), terrain),
            enemy_owned: Some(building.owner()) == enemy,
            allied: alliances.is_allied(interner, owner, building.owner()),
            passive: houses
                .get(&building.owner())
                .is_some_and(|house| house.multiplay_passive()),
        })
        .collect();
    let vm = teams;
    let only_enemy = vm
        .teams
        .get(&team_id)
        .and_then(|team| team.team_type_id)
        .and_then(|id| vm.definitions.team_type_ini(id))
        .is_some_and(|metadata| metadata.only_target_house_enemy);
    target_building_pick(
        &buildings,
        location_xyz(unit_entity, unit_status.on_bridge(), terrain),
        mode,
        only_enemy,
        |building| building_threat(entities, houses, resolved_terrain, owner, building),
    )
}

/// The threat `owner`'s house map holds at the cell of `building`'s
/// GetCoords (vt+0x48, its foundation centre; `0x0056BCD0`), as
/// FindOwnBuilding and Find_Best_Target_Building score it.
fn building_threat(
    entities: &EntityStore,
    houses: &Houses,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    owner: InternedId,
    building: u64,
) -> i32 {
    let coords = entities
        .get_with_status(building)
        .map(|(building, status)| {
            crate::sim::movement::ground_pose::object_get_coords(
                building,
                status.on_bridge(),
                terrain,
            )
        })
        .expect("a scored building is live");
    let cell = crate::util::lepton::lepton_to_cell_packed;
    house_threat_at_cell(houses, terrain, owner, (cell(coords.x), cell(coords.y)))
        .expect("building scoring requires its native House threat source")
}


/// Action 5's guard time (`0x006E97DA..0x006E97E9`): `argument * 15`
/// frames, wrapping.
pub(super) const fn guard_frames(argument: i32) -> i32 {
    argument.wrapping_mul(15)
}

/// Action 54's seed cell (`0x006EFAA3..0x006EFBEF`): the cell
/// `safe_distance` cells from the house's base centre `own` towards the
/// enemy's base centre, or along a facing of `draw() << 8` (the low byte of
/// `RandomRanged(0, 255)`) without an enemy.
pub(super) fn regroup_seed_cell(
    own: [i32; 2],
    enemy: Option<[i32; 2]>,
    safe_distance: i32,
    draw: impl FnOnce() -> i32,
) -> (i32, i32) {
    let facing = match enemy {
        None => (draw() as u16 & 0xFF) << 8,
        Some(enemy) => facing_towards(own, enemy),
    };
    safe_distance_cell(own, facing, safe_distance)
}

/// Action 53's seed cell (`0x006EF7B9..0x006EF93E`): `safe_distance` cells
/// from the enemy's base centre `enemy` towards the house's own `own`, or
/// towards the leader's location `leader` when the house has no base; none
/// when the enemy has no base.
pub(super) fn gather_seed_cell(
    own: [i32; 2],
    enemy: [i32; 2],
    leader: [i32; 2],
    safe_distance: i32,
) -> Option<(i32, i32)> {
    if enemy == [0, 0] {
        return None;
    }
    let own = if own == [0, 0] { leader } else { own };
    Some(safe_distance_cell(
        enemy,
        facing_towards(enemy, own),
        safe_distance,
    ))
}

/// `Coordinate_Attack`'s leader check runs when the signed `Frame % 8` is 4
/// (`0x006EB59A..0x006EB5AE`).
pub(super) const fn attack_check_frame(frame: i32) -> bool {
    frame % 8 == 4
}

/// The facing from `from` to `to` (`0x004CAE30` on the XY delta).
fn facing_towards(from: [i32; 2], to: [i32; 2]) -> u16 {
    crate::util::direction_tables::facing16_from_delta(
        to[0].wrapping_sub(from[0]),
        to[1].wrapping_sub(from[1]),
    )
}

/// Actions 53 and 54's seed (`0x006EF853..0x006EF93E`,
/// `0x006EFAA3..0x006EFBEF`): the point `safe_distance` cells (`<< 8`
/// leptons) from `from` along `facing`, as a cell of its truncated
/// quotients.
pub(super) fn safe_distance_cell(from: [i32; 2], facing: u16, safe_distance: i32) -> (i32, i32) {
    let point =
        crate::util::native_trig::facing_step_world_xy(from, facing, safe_distance.wrapping_shl(8));
    (
        i32::from((point[0] / 256) as i16),
        i32::from((point[1] / 256) as i16),
    )
}

/// ScriptExt::WaitUntillFullAmmoAction (0.2) and WaitUntilFullAmmoAction.
/// Only the first member still reloading can issue a return order this tick.
fn phobos_wait_until_full_ammo(
    sim: &mut Simulation,
    team_id: u64,
    action: i32,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    let Some(team) = sim.team_script_vm().vm().teams.get(&team_id) else {
        return;
    };
    let waiting = team.members().find_map(|id| {
        let (entity, core) = sim.entities().get_with_core(id)?;
        if !core.is_alive()
            || core.status().in_limbo()
            || (action == 10101
                && (!core.status().is_object_alive() || entity.sinking().is_active()))
        {
            return None;
        }
        let ty = sim.interner().object_type(entity.type_ref(), rules)?;
        if ty.ammo <= 0 || member_ammo(entity, ty) >= ty.ammo {
            return None;
        }
        let aircraft = entity.category().is_aircraft();
        let reloads = if aircraft {
            ty.airport_bound
        } else {
            ty.reload != 0
        };
        reloads.then_some((id, aircraft))
    });
    match waiting {
        Some((id, true)) => {
            let airborne = sim
                .entities()
                .get_with_core(id)
                .is_some_and(|(entity, core)| {
                    crate::sim::movement::air_movement::current_fly_height(
                        entity,
                        core.status().on_bridge(),
                        sim.resolved_terrain(),
                    ) > 0
                });
            sim.team_member_clear_target(id, rules);
            if airborne && sim.entities().current_mission(id) != Some(MissionType::Enter) {
                sim.team_member_queue_mission_starting(id, MissionType::Enter, rules);
            }
            sim.apply_call_follow_ups(rules, effects);
        }
        Some((_, false)) => {} // Self-reloading ground unit.
        None => {
            if let Some(team) = sim.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
                team.advance_pending = true;
            }
        }
    }
}

/// A member's shared live ammunition (`+0x2FC`). A component-only fixture
/// without a concrete constructor retains its explicitly declared type prior.
pub(super) fn member_ammo(
    entity: &GameEntity,
    object: &crate::rules::object_type::ObjectType,
) -> i32 {
    entity.ammo().map_or(object.ammo, |ammo| ammo.current())
}

/// An object's Location (`+0x9C`) as the building finders read it.
fn location_xyz(
    entity: &GameEntity,
    on_bridge: bool,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> [i32; 3] {
    let location = crate::sim::movement::ground_pose::object_location(entity, on_bridge, terrain);
    [location.x, location.y, location.z]
}

/// The score `FindOwnBuilding` (`0x006EEF02..0x006EF0C1`) and
/// `Find_Best_Target_Building` (`0x006EEC6D..0x006EEE1F`) give a building by
/// `mode`: 0 `0x7FFFFFFF - threat`, 1 `threat`, the threat the scorer's
/// house holds at the building's GetCoords cell (each axis rounded toward
/// zero, `0x006EEC91..0x006EECB9`, `0x0056BCD0`); 2 `0x7FFFFFFF - distance`,
/// 3 `distance`, between the two
/// Locations (`Sqrt_Approx`, ftol); any other mode -1, which no building
/// beats. Distance modes never read the threat.
fn building_pick_score(
    mode: u32,
    threat: impl FnOnce() -> i32,
    location: [i32; 3],
    from: [i32; 3],
) -> i32 {
    let distance = || crate::util::native_x87::distance_3d_leptons(location, from);
    match mode {
        0 => i32::MAX.wrapping_sub(threat()),
        1 => threat(),
        2 => i32::MAX.wrapping_sub(distance()),
        3 => distance(),
        _ => -1,
    }
}

/// `FindOwnBuilding @ 0x006EEEA0`'s pick among `buildings` (id, Location)
/// from `from` (the leader's Location): the highest
/// [`building_pick_score`] (signed, the first on a tie, none at or below
/// -1). `threat_at` answers a building's threat.
pub(super) fn own_building_pick(
    buildings: &[(u64, [i32; 3])],
    from: [i32; 3],
    mode: u32,
    mut threat_at: impl FnMut(u64) -> i32,
) -> Option<u64> {
    let mut best = None;
    let mut best_score = -1i32;
    for &(id, location) in buildings {
        let score = building_pick_score(mode, || threat_at(id), location, from);
        if score > best_score {
            best_score = score;
            best = Some(id);
        }
    }
    best
}

/// A building of the searched type on `Find_Best_Target_Building`'s walk.
pub(super) struct TargetBuilding {
    pub(super) id: u64,
    /// Location (`+0x9C`).
    pub(super) location: [i32; 3],
    /// Its owner is the enemy house the caller passes.
    pub(super) enemy_owned: bool,
    /// The unit's house is allied with its owner (`IsAlliedWith @
    /// 0x004F9A50`, true for the house itself).
    pub(super) allied: bool,
    /// Its owner's type is `MultiplayPassive=` (HouseType `+0x1A6`).
    pub(super) passive: bool,
}

/// `Find_Best_Target_Building @ 0x006EEBD0`'s walk (`0x006EEC0D..0x006EEE55`)
/// over the buildings of the searched type in BuildingClass::Array order:
/// one of the enemy, of a house the unit's is not allied with, or of an
/// allied passive house is scored ([`building_pick_score`] from `from`, the
/// unit's Location). The highest of the enemy's buildings and of all
/// (signed, the first on a tie, none at or below -1) are kept, and
/// `only_enemy` (`OnlyTargetHouseEnemy=`) picks the enemy's
/// (`0x006EEE5B..0x006EEE7A`). The original also returns the enemy's when it
/// beats the overall best (`0x006EEE6D`), which it never can.
pub(super) fn target_building_pick(
    buildings: &[TargetBuilding],
    from: [i32; 3],
    mode: u32,
    only_enemy: bool,
    mut threat_at: impl FnMut(u64) -> i32,
) -> Option<u64> {
    let (mut enemy_best, mut enemy_score) = (None, -1i32);
    let (mut any_best, mut any_score) = (None, -1i32);
    for building in buildings {
        if !building.enemy_owned && building.allied && !building.passive {
            continue;
        }
        let score = building_pick_score(mode, || threat_at(building.id), building.location, from);
        if score > enemy_score && building.enemy_owned {
            enemy_score = score;
            enemy_best = Some(building.id);
        }
        if score > any_score {
            any_score = score;
            any_best = Some(building.id);
        }
    }
    if only_enemy { enemy_best } else { any_best }
}

#[cfg(all(test, tests_sim_teams))]
#[path = "force_facing_tests.rs"]
mod force_facing_tests;
#[cfg(all(test, tests_sim_teams))]
#[path = "removal_actions_tests.rs"]
mod removal_tests;
#[cfg(all(test, tests_sim_teams))]
#[path = "transport_actions_tests.rs"]
mod transport_tests;

#[cfg(all(test, tests_sim_teams))]
#[path = "unpanic_tests.rs"]
mod unpanic_tests;

#[cfg(all(test, tests_sim_teams))]
#[path = "world_actions_tests.rs"]
mod world_actions_tests;
