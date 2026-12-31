//! Production boarding, cargo departure and save/load for stock IFVs.
//!
//! Native constructor/ReceiveGunner/RemoveGunner and cargo-head comparisons:
//! tools/spatial_oracle/ifv_turret_switching.{md,json}. These regressions feed
//! retail Battle rules through the ordinary spawn, command and passenger owners.
//! Boarding tests never assign the selected pair or cargo by hand; the empty
//! removal control starts its stale selection through the shared selector.

use super::{
    DepartureFailure, DepartureRoute, depart_cargo_head, exit_cell_position,
    reveal_unloaded_passenger,
};
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::combat_weapon::current_weapon;
use crate::sim::combat::threat_range::ScanMission;
use crate::sim::command::Command;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::movement::foot_navigation_coordinate;
use crate::sim::movement::ground_pose::foot_set_location_marked;
use crate::sim::pathfinding::PathGrid;
use crate::sim::snapshot::GameSnapshot;
use crate::sim::vision_fixtures::FogStateFixtures;
use crate::sim::world::Simulation;
use crate::sim::world::greatest_threat_represented;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::order_actor_admits;
use crate::sim::world::order_object_token_admits;
use crate::sim::world::path_grid_snapshot;

const OWNER: &str = "Americans";

fn arena(rules: &RuleSet) -> (Simulation, PathGrid) {
    let mut sim = Simulation::new();
    for (name, side) in [(OWNER, 0), ("Russians", 1)] {
        let id = sim.interner.intern(name);
        sim.houses
            .register(HouseState::new(id, side, None, true, 0, 10));
    }
    let grid = crate::sim::arena_fixture::flat_arena(&mut sim, rules);
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    (sim, grid)
}

fn entity(sim: &Simulation, id: u64) -> &GameEntity {
    sim.substrate.entities.get(id).expect("live test object")
}

fn assert_selection(sim: &Simulation, ifv: u64, expected: (i32, i32)) {
    let ifv = entity(sim, ifv);
    assert_eq!(
        (ifv.current_weapon_number(), ifv.current_turret_index()),
        expected
    );
}

fn assert_current_weapon(sim: &Simulation, rules: &RuleSet, ifv: u64, expected: &str) {
    assert_eq!(
        current_weapon(
            entity(sim, ifv),
            rules.object("FV").expect("retail FV"),
            &sim.substrate.entities,
            rules,
            &sim.interner,
        )
        .map(|weapon| weapon.id.as_str()),
        Some(expected)
    );
}

fn spawn_and_board(sim: &mut Simulation, rules: &RuleSet, passenger_type: &str) -> (u64, u64) {
    let ifv = sim
        .spawn_object("FV", OWNER, 16, 16, 64, rules)
        .expect("spawn retail FV");
    assert_selection(sim, ifv, (0, 0));
    assert_current_weapon(sim, rules, ifv, "HoverMissile");
    let passenger = sim
        .spawn_object(passenger_type, OWNER, 16, 15, 64, rules)
        .unwrap_or_else(|| panic!("spawn retail {passenger_type}"));
    assert!(
        sim.object_type(entity(sim, ifv).type_ref(), rules)
            .is_some()
    );
    assert!(
        sim.object_type(entity(sim, passenger).type_ref(), rules)
            .is_some()
    );
    assert!(order_actor_admits(&sim.substrate.entities, passenger));
    assert!(order_object_token_admits(
        &sim.substrate.entities,
        &sim.terrain_objects,
        ifv
    ));
    assert!(sim.apply_command(
        OWNER,
        &Command::clicked_mission(
            passenger,
            crate::sim::mission::MissionType::Enter,
            crate::sim::combat::TargetKind::Entity(ifv)
        ),
        Some(rules),
    ));
    // The Infantry setter's HELLO (`0x0051AC4B`) leaves the IFV its contact.
    assert_eq!(
        entity(sim, passenger).seldom.radio_contacts.slot(0),
        Some(ifv)
    );
    // Walk to the occupied transport cell through the production entry path.
    let grid = path_grid_snapshot(&sim.map.path_grid).unwrap();
    for _ in 0..240 {
        sim.advance_tick(&[], Some(rules), Some(&grid), None, 33);
        if sim.substrate.entities.passenger_role(passenger).is_inside_transport()
        {
            break;
        }
    }
    assert_boarded(sim, ifv, passenger);
    (ifv, passenger)
}

fn assert_boarded(sim: &Simulation, ifv: u64, passenger: u64) {
    let cargo = sim
        .substrate
        .entities
        .passenger_role(ifv)
        .cargo()
        .expect("IFV cargo");
    assert_eq!(cargo.passengers(), [passenger]);
    assert_eq!(cargo.passenger_sizes(), [1.0]);
    assert_eq!(cargo.total_size(), 1);
    let pax = entity(sim, passenger);
    assert_eq!(
        sim.substrate.entities.passenger_role(passenger).inside_transport(),
        Some((ifv, false))
    );
    assert!(sim.substrate.entities.in_limbo(passenger));
    assert!(!sim.live_object_order_snapshot().contains(&passenger));
}

fn unload_at_clear_exit(sim: &mut Simulation, rules: &RuleSet, ifv: u64, passenger: u64) {
    let exit = (
        entity(sim, ifv).position.rx(),
        entity(sim, ifv).position.ry() + 1,
    );
    assert_eq!(
        depart_cargo_head(
            sim,
            rules,
            ifv,
            DepartureRoute::Vehicle,
            |sim, departing, _| {
                assert_eq!(departing, passenger);
                // FootClass::RemoveFirstPassenger 4DE710 resets the gunner before
                // UnitClass::Mission_Unload attempts the passenger's Unlimbo.
                assert_selection(sim, ifv, (0, 0));
                let position =
                    exit_cell_position(&sim.substrate.entities, departing, exit.0, exit.1, 0);
                reveal_unloaded_passenger(
                    sim,
                    rules,
                    ifv,
                    departing,
                    position,
                    crate::sim::world::PlacementEvidence::MarkSucceeded,
                    None,
                    &mut crate::sim::world::FrameEffects::default(),
                )
            },
            &mut crate::sim::world::FrameEffects::default()
        ),
        Ok(())
    );
    assert_selection(sim, ifv, (0, 0));
    assert_current_weapon(sim, rules, ifv, "HoverMissile");
    let cargo = sim.substrate.entities.passenger_role(ifv).cargo().unwrap();
    assert!(cargo.is_empty());
    assert!(cargo.passenger_sizes().is_empty());
    assert_eq!(cargo.total_size(), 0);
    let pax = entity(sim, passenger);
    assert!(sim.substrate.entities.passenger_role(passenger).is_none());
    assert!(!sim.substrate.entities.in_limbo(passenger));
    assert_eq!((pax.position.rx(), pax.position.ry()), exit);
    assert_eq!(
        sim.live_object_order_snapshot()
            .iter()
            .filter(|&&id| id == passenger)
            .count(),
        1
    );
}

/// Infantry51F190 -> Foot4D76F8 ->6FFBE0 sends Enter7 with the clicked
/// transport as Destination; Event4C747C preserves that object token. Its
/// coordinate belongs to Foot4DBDF0 (foot_navigation_coordinate corpus).
/// This is a production command regression, not a whole boarding comparison.
#[test]
fn retail_infantry_enter_keeps_the_transport_destination_reference() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let (mut sim, _) = arena(rules);
    let ifv = sim.spawn_object("FV", OWNER, 16, 16, 64, rules).unwrap();
    let passenger = sim.spawn_object("E1", OWNER, 16, 15, 64, rules).unwrap();
    let transport_coord = foot_navigation_coordinate(
        &sim.substrate.entities,
        sim.map.resolved_terrain.as_ref(),
        ifv,
    )
    .unwrap();

    assert!(sim.apply_command(
        OWNER,
        &Command::clicked_mission(
            passenger,
            crate::sim::mission::MissionType::Enter,
            crate::sim::combat::TargetKind::Entity(ifv)
        ),
        Some(rules),
    ));
    let passenger = entity(&sim, passenger);
    assert_eq!(
        passenger.navigation.nav_com(),
        Some(crate::sim::components::NavTargetRef::object(ifv)),
        "the native Enter destination is the clicked object, retaining its identity"
    );
    assert_eq!(
        passenger.locomotor.as_ref().unwrap().walk_destination(),
        Some(transport_coord),
        "the class setter samples the transport's shared +4C coordinate"
    );
}

#[test]
fn retail_loaded_ifv_survives_transport_snapshot_unload_and_reentry() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let (mut sim, grid) = arena(rules);
    let (ifv, engineer) = spawn_and_board(&mut sim, rules, "ENGINEER");
    let initial_cargo =
        serde_json::to_value(sim.substrate.entities.passenger_role(ifv).cargo().unwrap()).unwrap();
    let boat = sim.spawn_object("LCRF", OWNER, 16, 19, 64, rules).unwrap();
    assert!(crate::sim::passenger::can_enter_transport(
        sim.playfield_bounds(),
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.interner,
        &sim.type_tech_levels,
        &sim.house_alliances,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &sim.ares_tunnels,
        rules,
        ifv,
        boat
    ));
    assert!(sim.apply_command(
        OWNER,
        &Command::clicked_mission(
            ifv,
            crate::sim::mission::MissionType::Enter,
            crate::sim::combat::TargetKind::Entity(boat)
        ),
        Some(rules)
    ));
    for _ in 0..600 {
        sim.advance_tick(&[], Some(rules), Some(&grid), None, 67);
        if sim.substrate.entities.passenger_role(ifv).is_inside_transport() {
            break;
        }
    }
    assert_eq!(
        sim.substrate.entities.passenger_role(ifv).inside_transport_id(),
        Some(boat)
    );
    assert_boarded(&sim, ifv, engineer);
    assert_selection(&sim, ifv, (1, 2));
    let outer_cargo = sim.substrate.entities.passenger_role(boat).cargo().unwrap();
    assert_eq!(outer_cargo.passengers(), [ifv]);
    assert_eq!(outer_cargo.total_size(), 3);

    let terrain_template = sim.map.resolved_terrain.as_ref().unwrap().clone();
    let bytes = GameSnapshot::save(&sim, 0, 0, "nested repair IFV", 0);
    let mut dangling = GameSnapshot::load(&bytes).unwrap().sim;
    dangling
        .substrate
        .entities
        .passenger_role_mut_for_test(ifv)
        .unwrap()
        .set_inside_transport(u64::MAX, false);
    let error = dangling.restore_after_snapshot_load().unwrap_err();
    assert!(format!("{error:?}").contains("passenger_role.inside"));
    let mut sim = GameSnapshot::load(&bytes)
        .expect("nested cargo snapshot")
        .sim;
    sim.restore_after_snapshot_load()
        .expect("both parent and own cargo resolve");
    sim.resolve_type_handles(rules);
    sim.install_resolved_terrain_for_new_map(terrain_template);
    assert!(sim.rebuild_dynamic_navigation(rules));
    assert_eq!(
        sim.substrate.entities.passenger_role(ifv).inside_transport_id(),
        Some(boat)
    );
    assert_boarded(&sim, ifv, engineer);
    assert_current_weapon(&sim, rules, ifv, "RepairBullet");

    assert_eq!(
        depart_cargo_head(
            &mut sim,
            rules,
            boat,
            DepartureRoute::Vehicle,
            |sim, departing, _| {
                assert_eq!(departing, ifv);
                let position = exit_cell_position(&sim.substrate.entities, departing, 16, 20, 0);
                reveal_unloaded_passenger(
                    sim,
                    rules,
                    boat,
                    departing,
                    position,
                    crate::sim::world::PlacementEvidence::MarkSucceeded,
                    None,
                    &mut crate::sim::world::FrameEffects::default(),
                )
            },
            &mut crate::sim::world::FrameEffects::default()
        ),
        Ok(())
    );
    assert_eq!(
        sim.substrate.entities.passenger_role(ifv).inside_transport_id(),
        None
    );
    assert!(!sim.substrate.entities.in_limbo(ifv));
    assert_eq!(
        serde_json::to_value(sim.substrate.entities.passenger_role(ifv).cargo().unwrap()).unwrap(),
        initial_cargo
    );
    assert_boarded(&sim, ifv, engineer);
    assert_current_weapon(&sim, rules, ifv, "RepairBullet");
    unload_at_clear_exit(&mut sim, rules, ifv, engineer);
    assert!(sim.apply_command(
        OWNER,
        &Command::clicked_mission(
            engineer,
            crate::sim::mission::MissionType::Enter,
            crate::sim::combat::TargetKind::Entity(ifv)
        ),
        Some(rules)
    ));
    let grid = path_grid_snapshot(&sim.map.path_grid).unwrap();
    for _ in 0..240 {
        sim.advance_tick(&[], Some(rules), Some(&grid), None, 67);
        if sim
            .substrate
            .entities
            .passenger_role(engineer)
            .is_inside_transport()
        {
            break;
        }
    }
    assert_boarded(&sim, ifv, engineer);
    assert_current_weapon(&sim, rules, ifv, "RepairBullet");
}

#[test]
fn retail_ifv_boarding_and_departure_retry_keep_one_selection_owner() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    // Original physical RULESMD readers plus ReceiveGunner 746420 establish
    // these values. The final production Battle/Hills rules remain the inputs.
    for (passenger_type, expected, weapon) in [
        ("E1", (2, 1), "CRM60"),
        ("ENGINEER", (1, 2), "RepairBullet"),
        ("SHK", (6, 3), "CRElectricBolt"),
        ("GGI", (16, 3), "CRMissileLauncher"),
    ] {
        let (mut sim, _) = arena(rules);
        let (ifv, passenger) = spawn_and_board(&mut sim, rules, passenger_type);
        assert_selection(&sim, ifv, expected);
        assert_current_weapon(&sim, rules, ifv, weapon);
        let before_cargo =
            serde_json::to_value(sim.substrate.entities.passenger_role(ifv).cargo().unwrap()).unwrap();
        assert_eq!(
            depart_cargo_head(
                &mut sim,
                rules,
                ifv,
                DepartureRoute::Vehicle,
                |sim, departing, _| {
                    assert_eq!(departing, passenger);
                    assert_selection(sim, ifv, (0, 0));
                    Err(DepartureFailure::Placement)
                },
                &mut crate::sim::world::FrameEffects::default(),
            ),
            Err(DepartureFailure::Placement)
        );
        assert_selection(&sim, ifv, expected);
        assert_current_weapon(&sim, rules, ifv, weapon);
        assert_boarded(&sim, ifv, passenger);
        assert_eq!(
            serde_json::to_value(sim.substrate.entities.passenger_role(ifv).cargo().unwrap()).unwrap(),
            before_cargo,
            "{passenger_type}: a refused exit restores exact cargo bookkeeping"
        );
        unload_at_clear_exit(&mut sim, rules, ifv, passenger);
    }
}

#[test]
fn retail_empty_ifv_departure_resets_selection_without_a_passenger() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let (mut sim, _) = arena(rules);
    let ifv = sim
        .spawn_object("FV", OWNER, 16, 16, 64, rules)
        .expect("spawn retail FV");
    assert_selection(&sim, ifv, (0, 0));
    let initial_cargo =
        serde_json::to_value(sim.substrate.entities.passenger_role(ifv).cargo().unwrap()).unwrap();
    for initial in [(0, 0), (2, 1)] {
        // The native Foot4DE710 -> Unit7464E0 null-passenger control resets
        // even an already-empty hold. Select the stale mode with the same
        // owner used by ReceiveGunner, without fabricating a cargo entry.
        sim.substrate
            .entities
            .get_mut(ifv)
            .unwrap()
            .set_gunner_weapon(initial.0, rules.object("FV").unwrap(), rules.ares());
        assert_selection(&sim, ifv, initial);
        assert_eq!(
            depart_cargo_head(
                &mut sim,
                rules,
                ifv,
                DepartureRoute::Vehicle,
                |_, _, _| { panic!("an empty hold must never attempt passenger placement") },
                &mut crate::sim::world::FrameEffects::default()
            ),
            Err(DepartureFailure::NoCargo)
        );
        assert_selection(&sim, ifv, (0, 0));
        assert_current_weapon(&sim, rules, ifv, "HoverMissile");
        assert_eq!(
            serde_json::to_value(sim.substrate.entities.passenger_role(ifv).cargo().unwrap()).unwrap(),
            initial_cargo
        );
    }
}

#[test]
fn retail_boarded_ifv_snapshot_restores_selection_and_cargo_then_unloads() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let (mut sim, _) = arena(rules);
    let (ifv, passenger) = spawn_and_board(&mut sim, rules, "ENGINEER");
    assert_selection(&sim, ifv, (1, 2));
    let cargo = serde_json::to_value(sim.substrate.entities.passenger_role(ifv).cargo().unwrap()).unwrap();
    let terrain_template = sim.map.resolved_terrain.as_ref().unwrap().clone();
    let bytes = GameSnapshot::save(&sim, 0, 0, "ifv gunner", 0);
    let mut restored = GameSnapshot::load(&bytes).expect("IFV snapshot").sim;
    restored
        .restore_after_snapshot_load()
        .expect("passenger and transport identities resolve");
    restored.resolve_type_handles(rules);
    // The app supplies map geometry again after load. This clear arena has no
    // dynamic overlay or bridge changes to replay onto that template.
    restored.install_resolved_terrain_for_new_map(terrain_template);
    assert!(restored.rebuild_dynamic_navigation(rules));
    assert_selection(&restored, ifv, (1, 2));
    assert_current_weapon(&restored, rules, ifv, "RepairBullet");
    assert_boarded(&restored, ifv, passenger);
    assert_eq!(
        serde_json::to_value(restored.substrate.entities.passenger_role(ifv).cargo().unwrap()).unwrap(),
        cargo
    );
    unload_at_clear_exit(&mut restored, rules, ifv, passenger);
}

#[test]
fn retail_gi_ifv_fires_its_selected_weapon_without_changing_the_turret() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let (mut sim, grid) = arena(rules);
    let (ifv, passenger) = spawn_and_board(&mut sim, rules, "E1");
    assert_selection(&sim, ifv, (2, 1));
    assert_current_weapon(&sim, rules, ifv, "CRM60");
    let target = sim
        .spawn_object("HTNK", "Russians", 20, 16, 192, rules)
        .expect("spawn target");
    assert!(sim.apply_command(
        OWNER,
        &Command::Attack {
            attacker_id: ifv,
            target_id: target,
        },
        Some(rules),
    ));
    let mut fired = false;
    for _ in 0..120 {
        sim.fire_events.clear_for_test();
        sim.advance_tick(&[], Some(rules), Some(&grid), None, 67);
        assert_selection(&sim, ifv, (2, 1));
        if let Some(event) = sim
            .fire_events
            .iter()
            .find(|event| event.attacker_id == ifv)
        {
            assert_eq!(sim.interner.resolve(event.weapon_id), "CRM60");
            assert!(sim.substrate.entities.rearm_timer(ifv).unwrap().duration() > 0);
            fired = true;
            break;
        }
    }
    assert!(fired, "the boarded GI IFV never fired its retail weapon");
    assert_boarded(&sim, ifv, passenger);
    assert_current_weapon(&sim, rules, ifv, "CRM60");
}

#[test]
fn retail_sniper_ifv_guard_scan_uses_its_boarded_weapon_range() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    assert_eq!(rules.object("SNIPE").unwrap().ifv_mode, 5);
    assert_eq!(rules.weapon("AWPE").unwrap().range_leptons, 14 * 256);
    assert_eq!(rules.weapon("HoverMissile").unwrap().range_leptons, 6 * 256);

    for (distance, expected_pick) in [(12, true), (15, false)] {
        let (mut sim, _) = arena(rules);
        let (ifv, passenger) = spawn_and_board(&mut sim, rules, "SNIPE");
        assert_selection(&sim, ifv, (5, 1));
        assert_current_weapon(&sim, rules, ifv, "AWPE");
        let (x, y) = (
            entity(&sim, ifv).position.rx(),
            entity(&sim, ifv).position.ry(),
        );
        // The target appears after boarding. Shared sight from another unit
        // can reveal it beyond the IFV's own Sight=8.
        let target = sim
            .spawn_object("E2", "Russians", x + distance, y, 192, rules)
            .expect("spawn visible infantry target");
        // The player has seen the enemy: the campaign scan gate needs +0x41B.
        crate::sim::arena_fixture::discover(&mut sim, target);
        let owner = entity(&sim, ifv).owner();
        sim.fog.reveal_all_for_owner(owner);
        let pick = greatest_threat_represented(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &mut sim.substrate,
            &sim.bombs,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.terrain_objects,
            &sim.session,
            &mut sim.scenario_rng,
            &sim.fog,
            &sim.house_alliances,
            &sim.active_wave_links,
            &*sim.team_script_vm,
            &sim.houses,
            sim.map.zone_grid.as_ref(),
            sim.map.path_grid.as_deref(),
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &sim.power_states,
            rules,
            None,
            ifv,
            ScanMission::Guard,
            None,
        )
        .and_then(crate::sim::combat::TargetKind::object_id);
        assert_eq!(
            pick,
            expected_pick.then_some(target),
            "sniper IFV Guard scan at {distance} cells"
        );
        assert_boarded(&sim, ifv, passenger);
        assert_selection(&sim, ifv, (5, 1));

        // RemoveGunner restores HoverMissile. The same Guard scan must stop
        // accepting the distant infantry once its longer-range gunner leaves.
        unload_at_clear_exit(&mut sim, rules, ifv, passenger);
        assert_eq!(
            greatest_threat_represented(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                &mut sim.substrate,
                &sim.bombs,
                &sim.interner,
                &sim.type_tech_levels,
                &sim.terrain_objects,
                &sim.session,
                &mut sim.scenario_rng,
                &sim.fog,
                &sim.house_alliances,
                &sim.active_wave_links,
                &*sim.team_script_vm,
                &sim.houses,
                sim.map.zone_grid.as_ref(),
                sim.map.path_grid.as_deref(),
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                &sim.power_states,
                rules,
                None,
                ifv,
                ScanMission::Guard,
                None
            )
            .and_then(crate::sim::combat::TargetKind::object_id),
            None,
            "empty IFV Guard scan at {distance} cells"
        );
    }
}

fn temporal_attack_arena(rules: &RuleSet) -> (Simulation, PathGrid, u64, u64, u64) {
    let (mut sim, grid) = arena(rules);
    let (ifv, passenger) = spawn_and_board(&mut sim, rules, "CLEG");
    assert_selection(&sim, ifv, (10, 3));
    assert!(entity(&sim, ifv).temporal().has_link());
    assert!(!entity(&sim, passenger).temporal().has_link());
    let target = sim
        .spawn_object("HTNK", "Russians", 20, 16, 192, rules)
        .expect("retail Temporal target");
    assert!(sim.apply_command(
        OWNER,
        &Command::Attack {
            attacker_id: ifv,
            target_id: target,
        },
        Some(rules),
    ));
    let mut fired = false;
    for _ in 0..120 {
        sim.fire_events.clear_for_test();
        sim.advance_tick(&[], Some(rules), Some(&grid), None, 67);
        fired |= sim.fire_events.iter().any(|event| event.attacker_id == ifv);
        if fired && entity(&sim, target).temporal().is_warped() {
            break;
        }
    }
    assert!(
        fired,
        "the boarded CLEG IFV must fire through ordinary Attack"
    );
    let frame = sim.session.binary_frame() as i32;
    assert!(sim.substrate.entities.rearm_timer(ifv).unwrap().remaining(frame) > 0);
    assert!(entity(&sim, target).temporal().is_warped());
    (sim, grid, ifv, passenger, target)
}

#[path = "gunner_temporal_tests.rs"]
mod temporal;

// Phobos `ROF.RandomDelay` (`0x006FD0B5`) redraws the full-rearm jitter, so
// these stock goldens only hold without the capability.
#[cfg(not(feature = "phobos"))]
#[path = "gunner_temporal_oracle_tests.rs"]
mod temporal_oracle;

/// Infantry run Mission_Enter (`0x004D9290`, InfantryClass vt+0x240) on
/// their way in: DOCKING to the transport, then the Rate epilogue,
/// `ftol([Enter] Rate × 900)` plus one RandomRanged(0, 2) on the Scenario
/// stream (`0x004D946C..0x004D9497`).
#[test]
fn retail_a_walking_passenger_runs_mission_enter() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let (mut sim, _) = arena(rules);
    let ifv = sim.spawn_object("FV", OWNER, 16, 16, 64, rules).unwrap();
    let gi = sim.spawn_object("E1", OWNER, 10, 16, 64, rules).unwrap();
    assert!(sim.apply_command(
        OWNER,
        &Command::clicked_mission(
            gi,
            crate::sim::mission::MissionType::Enter,
            crate::sim::combat::TargetKind::Entity(ifv)
        ),
        Some(rules),
    ));
    assert_eq!(
        sim.substrate.entities.mission(gi).unwrap().current(),
        crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Enter)
    );
    let mut replay = sim.scenario_rng.clone();
    let delay = crate::sim::mission::authority::rate_epilogue(
        rules,
        crate::sim::mission::MissionType::Enter,
        &mut replay,
    );
    crate::sim::world::dispatch_foot_mission(
        &mut sim,
        gi,
        rules,
        &mut crate::sim::world::ObjectAiCtx::default(),
    )
    .unwrap();
    assert_eq!(sim.scenario_rng.state(), replay.state());
    assert_eq!(
        sim.substrate
            .entities
            .mission(gi)
            .unwrap()
            .dispatch_timer()
            .delay(),
        delay
    );
    assert_eq!(entity(&sim, gi).seldom.radio_contacts.slot(0), Some(ifv));
}

/// A transport's DOCKING asks a passenger it holds NEED_TO_MOVE and sends
/// him MOVE_HERE with itself (Unit `0x00737994..0x00737A95`). One already in
/// its cell answers ALREADY_THERE (Foot `0x004D9139..0x004D9189`), and the
/// transport BREAKs the contact but answers ROGER, so his Mission_Enter
/// (`0x004D9290`) does not idle him.
#[test]
fn retail_a_refused_move_here_breaks_the_passengers_contact() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let (mut sim, _) = arena(rules);
    let ifv = sim.spawn_object("FV", OWNER, 16, 16, 64, rules).unwrap();
    let gi = sim.spawn_object("E1", OWNER, 15, 16, 64, rules).unwrap();
    let enter = crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Enter);
    sim.substrate.mission_assign_exact(gi, enter, 0).unwrap();
    assert_eq!(
        crate::sim::radio::transmit(
            &mut sim,
            gi,
            ifv,
            crate::sim::radio::RadioMessage::Hello,
            crate::sim::radio::RadioPayload::default(),
            rules,
            &mut crate::sim::world::FrameEffects::default(),
        ),
        crate::sim::radio::RadioResponse::Roger
    );
    let at = crate::sim::movement::ground_pose::position_world_coord(&entity(&sim, ifv).position);
    foot_set_location_marked(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.houses,
        &mut sim.map.zone_grid,
        &mut sim.map.path_grid,
        &sim.map.structure_navigation_cells,
        &mut sim.map.resolved_terrain,
        &mut sim.map.overlay_grid,
        &mut sim.power_states,
        &sim.trigger_runtime,
        gi,
        at,
        rules,
        None,
    );

    crate::sim::world::dispatch_foot_mission(
        &mut sim,
        gi,
        rules,
        &mut crate::sim::world::ObjectAiCtx::default(),
    )
    .unwrap();

    let pax = entity(&sim, gi);
    let pax_mission = sim.substrate.entities.mission(gi).unwrap();
    assert!(
        pax.seldom.radio_contacts.is_empty(),
        "the transport broke it"
    );
    assert!(entity(&sim, ifv).seldom.radio_contacts.is_empty());
    assert_eq!(pax_mission.effective(), enter);
    assert_eq!(
        pax_mission.queued(),
        crate::sim::mission::MissionId::NONE,
        "he does not idle"
    );
    assert!(!sim.substrate.entities.passenger_role(passenger).is_inside_transport());
}

#[test]
fn a_shore_repair_ifv_can_service_an_allied_carrier_without_spending_credits() {
    use crate::sim::combat::{EntityDamageEvent, ReceiverCallFlags};
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP26S6.MAP")
    else {
        return;
    };
    let rules = &retail.rules;
    let (mut sim, _) = arena(rules);
    crate::sim::arena_fixture::flood(
        &mut sim,
        rules,
        32,
        (0..32).flat_map(|y| (17..32).map(move |x| (x, y))),
    );
    let owner = sim.interner.intern(OWNER);
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .economy_mut_for_test()
        .add_credits(5000);
    let (ifv, _) = spawn_and_board(&mut sim, rules, "ENGINEER");
    let ship = sim
        .spawn_object("CARRIER", OWNER, 17, 16, 0, rules)
        .unwrap();
    let ap = sim.interner.intern("AP");
    sim.commit_direct_damage_receiver(
        rules,
        None,
        EntityDamageEvent::direct_receiver(
            ship,
            200,
            0,
            0,
            None,
            ap,
            ReceiverCallFlags {
                ignore_defenses: true,
                arg6: false,
            },
        ),
        &mut crate::sim::world::FrameEffects::default(),
    );
    let hp = sim.substrate.entities.health(ship).unwrap().current();
    let money = crate::sim::credit_income::available_money(&sim.houses, owner);
    assert!(sim.apply_command(
        OWNER,
        &Command::Attack {
            attacker_id: ifv,
            target_id: ship
        },
        Some(rules)
    ));
    let grid = path_grid_snapshot(&sim.map.path_grid).unwrap();
    for _ in 0..240 {
        sim.advance_tick(&[], Some(rules), Some(&grid), None, 22);
        if sim.substrate.entities.health(ship).unwrap().current() > hp {
            break;
        }
    }
    assert!(sim.substrate.entities.health(ship).unwrap().current() > hp);
    assert_eq!(
        crate::sim::credit_income::available_money(&sim.houses, owner),
        money
    );
}
