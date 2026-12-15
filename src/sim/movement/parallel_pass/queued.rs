// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Repeated traffic waits. The world still owns all cell claims and the
//! path scheduler owns urgency and fairness. This index only remembers
//! which unchanged movers have reached their next cell check. A current
//! collision query and an outstanding request are required on every use.
//!
//! The actor mark disappears on mutable access. Replacing the map,
//! changing the zone topology or moving slots retires the whole index.
//! No decision survives a clone or reload.

use super::{
    EntityCategory, EntitySlot, EntityStore, EntryReadContext, GameEntity, InfantryEntryArgs,
    LocomotorKind, MovementZone, NavTargetRef, ParallelMoveView, PlayfieldBounds,
    ResolvedTerrainGrid, RuleSet, WaitingRequest, ZoneGrid, cell_has_gate, coord_cell,
};
use crate::map::cell_index::NativeCellIdentity;
use crate::sim::cell_rect::cell_is_in_playfield_height_aware_in_query;
use crate::sim::movement::{ground_pose, track_head, track_path};

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
struct Geometry {
    layout: u64,
    rules: u64,
    corridor: bool,
    terrain: (u64, u64),
    topology: (u64, u64),
    bounds: PlayfieldBounds,
    height: i32,
}

#[derive(Debug, Default)]
pub(crate) struct TrafficWaits {
    geometry: Option<Geometry>,
    frame: u32,
    by_slot: Vec<Option<Wait>>,
}

impl Clone for TrafficWaits {
    fn clone(&self) -> Self {
        Self::default()
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Wait {
    next: u32,
    height: i8,
    direction: u8,
    drive: bool,
    zone: MovementZone,
}
const _: () = assert!(size_of::<Option<Wait>>() <= 12);

impl TrafficWaits {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare(
        &mut self,
        entities: &EntityStore,
        terrain: Option<&ResolvedTerrainGrid>,
        zones: Option<&ZoneGrid>,
        bounds: Option<PlayfieldBounds>,
        height: Option<i32>,
        frame: u32,
        rules: &RuleSet,
    ) {
        let geometry = (|| {
            let terrain = terrain?;
            if !terrain.is_regular()
                || entities.slot_count() < 512
                || rules.ares()
                || rules.ares_form()
                || rules.phobos()
                || rules.kratos()
            {
                return None;
            }
            Some(Geometry {
                layout: entities.slot_layout_version(),
                rules: rules.serial(),
                corridor: rules.general.astar_corridor,
                terrain: (terrain.mutation_epoch(), terrain.cells_writes()),
                topology: zones?.hierarchy_generation(),
                bounds: bounds?,
                height: height?,
            })
        })();
        if self.geometry != geometry || self.frame.checked_add(1) != Some(frame) {
            self.by_slot.clear();
        }
        self.geometry = geometry;
        self.frame = frame;
        if geometry.is_some() {
            self.by_slot.resize(entities.slot_count(), None);
        }
    }

    pub(super) fn insert(&mut self, entities: &mut EntityStore, slot: EntitySlot, wait: Wait) {
        self.by_slot[slot.index()] = Some(wait);
        entities.mark_traffic_wait(slot);
    }

    /// The caller has already completed all state changes on first refusal.
    /// Track waits with an object destination may trim the route when that
    /// object moves. Only a fixed destination inside the playfield makes
    /// the precheck independent of teammates and target motion.
    pub(super) fn observe(&self, view: &ParallelMoveView<'_>, slot: EntitySlot) -> Option<Wait> {
        self.geometry?;
        let actor = view.entities.get_slot(slot)?;
        let loco = actor.locomotor.as_ref()?;
        let direction = actor.navigation.path_replay().first_direction()?;
        let status = view.entities.status_at(slot);
        if direction >= 8
            || status.on_bridge()
            || !actor.navigation.path_runtime().path_blocked()
            || actor.navigation.destination_setter_owed()
            || actor.is_falling_down()
            || actor.active_tube().is_some()
            || actor.ai_frozen(status)
        {
            return None;
        }
        let terrain = view.resolved_terrain?;
        let object = view.interner.object_type(actor.type_ref(), view.rules)?;
        let drive = match (actor.category(), loco.active_kind()) {
            (EntityCategory::Infantry, LocomotorKind::Walk) => false,
            (EntityCategory::Unit, LocomotorKind::Drive) => {
                let destination = coord_cell(track_path::track_destination(actor)?);
                if terrain
                    .native_fixed_cell_index(destination.0, destination.1)
                    .is_none()
                    || object.is_train
                    || !matches!(actor.navigation.nav_com(), Some(NavTargetRef::Cell { .. }))
                    || !cell_is_in_playfield_height_aware_in_query(
                        (i32::from(destination.0), i32::from(destination.1)),
                        view.playfield_bounds,
                        Some(terrain),
                        None,
                    )
                {
                    return None;
                }
                true
            }
            _ => return None,
        };
        let current = ground_pose::position_world_coord(&actor.position);
        let target = coord_cell(track_head::offset_head(current, direction));
        let next = terrain.regular_cell_index(target)?;
        if terrain.native_fixed_cell_index(target.0, target.1) != Some(next) {
            return None;
        }
        let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
        let height = ground_pose::query_object_cell_height(&cells, current, false);
        Some(Wait {
            next: u32::try_from(next).ok()?,
            height: i8::try_from(height).ok()?,
            direction,
            drive,
            zone: object.movement_zone,
        })
    }

    #[inline]
    pub(super) fn check(
        &self,
        view: &ParallelMoveView<'_>,
        admission: &EntryReadContext<'_>,
        slot: EntitySlot,
        actor: &GameEntity,
    ) -> Option<WaitingRequest> {
        if !view.entities.traffic_wait_at(slot)
            || self.frame != view.session.binary_frame()
            || view.module_motion_active
            || view.overlay_grid.is_none()
            || view.entities.is_locomotor_resting_at(slot)
        {
            return None;
        }
        let wait = self.by_slot.get(slot.index()).copied().flatten()?;
        let id = actor.stable_id();
        let request = view.path_batch?.held_request(id)?;
        let terrain = view.resolved_terrain?;
        let cell = NativeCellIdentity::Real(wait.next as usize);
        let frame = self.frame;
        if !actor
            .navigation
            .path_runtime()
            .movement_timer()
            .expired(frame as i32)
        {
            return None;
        }
        if wait.drive {
            let object = view.interner.object_type(actor.type_ref(), view.rules)?;
            let facing = view.entities.body_facing_at(slot);
            if object.movement_zone != wait.zone
                || object.is_train
                || view.rules.fixed_vehicle_for(object)
                || facing.is_rotating(frame)
                || facing.current(frame) != u16::from(wait.direction) << 13
                || actor.parasite().is_paralyzed(frame)
                || cell_has_gate(view, terrain.native_cell_coord(cell), id)
                // A vehicle can start following a moving neighbour instead
                // of registering a fresh path request as traffic clears.
                || (view.rules.general.astar_corridor
                    && actor.navigation.path_runtime().code2_urgency(frame) == 1
                    && super::super::track_fresh::clearing_lane(
                        view.path_grid,
                        view.occupancy,
                        view.entities,
                        actor,
                        terrain.native_cell_coord(cell),
                        wait.direction,
                        frame,
                    ))
            {
                return None;
            }
        }
        let args = InfantryEntryArgs {
            direction: i32::from(wait.direction),
            height: i32::from(wait.height),
            previous_cell: None,
        };
        (admission.admit_step(slot, actor, cell, args).ok()? == 2).then_some(request)
    }
}

#[cfg(all(test, tests_sim_movement))]
mod tests {
    use super::*;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};

    #[test]
    fn traffic_wait_survives_stage_clock_but_an_order_or_slot_change_revokes_it() {
        let mut rules = RuleSet::from_ini(&clear_ground_ini(
            "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\nSpeed=6\n",
        ))
        .unwrap();
        rules.general.astar_corridor = false;
        let mut sim = rival_arena(&rules, 0xD5);
        let id = sim
            .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
            .unwrap();
        let bounds = sim.playfield_bounds();
        let height = sim.playfield_size_height();
        let actors = &mut sim.substrate.entities;
        for i in 1..512 {
            let uid = id + i;
            actors.insert(GameEntity::test_default(uid, "MTNK", "Americans", 5, 5));
        }
        let mut waits = TrafficWaits::default();
        let prepare = |waits: &mut TrafficWaits, actors: &EntityStore, frame| {
            waits.prepare(
                actors,
                sim.map.resolved_terrain.as_ref(),
                sim.map.zone_grid.as_ref(),
                bounds,
                height,
                frame,
                &rules,
            );
        };
        let slot = actors.slot_of(id).unwrap();
        prepare(&mut waits, actors, 10);
        assert!(waits.geometry.is_some());
        let wait = Wait {
            next: 5,
            height: 0,
            direction: 2,
            drive: true,
            zone: MovementZone::Normal,
        };
        waits.insert(actors, slot, wait);
        actors.count_visit_and_tick_stage_at_slot(slot, id, Some(11));
        prepare(&mut waits, actors, 11);
        assert!(actors.traffic_wait_at(slot));
        assert!(waits.by_slot[slot.index()].is_some());
        assert!(waits.clone().by_slot.is_empty());
        actors
            .get_mut(id)
            .unwrap()
            .navigation
            .path_replay_mut()
            .set_directions_for_test(vec![5]);
        assert!(!actors.traffic_wait_at(slot));
        waits.insert(actors, slot, wait);
        prepare(&mut waits, actors, 13);
        assert!(waits.by_slot[slot.index()].is_none());
        waits.insert(actors, slot, wait);
        actors.insert(GameEntity::test_default(id, "MTNK", "Americans", 15, 15));
        prepare(&mut waits, actors, 14);
        assert!(waits.by_slot[slot.index()].is_none());
        assert!(!actors.traffic_wait_at(actors.slot_of(id).unwrap()));

        let slot = actors.slot_of(id).unwrap();
        waits.insert(actors, slot, wait);
        rules.general.astar_corridor = true;
        waits.prepare(
            actors,
            sim.map.resolved_terrain.as_ref(),
            sim.map.zone_grid.as_ref(),
            bounds,
            height,
            15,
            &rules,
        );
        assert!(waits.geometry.unwrap().corridor);
        assert!(waits.by_slot[slot.index()].is_none());
        waits.insert(actors, slot, wait);
        assert!(waits.by_slot[slot.index()].is_some());
    }
}
