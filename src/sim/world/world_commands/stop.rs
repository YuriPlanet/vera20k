//! What Stop does to the target and the destination with Phobos on
//! ([`Simulation::phobos_stop`]).

use crate::map::resolved_terrain::NativeCellQuery;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::ruleset::RuleSet;
use crate::sim::components::NavTargetRef;
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::air_movement::is_high_flying;
use crate::sim::movement::ground_pose::target_get_coords;
use crate::sim::world::{FrameEffects, Simulation};
use crate::util::direction_tables::dir_from_facing16;

impl Simulation {
    /// Phobos's Stop for a vehicle that fires its deploy weapon
    /// (`EventClass_Execute_StopCommand`, hook `0x4C7512`): it leaves
    /// Unload, whose handler would aim at its cell and fire again. Its target
    /// goes in [`Self::phobos_stop`]. Retail: the Chaos Drone.
    pub(super) fn phobos_stop_deploy_fire(&mut self, id: u64, rules: &RuleSet) {
        let fires = self
            .substrate
            .entities
            .get_with_hot(id)
            .is_some_and(|(entity, hot)| {
                entity.category().is_unit()
                    && hot.mission().current().known() == Some(MissionType::Unload)
                    && self
                        .object_type(entity.type_ref(), rules)
                        .is_some_and(|object| object.deploy_fire && !object.is_simple_deployer)
            });
        if fires {
            self.queue_guard_now(id, rules);
        }
    }

    /// Phobos's Stop (`EventClass_RespondToEvent_Stop`, hook `0x4C75DA`) in
    /// place of `0x004C75ED..0x004C7624`, after the radio break. The target
    /// goes before the destination: with a target left, an attacking
    /// Aircraft's setter skips the stop (`0x004D9672`).
    ///
    /// `hidden` is `ground_pose::event_hidden_flat_cell`, on which the
    /// original drops the whole order. Phobos (patch `0x4C752A`) lets go of
    /// the target there and leaves only the mission and the destination.
    pub(super) fn phobos_stop(
        &mut self,
        id: u64,
        hidden: bool,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        if self
            .substrate
            .entities
            .get(id)
            .is_some_and(|entity| entity.seldom.mega_mission.is_attack_move())
        {
            self.substrate.foot_clear_all_tarcom(id);
        }
        let _ = self.assign_target_represented(id, None, rules, effects);
        // Pre-capture the mission-only fact: it leaves `GameEntity`, so
        // it cannot be read inside the `get_mut` hand-out below.
        let mission_only = self.substrate.entities.mission_only(id).get();
        let Some(entity) = self.substrate.entities.get_mut(id) else {
            return;
        };
        entity.clear_pending_entry();
        // Every Foot forgets its post. A building keeps the field.
        if !entity.category().is_structure() {
            entity.set_archive_target(None);
        }
        // An airstrike's plane and one sent for a single mission take the
        // ground units' arm.
        let own_aircraft = entity.category().is_aircraft()
            && entity.airstrike_link().is_none()
            && !mission_only;
        if own_aircraft {
            self.phobos_stop_aircraft(id, rules, effects);
            return;
        }
        let in_air = self
            .substrate
            .entities
            .get_with_status(id)
            .is_some_and(|(entity, status)| {
                is_high_flying(
                    entity,
                    status,
                    self.map.resolved_terrain.as_ref(),
                    Some((rules, &self.interner)),
                )
            });
        if hidden && !in_air {
            return;
        }
        let Some((entity, hot)) = self.substrate.entities.get_with_hot(id) else {
            return;
        };
        let leaves_post = hot.mission().current().known() == Some(MissionType::AreaGuard)
            && self
                .object_type(entity.type_ref(), rules)
                .is_some_and(|object| !object.default_to_guard_area);
        let flight = entity
            .locomotor
            .as_ref()
            .filter(|locomotor| locomotor.active_kind() == LocomotorKind::Jumpjet)
            .and_then(|locomotor| locomotor.jumpjet_runtime())
            .map(|jumpjet| {
                jumpjet
                    .flight()
                    .facing()
                    .current(self.session.binary_frame())
            });
        let destination = entity.navigation.nav_com();
        if leaves_post {
            self.queue_guard_now(id, rules);
        }
        match (flight, destination) {
            (None, _) => {
                self.assign_null_destination(id, rules);
                self.apply_call_follow_ups(rules, effects);
            }
            // Without a destination nothing would end the hover's mission.
            (Some(_), None) => self.queue_guard_now(id, rules),
            (Some(facing), Some(destination)) => {
                self.stop_one_cell_ahead(id, destination, facing, rules, effects);
            }
        }
    }

    /// The aircraft arm. With its dock as first radio contact it is going
    /// home or there; any other AirportBound or spent aircraft picks its next
    /// mission at once, home, and does not wait in the air for its dispatch.
    fn phobos_stop_aircraft(&mut self, id: u64, rules: &RuleSet, effects: &mut FrameEffects<'_>) {
        let Some(entity) = self.substrate.entities.get(id) else {
            return;
        };
        let airport_bound = self
            .object_type(entity.type_ref(), rules)
            .is_some_and(|object| object.airport_bound);
        if entity.ammo_current() != 0 {
            if !airport_bound {
                let facing = self
                    .substrate
                    .entities
                    .body_facing_current(id, self.session.binary_frame());
                if let (Some(destination), Some(facing)) = (entity.navigation.nav_com(), facing) {
                    self.stop_one_cell_ahead(id, destination, facing, rules, effects);
                }
                return;
            }
            self.assign_null_destination(id, rules);
            self.apply_call_follow_ups(rules, effects);
        }
        // Asked after the setter, which can give the pad up.
        let docked = self.substrate.entities.get(id).is_some_and(|entity| {
            entity
                .ammo()
                .and_then(|ammo| ammo.dock())
                .is_some_and(|dock| entity.seldom.radio_contacts.slot(0) == Some(dock))
        });
        if !docked {
            crate::sim::aircraft::enter_idle_mode_for(self, id, rules, effects);
        }
    }

    /// A flyer more than a cell from its destination stops in the next cell
    /// along `facing`. A closer one keeps its destination and settles there.
    fn stop_one_cell_ahead(
        &mut self,
        id: u64,
        destination: NavTargetRef,
        facing: u16,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(entity) = self.substrate.entities.get(id) else {
            return;
        };
        let Some(terrain) = self.map.resolved_terrain.as_ref() else {
            return;
        };
        let cells = NativeCellQuery::canonical(terrain);
        let Some(coord) = target_get_coords(
            destination.into(),
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.terrain_objects,
            Some(&cells),
        ) else {
            return;
        };
        let (x, y) = (entity.position.rx(), entity.position.ry());
        if i32::from(x).abs_diff(coord.x / 256) <= 1 && i32::from(y).abs_diff(coord.y / 256) <= 1 {
            return;
        }
        let here = cells.lookup((x as i16, y as i16));
        let ahead = cells.neighbor(here, usize::from(dir_from_facing16(facing)));
        let (rx, ry) = cells.coord(ahead);
        let ahead = NavTargetRef::cell(rx as u16, ry as u16);
        let _ = self.assign_destination_represented(id, Some(ahead), rules, effects);
    }

    /// `Queue_Mission(Guard, 1)`.
    fn queue_guard_now(&mut self, id: u64, rules: &RuleSet) {
        let _ = self.mission_queue_exact(
            id,
            MissionId::from_known(MissionType::Guard),
            1,
            self.session.binary_frame(),
            &LiveReadyInputProvider { rules },
        );
    }
}

#[cfg(all(test, tests_sim_world_t_z))]
#[path = "stop_tests.rs"]
mod tests;
