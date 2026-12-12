//! Drive/Ship outer Process prefix before fresh Process_Movement: the
//! same-cell/Guard stops, the retained turn observation (complete class+62)
//! and the mission/NavCom/zone gates.
//! Native: Drive4B066C..4B0A69, Ship69FD13..6A0131 (twins, R1); executable
//! entry evidence for the turn part in tools/spatial_oracle/track_process_entry.
//! Live Facing readiness is deliberately independent of this retained state.

use super::track_process::TrackFamily;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::NavTargetRef;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::MissionType;
use crate::sim::movement::foot_path::foot_path_zone_precheck;
use crate::sim::movement::track_path::complete_pending_order;
use crate::sim::movement::track_path::track_navcom_stop;
use crate::sim::movement::track_path::track_zone_drop;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::WorldMap;
use crate::sim::world::{FrameEffects, Simulation};

/// The outer Process distinguishes an immediate return from its common tail.
/// Same-cell/Guard-arrival and callback retirement returns skip the rest write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TrackProcessEntry {
    Movement,
    Tail,
    Return,
}

pub(super) fn sample(latched: &mut bool, rotating: bool) -> bool {
    let completed = *latched && !rotating;
    *latched = rotating;
    completed
}

/// TrackProcess4B0F26..63 /6A05FC..633 returns before its scalar prefix,
/// clearing +4C, unless the descriptor (or Foot queue8) and turn gates admit.
/// The world TrackProcess entry calls this once before the scalar prefix.
pub(super) fn admit_track_entry(entity: &mut GameEntity, has_turret: bool) -> bool {
    let queue_eight = entity
        .navigation
        .path_replay()
        .remaining_directions()
        .first()
        == Some(&8);
    let Some(loco) = entity.locomotor.as_mut() else {
        return false;
    };
    let Some(family) = TrackFamily::from_kind(loco.active_kind()) else {
        return false;
    };
    let Some(mut track) = loco.track_progress(family) else {
        return false;
    };
    let valid = loco.track_valid(family).unwrap();
    let latched = loco.track_turn_latched(family).unwrap();
    let admitted = ((valid && track.turn_index() != -1) || queue_eight) && (!latched || has_turret);
    if !admitted {
        track.clear_residual();
        loco.store_track_progress(family, track);
    }
    admitted
}

impl Simulation {
    /// Called by the actual ground Process owner, including synchronous calls.
    /// Active-track dispatch bypasses this sampler even if that call finishes
    /// the track; its native continuation goes to the later movement/tail arm.
    pub(crate) fn process_track_turn(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
        bridge_state_changed: &mut bool,
    ) -> Result<TrackProcessEntry, crate::sim::world::FrameAdvanceError> {
        let frame = self.session.binary_frame();
        let Some((entity, status)) = self.substrate.entities.get_with_status(id) else {
            return Ok(TrackProcessEntry::Return);
        };
        if status.is_dying() || !status.is_object_alive() {
            return Ok(TrackProcessEntry::Return);
        }
        if super::track_head::active_track_family(entity).is_some() {
            return Ok(TrackProcessEntry::Movement);
        }
        if !entity
            .locomotor
            .as_ref()
            .is_some_and(|l| matches!(l.active_kind(), LocomotorKind::Drive | LocomotorKind::Ship))
        {
            return Ok(TrackProcessEntry::Movement);
        }
        // Drive4B066C..4B06D2 / Ship69FD13..69FD79: a Cell NavCom naming the
        // current cell stops (or takes the next waypoint) and Process returns
        // before the turn observation, Process_Movement and Process_Track.
        // A quiet unit has no NavCom (`world::quiet_units`).
        if !self.quiet(id)
            && matches!(entity.navigation.nav_com(), Some(NavTargetRef::Cell { rx, ry })
                if (rx, ry) == (entity.position.rx(), entity.position.ry()))
        {
            track_navcom_stop(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &self.terrain_objects,
                &self.session,
                &self.debug_tools,
                &mut self.scenario_rng,
                &self.fog,
                &self.house_alliances,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &*self.team_script_vm,
                &self.houses,
                self.map.zone_grid.as_ref(),
                &self.map.path_grid,
                &self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                self.map.overlay_grid.as_ref(),
                &self.ares_firestorm,
                &self.ares_tunnels,
                &self.trigger_runtime,
                id,
                rules,
            );
            self.apply_call_follow_ups(rules, effects);
            return Ok(TrackProcessEntry::Return);
        }
        let loco = entity.locomotor.as_ref().unwrap();
        let family = TrackFamily::from_kind(loco.active_kind()).unwrap();
        // The sample reads; it takes the object only to install the class's
        // missing track state or to store a changed latch.
        if loco.track_turn_latched(family).is_none() {
            self.substrate
                .entities
                .get_mut(id)
                .unwrap()
                .locomotor
                .as_mut()
                .unwrap()
                .ensure_installed_track_state();
        }
        let (entity, hot) = self.substrate.entities.get_with_hot(id).unwrap();
        let current = super::ground_pose::position_world_coord(&entity.position);
        let loco = entity.locomotor.as_ref().unwrap();
        let mut latched = loco.track_turn_latched(family).unwrap();
        let valid = loco.track_valid(family).unwrap();
        let destination = loco.track_destination(family);
        // Drive4B06D5..4B0772 / Ship69FD7F..69FE1C: Guard (current +AC = 5)
        // with no valid track at its non-null exact destination takes the
        // same stop/waypoint pair, before Facing sampling.
        if hot.mission().current().known() == Some(MissionType::Guard)
            && !valid
            && destination.is_some_and(|dest| dest == current)
        {
            track_navcom_stop(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &self.terrain_objects,
                &self.session,
                &self.debug_tools,
                &mut self.scenario_rng,
                &self.fog,
                &self.house_alliances,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &*self.team_script_vm,
                &self.houses,
                self.map.zone_grid.as_ref(),
                &self.map.path_grid,
                &self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                self.map.overlay_grid.as_ref(),
                &self.ares_firestorm,
                &self.ares_tunnels,
                &self.trigger_runtime,
                id,
                rules,
            );
            self.apply_call_follow_ups(rules, effects);
            return Ok(TrackProcessEntry::Return);
        }
        let rotating = self
            .substrate
            .entities
            .body_facing(id)
            .is_some_and(|facing| facing.is_rotating(frame));
        let was_latched = latched;
        let completed = sample(&mut latched, rotating);
        if latched != was_latched {
            self.substrate
                .entities
                .get_mut(id)
                .unwrap()
                .locomotor
                .as_mut()
                .unwrap()
                .store_track_turn_latched(family, latched);
        }
        // Drive4B0788 ->4B078C..893 / Ship69FE35: live rotation
        // returns through the Process tail, never fresh ProcessMovement.
        if rotating {
            return Ok(TrackProcessEntry::Tail);
        }
        if completed {
            *bridge_state_changed |= self.per_cell_process(
                id,
                super::per_cell::PerCellReason::TurnComplete,
                rules,
                registry,
                effects,
            )?;
            // Native reloads these three bytes after the synchronous callback.
            if !self
                .substrate
                .entities
                .get_with_status(id)
                .is_some_and(|(e, status)| {
                    status.is_object_alive() && !status.in_limbo() && !e.is_falling_down()
                })
            {
                return Ok(TrackProcessEntry::Return);
            }
        }
        let movement = track_movement_gates(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &*self.team_script_vm,
            self.map.zone_grid.as_ref(),
            self.map.resolved_terrain.as_ref(),
            id,
            rules,
        );
        self.apply_call_follow_ups(rules, effects);
        Ok(if movement {
            TrackProcessEntry::Movement
        } else {
            TrackProcessEntry::Tail
        })
    }
}

/// Drive4B0828..4B0880 / Ship69FEF0..69FF47, reached only through the
/// common Process tail, up to its speed write: the owed class setter is
/// published and left for the caller, which applies it and then makes
/// the write ([`track_rest_speed_tail`]).
pub(crate) fn track_process_rest_tail(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    map: &WorldMap,
    id: u64,
    rules: &RuleSet,
) {
    if !entities.get_with_status(id).is_some_and(|(entity, status)| {
        status.is_object_alive()
            && entity
                .locomotor
                .as_ref()
                .is_some_and(|loco| TrackFamily::from_kind(loco.active_kind()).is_some())
    }) {
        return;
    }
    // A PerCell/idle callback's restored destination ran synchronously in
    // native code. Publish the existing owed setter before reading the
    // class coordinates, as the active-track continuation already does.
    complete_pending_order(
        &mut *entities,
        &mut *call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        map.resolved_terrain.as_ref(),
        map.overlay_grid.as_ref(),
        id,
        rules,
    );
}

/// The rest of the common Process tail after [`Simulation::track_process_rest_tail`]
/// and its notes. Stop4AFE00 / Stop69F510 leave Foot+578 alone. Neither
/// NavCom nor the selector decides this write: both class coordinates and
/// Foot's queue must be empty, and only a positive applied speed calls
/// SetSpeedFraction(0). Original whole-Process controls: track_order_path
/// --rest.
pub(crate) fn track_rest_speed_tail(entities: &mut EntityStore, id: u64) {
    if let Some((entity, _)) = entities.get_mut_if_with_status(id, |entity, status| {
        entity.locomotor.as_ref().is_some_and(|loco| {
            // The speed first: a unit at rest is let go without its
            // path being read (VERA-only order; every test only reads).
            TrackFamily::from_kind(loco.active_kind()).is_some_and(|family| {
                entity.foot_speed.speed_fraction_is_positive()
                    && status.is_object_alive()
                    && loco.track_destination(family).is_none()
                    && loco.track_head(family).is_none()
                    && entity
                        .navigation
                        .path_replay()
                        .remaining_directions()
                        .is_empty()
            })
        })
    }) {
        entity
            .foot_speed
            .set_speed_fraction(crate::util::fixed_math::SIM_ZERO);
    }
}

/// Drive4B08D1..4B0A69 / Ship69FF98..6A0131: the outer Process gates
/// between the turn observation and fresh Process_Movement. True admits
/// Process_Movement (4B0A79 / 6A0142); false is the Process tail, which
/// skips both Process_Movement and Process_Track.
fn track_movement_gates(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    teams: &dyn TeamRoster,
    zone_grid: Option<&ZoneGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some((entity, hot)) = entities.get_with_hot(id) else {
        return false;
    };
    let status = hot.status();
    let moving = super::motion_query::is_moving(entity).unwrap_or(false);
    let mission = hot.mission().effective().known();
    // 4B08D1..4B08FD: Guard while not moving, or Unload, take the tail.
    if (mission == Some(MissionType::Guard) && !moving) || mission == Some(MissionType::Unload) {
        return false;
    }
    if !moving
        && entity
            .navigation
            .path_replay()
            .remaining_directions()
            .is_empty()
    {
        // 4B0921..4B096C: the +3CD (sinking) arm is unreachable, as
        // FootClass::AI runs no locomotor Process while sinking (4DA81A
        // skips 4DA877). 4B0971..4B09A6: a NavCom re-enters the
        // locomotor's own Move_To (+0x44) with its live coordinate; either
        // way the tail follows and Process_Movement waits for the next visit.
        if let Some(target) = entity.navigation.nav_com()
            && let Ok(coord) = super::navcom::nav_target_coordinate(
                target,
                Some(id),
                &*entities,
                voxel_anims,
                terrain_objects,
                resolved_terrain,
                Some((rules, interner)),
            )
        {
            let terrain = resolved_terrain;
            if let Some((entity, status)) = entities.get_mut_with_status(id) {
                super::navcom::track_move_to(
                    entity,
                    *status,
                    coord,
                    terrain,
                    session.binary_frame(),
                );
            }
        }
        return false;
    }
    // Drive 0x004B0A51 / Ship 0x006A011A: on zone refusal a true
    // queued-waypoint idle return skips the native rest/wake tail. Here
    // the accepted waypoint supplies +4C so the rest test cannot write.
    // No turn was active above; dropping the track clears +40, and the
    // waypoint's Move_To sets only +4C. The immediate Is_Moving_Now
    // wake test therefore fails. Wakes are sampled in the frame batch.
    if status.in_playfield() && mission != Some(MissionType::Enter) && moving {
        let destination = super::track_path::track_destination_or_null(entity);
        // Unrepresented precheck inputs (no zone topology or bounds in a
        // component fixture) admit Process_Movement unchanged.
        if let Ok(false) = foot_path_zone_precheck(
            playfield_bounds,
            playfield_size_height,
            &*entities,
            interner,
            session,
            teams,
            zone_grid,
            resolved_terrain,
            id,
            destination,
            rules,
        ) {
            track_zone_drop(&mut *call_follow_ups, id);
            return false;
        }
    }
    true
}

#[cfg(all(test, tests_sim_movement))]
#[path = "track_turn_tests.rs"]
mod tests;

#[cfg(all(test, tests_sim_movement))]
#[path = "track_rest_tests.rs"]
mod rest_tests;
