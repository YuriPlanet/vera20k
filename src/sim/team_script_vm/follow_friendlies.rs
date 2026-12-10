//! Script10 / Team6EDB50 and the action-10 arm of Calc_Center6EAEE0.
//!
//! Adapted from the author's earlier ra2-mono follow-friendlies work; supplied
//! under this repository's GPLv3. See docs/en/script-action-10.md for the source
//! mapping and deliberate differences from the C# implementation.

use super::TeamTarget;
use super::team_ai::{member_is_live, member_is_live_joined};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::combat_weapon::is_armed;
use crate::sim::components::NavTargetRef;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::intern::StringInterner;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::motion_query::is_moving;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::team_script_vm::actions::canonical_team_cell;
use crate::sim::team_script_vm::orders::team_member_assign_target;
use crate::sim::team_script_vm::orders::team_member_clear_target;
use crate::sim::team_script_vm::orders::team_member_queue_mission;
use crate::sim::team_script_vm::team_ai::team_calc_center;
use crate::sim::team_script_vm::team_ai::team_target_coord;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::lifecycle::object_placement_scope_active;
use crate::sim::world::{FrameEffects, Simulation};
use crate::util::native_x87::distance_3d_leptons;

/// Calc_Center6EAF1C..6EB1B2: nearest live allied Unit, then Infantry,
/// outside this team, measured from the list head's full GetCoords.
/// Strictly smaller whole-lepton distances replace the winner. VERA's
/// stable IDs stand in for order within each native class array.
pub(super) fn team_follow_friendly_center(
    object_placement_scope_depth: u32,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    teams: &TeamScriptVm,
    terrain: Option<&ResolvedTerrainGrid>,
    team_id: u64,
) -> (Option<TeamTarget>, Option<u64>) {
    let Some(team) = teams.teams.get(&team_id) else {
        return (None, None);
    };
    let Some(head) = team.members().next() else {
        return (None, None);
    };
    let Some(from) = team_target_coord(
        entities,
        voxel_anims,
        terrain_objects,
        terrain,
        TeamTarget::Object(head),
    ) else {
        return (None, None);
    };
    let mut best = None;
    let mut best_distance = -1;
    for category in [EntityCategory::Unit, EntityCategory::Infantry] {
        for candidate in entities.values_of_category(category) {
            if !member_is_live(candidate, object_placement_scope_active(object_placement_scope_depth))
                || teams.member_team.get(&candidate.stable_id()) == Some(&team_id)
                // 6EAF7E/6EB079: the CANDIDATE asks whether the team
                // owner is allied. Do not turn this into a mutual test.
                || !alliances
                    .is_allied(interner, candidate.owner(), team.owner)
            {
                continue;
            }
            let Some(to) = team_target_coord(
                entities,
                voxel_anims,
                terrain_objects,
                terrain,
                TeamTarget::Object(candidate.stable_id()),
            ) else {
                continue;
            };
            // Coord magnitude41C380 and its inline Infantry equivalent
            // use the shared Sqrt_Approx/ftol length, not exact DistSq.
            let distance = distance_3d_leptons([from.x, from.y, from.z], [to.x, to.y, to.z]);
            if best_distance == -1 || distance < best_distance {
                best = Some(candidate);
                best_distance = distance;
            }
        }
    }
    let Some(friendly) = best else {
        return (None, None);
    };
    let zone = friendly
        .active_tube()
        .and_then(|state| terrain?.tube(state.tube_id()))
        .map_or(TeamTarget::Object(friendly.stable_id()), |tube| {
            // CalcCenter's Script10 arm resolves the exit at6EB17E.
            canonical_team_cell(terrain, (tube.exit.0 as i16, tube.exit.1 as i16))
        });
    (Some(zone), Some(head))
}

impl Simulation {
    /// Team6EDB50..6EDC6B (dispatch6E9832): refresh the centre, store it in
    /// focus directly, Coordinate_Move, then mirror the followed Techno's
    /// target for live joined, stationary, armed Guard members. A tube exit
    /// is a Cell, so it cannot supply a target. The argument is unused.
    /// Evidence: the author's saved instruction-level action-10 dump from
    /// gamemd.exe; addresses and evidence boundary in docs/en/script-action-10.md.
    pub(super) fn team_action_follow_friendlies(
        &mut self,
        team_id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        team_calc_center(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            &self.substrate.slave_managers,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.type_tech_levels,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &self.fog,
            &self.house_alliances,
            self.team_script_vm.vm_mut(),
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            &self.ares_firestorm,
            team_id,
            rules,
        );
        let Some(team) = self.team_script_vm.vm_mut().teams.get_mut(&team_id) else {
            return;
        };
        // Not Assign_Mission_Target: preserve mission_target and do not
        // broadcast that setter's member-order cleanup.
        team.focus = team.zone;
        self.team_coordinate_move(team_id, rules, registry, frame_effects);
        let Some(TeamTarget::Object(friendly)) = self
            .team_script_vm
            .vm()
            .teams
            .get(&team_id)
            .and_then(|team| team.zone)
        else {
            return;
        };
        let mut member = self
            .team_script_vm
            .vm()
            .teams
            .get(&team_id)
            .and_then(|team| team.members().next());
        // Where the walk meets each member, while the list stays as it is.
        let mut position = 0;
        while let Some(id) = member {
            let Some(team) = self.team_script_vm.vm().teams.get(&team_id) else {
                return;
            };
            member = team.next_member_after(id);
            let initiated = team.member_initiated(position, id);
            position += 1;
            let Some(entity) = self.substrate.entities.get(id) else {
                continue;
            };
            if !member_is_live_joined(entity, initiated, self.object_placement_scope_active()) {
                continue;
            }
            let Some(followed) = self.substrate.entities.get(friendly) else {
                return;
            };
            let target = followed.attack_target.target();
            // Script10/6EDBDD compares TarCom allocation identity.
            if let Some(held) = entity.attack_target.target()
                && !target.is_some_and(|target| {
                    NavTargetRef::from(held)
                        .same_pointer(target.into(), self.map.resolved_terrain.as_ref())
                })
            {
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
                    id,
                    rules,
                );
                self.apply_call_follow_ups(rules, frame_effects);
            }
            let Some(target) = self
                .substrate
                .entities
                .get(friendly)
                .and_then(|e| e.attack_target.target())
            else {
                continue;
            };
            let Some(entity) = self.substrate.entities.get(id) else {
                continue;
            };
            if is_moving(entity) == Some(false)
                && self
                    .object_type(entity.type_ref(), rules)
                    .is_some_and(|object| {
                        is_armed(
                            entity,
                            object,
                            &self.substrate.entities,
                            rules,
                            &self.interner,
                        )
                    })
                && entity.mission.effective() == MissionId::from_known(MissionType::Guard)
            {
                // Queue only, not Commence: the ordinary mission owner
                // decides when this queued Attack becomes current.
                team_member_queue_mission(
                    &self.substrate.occupancy,
                    &mut self.substrate.entities,
                    &self.substrate.miners,
                    &self.interner,
                    &self.houses,
                    self.map.resolved_terrain.as_ref(),
                    self.session.binary_frame(),
                    id,
                    MissionType::Attack,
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
                    id,
                    target.into(),
                    rules,
                );
                self.apply_call_follow_ups(rules, frame_effects);
            }
        }
        // Coordinate_Move6EBF25..6EBF45 may already have marked +80 on
        // arrival. Unlike the C# progress callback, do not force Waiting.
    }
}
