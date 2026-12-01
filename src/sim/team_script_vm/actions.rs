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

#[cfg(all(test, tests_sim_t_z))]
#[path = "idle_animation_tests.rs"]
mod idle_animation_tests;
use super::team_ai::{member_awaits_join_up, member_is_live_joined};
use super::{TeamScriptAction, TeamScriptRefusal, TeamScriptState, TeamTarget, script_action_at};
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::anim_class::anim_owner_coords;
use crate::sim::anim_class::spawn_anim_at_world;
use crate::sim::building_entry::foot_enter_battle_bunker;
use crate::sim::building_entry::foot_enter_bio_reactor;
use crate::sim::building_entry::foot_enter_grinder;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::find_nearby_cell::nearby_shrouded_cell;
use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint, PassabilityArgs};
use crate::sim::game_entity::store_techno_type;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::house_threat::house_threat_at_cell;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::find_blocking_object;
use crate::sim::movement::foot_mark::foot_mark_put;
use crate::sim::movement::foot_mark::foot_mark_remove;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::team_script_vm::membership::team_remove_member;
use crate::sim::team_script_vm::orders::team_member_assign_target;
use crate::sim::team_script_vm::orders::team_member_clear_target;
use crate::sim::team_script_vm::orders::team_member_commence;
use crate::sim::team_script_vm::orders::team_member_queue_mission;
use crate::sim::team_script_vm::orders::team_member_queue_mission_id;
use crate::sim::team_script_vm::orders::team_member_set_destination;
use crate::sim::team_script_vm::reinforcements::construct_team_unlimited;
use crate::sim::team_script_vm::team_ai::team_member_distance;
use crate::sim::team_script_vm::team_ai::team_member_initiated;
use crate::sim::team_script_vm::team_ai::team_own_turn;
use crate::sim::team_script_vm::team_ai::team_stray;
use crate::sim::team_script_vm::team_ai::team_target_cell_of_coord;
use crate::sim::team_script_vm::team_ai::team_target_coord;
use crate::sim::team_script_vm::team_ai::team_update_period;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::trigger_runtime::talk_bubble_set_object_and_frame;
use crate::sim::vision::FogState;
use crate::sim::wave::ActiveWaveLinks;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::DiscoveryFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::ScanBatch;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::entity_object_type;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::house_base_coordinate;
use crate::sim::world::house_by_country_index;
use crate::sim::world::lifecycle::object_placement_scope_active;
use crate::sim::world::mover_can_enter;
use crate::sim::world::request_player_outcome;
use crate::sim::world::selected_weapon_fire_error;

#[path = "scout_houses.rs"]
mod scout_houses;

#[cfg(all(test, tests_sim_t_z))]
#[path = "scout_tests.rs"]
mod scout_tests;

#[cfg(all(test, tests_sim_t_z))]
#[path = "scout_houses_tests.rs"]
mod scout_houses_tests;

#[cfg(all(test, tests_sim_t_z))]
#[path = "result_tests.rs"]
mod result_tests;

#[cfg(all(test, tests_sim_t_z))]
#[path = "spy_waypoint_tests.rs"]
mod spy_waypoint_tests;

impl TeamScriptState {
    /// TeamFlash6EF5F0 walks +54/+5D8 head first and writes signed Techno+F0.
    /// Script50 inlines the same loop at6E9CFF..6E9D18. Neither caller asks
    /// TechnoFlash6F9DD0 or filters dead, limbo, disguised or foreign members.
    /// Original Steam gamemd; trigger_flash_team's native
    /// dispatch/member controls and team_creation's signed countdown rows.
    fn flash_members(&self, entities: &mut EntityStore, frames: i32) {
        for member in self.members() {
            if let Some(entity) = entities.get_mut(member) {
                entity.flashing.start(frames);
            }
        }
    }
}

impl Simulation {
    /// TeamTypeFlash6F1F30, called by TAction104 at6DF574. Matching teams
    /// in live registration order flash all their linked members, including
    /// teams owned by another House. Member writes have no callback and do
    /// not change the registry, so the existing order can be read directly.
    pub(crate) fn flash_teams_of_type(
        substrate: &mut ObjectSubstrate,
        team_script_vm: &TeamScriptVm,
        team_type: InternedId,
        frames: i32,
    ) {
        for team in team_script_vm.teams_in_order() {
            if team.team_type_id() == Some(team_type) {
                team.flash_members(&mut substrate.entities, frames);
            }
        }
    }
}

/// Whether the dispatch has a port of `action_id`'s handler. Mode-specific
/// residuals can still refuse a path (Script22 currently admits single player).
/// `ares` is [`RuleSet::ares`](crate::rules::ruleset::RuleSet::ares).
pub(super) const fn action_is_ported(action_id: i32, ares: bool) -> bool {
    matches!(action_id, 0..=64) || (ares && matches!(action_id, 67 | 68))
}

/// A member's NavCom as a team target, for `Distance`.
fn nav_target(nav: NavTargetRef) -> TeamTarget {
    match nav {
        NavTargetRef::Cell { rx, ry } => TeamTarget::Cell {
            x: rx as i16,
            y: ry as i16,
        },
        NavTargetRef::Object { id } => TeamTarget::Object(id),
    }
}

impl Simulation {
    /// `0x006E9364..0x006E9455`: a finished action (`+0x80`) steps the script
    /// and runs the next one at once with `first` set: each member drops its
    /// archive target, unless the TeamType is `TransportsReturnOnUnload=`
    /// and the member carries passengers; a script run past its end
    /// destroys the team; the mission target and move target are cleared.
    /// Otherwise the move target falls back to the mission target. Stock
    /// actions outside `0..=0x40` do nothing; a game Ares plays in also
    /// admits68.
    pub(super) fn team_step_script(
        &mut self,
        team_id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let vm = &mut *self.team_script_vm;
        let Some(team) = vm.teams.get_mut(&team_id) else {
            return;
        };
        let mut first = false;
        if team.advance_pending {
            team.advance_pending = false;
            first = true;
            team.cursor = team.cursor.wrapping_add(1);
            let cursor = team.cursor;
            let members: Vec<u64> = team.members().collect();
            let keep_archive = team
                .team_type_id
                .and_then(|id| vm.team_type_ini.get(&id))
                .is_some_and(|metadata| metadata.transports_return_on_unload);
            let count = vm
                .scripts
                .get(&team.script_id)
                .map_or(0, |script| script.actions.len() as u32);
            for member in members {
                let carries = keep_archive
                    && self
                        .substrate
                        .entities
                        .get(member)
                        .and_then(|entity| self.object_type(entity.type_ref(), rules))
                        .is_some_and(|object| object.passengers > 0);
                if !carries {
                    self.substrate.team_member_clear_archive_target(member);
                }
            }
            if (cursor as u32) >= count {
                self.destroy_team(team_id, rules, frame_effects);
                return;
            }
            self.team_assign_mission_target(team_id, None, rules);
            self.apply_call_follow_ups(rules, frame_effects);
            if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                team.focus = None;
            }
        } else if team.focus.is_none() {
            team.focus = team.mission_target;
        }
        // `0x006E940F..0x006E942F`: `Coordinate_Attack`'s restart.
        if self
            .team_script_vm
            .teams
            .get_mut(&team_id)
            .is_some_and(|team| std::mem::take(&mut team.retarget))
        {
            first = true;
            self.team_assign_mission_target(team_id, None, rules);
            self.apply_call_follow_ups(rules, frame_effects);
            if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                team.focus = None;
            }
        }
        let vm = &self.team_script_vm;
        let Some(team) = vm.teams.get(&team_id) else {
            return;
        };
        let action = script_action_at(vm.scripts.get(&team.script_id), team.cursor).unwrap_or(
            TeamScriptAction {
                action_id: -1,
                argument: 0,
            },
        );
        if action.action_id as u32 > 0x40 && !(rules.ares() && action.action_id == 68) {
            return;
        }
        self.team_run_action(team_id, action, first, rules, registry, frame_effects);
    }

    /// The jump table's cases.
    fn team_run_action(
        &mut self,
        team_id: u64,
        action: TeamScriptAction,
        first: bool,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let current_frame = self.session.binary_frame() as i32;
        // The Ares action bodies below follow how the Rules were read.
        let ares = rules.ares_form();
        match action.action_id {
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
                        self.resolved_terrain.as_ref(),
                        (
                            (action.argument % 128) as i16,
                            (action.argument / 128) as i16,
                        ),
                    );
                    self.team_assign_mission_target(team_id, Some(target), rules);
                    self.apply_call_follow_ups(rules, frame_effects);
                }
                self.team_coordinate_move(team_id, rules, registry, frame_effects);
            }
            // TeamClass::AI Script22 at6E9583: first visit uses centre or
            // head, Map580BC0 and AssignMissionTarget; every visit moves.
            // Its script argument is unused. Shared movement owns timers
            // and detach/EOF cleanup; only the search can request RNG.
            22 => {
                let Some(local_view) = self.session.local_team_scout_view() else {
                    refuse_team_script_action(&mut self.team_script_vm, team_id, action.action_id);
                    return;
                };
                if first {
                    let origin = self.team_script_vm.teams.get(&team_id).and_then(|team| {
                        team.zone
                            .or_else(|| team.members().next().map(TeamTarget::Object))
                    });
                    let Some(viewer) = local_view.current_house else {
                        return;
                    };
                    let target = origin
                        .and_then(|origin| {
                            nearby_shrouded_cell(
                                self.playfield_bounds(),
                                self.playfield_size_height(),
                                &self.substrate.entities,
                                &self.substrate.voxel_anims,
                                &self.terrain_objects,
                                &mut self.scenario_rng,
                                &self.fog,
                                self.resolved_terrain.as_ref(),
                                origin.target_kind(),
                                viewer,
                            )
                        })
                        .map(|target| {
                            TeamTarget::from(crate::sim::combat::TargetKind::from(target))
                        });
                    self.team_assign_mission_target(team_id, target, rules);
                    self.apply_call_follow_ups(rules, frame_effects);
                }
                self.team_coordinate_move(team_id, rules, registry, frame_effects);
            }
            // TeamClass::AI Script7/23, table6E9F90/6E9FD0 ->6E98C9/6E98E5:
            // FlagWin4FC9E0/FlagLose4FCBD0(PlayerPtr, false), then Team+80=1.
            // Original gamemd instructions: no first-visit/argument gate,
            // RNG draw, private timer or detach; House owns SavourDelay+298.
            7 | 23 => {
                request_player_outcome(
                    &self.substrate.entities,
                    &self.interner,
                    &mut self.session,
                    &self.fog,
                    &self.house_alliances,
                    &mut self.trigger_effects,
                    &mut self.sound_events,
                    &mut self.houses,
                    self.resolved_terrain.as_ref(),
                    &self.super_weapons,
                    crate::sim::world::PlayerOutcomeRequest::Flag {
                        kind: if action.action_id == 7 {
                            crate::sim::house_state::HouseOutcomeKind::Victory
                        } else {
                            crate::sim::house_state::HouseOutcomeKind::Defeat
                        },
                        skip_timer: false,
                    },
                    rules,
                    frame_effects,
                );
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }
            // `0x006E97CE`: the guard timer starts on the first frame at
            // `argument * 15` frames; each frame the team regroups (the result
            // is ignored) and moves on once the timer has run out.
            5 => {
                if first && let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                    team.guard_timer = crate::sim::timer::CdTimer::started(
                        current_frame,
                        guard_frames(action.argument),
                    );
                }
                self.team_regroup(team_id, rules, frame_effects);
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id)
                    && team.guard_over(current_frame)
                {
                    team.advance_pending = true;
                }
            }
            // `0x006E98AE`: jump to line `argument` (1-based) through the
            // step, which adds one (`ScriptClass::Seek @ 0x006915A0`).
            6 => {
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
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
                    .team_script_vm
                    .teams
                    .get(&team_id)
                    .and_then(|team| team.members().next());
                while let Some(current) = member {
                    self.foot_play_idle_animation(current, action.argument, rules, frame_effects);
                    member = self
                        .team_script_vm
                        .teams
                        .get(&team_id)
                        .and_then(|team| team.next_member_after(current));
                }
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }
            14 => self.team_action_load_onto_transport(team_id, rules, frame_effects),
            16 => self.team_action_patrol_waypoint(
                team_id,
                action.argument,
                first,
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
                    .and_then(|index| self.team_script_vm.script_order.get(index))
                    .copied();
                if let Some(replacement) = replacement {
                    if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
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
                    .team_script_vm
                    .teams
                    .get(&team_id)
                    .and_then(|team| team.zone)
                    .and_then(|zone| {
                        team_target_coord(
                            &self.substrate.entities,
                            &self.substrate.voxel_anims,
                            &self.terrain_objects,
                            self.resolved_terrain.as_ref(),
                            zone,
                        )
                    });
                if let (Some(coord), Some(terrain)) = (coord, self.resolved_terrain.as_ref()) {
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
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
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
                    .team_script_vm
                    .teams
                    .get(&team_id)
                    .and_then(|team| team.members().next());
                while let Some(current) = member {
                    let next = self
                        .team_script_vm
                        .teams
                        .get(&team_id)
                        .and_then(|team| team.next_member_after(current));
                    let _ = self.techno_limbo_with_context(current, context.reborrow());
                    self.uninit_with_context(current, context.reborrow());
                    member = next;
                }
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }
            64 | 67 if action.action_id == 64 || rules.ares() => {
                //6E9F0D -> each member's vt34C/Foot4DFE00. Cache the next
                //member before its seek callback; successful entrants leave
                //the Team via the shared6EA870 owner with no_idle=true.
                let mut member = self
                    .team_script_vm
                    .teams
                    .get(&team_id)
                    .and_then(|team| team.members().next());
                while let Some(current) = member {
                    let next = self
                        .team_script_vm
                        .teams
                        .get(&team_id)
                        .and_then(|team| team.next_member_after(current));
                    // Installed Ares dispatcher1003A110 sets Ext+B0 for67,
                    // clears it for64, then calls the same Foot vt+34C.
                    if ares && let Some(foot) = self.substrate.entities.get_mut(current) {
                        foot.seldom
                            .ares
                            .vehicle_driver
                            .set_vehicle_seek(action.action_id != 64);
                    }
                    let entered = self.foot_enter_nearest_occupiable(current, rules, frame_effects);
                    self.apply_call_follow_ups(rules, frame_effects);
                    if entered {
                        team_remove_member(
                            self.object_placement_scope_depth(),
                            &mut self.substrate.entities,
                            &mut self.substrate.call_follow_ups,
                            &self.session,
                            &mut self.team_script_vm,
                            &self.houses,
                            &mut self.trigger_runtime,
                            team_id,
                            current,
                            true,
                        );
                        self.apply_call_follow_ups(rules, frame_effects);
                    }
                    member = next;
                }
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }
            // Retail TeamClass::AI6E9140's active table6E9F74 sends
            // Script12/38 to6E982B/6E9530 -> SetGlobal689670;39/40 at
            //6E9BA1/6E9BBE call SetLocal689910. All complete Team+80
            // even for a rejected or unchanged value. The shared trigger
            // owner retains dirty admission, linked timers and RNG order.
            12 | 38 | 39 | 40 => {
                Self::set_trigger_variable(
                    &self.session,
                    &mut self.scenario_rng,
                    &mut self.trigger_runtime,
                    matches!(action.action_id, 12 | 38),
                    action.argument,
                    matches!(action.action_id, 12 | 39),
                );
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }
            42 => Self::team_action_force_facing(
                &self.session,
                &mut self.substrate,
                &mut self.team_script_vm,
                team_id,
                action.argument,
            ),
            // gamemd.exe Team19@6E984B/41@6E9BDB: each member's
            // Panic+518/UnPanic+51C in list order, then advance+80=1.
            // The callbacks do not unlink; the next action waits for the
            // next Team visit. Fear/stance remain with the Infantry owner.
            19 | 41 => {
                let members: Vec<u64> = self
                    .team_script_vm
                    .teams
                    .get(&team_id)
                    .map(|team| team.members().collect())
                    .unwrap_or_default();
                for member in members {
                    let Some(object) = self
                        .substrate
                        .entities
                        .get(member)
                        .and_then(|entity| self.object_type(entity.type_ref(), rules))
                    else {
                        continue;
                    };
                    if let Some(entity) = self.substrate.entities.get_mut(member) {
                        if action.action_id == 19 {
                            crate::sim::infantry::apply_panic_force(object, entity);
                        } else {
                            crate::sim::infantry::apply_unpanic_force(object, entity);
                        }
                    }
                }
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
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
                    .team_script_vm
                    .teams
                    .get(&team_id)
                    .and_then(|team| team.members().next());
                while let Some(current) = member {
                    let next = self
                        .team_script_vm
                        .teams
                        .get(&team_id)
                        .and_then(|team| team.next_member_after(current));
                    let owner = u16::try_from(action.argument).ok().and_then(|country| {
                        house_by_country_index(
                            &self.interner,
                            &self.houses,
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
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }
            // `0x006E9650`: each member, in list order, scatters from the
            // team code's zero coordinate (`0x00B0E968`, written only by its
            // static initializer `0x006E8A30`), forced and not no-kidding
            // (`vt+0x174(&zero, 1, 0)`); the action is finished at once.
            21 => {
                let members: Vec<u64> = self
                    .team_script_vm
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
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }
            // `TeamClass::AI` case 25 (`0x006E9901..0x006E9912`): PlayAtPos
            // `0x00750920` of the raw argument, centred (`0x2000`), volume
            // 1.0, no handle, then Team+80=1. The argument is a SOUNDMD
            // ordinal the process catalog resolves.
            25 => {
                self.sound_events
                    .emit(crate::sim::world::SimSoundEvent::VocCenteredIndex {
                        index: action.argument,
                    });
                frame_effects.flush_sound(|| self.client_world(), rules);
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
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
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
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
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }
            // Original gamemd,6E9FEC ->6E99E1..6E99FD
            // (tools/native_inspect): House+250=4, then Team+80=1.
            // Argument/first are unused; the existing House Strategy timer
            // decides when FireSale/Hunt runs. No direct RNG/timer/detach.
            30 => {
                let owner = self
                    .team_script_vm
                    .teams
                    .get(&team_id)
                    .map(TeamScriptState::owner);
                if let Some(house) = owner.and_then(|owner| self.houses.get_mut(&owner)) {
                    house.strategy_emergency_mut().set_state_four();
                }
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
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
                let warhead = self.interner.intern(&rules.bridge_warheads.c4_name);
                loop {
                    let mut called_receiver = false;
                    let mut member = self
                        .team_script_vm
                        .teams
                        .get(&team_id)
                        .and_then(|team| team.members().next());
                    while let Some(current) = member {
                        let health = self.substrate.entities.get(current).and_then(|entity| {
                            (entity.health.current() > 0
                                && entity.lifecycle.object_alive()
                                && entity.lifecycle.cell_marked()
                                && !entity.lifecycle.in_limbo())
                            .then_some(entity.health.current())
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
                            .team_script_vm
                            .teams
                            .get(&team_id)
                            .and_then(|team| team.next_member_after(current));
                    }
                    if !called_receiver {
                        break;
                    }
                }
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }
            // Case 32 (`0x006E9A74..0x006E9A9F`), named Ion Storm Start but
            // the Lightning Storm in YR, like trigger action 44: unless
            // IsActive `0x0053A100`, Start `0x00539EB0` with the argument as
            // duration, LightningDeferment (Rules `+0x1794`), the zero cell
            // `[0x00B0E948]` and no house. Then Team+80=1 either way.
            32 => {
                if !crate::sim::superweapon::lightning_storm::raging(&self.lightning_storm) {
                    crate::sim::superweapon::lightning_storm::start(
                        self.playfield_bounds(),
                        self.playfield_size_height(),
                        &self.interner,
                        &mut self.session,
                        &mut self.scenario_rng,
                        &self.house_alliances,
                        &mut self.sound_events,
                        &mut self.lighting_sources,
                        &mut self.houses,
                        self.resolved_terrain.as_ref(),
                        &mut self.power_states,
                        &mut self.lightning_storm,
                        &self.psychic_dominator,
                        rules,
                        action.argument,
                        rules.general.lightning_deferment,
                        (0, 0),
                        None,
                    );
                }
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }
            // Case 33 (`0x006E9AAE..0x006E9AC0`), like trigger action 45: a
            // raging storm gets Stop `0x0053A090`'s end request. Then
            // Team+80=1 either way.
            33 => {
                if crate::sim::superweapon::lightning_storm::raging(&self.lightning_storm) {
                    crate::sim::superweapon::lightning_storm::request_end(
                        &mut self.lightning_storm,
                    );
                }
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }
            43 => Self::team_action_wait_until_loaded(
                &self.interner,
                &self.substrate,
                &mut self.team_script_vm,
                team_id,
                rules,
            ),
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
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                    team.advance_pending = true;
                    team.succeeded |= action.action_id == 49;
                }
            }
            // Original6E9CF7..6E9D12: signed operand goes straight to each
            // member's existing Techno+F0, head first, without an alive gate.
            50 => {
                if first {
                    if let Some(team) = self.team_script_vm.teams.get(&team_id) {
                        team.flash_members(&mut self.substrate.entities, action.argument);
                    }
                    if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                        team.advance_pending = true;
                    }
                }
            }
            51 => team_action_play_animation(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.team_script_vm,
                &mut self.resolved_terrain,
                &self.shared_cell_dummy,
                &mut self.overlay_grid,
                &mut self.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                team_id,
                first,
                action.argument,
                rules,
            ),
            52 => team_action_talk_bubble(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &self.substrate.occupancy,
                &mut self.substrate.entities,
                &mut self.substrate.discovery_follow_ups,
                &self.interner,
                &self.session,
                &mut self.fog,
                &mut self.trigger_effects,
                &mut self.team_script_vm,
                &mut self.houses,
                &self.path_grid,
                &self.resolved_terrain,
                &mut self.dirty_cells,
                &mut self.power_states,
                &self.trigger_runtime,
                team_id,
                first,
                action.argument,
                rules,
                frame_effects,
            ),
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
                    .team_script_vm
                    .teams
                    .get(&team_id)
                    .map(|team| team.members().collect())
                    .unwrap_or_default();
                for member in members {
                    let found = match action.action_id {
                        60 => foot_enter_grinder(
                            &self.substrate.entities,
                            &mut self.substrate.call_follow_ups,
                            &self.substrate.voxel_anims,
                            &self.interner,
                            &self.terrain_objects,
                            &self.session,
                            &self.house_alliances,
                            &self.houses,
                            self.resolved_terrain.as_ref(),
                            self.overlay_grid.as_ref(),
                            member,
                            rules,
                        ),
                        61 => self.foot_enter_tank_bunker(member, rules, frame_effects),
                        62 => foot_enter_bio_reactor(
                            &mut self.substrate,
                            &self.interner,
                            &self.terrain_objects,
                            &self.session,
                            &self.house_alliances,
                            &mut self.lifecycle_test_events,
                            &self.houses,
                            self.resolved_terrain.as_ref(),
                            self.overlay_grid.as_ref(),
                            &self.ares_tunnels,
                            member,
                            rules,
                        ),
                        _ => foot_enter_battle_bunker(
                            self.playfield_bounds(),
                            &mut self.substrate.entities,
                            &mut self.substrate.call_follow_ups,
                            &self.substrate.voxel_anims,
                            &self.interner,
                            &self.type_tech_levels,
                            &self.terrain_objects,
                            &self.session,
                            &self.house_alliances,
                            &self.houses,
                            self.resolved_terrain.as_ref(),
                            self.overlay_grid.as_ref(),
                            member,
                            rules,
                        ),
                    };
                    self.apply_call_follow_ups(rules, frame_effects);
                    if found {
                        team_remove_member(
                            self.object_placement_scope_depth(),
                            &mut self.substrate.entities,
                            &mut self.substrate.call_follow_ups,
                            &self.session,
                            &mut self.team_script_vm,
                            &self.houses,
                            &mut self.trigger_runtime,
                            team_id,
                            member,
                            true,
                        );
                        self.apply_call_follow_ups(rules, frame_effects);
                    }
                }
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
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
                    .team_script_vm
                    .teams
                    .get(&team_id)
                    .map(|team| team.members().collect())
                    .unwrap_or_default();
                for member in members {
                    let target = self.substrate.entities.get(member).and_then(|actor| {
                        entity_object_type(&self.interner, actor, rules)
                            .and_then(|object| object.script_conversion())
                            .cloned()
                    });
                    if let Some(target) = target {
                        self.convert_techno_type(member, &target, rules, frame_effects);
                    }
                }
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                    //10039D55: advance next visit, not recursively this tick.
                    team.advance_pending = true;
                }
            }
            18 => self.team_action_change_team(team_id, action.argument, rules, frame_effects),
            // Case 28 (`0x006E9958..0x006E99C7`): head first, each member's
            // GetCoords (`vt+0x48`) as a cell (signed /256 into shorts) is
            // reduced around (Map `0x0057B790`); then Team+80=1, also for an
            // empty team. A reduction cannot unlink a member.
            28 => {
                let members: Vec<u64> = self
                    .team_script_vm
                    .teams
                    .get(&team_id)
                    .map(|team| team.members().collect())
                    .unwrap_or_default();
                for member in members {
                    let Some(cell) = self.substrate.entities.get(member).map(|entity| {
                        let coord = object_get_coords(entity, self.resolved_terrain.as_ref());
                        ((coord.x / 256) as i16 as u16, (coord.y / 256) as i16 as u16)
                    }) else {
                        continue;
                    };
                    if let Err(error) = Self::reduce_tiberium_in_radius(
                        &self.terrain_objects,
                        &self.ore_growth_config,
                        &mut self.ore_growth_state,
                        &self.session,
                        &mut self.scenario_rng,
                        &self.substrate,
                        &mut self.resolved_terrain,
                        &mut self.overlay_grid,
                        &mut self.dirty_cells,
                        cell,
                        rules,
                        registry,
                    ) {
                        log::error!("Team {team_id} Script28 stopped reducing ore: {error}");
                        break;
                    }
                }
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }
            // Case 29 (`0x006E99C8..0x006E99E0`): the team's House+1EE
            // Production latch, as trigger action 3 sets it; then Team+80=1.
            29 => {
                let owner = self
                    .team_script_vm
                    .teams
                    .get(&team_id)
                    .map(TeamScriptState::owner);
                if let Some(house) = owner.and_then(|owner| self.houses.get_mut(&owner)) {
                    house.enable_scripted_production();
                }
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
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
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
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
                    .team_script_vm
                    .teams
                    .get(&team_id)
                    .map(|team| team.members().collect())
                    .unwrap_or_default();
                for member in members {
                    let matches = self.substrate.entities.get(member).is_some_and(|entity| {
                        entity.category() == EntityCategory::Unit
                            && self
                                .interner
                                .resolve(entity.type_ref())
                                .eq_ignore_ascii_case(from)
                    });
                    // Native reads the slot before the array when the type is
                    // missing; a rules set without it changes nothing.
                    if matches
                        && let Some(destination) =
                            rules.object_in_category(ObjectCategory::Vehicle, to)
                    {
                        store_techno_type(
                            &mut self.substrate.entities,
                            &mut self.interner,
                            member,
                            destination,
                            rules,
                        );
                    }
                }
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }
            action_id => {
                debug_assert!(!action_is_ported(action_id, rules.ares()));
                refuse_team_script_action(&mut self.team_script_vm, team_id, action_id);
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
    fn team_action_change_team(
        &mut self,
        team_id: u64,
        argument: i32,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let Some(owner) = self
            .team_script_vm
            .teams
            .get(&team_id)
            .map(TeamScriptState::owner)
        else {
            return;
        };
        let new_team = usize::try_from(argument)
            .ok()
            .and_then(|index| self.trigger_runtime.team_type_at(index))
            .and_then(|id| self.interner.get(id))
            .and_then(|team_type| {
                construct_team_unlimited(
                    &self.interner,
                    &self.session,
                    &mut self.scenario_rng,
                    &mut self.team_script_vm,
                    self.resolved_terrain.as_ref(),
                    &mut self.trigger_runtime,
                    team_type,
                    owner,
                )
            });
        let Some(new_team) = new_team else {
            if let Some(team) = self.team_script_vm.teams.get_mut(&team_id)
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
            .team_script_vm
            .teams
            .get(&team_id)
            .and_then(|team| team.members().next())
        {
            team_remove_member(
                self.object_placement_scope_depth(),
                &mut self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.session,
                &mut self.team_script_vm,
                &self.houses,
                &mut self.trigger_runtime,
                team_id,
                member,
                false,
            );
            self.apply_call_follow_ups(rules, frame_effects);
            if self
                .team_script_vm
                .teams
                .get(&team_id)
                .and_then(|team| team.members().next())
                == Some(member)
            {
                // The owner refused to unlink it; native cannot reach this.
                break;
            }
            self.team_add_member(new_team, member, false, rules, frame_effects);
        }
        self.destroy_team(team_id, rules, frame_effects);
    }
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
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    teams: &mut TeamScriptVm,
    resolved_terrain: &mut Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    team_id: u64,
    first: bool,
    argument: i32,
    rules: &crate::rules::ruleset::RuleSet,
) {
    if first {
        let index = argument & 0xffff;
        let type_name = rules.anim_type_runtime_key_by_index(index);
        if let Some(type_name) = type_name {
            let type_id = interner.intern(&type_name);
            let members: Vec<u64> = teams
                .teams
                .get(&team_id)
                .map(|team| team.members().collect())
                .unwrap_or_default();
            for member in members {
                let Some(world) = anim_owner_coords(
                    &substrate.entities,
                    &*terrain_objects,
                    resolved_terrain.as_ref(),
                    member,
                ) else {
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
                let _ = spawn_anim_at_world(
                    object_placement_scope_depth,
                    substrate,
                    interner,
                    terrain_objects,
                    ore_growth_config,
                    ore_growth_state,
                    session,
                    rng,
                    native_unique_ids_slot,
                    lifecycle_test_events,
                    sounds,
                    projectiles,
                    waves,
                    resolved_terrain,
                    shared_cell_dummy,
                    overlay_grid,
                    smudge_grid_slot,
                    dirty_cells,
                    alpha_shapes,
                    rules,
                    descriptor,
                    world,
                );
            }
        }
    }
    if let Some(team) = teams.teams.get_mut(&team_id) {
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
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    trigger_effects: &mut FrameChannel<crate::sim::trigger_runtime::TriggerEffect>,
    teams: &mut TeamScriptVm,
    houses: &mut Houses,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    team_id: u64,
    first: bool,
    argument: i32,
    rules: &RuleSet,
    frame_effects: &mut FrameEffects<'_>,
) {
    if !first {
        return;
    }
    let actor = teams
        .teams
        .get(&team_id)
        .and_then(|team| team.members().next());
    talk_bubble_set_object_and_frame(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        occupancy,
        entities,
        discovery_follow_ups,
        interner,
        session,
        fog,
        trigger_effects,
        houses,
        path_grid_slot,
        resolved_terrain,
        dirty_cells,
        power_states,
        triggers,
        actor,
        argument,
        crate::sim::world::UninitContext::new(rules).with_effects(frame_effects),
    );
    if let Some(team) = teams.teams.get_mut(&team_id) {
        team.advance_pending = true;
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
    teams.member_team.get(&member).is_some_and(|&team| {
        team_is_moving_outside_playfield(playfield_bounds, session, teams, terrain, team)
    })
}

impl Simulation {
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
                &self.substrate.entities,
                &self.interner,
                &self.team_script_vm,
                team_id,
                rules,
            ) else {
                return;
            };
            let Some(mut cell) = self.session.waypoint_cell(waypoint) else {
                log::warn!("Team {team_id} script3 names invalid waypoint {waypoint}");
                return;
            };
            let target = canonical_team_cell(self.resolved_terrain.as_ref(), cell);
            self.team_assign_mission_target(team_id, Some(target), rules);
            self.apply_call_follow_ups(rules, effects);
            if !team_is_moving_outside_playfield(
                self.playfield_bounds(),
                &self.session,
                &self.team_script_vm,
                self.resolved_terrain.as_ref(),
                team_id,
            ) {
                use crate::sim::movement::infantry_entry::{EntryQueryMode, InfantryEntryArgs};
                let entry = mover_can_enter(
                    self.playfield_bounds(),
                    self.object_placement_scope_depth(),
                    &self.substrate.occupancy,
                    &self.substrate.raw_cell_occupation,
                    &self.substrate.entities,
                    &self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.debug_tools,
                    &self.fog,
                    &self.house_alliances,
                    &self.team_script_vm,
                    &self.houses,
                    self.resolved_terrain.as_ref(),
                    self.overlay_grid.as_ref(),
                    &self.ares_firestorm,
                    leader,
                    cell,
                    InfantryEntryArgs::REPAIR,
                    EntryQueryMode::SkipLocomotor,
                    rules,
                )
                .expect("Team script3 uses its member's shared class entry receiver");
                if entry != 0 {
                    let speed = self
                        .substrate
                        .entities
                        .get(leader)
                        .and_then(|entity| self.object_type(entity.type_ref(), rules))
                        .expect("Team leader has its resolved TechnoType")
                        .speed_type;
                    cell = nearby_passable_cell(
                        self.playfield_bounds(),
                        self.playfield_size_height(),
                        &self.substrate.occupancy,
                        &self.substrate.raw_cell_occupation,
                        &self.substrate.entities,
                        &self.terrain_objects,
                        self.zone_grid.as_ref(),
                        self.path_grid.as_deref(),
                        self.resolved_terrain.as_ref(),
                        self.overlay_grid.as_ref(),
                        self.session.binary_frame(),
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
                (cell != (0, 0)).then(|| canonical_team_cell(self.resolved_terrain.as_ref(), cell));
            self.team_assign_mission_target(team_id, target, rules);
            self.apply_call_follow_ups(rules, effects);
        }
        self.team_coordinate_move(team_id, rules, registry, effects);
    }
}

/// Map5657A0 before a Team retains its Cell pointer. Real cells use the
/// selected allocation's coordinates; a miss retains its invalid request
/// as the Dummy token. Later virtual queries read that allocation's live
/// state through the shared target-coordinate owner.
pub(super) fn canonical_team_cell(
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    (x, y): (i16, i16),
) -> TeamTarget {
    let (x, y) = resolved_terrain.map_or((x, y), |terrain| {
        terrain.native_cell_coord(terrain.native_cell_identity((x, y)))
    });
    TeamTarget::Cell { x, y }
}

impl Simulation {
    /// Script42 / Team6EDCA0, dispatched at6E9C15. Every member is read
    /// head first without alive/limbo/initiated filtering. A moving locomotor
    /// keeps the action pending; otherwise low16(argument<<13) is compared
    /// with PrimaryFacing::Current and a differing direction goes through
    /// ILocomotion+4C. Completion waits for moving, not the facing timer.
    /// Native Steam gamemd; tools/team_recruit_oracle.py
    /// --force-facing. Missing locomotors fault natively; Rust retains the
    /// pending action and reports the invalid state instead.
    fn team_action_force_facing(
        session: &ScenarioSession,
        substrate: &mut ObjectSubstrate,
        team_script_vm: &mut TeamScriptVm,
        team_id: u64,
        argument: i32,
    ) {
        let Some(team) = team_script_vm.teams.get(&team_id) else {
            return;
        };
        let desired = argument.wrapping_shl(13) as u16;
        let frame = session.binary_frame();
        let mut finished = true;
        // The walk only turns members' bodies; nothing in it reaches the team.
        for member in team.members() {
            let Some(entity) = substrate.entities.get_mut(member) else {
                finished = false;
                continue;
            };
            match crate::sim::movement::motion_query::is_moving(entity) {
                Some(true) => finished = false,
                Some(false) => {
                    if entity.body_facing_current(frame) != desired {
                        crate::sim::movement::locomotor_do_turn(entity, desired, frame);
                    }
                }
                None => {
                    log::error!("Team {team_id} Script42 member {member} has no active locomotor");
                    finished = false;
                }
            }
        }
        if finished && let Some(team) = team_script_vm.teams.get_mut(&team_id) {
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
    ///   team updates on its own turn ([`Self::run_team_ai_pass`]), on the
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
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        // Scenario68BCE0 resolves even a missing/out-of-range waypoint to
        // CellStruct::Empty before asking the existing canonical Map owner.
        let waypoint_target = canonical_team_cell(
            self.resolved_terrain.as_ref(),
            self.session.waypoint_cell(waypoint).unwrap_or((0, 0)),
        );
        if first {
            self.team_assign_mission_target(team_id, Some(waypoint_target), rules);
            self.apply_call_follow_ups(rules, effects);
        }
        if self.team_script_vm.teams.get(&team_id).is_some_and(|team| {
            team.focus.is_none()
                && script_action_at(
                    self.team_script_vm.scripts.get(&team.script_id),
                    team.cursor,
                )
                .is_some_and(|action| {
                    crate::map::waypoints::waypoint_slot(action.argument).is_some()
                })
        }) {
            self.team_assign_mission_target(team_id, Some(waypoint_target), rules);
            self.apply_call_follow_ups(rules, effects);
        }
        match patrol_scan_due(
            &self.scan_batch,
            self.session.binary_frame(),
            team_id,
            rules,
        ) {
            Some(true) => {
                if let Some(leader) = team_leader(
                    self.object_placement_scope_depth(),
                    &self.substrate.entities,
                    &self.interner,
                    &self.team_script_vm,
                    team_id,
                    rules,
                ) {
                    let threat = crate::sim::world::direct_greatest_threat(
                        self.playfield_bounds(),
                        self.playfield_size_height(),
                        &mut self.substrate,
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
                        self.zone_grid.as_ref(),
                        self.path_grid.as_deref(),
                        self.resolved_terrain.as_ref(),
                        self.overlay_grid.as_ref(),
                        &self.power_states,
                        rules,
                        registry,
                        leader,
                        ScanMission::Guard,
                    );
                    let focus = self
                        .team_script_vm
                        .teams
                        .get(&team_id)
                        .and_then(|team| team.focus);
                    // Team6ECE1A compares Abstract pointers, including Dummy.
                    if threat.is_some()
                        || focus.is_none_or(|focus| {
                            !NavTargetRef::from(focus.target_kind()).same_pointer(
                                waypoint_target.target_kind().into(),
                                self.resolved_terrain.as_ref(),
                            )
                        })
                    {
                        self.team_assign_mission_target(
                            team_id,
                            threat.map(TeamTarget::from),
                            rules,
                        );
                        self.apply_call_follow_ups(rules, effects);
                    }
                }
            }
            Some(false) => {}
            None => log::error!("Team {team_id} Script16 has an invalid PatrolScan divisor"),
        }
        if self
            .team_script_vm
            .teams
            .get(&team_id)
            .is_some_and(|team| matches!(team.focus, Some(TeamTarget::Object(_))))
        {
            self.team_coordinate_attack(team_id, rules, effects);
        } else {
            self.team_coordinate_move(team_id, rules, registry, effects);
        }
    }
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
/// own turn.
pub(super) fn patrol_scan_due(
    scan_batch_slot: &Option<ScanBatch>,
    binary_frame: u32,
    team_id: u64,
    rules: &RuleSet,
) -> Option<bool> {
    let period = rules.general.patrol_scan_frames();
    let frame = binary_frame as i32;
    let Some(turns) = team_update_period(scan_batch_slot) else {
        return frame.checked_rem(period).map(|remainder| remainder == 0);
    };
    // Below the period's size, at most 2^31, so it fits.
    let phase = (team_id % u64::from(period.unsigned_abs().max(1))) as i32;
    let remainder = frame.wrapping_add(phase).checked_rem(period)?;
    Some(
        team_own_turn(scan_batch_slot, binary_frame, team_id)
            && (0..turns as i32).contains(&remainder),
    )
}

/// Whether `Coordinate_Attack`'s leader check runs in `team_id`'s update:
/// on frames where the signed `Frame % 8` is 4 (`0x006EB59A..0x006EB5AE`,
/// [`attack_check_frame`]). A team that updates on its own turn (a
/// sim-scale deviation, [`Self::run_team_ai_pass`]) checks on its own
/// turn when such a frame fell since its last one.
fn team_attack_check_due(
    scan_batch_slot: &Option<ScanBatch>,
    binary_frame: u32,
    team_id: u64,
) -> bool {
    let frame = binary_frame as i32;
    let Some(turns) = team_update_period(scan_batch_slot) else {
        return attack_check_frame(frame);
    };
    team_own_turn(scan_batch_slot, binary_frame, team_id)
        && frame.wrapping_sub(4).rem_euclid(8) < turns as i32
}

impl Simulation {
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
        if !self.team_script_vm.teams.contains_key(&team_id) {
            return;
        }
        // The walk reads a copy: a member's join or move can change the list.
        let members = self.team_script_vm.copy_members(team_id);
        for (position, &member) in members.iter().enumerate() {
            let Some(zone) = self
                .team_script_vm
                .teams
                .get(&team_id)
                .map(|team| team.zone)
            else {
                break;
            };
            let Some(entity) = self.substrate.entities.get(member) else {
                continue;
            };
            if !entity.lifecycle.object_alive() {
                continue;
            }
            self.team_member_join_up(team_id, position, member, rules, frame_effects);
            let Some(entity) = self.substrate.entities.get(member) else {
                continue;
            };
            if !member_is_live_joined(
                entity,
                team_member_initiated(&self.team_script_vm, team_id, position, member),
                self.object_placement_scope_active(),
            ) || entity.attack_target.target().is_some()
            {
                continue;
            }
            if entity.navigation.nav_com().is_none() {
                let stray = team_stray(&self.team_script_vm, team_id, rules);
                if team_member_distance(
                    &self.substrate.entities,
                    &self.substrate.voxel_anims,
                    &self.terrain_objects,
                    self.resolved_terrain.as_ref(),
                    entity,
                    zone,
                ) > stray.wrapping_mul(2)
                    && mission != MissionType::AreaGuard as i32
                {
                    team_member_queue_mission(
                        &self.substrate.occupancy,
                        &mut self.substrate.entities,
                        &self.interner,
                        &self.houses,
                        self.resolved_terrain.as_ref(),
                        self.session.binary_frame(),
                        member,
                        MissionType::Move,
                        rules,
                    );
                    team_member_set_destination(
                        &self.substrate.entities,
                        &mut self.substrate.call_follow_ups,
                        &self.substrate.voxel_anims,
                        &self.interner,
                        &self.terrain_objects,
                        &self.session,
                        &self.house_alliances,
                        &self.houses,
                        self.resolved_terrain.as_ref(),
                        self.overlay_grid.as_ref(),
                        member,
                        zone,
                        rules,
                    );
                    self.apply_call_follow_ups(rules, frame_effects);
                    team_member_queue_mission(
                        &self.substrate.occupancy,
                        &mut self.substrate.entities,
                        &self.interner,
                        &self.houses,
                        self.resolved_terrain.as_ref(),
                        self.session.binary_frame(),
                        member,
                        MissionType::Move,
                        rules,
                    );
                    let cell = zone.and_then(|zone| {
                        team_target_cell_of_coord(
                            &self.substrate.entities,
                            &self.substrate.voxel_anims,
                            &self.terrain_objects,
                            self.resolved_terrain.as_ref(),
                            zone,
                        )
                    });
                    team_member_set_destination(
                        &self.substrate.entities,
                        &mut self.substrate.call_follow_ups,
                        &self.substrate.voxel_anims,
                        &self.interner,
                        &self.terrain_objects,
                        &self.session,
                        &self.house_alliances,
                        &self.houses,
                        self.resolved_terrain.as_ref(),
                        self.overlay_grid.as_ref(),
                        member,
                        cell,
                        rules,
                    );
                    self.apply_call_follow_ups(rules, frame_effects);
                    continue;
                }
            }
            let Some(entity) = self.substrate.entities.get(member) else {
                continue;
            };
            if entity.attack_target.target().is_some() || entity.navigation.nav_com().is_some() {
                continue;
            }
            let current = entity.mission.effective().raw();
            if current == mission
                || (mission == MissionType::Guard as i32 && current == MissionType::Unload as i32)
            {
                continue;
            }
            self.substrate.team_member_clear_archive_target(member);
            team_member_queue_mission_id(
                &self.substrate.occupancy,
                &mut self.substrate.entities,
                &self.interner,
                &self.houses,
                self.resolved_terrain.as_ref(),
                self.session.binary_frame(),
                member,
                MissionId::from_raw(mission),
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
                self.resolved_terrain.as_ref(),
                self.overlay_grid.as_ref(),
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
                self.resolved_terrain.as_ref(),
                self.overlay_grid.as_ref(),
                member,
                None,
                rules,
            );
            self.apply_call_follow_ups(rules, frame_effects);
        }
        self.team_script_vm.restore_member_ids(members);
    }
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

impl Simulation {
    /// Script action 14 (`0x006ED200`, `first` unread), load onto transport.
    /// The transport is the first member, in list order, whose type's
    /// `Passengers=` is above its passenger count (`+0x114`) and that is a
    /// vehicle, or an aircraft with [`Self::team_air_transports`]; with none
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
    fn team_action_load_onto_transport(
        &mut self,
        team_id: u64,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let transport_class =
            if team_air_transports(&self.interner, &self.team_script_vm, team_id, rules) {
                EntityCategory::Aircraft
            } else {
                EntityCategory::Unit
            };
        if !self.team_script_vm.teams.contains_key(&team_id) {
            return;
        }
        // The walk reads a copy: a member's join or move can change the list.
        let members = self.team_script_vm.copy_members(team_id);
        'walk: {
            let transport = members.iter().copied().find(|&member| {
                self.substrate.entities.get(member).is_some_and(|entity| {
                    entity.category() == transport_class
                        && self
                            .object_type(entity.type_ref(), rules)
                            .is_some_and(|object| {
                                i64::from(entity.passenger_role().passenger_count())
                                    < i64::from(object.passengers)
                            })
                })
            });
            let Some(transport) = transport else {
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
                break 'walk;
            };
            if self
                .substrate
                .entities
                .get(transport)
                .is_some_and(|entity| !entity.seldom.radio_contacts.is_empty())
            {
                break 'walk;
            }
            let mut waiting = false;
            for (position, &member) in members.iter().enumerate() {
                if self
                    .team_script_vm
                    .teams
                    .get(&team_id)
                    .is_none_or(|team| team.members.len() <= 1)
                {
                    break;
                }
                self.team_member_join_up(team_id, position, member, rules, frame_effects);
                let Some(entity) = self.substrate.entities.get(member) else {
                    continue;
                };
                if member == transport
                    || !member_is_live_joined(
                        entity,
                        team_member_initiated(&self.team_script_vm, team_id, position, member),
                        self.object_placement_scope_active(),
                    )
                {
                    continue;
                }
                waiting = true;
                if entity.mission.effective() != MissionId::from_known(MissionType::Enter) {
                    team_member_queue_mission(
                        &self.substrate.occupancy,
                        &mut self.substrate.entities,
                        &self.interner,
                        &self.houses,
                        self.resolved_terrain.as_ref(),
                        self.session.binary_frame(),
                        member,
                        MissionType::Enter,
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
                        self.resolved_terrain.as_ref(),
                        self.overlay_grid.as_ref(),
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
                        self.resolved_terrain.as_ref(),
                        self.overlay_grid.as_ref(),
                        member,
                        Some(TeamTarget::Object(transport)),
                        rules,
                    );
                    self.apply_call_follow_ups(rules, frame_effects);
                    break 'walk;
                }
            }
            if waiting {
                break 'walk;
            }
            let vm = &self.team_script_vm;
            if vm
                .teams
                .get(&team_id)
                .is_some_and(|team| vm.transports_return_on_unload(team))
                && let Some(entity) = self.substrate.entities.get_mut(transport)
            {
                // Team6ED44C..6ED47C: raw Location -> ONE Map565730 lookup,
                // then SetArchiveTarget. Object+1BC would query twice.
                let physical = position_world_coord(&entity.position);
                let (x, y) = self.resolved_terrain.as_ref().map_or(
                    ((physical.x / 256) as i16, (physical.y / 256) as i16),
                    |terrain| {
                        let cells = NativeCellQuery::canonical(terrain);
                        cells.coord(cells.lookup_world(physical.x, physical.y))
                    },
                );
                entity.set_archive_target(Some(crate::sim::combat::TargetKind::Cell(
                    x as u16, y as u16,
                )));
            }
            if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                team.advance_pending = true;
            }
        }
        self.team_script_vm.restore_member_ids(members);
    }

    /// Script action 43 (`0x006E9C22..0x006E9C5C`, inline), wait until
    /// fully loaded: the action is finished once no member's type has
    /// `Passengers=` above its passenger count (`+0x114`), also with no
    /// member (`0x006E953E`); it reads no other member state. The two retail
    /// Ivan teams (an HTK and three Crazy Ivans) never fill its five seats,
    /// so they wait here for good.
    fn team_action_wait_until_loaded(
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
    /// [`Self::team_air_transports`], it is an aircraft), another member when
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
    fn team_action_unload(
        &mut self,
        team_id: u64,
        argument: i32,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        if !self.team_script_vm.teams.contains_key(&team_id) {
            return;
        }
        // The walk reads a copy: a member's join or move can change the list.
        let members = self.team_script_vm.copy_members(team_id);
        'walk: {
            let mut unloaded = true;
            for (position, &member) in members.iter().enumerate() {
                self.team_member_join_up(team_id, position, member, rules, frame_effects);
                let Some(entity) = self.substrate.entities.get(member) else {
                    continue;
                };
                if !member_is_live_joined(
                    entity,
                    team_member_initiated(&self.team_script_vm, team_id, position, member),
                    self.object_placement_scope_active(),
                ) || entity.passenger_role().passenger_count() == 0
                {
                    continue;
                }
                unloaded = false;
                let coords = object_get_coords(entity, self.resolved_terrain.as_ref());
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
                    self.resolved_terrain.as_ref(),
                    self.overlay_grid.as_ref(),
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
                    self.resolved_terrain.as_ref(),
                    self.overlay_grid.as_ref(),
                    member,
                    rules,
                );
                self.apply_call_follow_ups(rules, frame_effects);
                team_member_queue_mission(
                    &self.substrate.occupancy,
                    &mut self.substrate.entities,
                    &self.interner,
                    &self.houses,
                    self.resolved_terrain.as_ref(),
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
                team_air_transports(&self.interner, &self.team_script_vm, team_id, rules)
                    .then_some(EntityCategory::Aircraft);
            let vm = &self.team_script_vm;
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
                        &mut self.team_script_vm,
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
                        self.resolved_terrain.as_ref(),
                        self.overlay_grid.as_ref(),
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
                        self.resolved_terrain.as_ref(),
                        self.overlay_grid.as_ref(),
                        member,
                        archive,
                        rules,
                    );
                    self.apply_call_follow_ups(rules, frame_effects);
                    team_member_queue_mission(
                        &self.substrate.occupancy,
                        &mut self.substrate.entities,
                        &self.interner,
                        &self.houses,
                        self.resolved_terrain.as_ref(),
                        self.session.binary_frame(),
                        member,
                        MissionType::Move,
                        rules,
                    );
                    team_member_commence(
                        &mut self.substrate,
                        &self.interner,
                        &self.houses,
                        self.resolved_terrain.as_ref(),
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
                        &mut self.team_script_vm,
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
                        self.resolved_terrain.as_ref(),
                        self.overlay_grid.as_ref(),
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
                        self.resolved_terrain.as_ref(),
                        self.overlay_grid.as_ref(),
                        member,
                        None,
                        rules,
                    );
                    self.apply_call_follow_ups(rules, frame_effects);
                }
            }
            if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                team.advance_pending = true;
            }
        }
        self.team_script_vm.restore_member_ids(members);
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
    fn team_action_deploy(
        &mut self,
        team_id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        if !self.team_script_vm.teams.contains_key(&team_id) {
            return;
        }
        // The walk reads a copy: a member's join or move can change the list.
        let members = self.team_script_vm.copy_members(team_id);
        let mut deployed = true;
        for (position, &member) in members.iter().enumerate() {
            self.team_member_join_up(team_id, position, member, rules, frame_effects);
            let Some(entity) = self.substrate.entities.get(member) else {
                continue;
            };
            if !member_is_live_joined(
                entity,
                team_member_initiated(&self.team_script_vm, team_id, position, member),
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
                    &mut self.zone_grid,
                    &mut self.path_grid,
                    &self.structure_navigation_cells,
                    &mut self.resolved_terrain,
                    &mut self.overlay_grid,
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
                    self.resolved_terrain.as_ref(),
                    self.overlay_grid.as_ref(),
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
                        self, rules, building, cell, owner,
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
                    &mut self.zone_grid,
                    &mut self.path_grid,
                    &self.structure_navigation_cells,
                    &mut self.resolved_terrain,
                    &mut self.overlay_grid,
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
                        self.resolved_terrain.as_ref(),
                        self.overlay_grid.as_ref(),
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
                        self.resolved_terrain.as_ref(),
                        self.overlay_grid.as_ref(),
                        member,
                        rules,
                    );
                    self.apply_call_follow_ups(rules, frame_effects);
                    team_member_queue_mission(
                        &self.substrate.occupancy,
                        &mut self.substrate.entities,
                        &self.interner,
                        &self.houses,
                        self.resolved_terrain.as_ref(),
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
                    &self.interner,
                    &self.houses,
                    self.resolved_terrain.as_ref(),
                    self.session.binary_frame(),
                    member,
                    MissionType::Unload,
                    rules,
                );
            }
        }
        if deployed && let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
            team.advance_pending = true;
        }
        self.team_script_vm.restore_member_ids(members);
    }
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
        let Some(entity) = entities.get(member.id) else {
            continue;
        };
        let rating = interner
            .object_type(entity.type_ref(), rules)
            .map_or(0, |object| object.leadership_rating);
        if member_is_live_joined(
            entity,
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

impl Simulation {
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
                &self.substrate.entities,
                &self.interner,
                &self.team_script_vm,
                team_id,
                rules,
            )
        {
            let Some(entity) = self.substrate.entities.get(leader) else {
                return;
            };
            let owner = entity.owner();
            let speed_type = self
                .object_type(entity.type_ref(), rules)
                .map(|object| object.speed_type);
            let enemy = crate::sim::house_state::house_state_for_owner_id(&self.houses, owner)
                .and_then(|house| house.enemy_house());
            let cells = self
                .resolved_terrain
                .as_ref()
                .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
            // 6EFAAE/6EFAF7: preserve the shared Map/Dummy query order.
            let [own_x, own_y, _] = house_base_coordinate(&self.houses, owner, cells.as_ref());
            let own = [own_x, own_y];
            let enemy = enemy.map(|enemy| {
                let [x, y, _] = house_base_coordinate(&self.houses, enemy, cells.as_ref());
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
            let seed = regroup_seed_cell(own, enemy, distance, || {
                self.scenario_rng.next_range_i32_inclusive(0, 255)
            });
            self.team_assign_gather_cell(team_id, seed, speed_type, rules, frame_effects);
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
            &self.substrate.entities,
            &self.interner,
            &self.team_script_vm,
            team_id,
            rules,
        )
        .and_then(|leader| {
            let entity = self.substrate.entities.get(leader)?;
            let owner = entity.owner();
            let enemy = crate::sim::house_state::house_state_for_owner_id(&self.houses, owner)?
                .enemy_house()?;
            let cells = self
                .resolved_terrain
                .as_ref()
                .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
            // 6EF7C0 precedes 6EF812; an empty enemy base returns before
            // querying the own base, including its Map/Dummy side effects.
            let enemy = house_base_coordinate(&self.houses, enemy, cells.as_ref());
            if enemy == [0, 0, 0] {
                return None;
            }
            let own = house_base_coordinate(&self.houses, owner, cells.as_ref());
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
            if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                team.advance_pending = true;
            }
            return;
        };
        self.team_assign_gather_cell(team_id, seed, speed_type, rules, frame_effects);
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
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let cell = speed_type
            .and_then(|speed_type| {
                nearby_passable_cell(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate.occupancy,
                    &self.substrate.raw_cell_occupation,
                    &self.substrate.entities,
                    &self.terrain_objects,
                    self.zone_grid.as_ref(),
                    self.path_grid.as_deref(),
                    self.resolved_terrain.as_ref(),
                    self.overlay_grid.as_ref(),
                    self.session.binary_frame(),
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
        let target = canonical_team_cell(
            self.resolved_terrain.as_ref(),
            (cell.0 as i16, cell.1 as i16),
        );
        self.team_assign_mission_target(team_id, Some(target), rules);
        self.apply_call_follow_ups(rules, frame_effects);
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
                &self.substrate.entities,
                &self.interner,
                &self.team_script_vm,
                team_id,
                rules,
            )
            && let Some(building) = team_find_own_building(
                &self.substrate.entities,
                &self.houses,
                self.resolved_terrain.as_ref(),
                leader,
                argument,
            )
            && let Some(cell) = team_building_approach_cell(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &self.substrate.occupancy,
                &self.substrate.raw_cell_occupation,
                &self.substrate.entities,
                &self.interner,
                &self.terrain_objects,
                self.zone_grid.as_ref(),
                self.path_grid.as_deref(),
                self.resolved_terrain.as_ref(),
                self.overlay_grid.as_ref(),
                self.session.binary_frame(),
                leader,
                building,
                rules,
            )
        {
            // TeamMoveToOwnBuilding6EE7B9 resolves the returned CellStruct.
            let target = canonical_team_cell(
                self.resolved_terrain.as_ref(),
                (cell.0 as i16, cell.1 as i16),
            );
            self.team_assign_mission_target(team_id, Some(target), rules);
            self.apply_call_follow_ups(rules, frame_effects);
        }
        let Some(team) = self.team_script_vm.teams.get_mut(&team_id) else {
            return;
        };
        if team.mission_target.is_some() {
            self.team_coordinate_move(team_id, rules, registry, frame_effects);
        } else {
            team.advance_pending = true;
        }
    }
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
    let leader = entities.get(leader)?;
    let house = crate::sim::house_state::house_state_for_owner_id(houses, leader.owner())?;
    let terrain = resolved_terrain;
    let buildings: Vec<(u64, [i32; 3])> = house
        .base_projection()
        .buildings()
        .iter()
        .filter_map(|&id| {
            let building = entities.get(id)?;
            (building.seldom.type_facts.base_plan_type_index() == index)
                .then(|| (id, location_xyz(building, terrain)))
        })
        .collect();
    own_building_pick(
        &buildings,
        location_xyz(leader, terrain),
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
    let leader = entities.get(leader)?;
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
        leader.on_bridge(),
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

impl Simulation {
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
    pub(crate) fn team_assign_mission_target(
        &mut self,
        team_id: u64,
        target: Option<TeamTarget>,
        rules: &RuleSet,
    ) {
        let Some(team) = self.team_script_vm.teams.get(&team_id) else {
            return;
        };
        let old = team.mission_target;
        // The walk reads a copy: a member's join or move can change the list.
        let members = self.team_script_vm.copy_members(team_id);
        'walk: {
            if let Some(old) = old
                && !target.is_some_and(|new| {
                    NavTargetRef::from(old.target_kind())
                        .same_pointer(new.target_kind().into(), self.resolved_terrain.as_ref())
                })
            {
                for &member in &members {
                    let Some(entity) = self.substrate.entities.get(member) else {
                        continue;
                    };
                    //6E907B/6E9080 compare the retained allocation, not XYZ.
                    let aimed = entity.attack_target.target().is_some_and(|attack| {
                        NavTargetRef::from(attack)
                            .same_pointer(old.target_kind().into(), self.resolved_terrain.as_ref())
                    });
                    let moving = entity.navigation.nav_com().is_some_and(|nav| {
                        nav.same_pointer(old.target_kind().into(), self.resolved_terrain.as_ref())
                    });
                    if aimed || moving {
                        team_member_queue_mission(
                            &self.substrate.occupancy,
                            &mut self.substrate.entities,
                            &self.interner,
                            &self.houses,
                            self.resolved_terrain.as_ref(),
                            self.session.binary_frame(),
                            member,
                            MissionType::Guard,
                            rules,
                        );
                        if moving {
                            team_member_set_destination(
                                &self.substrate.entities,
                                &mut self.substrate.call_follow_ups,
                                &self.substrate.voxel_anims,
                                &self.interner,
                                &self.terrain_objects,
                                &self.session,
                                &self.house_alliances,
                                &self.houses,
                                self.resolved_terrain.as_ref(),
                                self.overlay_grid.as_ref(),
                                member,
                                None,
                                rules,
                            );
                        }
                        if aimed {
                            team_member_clear_target(
                                &self.substrate.entities,
                                &mut self.substrate.call_follow_ups,
                                &self.substrate.voxel_anims,
                                &self.interner,
                                &self.terrain_objects,
                                &self.session,
                                &self.house_alliances,
                                &self.houses,
                                self.resolved_terrain.as_ref(),
                                self.overlay_grid.as_ref(),
                                member,
                                rules,
                            );
                        }
                    }
                }
            }
            let playfield_bounds = self.playfield_bounds();
            let Some(team) = self.team_script_vm.teams.get_mut(&team_id) else {
                break 'walk;
            };
            //6E90D3 reloads the old pointer after the member setters return.
            if team.focus.is_none()
                || team
                    .focus
                    .zip(team.mission_target)
                    .is_some_and(|(focus, old)| {
                        NavTargetRef::from(focus.target_kind())
                            .same_pointer(old.target_kind().into(), self.resolved_terrain.as_ref())
                    })
            {
                team.focus = target;
            }
            team.mission_target = target;
            if let Some(cell @ TeamTarget::Cell { x, y }) = target {
                //6E90FD -> Map578540 reads the retained Cell, even when the
                //new/old pointers matched. It does not restamp Map's Dummy.
                let in_playfield = self.resolved_terrain.as_ref().map_or_else(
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
                if !in_playfield {
                    for &member in &members {
                        team_member_set_destination(
                            &self.substrate.entities,
                            &mut self.substrate.call_follow_ups,
                            &self.substrate.voxel_anims,
                            &self.interner,
                            &self.terrain_objects,
                            &self.session,
                            &self.house_alliances,
                            &self.houses,
                            self.resolved_terrain.as_ref(),
                            self.overlay_grid.as_ref(),
                            member,
                            None,
                            rules,
                        );
                    }
                } else {
                    // Every visit of an infantry member in the playfield sets the
                    // byte again (`InfantryClass::AI @ 0x0051BE3E`); a sleeping
                    // one must take that visit (`world::idle_sleep`).
                    for &member in &members {
                        self.substrate.entities.wake(member);
                    }
                }
            }
        }
        self.team_script_vm.restore_member_ids(members);
    }

    /// FireAt's FireOnce team branch (`0x006FF905..0x006FF91C`): release
    /// the team's mission target through `Assign_Mission_Target @ 0x006E9050`,
    /// then mark its script action complete (`+0x80`). The cursor advances
    /// at the next ordinary Team AI visit, not during the shot. Membership,
    /// focus, member orders and the pending flag retain their existing owners.
    /// Native execution: `tools/projectile_oracle/fire_once.py`.
    pub(crate) fn team_fire_once_complete(&mut self, firer: u64, rules: &RuleSet) {
        let Some(team_id) = self.team_script_vm.member_team.get(&firer).copied() else {
            return;
        };
        self.team_assign_mission_target(team_id, None, rules);
        // FireAt rereads Foot+0x5D4 after the member setters return.
        let vm = &mut *self.team_script_vm;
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
    pub(crate) fn team_scan_limit(&mut self, team_id: u64, rules: &RuleSet) {
        self.team_assign_mission_target(team_id, None, rules);
        let members: Vec<u64> = self
            .team_script_vm
            .teams
            .get(&team_id)
            .map(|team| team.members().collect())
            .unwrap_or_default();
        for member in members {
            team_member_clear_target(
                &self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.substrate.voxel_anims,
                &self.interner,
                &self.terrain_objects,
                &self.session,
                &self.house_alliances,
                &self.houses,
                self.resolved_terrain.as_ref(),
                self.overlay_grid.as_ref(),
                member,
                rules,
            );
            if let Some(entity) = self.substrate.entities.get_mut(member) {
                entity
                    .seldom
                    .foot_retarget_after_stop
                    .mark_stopped_cannot_fire();
            }
        }
    }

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
    pub(super) fn team_coordinate_move(
        &mut self,
        team_id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let vm = &mut *self.team_script_vm;
        let Some(team) = vm.teams.get_mut(&team_id) else {
            return;
        };
        if team.members.is_empty() {
            return;
        }
        if team.focus.is_none() {
            team.focus = team.mission_target;
        }
        let Some(focus) = team.focus else {
            return;
        };
        let aggressive = team
            .team_type_id
            .and_then(|id| vm.team_types.get(&id))
            .is_some_and(|definition| definition.aggressive);
        let next_action =
            script_action_at(vm.scripts.get(&team.script_id), team.cursor.wrapping_add(1))
                .map_or(-1, |action| action.action_id);
        // The walk reads a copy: a member's join or move can change the list.
        let members = vm.copy_members(team_id);
        'walk: {
            let mut finished = true;
            let mut found = false;
            // The walk reads the team and the member once, and again only
            // after a call that can change them.
            for (position, &member) in members.iter().enumerate() {
                let vm = &self.team_script_vm;
                let Some(team) = vm.teams.get(&team_id) else {
                    break 'walk;
                };
                let Some(mut entity) = self.substrate.entities.get(member) else {
                    continue;
                };
                let mut initiated = team.member_initiated(position, member);
                let mut stray = team.stray(vm, rules);
                if member_awaits_join_up(entity, initiated, self.object_placement_scope_active()) {
                    if self.team_member_join_up(team_id, position, member, rules, frame_effects) {
                        finished = false;
                    }
                    let Some(joining) = self.substrate.entities.get(member) else {
                        continue;
                    };
                    entity = joining;
                    initiated =
                        team_member_initiated(&self.team_script_vm, team_id, position, member);
                    stray = team_stray(&self.team_script_vm, team_id, rules);
                }
                let unload = MissionType::Unload as i32;
                let unloading = entity.mission.effective().raw() == unload
                    || entity.mission.queued().raw() == unload;
                if unloading {
                    finished = false;
                }
                if unloading
                    || !member_is_live_joined(
                        entity,
                        initiated,
                        self.object_placement_scope_active(),
                    )
                {
                    continue;
                }
                let terrain = self.resolved_terrain.as_ref();
                if crate::sim::movement::air_movement::is_high_flying(
                    entity,
                    terrain,
                    Some((rules, &self.interner)),
                ) {
                    stray = stray.wrapping_mul(2);
                }
                found = true;
                let aircraft = entity.category() == EntityCategory::Aircraft;
                let distance = team_member_distance(
                    &self.substrate.entities,
                    &self.substrate.voxel_anims,
                    &self.terrain_objects,
                    self.resolved_terrain.as_ref(),
                    entity,
                    Some(focus),
                );
                let mut near = distance <= stray;
                if near
                    && crate::sim::movement::air_movement::current_fly_height(entity, terrain) < 0
                    && next_action != 3
                {
                    near = false;
                }
                if near && aircraft && position_world_coord(&entity.position).z > 0 {
                    //6EBD25..6EBD33: GetCoords+48 -> one Map565730 lookup.
                    let same_cell = self.resolved_terrain.as_ref().map_or_else(
                        || {
                            NavTargetRef::cell(entity.position.rx(), entity.position.ry())
                                .same_pointer(focus.target_kind().into(), None)
                        },
                        |terrain| {
                            let cells = NativeCellQuery::canonical(terrain);
                            let coord = object_get_coords(entity, Some(terrain));
                            let current = cells.lookup_world(coord.x, coord.y);
                            focus.target_kind().cell_identity(terrain) == Some(current)
                        },
                    );
                    if !same_cell && next_action != 3 {
                        near = false;
                    }
                }
                if near {
                    if entity.mission.effective() == MissionId::from_known(MissionType::Move) {
                        let still_moving = entity.navigation.nav_com().is_some_and(|nav| {
                            team_member_distance(
                                &self.substrate.entities,
                                &self.substrate.voxel_anims,
                                &self.terrain_objects,
                                self.resolved_terrain.as_ref(),
                                entity,
                                Some(nav_target(nav)),
                            ) > rules.general.close_enough
                                || crate::sim::movement::motion_query::is_moving(entity)
                                    == Some(true)
                        });
                        if !still_moving && entity.attack_target.target().is_none() {
                            team_member_set_destination(
                                &self.substrate.entities,
                                &mut self.substrate.call_follow_ups,
                                &self.substrate.voxel_anims,
                                &self.interner,
                                &self.terrain_objects,
                                &self.session,
                                &self.house_alliances,
                                &self.houses,
                                self.resolved_terrain.as_ref(),
                                self.overlay_grid.as_ref(),
                                member,
                                None,
                                rules,
                            );
                            self.apply_call_follow_ups(rules, frame_effects);
                            crate::sim::world::enter_idle_mode(
                                self,
                                member,
                                rules,
                                registry,
                                frame_effects,
                            );
                            let Some(idle) = self.substrate.entities.get(member) else {
                                continue;
                            };
                            entity = idle;
                        }
                    }
                } else {
                    if aggressive && entity.attack_target.target().is_some() {
                        if !entity.seldom.tesla_charger.is_active() {
                            continue;
                        }
                        //6EBDF3..6EBE0D recalls an automatic coil charger: the
                        //class setter clears its target before Move/Commence.
                        team_member_clear_target(
                            &self.substrate.entities,
                            &mut self.substrate.call_follow_ups,
                            &self.substrate.voxel_anims,
                            &self.interner,
                            &self.terrain_objects,
                            &self.session,
                            &self.house_alliances,
                            &self.houses,
                            self.resolved_terrain.as_ref(),
                            self.overlay_grid.as_ref(),
                            member,
                            rules,
                        );
                        self.apply_call_follow_ups(rules, frame_effects);
                        let Some(recalled) = self.substrate.entities.get(member) else {
                            continue;
                        };
                        entity = recalled;
                    }
                    if entity.mission.effective() != MissionId::from_known(MissionType::Move) {
                        team_member_queue_mission(
                            &self.substrate.occupancy,
                            &mut self.substrate.entities,
                            &self.interner,
                            &self.houses,
                            self.resolved_terrain.as_ref(),
                            self.session.binary_frame(),
                            member,
                            MissionType::Move,
                            rules,
                        );
                        team_member_commence(
                            &mut self.substrate,
                            &self.interner,
                            &self.houses,
                            self.resolved_terrain.as_ref(),
                            self.session.binary_frame(),
                            member,
                            rules,
                        );
                        let Some(moving) = self.substrate.entities.get(member) else {
                            continue;
                        };
                        entity = moving;
                    }
                    if entity.navigation.nav_com().is_none() {
                        team_member_set_destination(
                            &self.substrate.entities,
                            &mut self.substrate.call_follow_ups,
                            &self.substrate.voxel_anims,
                            &self.interner,
                            &self.terrain_objects,
                            &self.session,
                            &self.house_alliances,
                            &self.houses,
                            self.resolved_terrain.as_ref(),
                            self.overlay_grid.as_ref(),
                            member,
                            Some(focus),
                            rules,
                        );
                        self.apply_call_follow_ups(rules, frame_effects);
                        let Some(sent) = self.substrate.entities.get(member) else {
                            continue;
                        };
                        entity = sent;
                    }
                    let balloon_hover = self
                        .object_type(entity.type_ref(), rules)
                        .is_some_and(|object| object.balloon_hover);
                    let resend = entity.navigation.nav_com().is_some_and(|nav| {
                        !nav.same_pointer(
                            focus.target_kind().into(),
                            self.resolved_terrain.as_ref(),
                        ) && (balloon_hover
                            || (aircraft
                                && self.resolved_terrain.as_ref().map_or_else(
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
                        team_member_set_destination(
                            &self.substrate.entities,
                            &mut self.substrate.call_follow_ups,
                            &self.substrate.voxel_anims,
                            &self.interner,
                            &self.terrain_objects,
                            &self.session,
                            &self.house_alliances,
                            &self.houses,
                            self.resolved_terrain.as_ref(),
                            self.overlay_grid.as_ref(),
                            member,
                            Some(focus),
                            rules,
                        );
                        self.apply_call_follow_ups(rules, frame_effects);
                        let Some(resent) = self.substrate.entities.get(member) else {
                            continue;
                        };
                        entity = resent;
                    }
                }
                let nav = entity.navigation.nav_com();
                //6EBEC1 repeats Object+1BC after the destination setter, even
                //with a NULL NavCom; its ordered Dummy lookups still take effect.
                let aircraft_on_it = aircraft
                    && self.resolved_terrain.as_ref().map_or_else(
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
                    let balloon_hover = self
                        .object_type(entity.type_ref(), rules)
                        .is_some_and(|object| object.balloon_hover);
                    if !aircraft_on_it && !(balloon_hover && distance < stray) {
                        finished = false;
                    }
                }
            }
            if let Some(team) = self.team_script_vm.teams.get_mut(&team_id)
                && found
                && finished
                && team.formed
            {
                team.advance_pending = true;
            }
        }
        self.team_script_vm.restore_member_ids(members);
    }
}

/// The leader's `Greatest_Threat` (vt+0x3C4) for a script argument's
/// quarry, as actions 0 and 57 call it (`0x006ED120..0x006ED15E`,
/// `0x006F0210..0x006F0253`), around a copy of the leader's Location
/// with [`Self::team_quarry_mission`].
pub(super) fn team_quarry_threat(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    teams: &TeamScriptVm,
    houses: &Houses,
    scan_batch_slot: &mut Option<ScanBatch>,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    team_id: u64,
    leader: u64,
    quarry: i32,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) -> Option<crate::sim::combat::TargetKind> {
    let mission = team_quarry_mission(teams, team_id, quarry);
    crate::sim::world::direct_greatest_threat(
        playfield_bounds,
        playfield_size_height,
        substrate,
        interner,
        type_tech_levels,
        terrain_objects,
        session,
        rng,
        fog,
        alliances,
        active_wave_links,
        teams,
        houses,
        scan_batch_slot,
        zone_grid,
        path_grid,
        terrain,
        overlays,
        power_states,
        rules,
        registry,
        leader,
        mission,
    )
}

/// What [`Self::team_quarry_threat`] asks for: `Quarry_To_Threat`'s mask
/// of `quarry` and the team's TeamType's `OnlyTargetHouseEnemy=`
/// (`+0xF7`).
pub(super) fn team_quarry_mission(teams: &TeamScriptVm, team_id: u64, quarry: i32) -> ScanMission {
    let vm = teams;
    let only_target_house_enemy = vm
        .teams
        .get(&team_id)
        .and_then(|team| team.team_type_id)
        .and_then(|id| vm.team_type_ini.get(&id))
        .is_some_and(|metadata| metadata.only_target_house_enemy);
    ScanMission::Quarry {
        mask: quarry_mask(quarry),
        only_target_house_enemy,
    }
}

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
    fn team_action_attack_waypoint(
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
                self.resolved_terrain.as_ref(),
                waypoint,
            )
            .map(|(target, blocker)| match blocker {
                Some(BlockingObject::Entity(object) | BlockingObject::Terrain(object)) => {
                    TeamTarget::Object(object)
                }
                None => target,
            });
            self.team_assign_mission_target(team_id, target, rules);
            self.apply_call_follow_ups(rules, frame_effects);
        }
        let Some(team) = self.team_script_vm.teams.get(&team_id) else {
            return;
        };
        if team.mission_target.is_none()
            || team_out_of_ammo(
                &self.substrate.entities,
                &self.interner,
                &self.team_script_vm,
                team_id,
                rules,
            )
        {
            self.team_assign_mission_target(team_id, None, rules);
            self.apply_call_follow_ups(rules, frame_effects);
            if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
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
    fn team_action_spy_waypoint(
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
                .map(|cell| canonical_team_cell(self.resolved_terrain.as_ref(), cell));
            self.team_assign_mission_target(team_id, target, rules);
            self.apply_call_follow_ups(rules, effects);
        }
        let Some(team) = self.team_script_vm.teams.get(&team_id) else {
            return;
        };
        match team.mission_target {
            Some(target @ TeamTarget::Cell { .. }) => {
                let cell = target
                    .target_kind()
                    .tarcom_cell(self.resolved_terrain.as_ref())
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
                self.team_assign_mission_target(team_id, Some(TeamTarget::Object(object)), rules);
                self.apply_call_follow_ups(rules, effects);
            }
            Some(TeamTarget::Object(_)) => {}
            None => {
                self.team_assign_mission_target(team_id, None, rules);
                self.apply_call_follow_ups(rules, effects);
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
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
    fn team_action_attack_waypoint_building(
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
                self.resolved_terrain.as_ref(),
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
            self.team_assign_mission_target(team_id, target, rules);
            self.apply_call_follow_ups(rules, effects);
        }
        let Some(team) = self.team_script_vm.teams.get(&team_id) else {
            return;
        };
        if team.mission_target.is_some()
            && !team_out_of_ammo(
                &self.substrate.entities,
                &self.interner,
                &self.team_script_vm,
                team_id,
                rules,
            )
        {
            self.team_coordinate_attack(team_id, rules, effects);
            return;
        }
        self.team_assign_mission_target(team_id, None, rules);
        self.apply_call_follow_ups(rules, effects);
        if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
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
    fn team_action_attack_quarry(
        &mut self,
        team_id: u64,
        quarry: i32,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let Some(team) = self.team_script_vm.teams.get(&team_id) else {
            return;
        };
        if team.mission_target.is_none()
            && let Some(leader) = team_leader(
                self.object_placement_scope_depth(),
                &self.substrate.entities,
                &self.interner,
                &self.team_script_vm,
                team_id,
                rules,
            )
        {
            let target = team_quarry_threat(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &mut self.substrate,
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
                self.zone_grid.as_ref(),
                self.path_grid.as_deref(),
                self.resolved_terrain.as_ref(),
                self.overlay_grid.as_ref(),
                &self.power_states,
                team_id,
                leader,
                quarry,
                rules,
                registry,
            );
            self.team_assign_mission_target(team_id, target.map(TeamTarget::from), rules);
            self.apply_call_follow_ups(rules, frame_effects);
        }
        let Some(team) = self.team_script_vm.teams.get(&team_id) else {
            return;
        };
        let finished = team.mission_target.is_none()
            || team_out_of_ammo(
                &self.substrate.entities,
                &self.interner,
                &self.team_script_vm,
                team_id,
                rules,
            );
        if finished && let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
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
    fn team_action_attack_enemy_building(
        &mut self,
        team_id: u64,
        argument: i32,
        first: bool,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let Some(team) = self.team_script_vm.teams.get(&team_id) else {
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
                &self.team_script_vm,
                &self.houses,
                self.resolved_terrain.as_ref(),
                team_id,
                unit,
                argument,
            )
        {
            self.team_assign_mission_target(team_id, Some(TeamTarget::Object(building)), rules);
            self.apply_call_follow_ups(rules, frame_effects);
        }
        let Some(team) = self.team_script_vm.teams.get(&team_id) else {
            return;
        };
        if team.mission_target.is_some()
            && !team_out_of_ammo(
                &self.substrate.entities,
                &self.interner,
                &self.team_script_vm,
                team_id,
                rules,
            )
        {
            self.team_coordinate_attack(team_id, rules, frame_effects);
            return;
        }
        // `0x006EE3BE..0x006EE3C8`.
        self.team_assign_mission_target(team_id, None, rules);
        self.apply_call_follow_ups(rules, frame_effects);
        if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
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
    fn team_action_move_to_enemy_building(
        &mut self,
        team_id: u64,
        argument: i32,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let Some(team) = self.team_script_vm.teams.get(&team_id) else {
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
                &self.team_script_vm,
                &self.houses,
                self.resolved_terrain.as_ref(),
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
                    self.zone_grid.as_ref(),
                    self.path_grid.as_deref(),
                    self.resolved_terrain.as_ref(),
                    self.overlay_grid.as_ref(),
                    self.session.binary_frame(),
                    unit,
                    building,
                    rules,
                )
                //TeamMoveToBuilding6EE583 selects the Cell pointer.
                .map(|(x, y)| {
                    canonical_team_cell(self.resolved_terrain.as_ref(), (x as i16, y as i16))
                });
                self.team_assign_mission_target(team_id, target, rules);
                self.apply_call_follow_ups(rules, frame_effects);
            }
            // `0x006EE59A..0x006EE5A3`.
            if let Some(team) = self.team_script_vm.teams.get_mut(&team_id)
                && team.mission_target.is_none()
            {
                team.advance_pending = true;
            }
        }
        self.team_coordinate_move(team_id, rules, registry, frame_effects);
    }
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
    let unit_entity = entities.get(unit)?;
    let owner = unit_entity.owner();
    let enemy = houses.get(&owner).and_then(|house| house.enemy_house());
    let terrain = resolved_terrain;
    let buildings: Vec<TargetBuilding> = entities
        .iter_sorted()
        .filter(|(_, building)| {
            building.category() == EntityCategory::Structure
                && building.seldom.type_facts.base_plan_type_index() == index
        })
        .map(|(id, building)| TargetBuilding {
            id,
            location: location_xyz(building, terrain),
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
        .and_then(|id| vm.team_type_ini.get(&id))
        .is_some_and(|metadata| metadata.only_target_house_enemy);
    target_building_pick(
        &buildings,
        location_xyz(unit_entity, terrain),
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
        .get(building)
        .map(|building| crate::sim::movement::ground_pose::object_get_coords(building, terrain))
        .expect("a scored building is live");
    let cell = crate::util::lepton::lepton_to_cell_packed;
    house_threat_at_cell(houses, terrain, owner, (cell(coords.x), cell(coords.y)))
        .expect("building scoring requires its native House threat source")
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
    /// member in limbo.
    fn team_coordinate_attack(
        &mut self,
        team_id: u64,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let Some(team) = self.team_script_vm.teams.get_mut(&team_id) else {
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
            &self.team_script_vm,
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
            && let Some(team) = self.team_script_vm.teams.get_mut(&team_id)
        {
            focus = Some(TeamTarget::Object(object));
            team.focus = focus;
        }
        // `0x006EB59A..0x006EB5D2`. Without a target the action finishes
        // below, and a restart after the step's advance changes nothing.
        if team_attack_check_due(&self.scan_batch, self.session.binary_frame(), team_id)
            && let (Some(leader), Some(target)) = (leader, focus)
            && selected_weapon_fire_error(
                &self.substrate.occupancy,
                &self.substrate.entities,
                &self.substrate.voxel_anims,
                &self.interner,
                &self.terrain_objects,
                &self.session,
                &self.fog,
                &self.house_alliances,
                &self.active_wave_links,
                &self.houses,
                self.resolved_terrain.as_ref(),
                self.overlay_grid.as_ref(),
                &self.power_states,
                rules,
                leader,
                target.target_kind(),
                true,
            ) == FireError::Illegal
            && let Some(team) = self.team_script_vm.teams.get_mut(&team_id)
        {
            team.retarget = true;
        }
        let vm = &self.team_script_vm;
        let Some(team) = vm.teams.get(&team_id) else {
            return;
        };
        let Some(target) = focus.filter(|_| has_members) else {
            if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                team.advance_pending = true;
            }
            return;
        };
        let action = team.current_action(vm);
        let droppod = team
            .team_type_id
            .and_then(|id| vm.team_type_ini.get(&id))
            .is_some_and(|metadata| metadata.droppod);
        // The walk reads a copy: a member's join or move can change the list.
        let members = self.team_script_vm.copy_members(team_id);
        'walk: {
            let mut busy = false;
            // The walk reads the team and the member once, and again only
            // after a call that can change them.
            for (position, &member) in members.iter().enumerate() {
                let Some(team) = self.team_script_vm.teams.get(&team_id) else {
                    break 'walk;
                };
                let Some(mut entity) = self.substrate.entities.get(member) else {
                    continue;
                };
                let mut initiated = team.member_initiated(position, member);
                if member_awaits_join_up(entity, initiated, self.object_placement_scope_active()) {
                    self.team_member_join_up(team_id, position, member, rules, frame_effects);
                    let Some(joining) = self.substrate.entities.get(member) else {
                        continue;
                    };
                    entity = joining;
                    initiated =
                        team_member_initiated(&self.team_script_vm, team_id, position, member);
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
                        &self.interner,
                        &self.houses,
                        self.resolved_terrain.as_ref(),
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
                        self.resolved_terrain.as_ref(),
                        self.overlay_grid.as_ref(),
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
                        self.resolved_terrain.as_ref(),
                        self.session.binary_frame(),
                        &mut self.lifecycle_test_events,
                        member,
                        crate::sim::radio::RadioMessage::Break,
                        rules,
                    );
                    team_member_queue_mission(
                        &self.substrate.occupancy,
                        &mut self.substrate.entities,
                        &self.interner,
                        &self.houses,
                        self.resolved_terrain.as_ref(),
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
                        self.resolved_terrain.as_ref(),
                        self.overlay_grid.as_ref(),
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
                        self.resolved_terrain.as_ref(),
                        self.overlay_grid.as_ref(),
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
                        self.resolved_terrain.as_ref(),
                        self.overlay_grid.as_ref(),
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
            if !busy && let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                team.advance_pending = true;
            }
        }
        self.team_script_vm.restore_member_ids(members);
    }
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

/// A member's shared live ammunition (`+0x2FC`). A component-only fixture
/// without a concrete constructor retains its explicitly declared type prior.
fn member_ammo(entity: &GameEntity, object: &crate::rules::object_type::ObjectType) -> i32 {
    entity.ammo().map_or(object.ammo, |ammo| ammo.current())
}

/// An object's Location (`+0x9C`) as the building finders read it.
fn location_xyz(
    entity: &GameEntity,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> [i32; 3] {
    let location = crate::sim::movement::ground_pose::object_location(entity, terrain);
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

#[cfg(all(test, tests_sim_t_z))]
#[path = "force_facing_tests.rs"]
mod force_facing_tests;
#[cfg(all(test, tests_sim_t_z))]
#[path = "removal_actions_tests.rs"]
mod removal_tests;
#[cfg(all(test, tests_sim_t_z))]
#[path = "actions_tests.rs"]
mod tests;
#[cfg(all(test, tests_sim_t_z))]
#[path = "transport_actions_tests.rs"]
mod transport_tests;

#[cfg(all(test, tests_sim_t_z))]
#[path = "unpanic_tests.rs"]
mod unpanic_tests;

#[cfg(all(test, tests_sim_t_z))]
#[path = "world_actions_tests.rs"]
mod world_actions_tests;
