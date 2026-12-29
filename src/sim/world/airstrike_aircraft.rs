//! Boris' aircraft creation: `Create_Air_Reinforcement @ 0x0065E850`,
//! called by `AirstrikeClass::StartStrike @ 0x0041D926` with Attack, a
//! target cell, no destination and no passengers.
//!
//! Original instructions pick one house edge before constructing any plane,
//! prepend each plane to the manager's list, run FNPC per plane, then queue,
//! target, Unlimbo and Commence. The edge and constructor/unlimbo owners keep
//! their Scenario draws; FNPC draws nothing. Commence writes the mission timer.
//! A failed Unlimbo deletes that plane and returns the prior count minus one.

use super::{FrameEffects, PlacementEvidence, Simulation};
#[cfg(test)]
use crate::map::entities::EntityCategory;
use crate::rules::locomotor_type::{MovementZone, SpeedType};
use crate::rules::ruleset::RuleSet;
use crate::sim::aircraft::reinforcement_spawn::{
    phobos_reinforcement_spawn, reinforcement_target_cell,
};
use crate::sim::combat::TargetKind;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint, PassabilityArgs};
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::ground_pose;
use crate::sim::world::edge_cell::find_aircraft_edge_cell;
use crate::sim::world::world_spawn::construct_object_limbo_at_height;

#[derive(Default)]
pub(crate) struct AirstrikeAircraftSpawn {
    /// Native head-first list, the reverse of construction/Logic order.
    pub(crate) aircraft: Vec<u64>,
    /// Native return, including its unusual failed-Unlimbo decrement.
    pub(crate) count: i32,
}

impl Simulation {
    pub(crate) fn create_airstrike_aircraft(
        &mut self,
        owner: u64,
        target: u64,
        type_id: &str,
        count: i32,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> AirstrikeAircraftSpawn {
        let mut result = AirstrikeAircraftSpawn::default();
        let Some(boris) = self.substrate.entities.get(owner) else {
            return result;
        };
        let house_id = boris.owner();
        let Some((target_entity, target_status)) = self.substrate.entities.get_with_status(target)
        else {
            return result;
        };
        //41D8C9 calls GetCoords (+48), not TargetCoords (+A4), and divides
        //towards zero before narrowing to the CellStruct words. Phobos
        //`AirstrikeClass_Fire_SetAirstrike` (`0x41D97B`) keeps that path for a
        //building only; with Phobos on, every other target stays the object
        //itself, so the aircraft follow a moving unit instead of the cell it
        //stood on. With Phobos off the vanilla cell target remains.
        let keep_object = rules.phobos() && !target_entity.category().is_structure();
        let target = if keep_object {
            TargetKind::Entity(target)
        } else {
            let coord = ground_pose::object_get_coords(
                target_entity,
                target_status.on_bridge(),
                self.map.resolved_terrain.as_ref(),
            );
            TargetKind::Cell(
                crate::util::lepton::lepton_to_cell_packed(coord.x) as u16,
                crate::util::lepton::lepton_to_cell_packed(coord.y) as u16,
            )
        };
        let (authored, waypoint) = self.houses.get(&house_id).map_or((-1, 0), |house| {
            (house.authored_edge(), house.waypoint_edge())
        });
        let edge = super::edge_cell::Edge::authored_or_waypoint(authored, waypoint);
        let edge_mode = rules.aircraft_edge_mode(type_id, false);
        let target_cell = reinforcement_target_cell(
            target,
            &self.substrate.entities,
            &self.terrain_objects,
            &self.map,
        );
        let Some(seed) = find_aircraft_edge_cell(
            self.playfield_bounds(),
            self.map.resolved_terrain.as_ref(),
            edge,
            edge_mode,
            target_cell,
            &mut self.scenario_rng,
        ) else {
            return result;
        };
        for _ in 0..count {
            let placement_bracket = self.object_placement_scope.open();
            let plane = construct_object_limbo_at_height(
                &mut self.substrate,
                &mut self.interner,
                &self.session,
                &self.object_placement_scope,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.houses,
                &mut self.planning,
                type_id,
                house_id,
                0,
                0,
                0,
                0,
                rules,
                effects,
            );
            self.object_placement_scope.close(placement_bracket);
            let Some(plane) = plane else {
                break;
            };
            self.substrate.link_airstrike_aircraft(owner, plane);
            self.substrate
                .entities
                .get_mut(plane)
                .unwrap()
                .seldom
                .mission_only
                .mark();
            //65E91C..65E94F: Winged, zone -1, Normal, bridge-zone false,
            //1x1, no height/occupation/overlay gate, bridges allowed.
            let cell = nearby_passable_cell(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &self.substrate.occupancy,
                &self.substrate.raw_cell_occupation,
                &self.substrate.entities,
                &self.terrain_objects,
                self.map.zone_grid.as_ref(),
                self.map.path_grid.as_deref(),
                self.map.resolved_terrain.as_ref(),
                self.map.overlay_grid.as_ref(),
                self.session.binary_frame(),
                (i32::from(seed.0 as i16), i32::from(seed.1 as i16)),
                NearbyArgs::plain(
                    PassabilityArgs {
                        speed_type: SpeedType::Winged,
                        required_zone_id: None,
                        movement_zone: MovementZone::Normal,
                        bridge_aware_zone: false,
                    },
                    NearbyFootprint::SINGLE,
                ),
            )
            .unwrap_or((0, 0));
            {
                let (entity, mission) = self
                    .substrate
                    .entities
                    .get_mut_with_mission(plane)
                    .unwrap();
                crate::sim::mission::authority::queue_entity_mission_deferred(
                    entity,
                    mission,
                    MissionId::from_known(MissionType::Attack),
                );
            }
            self.assign_target_represented(plane, Some(target), rules, effects)
                .expect("constructed aircraft target setter");
            let spawn = phobos_reinforcement_spawn(
                rules,
                type_id,
                cell,
                Some(target),
                &self.substrate.entities,
                &self.terrain_objects,
                &self.map,
            );
            let facing = spawn.facing.unwrap_or(0);
            let bracket = self.object_placement_scope.open();
            let placed = if let Some(coord) = spawn.coord {
                self.reveal_constructed_object_at_coord_with_overlay_context(
                    plane,
                    coord,
                    facing,
                    PlacementEvidence::MarkSucceeded,
                    rules,
                    Some(rules.overlay_registry()),
                    effects,
                )
            } else {
                self.reveal_constructed_object_at_height(
                    plane,
                    cell.0,
                    cell.1,
                    facing,
                    0,
                    PlacementEvidence::MarkSucceeded,
                    rules,
                    effects,
                )
            };
            self.object_placement_scope.close(bracket);
            if placed.is_none() {
                let _ = self.discard_constructed_limbo(plane, rules, effects);
                result.count -= 1;
                break;
            }
            if let Some(height) = spawn.height {
                self.set_object_height(plane, height, rules, effects);
            }
            if let Some(desired) = spawn.desired_facing
                && let Some(facing) = self.substrate.entities.body_facing_mut(plane)
            {
                facing.set(desired, self.session.binary_frame());
            }
            {
                let (entity, mission) = self
                    .substrate
                    .entities
                    .get_mut_with_mission(plane)
                    .unwrap();
                crate::sim::mission::authority::commence_entity_mission(
                    entity,
                    mission,
                    self.session.binary_frame(),
                );
            }
            result.aircraft.push(plane);
            result.count += 1;
        }
        result.aircraft.reverse();
        result
    }
}

#[cfg(all(test, tests_sim_world_a_b))]
mod tests {
    use super::*;
    use crate::map::playfield::PlayfieldBounds;
    use crate::rules::object_type::AircraftEdgeMode;
    use crate::sim::world::edge_cell::{Edge, find_aircraft_edge_cell};

    fn world() -> Option<(RuleSet, Simulation, u64, u64)> {
        let rules = crate::rules::retail_ini_fixture::retail_unlayered_rules()?;
        let (rules, mut sim, _) =
            crate::sim::superweapon::chronosphere_tests::world_with(rules, 64, &[]);
        sim.playfield_bounds = Some(PlayfieldBounds::from_raw_local_size(32, 32, [2, 4, 28, 22]));
        sim.playfield_size_height = Some(32);
        let boris = sim
            .spawn_object("BORIS", "Russians", 38, 38, 0, &rules)
            .unwrap();
        let target = sim
            .spawn_object("GAPOWR", "Americans", 40, 40, 0, &rules)
            .unwrap();
        Some((rules, sim, boris, target))
    }

    #[test]
    fn retail_sortie_uses_one_seed_cell_and_reverse_construction_membership() {
        let Some((rules, mut sim, boris, target)) = world() else {
            return;
        };
        let owner = sim.substrate.entities.get(boris).unwrap().owner();
        let (target_entity, target_status) =
            sim.substrate.entities.get_with_status(target).unwrap();
        let at = ground_pose::object_get_coords(
            target_entity,
            target_status.on_bridge(),
            sim.map.resolved_terrain.as_ref(),
        );
        let sortie = sim.create_airstrike_aircraft(
            boris,
            target,
            "BPLN",
            3,
            &rules,
            &mut FrameEffects::default(),
        );
        assert_eq!(sortie.count, 3);
        assert_eq!(sortie.aircraft.len(), 3);
        assert!(sortie.aircraft.windows(2).all(|pair| pair[0] > pair[1]));
        let first = sim.substrate.entities.get(sortie.aircraft[0]).unwrap();
        let position = (first.position.rx(), first.position.ry());
        for id in sortie.aircraft {
            let (plane, plane_hot) = sim.substrate.entities.get_with_hot(id).unwrap();
            assert_eq!(plane.owner(), owner);
            assert_eq!(plane.airstrike_link(), Some(boris));
            assert!(plane.seldom.spawn_owner_id.owner().is_none());
            assert!(plane.is_mission_only());
            assert_eq!(
                sim.substrate.entities.attack_target_of(id),
                Some(TargetKind::Cell((at.x / 256) as u16, (at.y / 256) as u16))
            );
            // TechnoUnlimbo6F6E2A calls AircraftEnterIdle4176F0. Its
            // airborne loaner arm (417802..417A33), with ammo and no Team,
            // replaces the previously queued Attack with Hunt. Target stays
            // the designated Cell; CreateAir65EA5C's final Commence retains it.
            assert_eq!(plane_hot.mission().current().known(), Some(MissionType::Hunt));
            assert_eq!((plane.position.rx(), plane.position.ry()), position);
            assert!(!plane_hot.status().in_limbo());
        }
    }

    #[test]
    fn a_non_building_target_keeps_the_object_instead_of_its_cell() {
        let Some((mut rules, mut sim, boris, _)) = world() else {
            return;
        };
        rules.set_phobos_for_test(true);
        let target = sim
            .spawn_object_limbo_at_height("MTNK", "Americans", 40, 40, 0, 0, &rules)
            .unwrap();
        assert_eq!(
            sim.substrate.entities.get(target).unwrap().category(),
            EntityCategory::Unit
        );
        let sortie = sim.create_airstrike_aircraft(
            boris,
            target,
            "BPLN",
            1,
            &rules,
            &mut FrameEffects::default(),
        );
        assert_eq!(sortie.count, 1);
        let plane_id = sortie.aircraft[0];
        assert_eq!(
            sim.substrate.entities.attack_target(plane_id).unwrap().target(),
            Some(TargetKind::Entity(target)),
            "Phobos keeps a non-building target as the object"
        );
    }

    #[test]
    fn a_non_building_target_uses_its_cell_when_phobos_is_off() {
        let Some((rules, mut sim, boris, _)) = world() else {
            return;
        };
        let target = sim
            .spawn_object_limbo_at_height("MTNK", "Americans", 41, 40, 0, 0, &rules)
            .unwrap();
        let (target_entity, target_status) =
            sim.substrate.entities.get_with_status(target).unwrap();
        let at = ground_pose::object_get_coords(
            target_entity,
            target_status.on_bridge(),
            sim.map.resolved_terrain.as_ref(),
        );
        let sortie = sim.create_airstrike_aircraft(
            boris,
            target,
            "BPLN",
            1,
            &rules,
            &mut FrameEffects::default(),
        );
        assert_eq!(sortie.count, 1);
        let plane_id = sortie.aircraft[0];
        assert_eq!(
            sim.substrate.entities.attack_target(plane_id).unwrap().target(),
            Some(TargetKind::Cell((at.x / 256) as u16, (at.y / 256) as u16)),
            "without Phobos the aircraft keep the vanilla cell target"
        );
    }

    #[test]
    fn zero_count_still_spends_the_single_edge_pick_before_the_count_gate() {
        let Some((rules, mut sim, boris, target)) = world() else {
            return;
        };
        let owner = sim.substrate.entities.get(boris).unwrap().owner();
        let house = sim.houses.get(&owner).unwrap();
        let edge = Edge::authored_or_waypoint(house.authored_edge(), house.waypoint_edge());
        let mut expected = sim.scenario_rng.clone();
        super::super::edge_cell::find_paradrop_edge_cell(
            sim.playfield_bounds,
            sim.map.resolved_terrain.as_ref(),
            edge,
            &mut expected,
        );
        let sortie = sim.create_airstrike_aircraft(
            boris,
            target,
            "BPLN",
            0,
            &rules,
            &mut FrameEffects::default(),
        );
        assert_eq!(sortie.count, 0);
        assert!(sortie.aircraft.is_empty());
        assert_eq!(sim.scenario_rng.logical_state(), expected.logical_state());
    }

    #[test]
    fn zero_count_applies_the_phobos_spawn_edge_before_the_count_gate() {
        for mode in [AircraftEdgeMode::Closest, AircraftEdgeMode::Random] {
            let Some((mut rules, mut sim, boris, target)) = world() else {
                return;
            };
            rules.set_phobos_for_test(true);
            rules
                .object_mut_for_test("BPLN")
                .expect("BPLN type")
                .spawn_from_edge = Some(mode);
            let owner = sim.substrate.entities.get(boris).unwrap().owner();
            let house = sim.houses.get(&owner).unwrap();
            let edge = Edge::authored_or_waypoint(house.authored_edge(), house.waypoint_edge());
            let at = ground_pose::object_get_coords(
                sim.substrate.entities.get(target).unwrap(),
                sim.substrate.entities.on_bridge(target),
                sim.map.resolved_terrain.as_ref(),
            );
            let target_cell = (
                crate::util::lepton::lepton_to_cell_packed(at.x) as i16,
                crate::util::lepton::lepton_to_cell_packed(at.y) as i16,
            );
            let mut expected = sim.scenario_rng.clone();
            assert!(
                find_aircraft_edge_cell(
                    sim.playfield_bounds(),
                    sim.map.resolved_terrain.as_ref(),
                    edge,
                    mode,
                    Some(target_cell),
                    &mut expected,
                )
                .is_some(),
                "{mode:?} must find an edge cell"
            );
            let sortie = sim.create_airstrike_aircraft(
                boris,
                target,
                "BPLN",
                0,
                &rules,
                &mut FrameEffects::default(),
            );
            assert_eq!(sortie.count, 0, "{mode:?}");
            assert_eq!(
                sim.scenario_rng.logical_state(),
                expected.logical_state(),
                "{mode:?}: the airstrike call site must spend the Phobos edge pick"
            );
        }
    }

    #[test]
    fn phobos_distance_uses_the_target_to_edge_ray_in_both_directions() {
        let Some((mut rules, sim, _, _)) = world() else {
            return;
        };
        rules.set_phobos_for_test(true);
        let target = [40 * 256 + 128, 40 * 256 + 128];
        for (distance, expected_sign) in [(2 * 256, -1), (-(2 * 256), 1)] {
            rules
                .object_mut_for_test("BPLN")
                .expect("BPLN type")
                .spawn_distance_from_target = Some(distance);
            let spawn = phobos_reinforcement_spawn(
                &rules,
                "BPLN",
                (32, 32),
                Some(TargetKind::Cell(40, 40)),
                &sim.substrate.entities,
                &sim.terrain_objects,
                &sim.map,
            )
            .coord
            .expect("distance coordinate");
            assert_eq!(
                (spawn.x - target[0]).signum(),
                expected_sign,
                "distance {distance} stays on its side of the target on X"
            );
            assert_eq!(
                (spawn.y - target[1]).signum(),
                expected_sign,
                "distance {distance} stays on its side of the target on Y"
            );
        }
    }

    #[test]
    fn phobos_spawn_distance_height_and_target_facing() {
        let Some((mut rules, mut sim, boris, target)) = world() else {
            return;
        };
        rules.set_phobos_for_test(true);
        {
            let ty = rules.object_mut_for_test("BPLN").expect("BPLN type");
            ty.spawn_distance_from_target = Some(2 * 256);
            ty.spawn_height = Some(1200);
        }
        let sortie = sim.create_airstrike_aircraft(
            boris,
            target,
            "BPLN",
            1,
            &rules,
            &mut FrameEffects::default(),
        );
        assert_eq!(sortie.count, 1);
        let (plane, core) = sim
            .substrate
            .entities
            .get_with_core(sortie.aircraft[0])
            .unwrap();
        let Some(TargetKind::Cell(rx, ry)) = core.attack_target().target() else {
            panic!("a building target is its cell");
        };
        let target = [i32::from(rx) * 256 + 128, i32::from(ry) * 256 + 128];
        let coord = ground_pose::object_get_coords(
            plane,
            core.status().on_bridge(),
            sim.map.resolved_terrain.as_ref(),
        );
        let dx = i64::from(coord.x) - i64::from(target[0]);
        let dy = i64::from(coord.y) - i64::from(target[1]);
        let distance = ((dx * dx + dy * dy) as f64).sqrt();
        assert!(
            (distance - 512.0).abs() <= 2.0,
            "spawn is two cells from the target, got {distance}"
        );
        assert_eq!(
            crate::sim::movement::air_movement::current_fly_height(
                plane,
                core.status().on_bridge(),
                sim.map.resolved_terrain.as_ref()
            ),
            1200
        );
        assert_eq!(
            core.body_facing().destination(),
            crate::util::direction_tables::facing16_between([coord.x, coord.y], target)
        );
    }

    #[test]
    fn spawned_aircraft_retarget_uses_type_flags_even_without_spawnowner() {
        let Some((rules, mut sim, _, _)) = world() else {
            return;
        };
        for name in ["BPLN", "HORNET", "V3ROCKET", "ORCA"] {
            for target in [None, Some(TargetKind::Cell(42, 42))] {
                let id = sim
                    .spawn_object(name, "Russians", 30, 30, 0, &rules)
                    .unwrap();
                let (plane, mission) = sim.substrate.entities.get_mut_with_mission(id).unwrap();
                assert!(plane.seldom.spawn_owner_id.owner().is_none());
                mission.set_current_for_test(MissionId::from_known(MissionType::Attack), 5);
                plane.ammo_mut().unwrap().set_current_for_test(2);
                sim.substrate
                    .entities
                    .attack_target_mut_for_test(id)
                    .unwrap()
                    .set_for_test(Some(TargetKind::Cell(40, 40)));
                sim.assign_target_represented(id, target, &rules, &mut FrameEffects::default())
                    .unwrap();
                let plane = sim.substrate.entities.get(id).unwrap();
                // A NULL request jumps to the store (0x006FCDF3), keeping
                // the ammo; only a new target leaves the run.
                let should_clear = matches!(name, "BPLN" | "HORNET") && target.is_some();
                assert_eq!(
                    plane.ammo().unwrap().current(),
                    if should_clear { 0 } else { 2 },
                    "{name}, {target:?}"
                );
                assert_eq!(
                    sim.substrate.entities.attack_target_of(id),
                    if should_clear { None } else { target },
                    "{name}, {target:?}"
                );
            }
        }
    }

    /// The clients' Phobos leaves an entering plane facing north and turns
    /// one with `SpawnDistanceFromTarget=` from there; a newer one faces every
    /// plane to its target at once.
    #[test]
    fn a_recorded_airstrike_enters_facing_north() {
        use crate::rules::{cncnet_client::CncnetClient, recording_rules::RecordingRules};
        let clients = [None, Some(CncnetClient::V9_5_3), Some(CncnetClient::V9_5_4)];
        for (client, distance) in clients
            .into_iter()
            .flat_map(|c| [(c, None), (c, Some(512))])
        {
            let Some((mut rules, mut sim, boris, target)) = world() else {
                return;
            };
            rules.set_phobos_for_test(true);
            rules.set_recording_for_test(client.map(RecordingRules::new));
            let ty = rules.object_mut_for_test("BPLN").expect("BPLN type");
            ty.spawn_distance_from_target = distance;
            let effects = &mut FrameEffects::default();
            let sortie = sim.create_airstrike_aircraft(boris, target, "BPLN", 1, &rules, effects);
            let entities = &sim.substrate.entities;
            let facing = entities.body_facing(sortie.aircraft[0]).unwrap();
            // A turn just begun is off by less than one step of it.
            let north = facing.current(sim.session.binary_frame()) < 0x200;
            assert_eq!(north, client.is_some(), "{client:?} {distance:?}");
            let turns = facing.destination() != 0;
            assert_eq!(
                turns,
                client.is_none() || distance.is_some(),
                "{client:?} {distance:?}"
            );
        }
    }
}
